//! HTTP handlers for Studio inventory management (`#131`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use sws_assets::time::utc_text;
use worker::{Env, Request, Response, Result};

use super::{InventoryRoute, logic, sql};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::{d1, publish};

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct SetStockBody {
    stock_qty: i64,
    #[serde(default = "default_true")]
    track_inventory: bool,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
struct AdjustStockBody {
    delta: i64,
    #[serde(default)]
    reason: Option<String>,
}

fn default_true() -> bool {
    true
}

async fn read_json_body<T: for<'de> Deserialize<'de>>(req: &mut Request, cap: usize) -> Result<Option<T>> {
    let mut lim = BodyLimiter::new(cap);
    let mut buf = Vec::new();
    let Ok(mut stream) = req.stream() else {
        return Ok(None);
    };
    while let Some(chunk) = stream.next().await {
        let Ok(bytes) = chunk else {
            return Ok(None);
        };
        if lim.push(bytes.len()).is_err() {
            return Ok(None);
        }
        buf.extend_from_slice(&bytes);
    }
    Ok(serde_json::from_slice(&buf).ok())
}

pub async fn handle(mut req: Request, env: &Env, route: InventoryRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (InventoryRoute::List { .. }, "GET")
            | (InventoryRoute::SetStock { .. }, "PUT")
            | (InventoryRoute::AdjustStock { .. }, "POST")
    );
    if !allowed {
        return to_response(super::method_not_allowed(&route));
    }

    let url = req.url()?;
    let url_len = url.path().len() + url.query().map_or(0, |q| q.len() + 1);
    if url_len > MAX_URL_BYTES {
        return to_response(respond::reject(bounds::Reject::UriTooLong));
    }
    let headers = req.headers();
    let content_length = headers.get("Content-Length")?;
    let transfer_encoding = headers.get("Transfer-Encoding")?;
    let content_type = headers.get("Content-Type")?;
    if let Err(rej) = bounds::check_request_with_cap(
        &method,
        url_len,
        content_length.as_deref(),
        transfer_encoding.as_deref(),
        content_type.as_deref(),
        8 * 1024,
    ) {
        return to_response(respond::reject(rej));
    }

    let (ws, site) = route.ids();
    let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
        return to_response(respond::json_error(401, "unauthenticated", &[]));
    };
    let db = d1::database(env)?;
    let role = crate::auth_http::role_in(&db, ws, principal.user_id).await?;

    match &route {
        InventoryRoute::List { .. } => {
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Read) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let items = d1::all(
                &db,
                &Statement {
                    sql: sql::INVENTORY_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(500),
                    ],
                },
            )
            .await?;
            let audit = d1::all(
                &db,
                &Statement {
                    sql: sql::INVENTORY_AUDIT_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(100),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "items": items, "audit": audit })))
        }
        InventoryRoute::SetStock { sku, .. } => {
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Publish) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let Some(body) = read_json_body::<SetStockBody>(&mut req, 8 * 1024).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            if !logic::is_valid_stock_qty(body.stock_qty) {
                return to_response(respond::json_error(400, "invalid_stock_qty", &[]));
            }
            let now = utc_text(publish::drive::real_now());
            let actor = principal.user_id.to_string();
            let reason = logic::sanitize_reason(body.reason.as_deref(), "set_stock");
            let prev_qty = d1::first(
                &db,
                &Statement {
                    sql: sql::INVENTORY_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(sku.clone()),
                    ],
                },
            )
            .await?
            .and_then(|v| v.get("stock_qty").and_then(|x| x.as_i64()))
            .unwrap_or(0);
            let delta = body.stock_qty - prev_qty;
            d1::run(
                &db,
                &Statement {
                    sql: sql::INVENTORY_UPSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(sku.clone()),
                        Param::Int(body.stock_qty),
                        Param::Int(i64::from(body.track_inventory)),
                        Param::Text(actor.clone()),
                        Param::Text(now.clone()),
                    ],
                },
            )
            .await?;
            let _ = d1::first(
                &db,
                &Statement {
                    sql: sql::INVENTORY_AUDIT_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(sku.clone()),
                        Param::Int(delta),
                        Param::Text(reason),
                        Param::Text(actor),
                        Param::Text(now),
                    ],
                },
            )
            .await?;
            to_response(ok(
                200,
                json!({
                    "ok": true,
                    "sku": sku,
                    "stock_qty": body.stock_qty,
                    "track_inventory": body.track_inventory,
                }),
            ))
        }
        InventoryRoute::AdjustStock { sku, .. } => {
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Publish) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let Some(body) = read_json_body::<AdjustStockBody>(&mut req, 8 * 1024).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            if !logic::is_valid_delta(body.delta) {
                return to_response(respond::json_error(400, "invalid_delta", &[]));
            }
            let now = utc_text(publish::drive::real_now());
            let actor = principal.user_id.to_string();
            let reason = logic::sanitize_reason(body.reason.as_deref(), "manual_adjustment");
            let updated = d1::first(
                &db,
                &Statement {
                    sql: sql::INVENTORY_ADJUST_ATOMIC,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(sku.clone()),
                        Param::Int(body.delta),
                        Param::Text(actor.clone()),
                        Param::Text(now.clone()),
                    ],
                },
            )
            .await?;
            let Some(row) = updated else {
                return to_response(respond::json_error(409, "insufficient_stock", &[]));
            };
            let new_qty = row.get("stock_qty").and_then(|v| v.as_i64()).unwrap_or(0);
            let _ = d1::first(
                &db,
                &Statement {
                    sql: sql::INVENTORY_AUDIT_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(sku.clone()),
                        Param::Int(body.delta),
                        Param::Text(reason),
                        Param::Text(actor),
                        Param::Text(now),
                    ],
                },
            )
            .await?;
            to_response(ok(
                200,
                json!({
                    "ok": true,
                    "sku": sku,
                    "stock_qty": new_qty,
                }),
            ))
        }
    }
}
