//! Cron Trigger driver for signed outbound webhook deliveries (`#119`).

use std::time::Duration;

use serde_json::Value;
use sws_assets::time::utc_text;
use sws_security::worker_utils::{secret, with_timeout};
use worker::wasm_bindgen::JsValue;
use worker::{
    AbortSignal, Env, Fetch, Headers, Method, Request, RequestInit, RequestRedirect, Result,
    console_log, web_sys,
};

use super::signing::{
    DeliveryOutcome, backoff_secs, classify_delivery_outcome, derive_signing_secret, sign_payload,
};
use super::ssrf::validate_webhook_url;
use super::{DELIVERY_TIMEOUT_MS, MAX_DELIVERIES_PER_RUN, WEBHOOK_KEY_SECRET, sql};
use crate::auth::secret::{ct_eq, hash, redact};
use crate::d1;
use crate::repo::{Param, Statement};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebhookReport {
    pub inspected: u32,
    pub delivered: u32,
    pub retried: u32,
    pub dead: u32,
}

impl std::fmt::Display for WebhookReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "inspected={} delivered={} retried={} dead={}",
            self.inspected, self.delivered, self.retried, self.dead
        )
    }
}

fn truncate_error(s: &str) -> String {
    let redacted = redact(s);
    if redacted.len() <= 200 {
        return redacted;
    }
    let mut end = 200;
    while !redacted.is_char_boundary(end) {
        end -= 1;
    }
    redacted[..end].to_string()
}

async fn mark_dead(
    db: &worker::D1Database,
    ws: &str,
    delivery_id: &str,
    attempt_count: u32,
    http_status: Option<u16>,
    error: &str,
    now_iso: &str,
) -> Result<bool> {
    let status_param = http_status.map_or(Param::Null, |s| Param::Int(i64::from(s)));
    let stmt = Statement {
        sql: sql::DELIVERY_MARK_RETRY_OR_DEAD,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(delivery_id.to_string()),
            Param::Text("dead".to_string()),
            Param::Int(i64::from(attempt_count)),
            Param::Text(now_iso.to_string()),
            status_param,
            Param::Text(truncate_error(error)),
            Param::Text(now_iso.to_string()),
        ],
    };
    Ok(d1::run(db, &stmt).await? > 0)
}

async fn send_webhook(
    url: &str,
    signature: &str,
    event_id: &str,
    event_type: &str,
    payload_json: &str,
) -> std::result::Result<u16, String> {
    let headers = Headers::new();
    headers
        .set("Content-Type", "application/json")
        .map_err(|e| format!("header_error: {e}"))?;
    headers
        .set("X-Sws-Signature", signature)
        .map_err(|e| format!("header_error: {e}"))?;
    headers
        .set("X-Sws-Event-Id", event_id)
        .map_err(|e| format!("header_error: {e}"))?;
    headers
        .set("X-Sws-Event-Type", event_type)
        .map_err(|e| format!("header_error: {e}"))?;

    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(JsValue::from_str(payload_json)))
        .with_redirect(RequestRedirect::Manual);

    let outbound =
        Request::new_with_init(url, &init).map_err(|e| format!("request_init_failed: {e}"))?;
    let controller = web_sys::AbortController::new()
        .map_err(|e| format!("abort_controller_failed: {e:?}"))?;
    let signal = AbortSignal::from(controller.signal());

    match with_timeout(
        Duration::from_millis(DELIVERY_TIMEOUT_MS),
        Fetch::Request(outbound).send_with_signal(&signal),
    )
    .await
    {
        Ok(Ok(resp)) => Ok(resp.status_code()),
        Ok(Err(e)) => Err(format!("fetch_failed: {e}")),
        Err(()) => {
            controller.abort();
            Err("delivery_timeout".to_string())
        }
    }
}

pub async fn run_due(env: &Env, now_secs: u64) -> Result<WebhookReport> {
    let Some(master_key) = secret(env, WEBHOOK_KEY_SECRET) else {
        console_log!("webhook sweep skipped: WEBHOOK_SECRET_KEY not configured");
        return Ok(WebhookReport::default());
    };

    let db = d1::database(env)?;
    let now_iso = utc_text(now_secs);
    let due_stmt = Statement {
        sql: sql::DELIVERY_DUE,
        params: vec![
            Param::Text(now_iso.clone()),
            Param::Int(i64::from(MAX_DELIVERIES_PER_RUN)),
        ],
    };
    let rows = d1::all(&db, &due_stmt).await?;
    let mut report = WebhookReport::default();

    for row in rows {
        report.inspected += 1;
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(ws) = row.get("workspace_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(site) = row.get("site_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(endpoint_id) = row.get("endpoint_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(event_id) = row.get("event_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(event_type) = row.get("event_type").and_then(Value::as_str) else {
            continue;
        };
        let Some(payload_json) = row.get("payload_json").and_then(Value::as_str) else {
            continue;
        };
        let Some(url) = row.get("url").and_then(Value::as_str) else {
            continue;
        };
        let Some(secret_salt) = row.get("secret_salt").and_then(Value::as_str) else {
            continue;
        };
        let Some(secret_hash) = row.get("secret_hash").and_then(Value::as_str) else {
            continue;
        };
        let enabled = row.get("enabled").and_then(Value::as_i64).unwrap_or(0);
        let attempt_count = row
            .get("attempt_count")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);
        let next_attempt = attempt_count.saturating_add(1);

        if enabled != 1 {
            if mark_dead(&db, ws, id, next_attempt, None, "endpoint_disabled", &now_iso).await? {
                report.dead += 1;
            }
            continue;
        }

        if validate_webhook_url(url).is_err() {
            if mark_dead(&db, ws, id, next_attempt, None, "invalid_webhook_url", &now_iso).await? {
                report.dead += 1;
            }
            continue;
        }

        let signing_secret =
            derive_signing_secret(&master_key, ws, site, endpoint_id, secret_salt);
        if !ct_eq(hash(&signing_secret).as_bytes(), secret_hash.as_bytes()) {
            if mark_dead(&db, ws, id, next_attempt, None, "secret_hash_mismatch", &now_iso).await? {
                report.dead += 1;
            }
            continue;
        }

        let sig = sign_payload(&signing_secret, now_secs, payload_json);
        let (http_status, err_msg) = match send_webhook(url, &sig, event_id, event_type, payload_json).await {
            Ok(status) => (Some(status), None),
            Err(err) => (None, Some(err)),
        };

        match classify_delivery_outcome(http_status, next_attempt) {
            DeliveryOutcome::Delivered => {
                let status_val = http_status.unwrap_or(200);
                let stmt = Statement {
                    sql: sql::DELIVERY_MARK_DELIVERED,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(id.to_string()),
                        Param::Int(i64::from(next_attempt)),
                        Param::Int(i64::from(status_val)),
                        Param::Text(now_iso.clone()),
                    ],
                };
                if d1::run(&db, &stmt).await? > 0 {
                    report.delivered += 1;
                }
            }
            DeliveryOutcome::Retry => {
                let delay = backoff_secs(next_attempt);
                let next_at = utc_text(now_secs.saturating_add(delay));
                let err_text = err_msg.unwrap_or_else(|| {
                    http_status.map_or_else(
                        || "delivery_failed".to_string(),
                        |s| format!("http_{s}"),
                    )
                });
                let status_param = http_status.map_or(Param::Null, |s| Param::Int(i64::from(s)));
                let stmt = Statement {
                    sql: sql::DELIVERY_MARK_RETRY_OR_DEAD,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(id.to_string()),
                        Param::Text("failed".to_string()),
                        Param::Int(i64::from(next_attempt)),
                        Param::Text(next_at),
                        status_param,
                        Param::Text(truncate_error(&err_text)),
                        Param::Text(now_iso.clone()),
                    ],
                };
                if d1::run(&db, &stmt).await? > 0 {
                    report.retried += 1;
                }
            }
            DeliveryOutcome::Dead => {
                let err_text = err_msg.unwrap_or_else(|| {
                    http_status.map_or_else(
                        || "max_attempts_reached".to_string(),
                        |s| format!("http_{s}"),
                    )
                });
                if mark_dead(&db, ws, id, next_attempt, http_status, &err_text, &now_iso).await? {
                    report.dead += 1;
                }
            }
        }
    }

    Ok(report)
}
