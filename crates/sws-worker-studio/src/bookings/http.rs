//! HTTP handlers for Studio bookings management (`#146`, `#147`, `#148`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_security::seal::{NONCE_LEN, SealContext, seal_secret};
use sws_security::worker_utils::var;
use worker::{Env, Request, Response, Result};

use super::{BookingsRoute, logic, sql};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::session::is_valid_id;
use crate::d1;

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct StatusBody {
    status: String,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Deserialize)]
struct ResourceBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default = "default_kind")]
    kind: String,
    #[serde(default = "default_capacity")]
    capacity: i64,
    timezone: String,
    #[serde(default)]
    schedule_json: Option<String>,
    #[serde(default)]
    calendar_id: Option<String>,
    #[serde(default = "default_true")]
    active: bool,
}

fn default_kind() -> String {
    "generic".to_string()
}
fn default_capacity() -> i64 {
    1
}
fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct BlackoutBody {
    id: String,
    #[serde(default)]
    resource_id: Option<String>,
    start_utc: String,
    end_utc: String,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
struct IntegrationPutBody {
    #[serde(default = "default_resource")]
    resource_id: String,
    token: String,
    scopes: String,
    #[serde(default)]
    calendar_id: Option<String>,
}

fn default_resource() -> String {
    "default".to_string()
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

pub async fn handle(mut req: Request, env: &Env, route: BookingsRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (BookingsRoute::List { .. } | BookingsRoute::SyncFailures { .. }, "GET")
            | (BookingsRoute::Status { .. } | BookingsRoute::SyncRetry { .. }, "POST")
            | (BookingsRoute::Resources { .. } | BookingsRoute::Blackouts { .. }, "GET" | "POST")
            | (BookingsRoute::ResourceItem { .. }, "PUT" | "DELETE")
            | (BookingsRoute::BlackoutItem { .. }, "DELETE")
            | (BookingsRoute::Integration { .. }, "GET" | "PUT" | "DELETE")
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
        16 * 1024,
    ) {
        return to_response(respond::reject(rej));
    }

    let (ws, site) = route.ids();
    let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
        return to_response(respond::json_error(401, "unauthenticated", &[]));
    };
    let db = d1::database(env)?;
    let role = crate::auth_http::role_in(&db, ws, principal.user_id).await?;
    let is_read = method == "GET";
    let required = if is_read {
        Permission::Read
    } else {
        Permission::Publish
    };
    if let Err(d) = policy::authorize(&principal.credential, role, ws, required) {
        return to_response(respond::json_error(d.status(), d.code(), &[]));
    }
    if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
        return to_response(respond::json_error(404, "site_not_found", &[]));
    }
    if !is_read && !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
        return to_response(respond::json_error(403, "forbidden_origin", &[]));
    }

    match &route {
        BookingsRoute::List { .. } => {
            let rows = d1::all(
                &db,
                &Statement {
                    sql: sql::BOOKING_LIST,
                    params: vec![Param::Text(ws.into()), Param::Text(site.into()), Param::Int(200)],
                },
            )
            .await?;
            let accept = req.headers().get("Accept")?.unwrap_or_default();
            if accept.contains("text/html") && !accept.contains("application/json") {
                let html = logic::render_bookings_html(site, &rows);
                let resp = Response::from_html(html)?;
                resp.headers().set("Cache-Control", "no-store")?;
                return Ok(resp);
            }
            to_response(ok(200, json!({ "bookings": rows })))
        }
        BookingsRoute::Status { booking_id, .. } => {
            let Some(body) = read_json::<StatusBody>(&mut req, 4096).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            let Some(existing) = d1::first(
                &db,
                &Statement {
                    sql: sql::BOOKING_GET_STATUS,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(booking_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "booking_not_found", &[]));
            };
            let prior = existing.get("status").and_then(Value::as_str).unwrap_or("");
            if !logic::is_valid_status_transition(prior, &body.status) {
                return to_response(respond::json_error(409, "invalid_transition", &[]));
            }
            d1::run(
                &db,
                &Statement {
                    sql: sql::BOOKING_UPDATE_STATUS,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(booking_id.clone()),
                        Param::Text(body.status.clone()),
                    ],
                },
            )
            .await?;
            d1::run(
                &db,
                &Statement {
                    sql: sql::BOOKING_AUDIT_INSERT,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(booking_id.clone()),
                        Param::Text(principal.user_id.to_string()),
                        Param::Text("status_change".into()),
                        Param::Text(prior.to_string()),
                        Param::Text(body.status.clone()),
                        body.note.map_or(Param::Null, Param::Text),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "status": body.status })))
        }
        BookingsRoute::Resources { .. } if method == "GET" => {
            let rows = d1::all(
                &db,
                &Statement {
                    sql: sql::RESOURCE_LIST,
                    params: vec![Param::Text(ws.into()), Param::Text(site.into())],
                },
            )
            .await?;
            to_response(ok(200, json!({ "resources": rows })))
        }
        BookingsRoute::Resources { .. } | BookingsRoute::ResourceItem { .. } if method != "DELETE" => {
            let Some(body) = read_json::<ResourceBody>(&mut req, 8192).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            let rid = match &route {
                BookingsRoute::ResourceItem { resource_id, .. } => resource_id.clone(),
                _ => body.id.clone().unwrap_or_default(),
            };
            if !is_valid_id(&rid)
                || body.name.trim().is_empty()
                || !logic::is_valid_resource_kind(&body.kind)
                || !(1..=500).contains(&body.capacity)
                || body.timezone.trim().is_empty()
            {
                return to_response(respond::json_error(400, "invalid_resource", &[]));
            }
            let schedule = body.schedule_json.unwrap_or_else(|| "[]".to_string());
            d1::run(
                &db,
                &Statement {
                    sql: sql::RESOURCE_UPSERT,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(rid.clone()),
                        Param::Text(body.name.trim().to_string()),
                        Param::Text(body.kind),
                        Param::Int(body.capacity),
                        Param::Text(body.timezone.trim().to_string()),
                        Param::Text(schedule),
                        body.calendar_id.map_or(Param::Null, Param::Text),
                        Param::Int(i64::from(body.active)),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "id": rid })))
        }
        BookingsRoute::ResourceItem { resource_id, .. } => {
            d1::run(
                &db,
                &Statement {
                    sql: sql::RESOURCE_DELETE,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(resource_id.clone()),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true })))
        }
        BookingsRoute::Blackouts { .. } if method == "GET" => {
            let rows = d1::all(
                &db,
                &Statement {
                    sql: sql::BLACKOUT_LIST,
                    params: vec![Param::Text(ws.into()), Param::Text(site.into())],
                },
            )
            .await?;
            to_response(ok(200, json!({ "blackouts": rows })))
        }
        BookingsRoute::Blackouts { .. } => {
            let Some(body) = read_json::<BlackoutBody>(&mut req, 4096).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            if !is_valid_id(&body.id) {
                return to_response(respond::json_error(400, "invalid_blackout", &[]));
            }
            d1::run(
                &db,
                &Statement {
                    sql: sql::BLACKOUT_INSERT,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(body.id.clone()),
                        body.resource_id.map_or(Param::Null, Param::Text),
                        Param::Text(body.start_utc),
                        Param::Text(body.end_utc),
                        body.reason.map_or(Param::Null, Param::Text),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "id": body.id })))
        }
        BookingsRoute::BlackoutItem { blackout_id, .. } => {
            d1::run(
                &db,
                &Statement {
                    sql: sql::BLACKOUT_DELETE,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(blackout_id.clone()),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true })))
        }
        BookingsRoute::Integration { provider, .. } if method == "GET" => {
            let resource_id = url
                .query_pairs()
                .find(|(k, _)| k == "resource_id")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_else(|| "default".to_string());
            let row = d1::first(
                &db,
                &Statement {
                    sql: sql::CREDENTIAL_GET_META,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(provider.clone()),
                        Param::Text(resource_id),
                    ],
                },
            )
            .await?;
            match row {
                Some(r) => to_response(ok(200, logic::redact_integration_row(&r))),
                None => to_response(ok(200, json!({ "provider": provider, "configured": false }))),
            }
        }
        BookingsRoute::Integration { provider, .. } if method == "PUT" => {
            let Some(body) = read_json::<IntegrationPutBody>(&mut req, 8192).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            if !is_valid_id(&body.resource_id)
                || body.token.trim().is_empty()
                || !logic::validate_provider_scopes(provider, &body.scopes)
            {
                return to_response(respond::json_error(400, "invalid_integration", &[]));
            }
            let Some(master_key) = var(env, "BOOKING_TOKEN_ENCRYPTION_KEY")
                .or_else(|| env.secret("BOOKING_TOKEN_ENCRYPTION_KEY").ok().map(|s| s.to_string()))
            else {
                return to_response(respond::json_error(503, "encryption_key_missing", &[]));
            };
            let ctx = SealContext {
                tenant_slug: site,
                provider,
                resource_id: &body.resource_id,
            };
            let Ok(nonce) = crate::auth_http::random_bytes::<NONCE_LEN>() else {
                return to_response(respond::json_error(503, "encryption_failed", &[]));
            };
            let Ok(sealed) = seal_secret(&master_key, &ctx, body.token.trim(), nonce) else {
                return to_response(respond::json_error(503, "encryption_failed", &[]));
            };
            d1::run(
                &db,
                &Statement {
                    sql: sql::CREDENTIAL_UPSERT,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(provider.clone()),
                        Param::Text(body.resource_id.clone()),
                        Param::Text(sealed),
                        Param::Text(body.scopes),
                        body.calendar_id.map_or(Param::Null, Param::Text),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "provider": provider, "configured": true })))
        }
        BookingsRoute::Integration { provider, .. } => {
            let resource_id = url
                .query_pairs()
                .find(|(k, _)| k == "resource_id")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_else(|| "default".to_string());
            d1::run(
                &db,
                &Statement {
                    sql: sql::CREDENTIAL_DELETE,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(provider.clone()),
                        Param::Text(resource_id),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true })))
        }
        BookingsRoute::SyncFailures { .. } => {
            let rows = d1::all(
                &db,
                &Statement {
                    sql: sql::SYNC_FAILURE_LIST,
                    params: vec![Param::Text(ws.into()), Param::Text(site.into())],
                },
            )
            .await?;
            to_response(ok(200, json!({ "failures": rows })))
        }
        BookingsRoute::SyncRetry { job_id, .. } => {
            d1::run(
                &db,
                &Statement {
                    sql: sql::SYNC_FAILURE_RETRY,
                    params: vec![
                        Param::Text(ws.into()),
                        Param::Text(site.into()),
                        Param::Text(job_id.clone()),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "id": job_id, "status": "pending" })))
        }
        _ => to_response(super::method_not_allowed(&route)),
    }
}
