//! HTTP handlers for `/api/sites/{ws}/{site}/schedules[/{id}]` (`#112`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::time::utc_text;
use worker::{Env, Request, Response, Result};

use super::logic::{deterministic_schedule_id, parse_utc_secs};
use super::{DEFAULT_WINDOW_SECS, ScheduleRoute, sql};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::publish::authz::require_publish;
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::session::is_valid_id;
use crate::{d1, publish};

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct CreateScheduleBody {
    revision_id: String,
    scheduled_for: String,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    window_secs: Option<u64>,
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    auto_activate: Option<bool>,
}

pub async fn handle(mut req: Request, env: &Env, route: ScheduleRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (ScheduleRoute::ListCreate { .. }, "GET" | "POST")
            | (ScheduleRoute::Item { .. }, "GET" | "DELETE")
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
    let max_body = 64 * 1024;
    if let Err(rej) = bounds::check_request_with_cap(
        &method,
        url_len,
        content_length.as_deref(),
        transfer_encoding.as_deref(),
        content_type.as_deref(),
        max_body,
    ) {
        return to_response(respond::reject(rej));
    }

    let (ws, site) = route.ids();

    if method == "GET" {
        let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
            return to_response(respond::json_error(401, "unauthenticated", &[]));
        };
        let db = d1::database(env)?;
        let role = crate::auth_http::role_in(&db, ws, principal.user_id).await?;
        if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Read) {
            return to_response(respond::json_error(d.status(), d.code(), &[]));
        }
        if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
            return to_response(respond::json_error(404, "site_not_found", &[]));
        }
        return match &route {
            ScheduleRoute::ListCreate { .. } => {
                let stmt = Statement {
                    sql: sql::SCHEDULE_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(50),
                    ],
                };
                let rows = d1::all(&db, &stmt).await?;
                to_response(ok(200, json!({ "ok": true, "schedules": rows })))
            }
            ScheduleRoute::Item { schedule_id, .. } => {
                let stmt = Statement {
                    sql: sql::SCHEDULE_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(schedule_id.clone()),
                    ],
                };
                let Some(row) = d1::first(&db, &stmt).await? else {
                    return to_response(respond::json_error(404, "schedule_not_found", &[]));
                };
                to_response(ok(200, json!({ "ok": true, "schedule": row })))
            }
        };
    }

    // Mutating routes require Publish permission + CSRF + fresh session.
    let (principal, _role) = match require_publish(&req, env, &method, ws, site).await? {
        Ok(ok) => ok,
        Err(d) => return to_response(respond::json_error(d.status(), d.code(), &[])),
    };
    let db = d1::database(env)?;
    let now_secs = publish::drive::real_now();
    let now_iso = utc_text(now_secs);

    match &route {
        ScheduleRoute::Item { schedule_id, .. } => {
            let cancel_stmt = Statement {
                sql: sql::SCHEDULE_CANCEL,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(schedule_id.clone()),
                    Param::Text(now_iso),
                ],
            };
            let changes = d1::run(&db, &cancel_stmt).await?;
            if changes == 0 {
                let get_stmt = Statement {
                    sql: sql::SCHEDULE_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(schedule_id.clone()),
                    ],
                };
                if d1::first(&db, &get_stmt).await?.is_none() {
                    return to_response(respond::json_error(404, "schedule_not_found", &[]));
                }
                return to_response(respond::json_error(
                    409,
                    "schedule_not_cancellable",
                    &[],
                ));
            }
            to_response(ok(200, json!({ "ok": true, "status": "cancelled" })))
        }
        ScheduleRoute::ListCreate { .. } => {
            let mut body = Vec::new();
            let mut limiter = BodyLimiter::new(max_body);
            if let Ok(mut stream) = req.stream() {
                while let Some(chunk) = stream.next().await {
                    let c = chunk?;
                    if limiter.push(c.len()).is_err() {
                        return to_response(respond::reject(bounds::Reject::PayloadTooLarge));
                    }
                    body.extend_from_slice(&c);
                }
            }
            let Ok(parsed) = serde_json::from_slice::<CreateScheduleBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            if !is_valid_id(&parsed.revision_id) {
                return to_response(respond::json_error(400, "invalid_revision_id", &[]));
            }
            if parse_utc_secs(&parsed.scheduled_for).is_none() {
                return to_response(respond::json_error(400, "invalid_scheduled_for", &[]));
            }
            let window_secs = parsed.window_secs.unwrap_or(DEFAULT_WINDOW_SECS);
            if !(60..=86400).contains(&window_secs) {
                return to_response(respond::json_error(400, "invalid_window_secs", &[]));
            }
            let origin = parsed.origin.as_deref().unwrap_or("cli");
            if !matches!(origin, "cli" | "server") {
                return to_response(respond::json_error(400, "invalid_origin", &[]));
            }
            let request_id = match &parsed.request_id {
                Some(r) => {
                    if !is_valid_id(r) {
                        return to_response(respond::json_error(400, "invalid_request_id", &[]));
                    }
                    r.clone()
                }
                None => format!("req-{}-{}", now_secs, parsed.revision_id),
            };
            let sched_id = deterministic_schedule_id(ws, site, &request_id);

            if d1::first(&db, &repo::revision_get(ws, site, &parsed.revision_id))
                .await?
                .is_none()
            {
                return to_response(respond::json_error(404, "revision_not_found", &[]));
            }

            let auto_activate = i64::from(parsed.auto_activate.unwrap_or(false));
            let insert_stmt = Statement {
                sql: sql::SCHEDULE_INSERT,
                params: vec![
                    Param::Text(sched_id.clone()),
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(parsed.revision_id.clone()),
                    Param::Text(request_id.clone()),
                    Param::Text(parsed.scheduled_for.clone()),
                    Param::Int(window_secs as i64),
                    Param::Text(origin.to_string()),
                    Param::Int(auto_activate),
                    Param::Int(principal.user_id),
                    Param::Text(now_iso),
                ],
            };
            let inserted = d1::run(&db, &insert_stmt).await?;
            let get_stmt = Statement {
                sql: sql::SCHEDULE_GET_BY_REQUEST,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(request_id),
                ],
            };
            let row = d1::first(&db, &get_stmt).await?.unwrap_or(Value::Null);
            let status = if inserted > 0 { 201 } else { 200 };
            to_response(ok(status, json!({ "ok": true, "schedule": row })))
        }
    }
}
