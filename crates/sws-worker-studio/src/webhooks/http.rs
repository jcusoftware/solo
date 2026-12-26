//! HTTP handlers for `/api/sites/{ws}/{site}/webhooks[/{id}|/deliveries|/dispatch]` (`#119`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::hash::{sha256_hex, to_hex};
use sws_assets::time::utc_text;
use sws_security::worker_utils::secret;
use worker::{Env, Request, Response, Result};

use super::signing::derive_signing_secret;
use super::ssrf::validate_webhook_url;
use super::{
    MAX_ENDPOINTS_PER_SITE, WEBHOOK_KEY_SECRET, WebhookRoute, is_supported_event, sql,
};
use crate::auth::policy::{self, Permission};
use crate::auth::secret::hash;
use crate::auth_http::random_bytes;
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::publish::authz::require_publish;
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::session::is_valid_id;
use crate::{d1, publish};

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_PAYLOAD_JSON_BYTES: usize = 16 * 1024;

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct CreateEndpointBody {
    url: String,
    events: Vec<String>,
    #[serde(default)]
    enabled: Option<bool>,
}

#[derive(Deserialize)]
struct UpdateEndpointBody {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    events: Option<Vec<String>>,
    #[serde(default)]
    enabled: Option<bool>,
}

#[derive(Deserialize)]
struct DispatchBody {
    #[serde(default)]
    event_id: Option<String>,
    event_type: String,
    payload: Value,
}

async fn read_body(req: &mut Request) -> Result<std::result::Result<Vec<u8>, Resp>> {
    let mut body = Vec::new();
    let mut limiter = BodyLimiter::new(MAX_BODY_BYTES);
    if let Ok(mut stream) = req.stream() {
        while let Some(chunk) = stream.next().await {
            let c = chunk?;
            if limiter.push(c.len()).is_err() {
                return Ok(Err(respond::reject(bounds::Reject::PayloadTooLarge)));
            }
            body.extend_from_slice(&c);
        }
    }
    Ok(Ok(body))
}

fn validate_events(events: &[String]) -> std::result::Result<String, &'static str> {
    if events.is_empty() || events.len() > 10 {
        return Err("invalid_events");
    }
    let mut deduped: Vec<&str> = Vec::with_capacity(events.len());
    for ev in events {
        if !is_supported_event(ev) {
            return Err("unsupported_event_type");
        }
        if !deduped.contains(&ev.as_str()) {
            deduped.push(ev.as_str());
        }
    }
    serde_json::to_string(&deduped).map_err(|_| "invalid_events")
}

pub async fn handle(mut req: Request, env: &Env, route: WebhookRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (WebhookRoute::Endpoints { .. }, "GET" | "POST")
            | (WebhookRoute::EndpointItem { .. }, "PATCH" | "DELETE")
            | (WebhookRoute::Deliveries { .. }, "GET")
            | (WebhookRoute::Dispatch { .. }, "POST")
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
        MAX_BODY_BYTES,
    ) {
        return to_response(respond::reject(rej));
    }

    let (ws, site) = route.ids();
    let ws_owned = ws.to_string();
    let site_owned = site.to_string();

    if method == "GET" {
        let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
            return to_response(respond::json_error(401, "unauthenticated", &[]));
        };
        let db = d1::database(env)?;
        let role = crate::auth_http::role_in(&db, &ws_owned, principal.user_id).await?;
        if let Err(d) = policy::authorize(&principal.credential, role, &ws_owned, Permission::Read)
        {
            return to_response(respond::json_error(d.status(), d.code(), &[]));
        }
        if d1::first(&db, &repo::site_get(&ws_owned, &site_owned))
            .await?
            .is_none()
        {
            return to_response(respond::json_error(404, "site_not_found", &[]));
        }
        return match &route {
            WebhookRoute::Endpoints { .. } => {
                let stmt = Statement {
                    sql: sql::WEBHOOK_ENDPOINT_LIST,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(site_owned),
                        Param::Int(50),
                    ],
                };
                let rows = d1::all(&db, &stmt).await?;
                to_response(ok(200, json!({ "ok": true, "endpoints": rows })))
            }
            WebhookRoute::Deliveries { .. } => {
                let stmt = Statement {
                    sql: sql::DELIVERY_LIST,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(site_owned),
                        Param::Int(50),
                    ],
                };
                let rows = d1::all(&db, &stmt).await?;
                to_response(ok(200, json!({ "ok": true, "deliveries": rows })))
            }
            _ => to_response(super::method_not_allowed(&route)),
        };
    }

    if let WebhookRoute::Dispatch { .. } = &route {
        let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
            return to_response(respond::json_error(401, "unauthenticated", &[]));
        };
        if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
            return to_response(respond::json_error(403, "forbidden_origin", &[]));
        }
        let db = d1::database(env)?;
        let role = crate::auth_http::role_in(&db, &ws_owned, principal.user_id).await?;
        if let Err(d) = policy::authorize(&principal.credential, role, &ws_owned, Permission::Edit)
        {
            return to_response(respond::json_error(d.status(), d.code(), &[]));
        }
        if d1::first(&db, &repo::site_get(&ws_owned, &site_owned))
            .await?
            .is_none()
        {
            return to_response(respond::json_error(404, "site_not_found", &[]));
        }

        let body = match read_body(&mut req).await? {
            Ok(b) => b,
            Err(resp) => return to_response(resp),
        };
        let Ok(parsed) = serde_json::from_slice::<DispatchBody>(&body) else {
            return to_response(respond::json_error(400, "invalid_json", &[]));
        };
        if !is_supported_event(&parsed.event_type) {
            return to_response(respond::json_error(400, "unsupported_event_type", &[]));
        }
        let event_id = match parsed.event_id {
            Some(id) => {
                if !is_valid_id(&id) {
                    return to_response(respond::json_error(400, "invalid_event_id", &[]));
                }
                id
            }
            None => format!("ev_{}", to_hex(&random_bytes::<12>()?)),
        };
        let Ok(payload_json) = serde_json::to_string(&parsed.payload) else {
            return to_response(respond::json_error(400, "invalid_payload", &[]));
        };
        if !(2..=MAX_PAYLOAD_JSON_BYTES).contains(&payload_json.len()) {
            return to_response(respond::json_error(400, "payload_too_large", &[]));
        }

        let list_stmt = Statement {
            sql: sql::WEBHOOK_ENDPOINT_LIST_ENABLED,
            params: vec![
                Param::Text(ws_owned.clone()),
                Param::Text(site_owned.clone()),
                Param::Int(MAX_ENDPOINTS_PER_SITE as i64),
            ],
        };
        let endpoints = d1::all(&db, &list_stmt).await?;
        let now_iso = utc_text(publish::drive::real_now());
        let mut enqueued: usize = 0;

        for ep in endpoints {
            let Some(ep_id) = ep.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Some(events_raw) = ep.get("events_json").and_then(Value::as_str) else {
                continue;
            };
            let Ok(subscribed) = serde_json::from_str::<Vec<String>>(events_raw) else {
                continue;
            };
            if !subscribed.iter().any(|e| e == &parsed.event_type) {
                continue;
            }
            let del_id = format!(
                "del_{}",
                &sha256_hex(
                    format!("{ws_owned}\0{site_owned}\0{ep_id}\0{event_id}").as_bytes()
                )[..40]
            );
            let enqueue_stmt = Statement {
                sql: sql::DELIVERY_ENQUEUE,
                params: vec![
                    Param::Text(ws_owned.clone()),
                    Param::Text(del_id),
                    Param::Text(site_owned.clone()),
                    Param::Text(ep_id.to_string()),
                    Param::Text(event_id.clone()),
                    Param::Text(parsed.event_type.clone()),
                    Param::Text(payload_json.clone()),
                    Param::Text(now_iso.clone()),
                ],
            };
            if d1::run(&db, &enqueue_stmt).await? > 0 {
                enqueued += 1;
            }
        }

        return to_response(ok(
            202,
            json!({ "ok": true, "event_id": event_id, "enqueued": enqueued }),
        ));
    }

    // Endpoint management routes (POST, PATCH, DELETE) require Publish permission + CSRF + fresh session.
    let (principal, _role) =
        match require_publish(&req, env, &method, &ws_owned, &site_owned).await? {
            Ok(ok) => ok,
            Err(d) => return to_response(respond::json_error(d.status(), d.code(), &[])),
        };
    let db = d1::database(env)?;
    let now_iso = utc_text(publish::drive::real_now());

    match &route {
        WebhookRoute::Endpoints { .. } => {
            let Some(master_key) = secret(env, WEBHOOK_KEY_SECRET) else {
                return to_response(respond::json_error(
                    503,
                    "webhook_secret_not_configured",
                    &[],
                ));
            };
            let body = match read_body(&mut req).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(parsed) = serde_json::from_slice::<CreateEndpointBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let validated_url = match validate_webhook_url(&parsed.url) {
                Ok(u) => u,
                Err(e) => return to_response(respond::json_error(400, e.code(), &[])),
            };
            let events_json = match validate_events(&parsed.events) {
                Ok(j) => j,
                Err(code) => return to_response(respond::json_error(400, code, &[])),
            };

            let count_stmt = Statement {
                sql: sql::WEBHOOK_ENDPOINT_COUNT,
                params: vec![Param::Text(ws_owned.clone()), Param::Text(site_owned.clone())],
            };
            let count = d1::first(&db, &count_stmt)
                .await?
                .and_then(|r| r.get("cnt").and_then(Value::as_u64))
                .unwrap_or(0);
            if count >= MAX_ENDPOINTS_PER_SITE as u64 {
                return to_response(respond::json_error(409, "endpoint_limit_reached", &[]));
            }

            let endpoint_id = format!("wh_{}", to_hex(&random_bytes::<8>()?));
            let secret_salt = to_hex(&random_bytes::<32>()?);
            let signing_secret = derive_signing_secret(
                &master_key,
                &ws_owned,
                &site_owned,
                &endpoint_id,
                &secret_salt,
            );
            let secret_hash = hash(&signing_secret);
            let enabled = i64::from(parsed.enabled.unwrap_or(true));

            let insert_stmt = Statement {
                sql: sql::WEBHOOK_ENDPOINT_INSERT,
                params: vec![
                    Param::Text(ws_owned.clone()),
                    Param::Text(endpoint_id.clone()),
                    Param::Text(site_owned.clone()),
                    Param::Text(validated_url),
                    Param::Text(events_json),
                    Param::Text(secret_salt),
                    Param::Text(secret_hash),
                    Param::Int(enabled),
                    Param::Int(principal.user_id),
                    Param::Text(now_iso),
                ],
            };
            d1::run(&db, &insert_stmt).await?;

            let get_stmt = Statement {
                sql: sql::WEBHOOK_ENDPOINT_GET,
                params: vec![
                    Param::Text(ws_owned),
                    Param::Text(site_owned),
                    Param::Text(endpoint_id),
                ],
            };
            let row = d1::first(&db, &get_stmt).await?.unwrap_or(Value::Null);
            to_response(ok(
                201,
                json!({
                    "ok": true,
                    "endpoint": row,
                    "signing_secret": signing_secret,
                }),
            ))
        }
        WebhookRoute::EndpointItem { endpoint_id, .. } => {
            if method == "DELETE" {
                let del_stmt = Statement {
                    sql: sql::WEBHOOK_ENDPOINT_DELETE,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(site_owned),
                        Param::Text(endpoint_id.clone()),
                    ],
                };
                if d1::run(&db, &del_stmt).await? == 0 {
                    return to_response(respond::json_error(404, "endpoint_not_found", &[]));
                }
                return to_response(ok(200, json!({ "ok": true, "deleted": true })));
            }

            // PATCH
            let get_stmt = Statement {
                sql: sql::WEBHOOK_ENDPOINT_GET,
                params: vec![
                    Param::Text(ws_owned.clone()),
                    Param::Text(site_owned.clone()),
                    Param::Text(endpoint_id.clone()),
                ],
            };
            let Some(existing) = d1::first(&db, &get_stmt).await? else {
                return to_response(respond::json_error(404, "endpoint_not_found", &[]));
            };
            let body = match read_body(&mut req).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(parsed) = serde_json::from_slice::<UpdateEndpointBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };

            let next_url = match parsed.url {
                Some(u) => match validate_webhook_url(&u) {
                    Ok(valid) => valid,
                    Err(e) => return to_response(respond::json_error(400, e.code(), &[])),
                },
                None => existing
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            };
            let next_events = match parsed.events {
                Some(evs) => match validate_events(&evs) {
                    Ok(j) => j,
                    Err(code) => return to_response(respond::json_error(400, code, &[])),
                },
                None => existing
                    .get("events_json")
                    .and_then(Value::as_str)
                    .unwrap_or("[]")
                    .to_string(),
            };
            let next_enabled = match parsed.enabled {
                Some(b) => i64::from(b),
                None => existing
                    .get("enabled")
                    .and_then(Value::as_i64)
                    .unwrap_or(1),
            };

            let update_stmt = Statement {
                sql: sql::WEBHOOK_ENDPOINT_UPDATE,
                params: vec![
                    Param::Text(ws_owned.clone()),
                    Param::Text(site_owned.clone()),
                    Param::Text(endpoint_id.clone()),
                    Param::Text(next_url),
                    Param::Text(next_events),
                    Param::Int(next_enabled),
                    Param::Text(now_iso),
                ],
            };
            d1::run(&db, &update_stmt).await?;
            let updated = d1::first(&db, &get_stmt).await?.unwrap_or(Value::Null);
            to_response(ok(200, json!({ "ok": true, "endpoint": updated })))
        }
        _ => to_response(super::method_not_allowed(&route)),
    }
}
