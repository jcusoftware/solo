//! HTTP handlers for Studio promotions management (`#137`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use sws_assets::hash::sha256_hex;
use sws_assets::time::utc_text;
use worker::{Env, Request, Response, Result};

use super::{PromotionsRoute, sql};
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
struct UpsertDiscountBody {
    kind: String,
    value: i64,
    #[serde(default)]
    min_subtotal_minor: i64,
    #[serde(default)]
    max_redemptions: Option<i64>,
    #[serde(default = "default_true")]
    active: bool,
    #[serde(default)]
    starts_at: Option<String>,
    #[serde(default)]
    expires_at: Option<String>,
}

#[derive(Deserialize)]
struct CreateGiftCardBody {
    id: String,
    code: String,
    currency: String,
    initial_minor: i64,
    #[serde(default)]
    expires_at: Option<String>,
}

fn default_true() -> bool {
    true
}

async fn read_json<T: for<'de> Deserialize<'de>>(req: &mut Request, cap: usize) -> Result<Option<T>> {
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

pub async fn handle(mut req: Request, env: &Env, route: PromotionsRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (PromotionsRoute::DiscountsList { .. }, "GET")
            | (PromotionsRoute::DiscountUpsert { .. }, "PUT")
            | (PromotionsRoute::GiftCardsList { .. }, "GET" | "POST")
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
    if let Err(rej) = bounds::check_request_with_cap(
        &method,
        url_len,
        headers.get("Content-Length")?.as_deref(),
        headers.get("Transfer-Encoding")?.as_deref(),
        headers.get("Content-Type")?.as_deref(),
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
        PromotionsRoute::DiscountsList { .. } => {
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Read) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let discounts = d1::all(
                &db,
                &Statement {
                    sql: sql::DISCOUNT_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(200),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "discounts": discounts })))
        }
        PromotionsRoute::DiscountUpsert { code, .. } => {
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Publish) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let Some(body) = read_json::<UpsertDiscountBody>(&mut req, 8 * 1024).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            if !matches!(body.kind.as_str(), "percent" | "fixed_minor") || body.value <= 0 {
                return to_response(respond::json_error(400, "invalid_discount", &[]));
            }
            if body.kind == "percent" && body.value > 100 {
                return to_response(respond::json_error(400, "invalid_percent", &[]));
            }
            let now = utc_text(publish::drive::real_now());
            let actor = principal.user_id.to_string();
            d1::run(
                &db,
                &Statement {
                    sql: sql::DISCOUNT_UPSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(code.clone()),
                        Param::Text(body.kind),
                        Param::Int(body.value),
                        Param::Int(body.min_subtotal_minor.max(0)),
                        body.max_redemptions.map_or(Param::Null, Param::Int),
                        Param::Int(i64::from(body.active)),
                        body.starts_at.map_or(Param::Null, Param::Text),
                        body.expires_at.map_or(Param::Null, Param::Text),
                        Param::Text(actor),
                        Param::Text(now),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "code": code })))
        }
        PromotionsRoute::GiftCardsList { .. } if method == "GET" => {
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Read) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let cards = d1::all(
                &db,
                &Statement {
                    sql: sql::GIFT_CARD_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(200),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "gift_cards": cards })))
        }
        PromotionsRoute::GiftCardsList { .. } | PromotionsRoute::GiftCardCreate { .. } => {
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Publish) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let Some(body) = read_json::<CreateGiftCardBody>(&mut req, 8 * 1024).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            let norm_code = body.code.trim().to_ascii_uppercase();
            if norm_code.len() < 6 || body.initial_minor <= 0 || body.currency.len() != 3 {
                return to_response(respond::json_error(400, "invalid_gift_card", &[]));
            }
            let code_hash = sha256_hex(norm_code.as_bytes());
            let last4 = norm_code[norm_code.len() - 4..].to_string();
            let now = utc_text(publish::drive::real_now());
            let actor = principal.user_id.to_string();
            d1::run(
                &db,
                &Statement {
                    sql: sql::GIFT_CARD_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(body.id.clone()),
                        Param::Text(code_hash),
                        Param::Text(last4),
                        Param::Text(body.currency.to_ascii_uppercase()),
                        Param::Int(body.initial_minor),
                        body.expires_at.map_or(Param::Null, Param::Text),
                        Param::Text(actor.clone()),
                        Param::Text(now.clone()),
                    ],
                },
            )
            .await?;
            let _ = d1::first(
                &db,
                &Statement {
                    sql: sql::GIFT_CARD_LEDGER_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(body.id.clone()),
                        Param::Int(body.initial_minor),
                        Param::Int(body.initial_minor),
                        Param::Text("issued".into()),
                        Param::Text(actor),
                        Param::Text(now),
                    ],
                },
            )
            .await?;
            to_response(ok(201, json!({ "ok": true, "id": body.id })))
        }
    }
}
