//! HTTP handlers for Studio orders dashboard, refunds, BYO notifications, and CSV reports (`#139`, `#145`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::time::utc_text;
use worker::{Env, Request, Response, Result};

use super::{OrdersRoute, logic, sql};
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
struct FulfilmentBody {
    status: String,
    #[serde(default)]
    notify: bool,
}

#[derive(Deserialize)]
struct RefundBody {
    id: String,
    amount_minor: i64,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
struct ReconcileRefundBody {
    refund_id: String,
    provider_refund_id: Option<String>,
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

pub async fn handle(mut req: Request, env: &Env, route: OrdersRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (OrdersRoute::List { .. } | OrdersRoute::SalesCsv { .. } | OrdersRoute::SalesJson { .. }, "GET")
            | (
                OrdersRoute::Fulfilment { .. }
                    | OrdersRoute::Refund { .. }
                    | OrdersRoute::ReconcileRefund { .. },
                "POST"
            )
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
        OrdersRoute::List { .. } => {
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Read) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let rows = d1::all(
                &db,
                &Statement {
                    sql: sql::ORDER_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(200),
                    ],
                },
            )
            .await?;
            let accept = req.headers().get("Accept")?.unwrap_or_default();
            if accept.contains("text/html") && !accept.contains("application/json") {
                let summaries: Vec<logic::OrderSummary> = rows
                    .into_iter()
                    .filter_map(|v| serde_json::from_value(v).ok())
                    .collect();
                let html = logic::render_orders_dashboard_html(ws, site, &summaries);
                let resp = Response::from_html(html)?;
                resp.headers().set("Cache-Control", "no-store")?;
                return Ok(resp);
            }
            to_response(ok(200, json!({ "ok": true, "orders": rows })))
        }
        OrdersRoute::SalesCsv { .. } | OrdersRoute::SalesJson { .. } => {
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Read) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let rows = d1::all(
                &db,
                &Statement {
                    sql: sql::SALES_REPORT_AGGREGATE,
                    params: vec![Param::Text(ws.to_string()), Param::Text(site.to_string())],
                },
            )
            .await?;
            if matches!(route, OrdersRoute::SalesJson { .. }) {
                return to_response(ok(200, json!({ "ok": true, "report": rows })));
            }
            let parsed: Vec<logic::SalesReportRow> = rows
                .into_iter()
                .filter_map(|v| serde_json::from_value(v).ok())
                .collect();
            let csv = logic::render_sales_csv(&parsed);
            let resp = Response::ok(csv)?;
            resp.headers().set("Content-Type", "text/csv; charset=utf-8")?;
            resp.headers()
                .set("Content-Disposition", "attachment; filename=\"sales-report.csv\"")?;
            resp.headers().set("Cache-Control", "no-store")?;
            Ok(resp)
        }
        OrdersRoute::Fulfilment { order_id, .. } => {
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Publish) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let Some(body) = read_json::<FulfilmentBody>(&mut req, 4 * 1024).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            if !logic::is_valid_fulfilment_status(&body.status) {
                return to_response(respond::json_error(400, "invalid_fulfilment_status", &[]));
            }
            if d1::first(
                &db,
                &Statement {
                    sql: sql::ORDER_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(order_id.clone()),
                    ],
                },
            )
            .await?
            .is_none()
            {
                return to_response(respond::json_error(404, "order_not_found", &[]));
            }
            let now = utc_text(publish::drive::real_now());
            let actor = principal.user_id.to_string();
            d1::run(
                &db,
                &Statement {
                    sql: sql::ORDER_UPDATE_FULFILMENT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(order_id.clone()),
                        Param::Text(body.status.clone()),
                        Param::Text(now.clone()),
                    ],
                },
            )
            .await?;
            let detail = format!("fulfilment={} notify={}", body.status, body.notify);
            let _ = d1::first(
                &db,
                &Statement {
                    sql: sql::ORDER_AUDIT_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(order_id.clone()),
                        Param::Text("fulfilment_updated".into()),
                        Param::Text(detail),
                        Param::Text(actor),
                        Param::Text(now),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "order_id": order_id, "fulfilment_status": body.status })))
        }
        OrdersRoute::Refund { order_id, .. } => {
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Publish) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let Some(body) = read_json::<RefundBody>(&mut req, 4 * 1024).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            let Some(order_val) = d1::first(
                &db,
                &Statement {
                    sql: sql::ORDER_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(order_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "order_not_found", &[]));
            };
            let total_minor = order_val.get("total_minor").and_then(Value::as_i64).unwrap_or(0);
            let refunded_minor = order_val.get("refunded_minor").and_then(Value::as_i64).unwrap_or(0);
            if !logic::is_valid_refund_amount(body.amount_minor, total_minor, refunded_minor) {
                return to_response(respond::json_error(400, "invalid_refund_amount", &[]));
            }
            let now = utc_text(publish::drive::real_now());
            let actor = principal.user_id.to_string();
            let reason = if body.reason.trim().is_empty() {
                "requested_by_operator".to_string()
            } else {
                body.reason.trim().chars().take(200).collect()
            };
            d1::run(
                &db,
                &Statement {
                    sql: sql::REFUND_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(body.id.clone()),
                        Param::Text(order_id.clone()),
                        Param::Int(body.amount_minor),
                        Param::Text(reason.clone()),
                        Param::Null,
                        Param::Text(actor.clone()),
                        Param::Text(now.clone()),
                    ],
                },
            )
            .await?;
            let _ = d1::first(
                &db,
                &Statement {
                    sql: sql::ORDER_AUDIT_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(order_id.clone()),
                        Param::Text("refund_requested".into()),
                        Param::Text(format!("refund_id={} amount={}", body.id, body.amount_minor)),
                        Param::Text(actor),
                        Param::Text(now),
                    ],
                },
            )
            .await?;
            // Pending until reconciled by verified provider webhook.
            to_response(ok(202, json!({ "ok": true, "refund_id": body.id, "status": "pending" })))
        }
        OrdersRoute::ReconcileRefund { .. } => {
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Publish) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let Some(body) = read_json::<ReconcileRefundBody>(&mut req, 4 * 1024).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            let now = utc_text(publish::drive::real_now());
            let Some(ref_row) = d1::first(
                &db,
                &Statement {
                    sql: sql::REFUND_MARK_SUCCEEDED,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(body.refund_id.clone()),
                        body.provider_refund_id.map_or(Param::Null, Param::Text),
                        Param::Text(now.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "refund_not_pending", &[]));
            };
            let order_id = ref_row
                .get("order_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let amount_minor = ref_row
                .get("amount_minor")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let _ = d1::first(
                &db,
                &Statement {
                    sql: sql::ORDER_APPLY_REFUND,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(order_id),
                        Param::Int(amount_minor),
                        Param::Text(now),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "refund_id": body.refund_id, "status": "succeeded" })))
        }
    }
}
