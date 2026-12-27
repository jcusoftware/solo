//! Cron Trigger queue drainer for BYO email campaigns & automations (`#124`).

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{Value, json};
use sws_assets::time::utc_text;
use sws_security::worker_utils::{secret, var, with_timeout};
use worker::wasm_bindgen::JsValue;
use worker::{
    AbortSignal, Env, Fetch, Headers, Method, Request, RequestInit, RequestRedirect, Result,
    console_log, web_sys,
};

use super::logic::{
    ProviderKind, SendOutcome, backoff_secs, build_provider_request, classify_send_outcome,
    mint_unsubscribe_token, render_accessible_email,
};
use super::{
    DELIVERY_TIMEOUT_MS, EMAIL_PROVIDER_API_KEY_SECRET, EMAIL_UNSUBSCRIBE_SECRET, MAX_SENDS_PER_RUN,
    UNSUBSCRIBE_TOKEN_TTL_SECS, sql,
};
use crate::auth::secret::redact;
use crate::d1;
use crate::inbox::logic::redact_pii_for_log;
use crate::preview::origin::STUDIO_ORIGIN_VAR;
use crate::repo::{Param, Statement};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CampaignReport {
    pub inspected: u32,
    pub sent: u32,
    pub suppressed: u32,
    pub retried: u32,
    pub dead: u32,
    pub rate_limited: u32,
}

impl std::fmt::Display for CampaignReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "inspected={} sent={} suppressed={} retried={} dead={} rate_limited={}",
            self.inspected, self.sent, self.suppressed, self.retried, self.dead, self.rate_limited
        )
    }
}

fn truncate_error(s: &str) -> String {
    let redacted = redact_pii_for_log(&redact(s));
    if redacted.len() <= 200 {
        return redacted;
    }
    let mut end = 200;
    while !redacted.is_char_boundary(end) {
        end -= 1;
    }
    redacted[..end].to_string()
}

async fn send_provider_http(
    req_spec: &super::logic::ProviderHttpRequest,
) -> std::result::Result<(u16, Option<String>), String> {
    let headers = Headers::new();
    for (k, v) in &req_spec.headers {
        headers
            .set(k, v)
            .map_err(|e| format!("header_error: {e}"))?;
    }

    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(JsValue::from_str(&req_spec.body_json)))
        .with_redirect(RequestRedirect::Manual);

    let outbound = Request::new_with_init(&req_spec.url, &init)
        .map_err(|e| format!("request_init_failed: {e}"))?;
    let controller = web_sys::AbortController::new()
        .map_err(|e| format!("abort_controller_failed: {e:?}"))?;
    let signal = AbortSignal::from(controller.signal());

    match with_timeout(
        Duration::from_millis(DELIVERY_TIMEOUT_MS),
        Fetch::Request(outbound).send_with_signal(&signal),
    )
    .await
    {
        Ok(Ok(mut resp)) => {
            let status = resp.status_code();
            let msg_id = if (200..300).contains(&status) {
                resp.text()
                    .await
                    .ok()
                    .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                    .and_then(|v| {
                        v.get("id")
                            .or_else(|| v.get("MessageID"))
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
            } else {
                None
            };
            Ok((status, msg_id))
        }
        Ok(Err(e)) => Err(format!("fetch_failed: {e}")),
        Err(()) => {
            controller.abort();
            Err("delivery_timeout".to_string())
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn mark_suppressed(
    db: &worker::D1Database,
    ws: &str,
    site: &str,
    queue_id: &str,
    email: &str,
    campaign_id: Option<&str>,
    automation_id: Option<&str>,
    reason: &str,
    now_iso: &str,
) -> Result<()> {
    let stmts = vec![
        Statement {
            sql: sql::QUEUE_MARK_SUPPRESSED,
            params: vec![
                Param::Text(ws.to_string()),
                Param::Text(queue_id.to_string()),
                Param::Text(reason.to_string()),
                Param::Text(now_iso.to_string()),
            ],
        },
        Statement {
            sql: sql::EMAIL_EVENT_INSERT,
            params: vec![
                Param::Text(ws.to_string()),
                Param::Text(site.to_string()),
                Param::Text("suppressed".to_string()),
                Param::Text(email.to_string()),
                campaign_id.map_or(Param::Null, |c| Param::Text(c.to_string())),
                automation_id.map_or(Param::Null, |a| Param::Text(a.to_string())),
                Param::Text(json!({ "reason": reason }).to_string()),
                Param::Text(now_iso.to_string()),
            ],
        },
    ];
    d1::batch(db, &stmts).await?;
    Ok(())
}

pub async fn run_due(env: &Env, now_secs: u64) -> Result<CampaignReport> {
    let Some(api_key) = secret(env, EMAIL_PROVIDER_API_KEY_SECRET) else {
        console_log!("campaigns sweep skipped: EMAIL_PROVIDER_API_KEY not configured");
        return Ok(CampaignReport::default());
    };
    let Some(unsub_secret) = secret(env, EMAIL_UNSUBSCRIBE_SECRET) else {
        console_log!("campaigns sweep skipped: EMAIL_UNSUBSCRIBE_SECRET not configured");
        return Ok(CampaignReport::default());
    };

    let studio_origin = var(env, STUDIO_ORIGIN_VAR)
        .unwrap_or_else(|| "https://studio.example".to_string())
        .trim_end_matches('/')
        .to_string();

    let db = d1::database(env)?;
    let now_iso = utc_text(now_secs);
    let since_iso = utc_text(now_secs.saturating_sub(60));

    let due_stmt = Statement {
        sql: sql::QUEUE_DUE,
        params: vec![
            Param::Text(now_iso.clone()),
            Param::Int(i64::from(MAX_SENDS_PER_RUN)),
        ],
    };
    let rows = d1::all(&db, &due_stmt).await?;
    let mut report = CampaignReport::default();
    let mut site_sent_counts: HashMap<(String, String), u32> = HashMap::new();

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
        let Some(contact_id) = row.get("contact_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(recipient_email) = row.get("recipient_email").and_then(Value::as_str) else {
            continue;
        };
        let campaign_id = row.get("campaign_id").and_then(Value::as_str);
        let automation_id = row.get("automation_id").and_then(Value::as_str);
        let marketing_status = row
            .get("marketing_status")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let is_suppressed = row
            .get("is_suppressed")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            != 0;

        if is_suppressed || marketing_status != "subscribed" {
            mark_suppressed(
                &db,
                ws,
                site,
                id,
                recipient_email,
                campaign_id,
                automation_id,
                if is_suppressed {
                    "suppressed_list"
                } else {
                    marketing_status
                },
                &now_iso,
            )
            .await?;
            report.suppressed += 1;
            continue;
        }

        let provider_enabled = row
            .get("provider_enabled")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            != 0;
        if !provider_enabled {
            continue;
        }

        let rate_limit = row
            .get("rate_limit_per_min")
            .and_then(Value::as_i64)
            .unwrap_or(60)
            .clamp(1, 600) as u32;

        let site_key = (ws.to_string(), site.to_string());
        let recent_sent = match site_sent_counts.get(&site_key) {
            Some(&cnt) => cnt,
            None => {
                let cnt_stmt = Statement {
                    sql: sql::QUEUE_COUNT_SENT_SINCE,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(since_iso.clone()),
                    ],
                };
                let cnt = d1::first(&db, &cnt_stmt)
                    .await?
                    .and_then(|v| v.get("cnt").and_then(Value::as_i64))
                    .unwrap_or(0)
                    .max(0) as u32;
                site_sent_counts.insert(site_key.clone(), cnt);
                cnt
            }
        };

        if recent_sent >= rate_limit {
            report.rate_limited += 1;
            continue;
        }

        let Some(provider_kind) = row
            .get("provider_kind")
            .and_then(Value::as_str)
            .and_then(ProviderKind::parse)
        else {
            continue;
        };
        let from_email = row
            .get("from_email")
            .and_then(Value::as_str)
            .unwrap_or("");
        let from_name = row.get("from_name").and_then(Value::as_str).unwrap_or("");
        let reply_to = row.get("reply_to").and_then(Value::as_str).unwrap_or("");
        let api_base_url = row
            .get("api_base_url")
            .and_then(Value::as_str)
            .unwrap_or("");
        let subject = row.get("subject").and_then(Value::as_str).unwrap_or("");
        let body_html = row.get("body_html").and_then(Value::as_str).unwrap_or("");
        let body_text = row.get("body_text").and_then(Value::as_str).unwrap_or("");
        let attempt_count = row
            .get("attempt_count")
            .and_then(Value::as_i64)
            .unwrap_or(0) as u32
            + 1;

        let token = mint_unsubscribe_token(
            &unsub_secret,
            ws,
            site,
            contact_id,
            recipient_email,
            now_secs + UNSUBSCRIBE_TOKEN_TTL_SECS,
        );
        let unsub_url = format!("{studio_origin}/api/public/unsubscribe?token={token}");
        let rendered = render_accessible_email(subject, body_html, body_text, &unsub_url);
        let req_spec = build_provider_request(
            provider_kind,
            api_base_url,
            &api_key,
            from_email,
            from_name,
            reply_to,
            recipient_email,
            subject,
            &rendered,
        );

        let (http_status, provider_msg_id, err_msg) = match send_provider_http(&req_spec).await {
            Ok((status, msg_id)) => (Some(status), msg_id, None),
            Err(e) => (None, None, Some(e)),
        };

        match classify_send_outcome(http_status, attempt_count) {
            SendOutcome::Sent => {
                let stmts = vec![
                    Statement {
                        sql: sql::QUEUE_MARK_SENT,
                        params: vec![
                            Param::Text(ws.to_string()),
                            Param::Text(id.to_string()),
                            Param::Int(i64::from(attempt_count)),
                            provider_msg_id
                                .as_deref()
                                .map_or(Param::Null, |m| Param::Text(m.to_string())),
                            Param::Text(now_iso.clone()),
                        ],
                    },
                    Statement {
                        sql: sql::EMAIL_EVENT_INSERT,
                        params: vec![
                            Param::Text(ws.to_string()),
                            Param::Text(site.to_string()),
                            Param::Text("sent".to_string()),
                            Param::Text(recipient_email.to_string()),
                            campaign_id.map_or(Param::Null, |c| Param::Text(c.to_string())),
                            automation_id.map_or(Param::Null, |a| Param::Text(a.to_string())),
                            Param::Text(
                                json!({ "status": http_status, "provider_message_id": provider_msg_id })
                                    .to_string(),
                            ),
                            Param::Text(now_iso.clone()),
                        ],
                    },
                ];
                d1::batch(&db, &stmts).await?;
                if let Some(cnt) = site_sent_counts.get_mut(&site_key) {
                    *cnt += 1;
                }
                report.sent += 1;
            }
            SendOutcome::Retry => {
                let next_at = utc_text(now_secs + backoff_secs(attempt_count));
                let err_str = err_msg.unwrap_or_else(|| {
                    format!("http_{}", http_status.unwrap_or(0))
                });
                let stmt = Statement {
                    sql: sql::QUEUE_MARK_RETRY_OR_DEAD,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(id.to_string()),
                        Param::Text("failed".to_string()),
                        Param::Int(i64::from(attempt_count)),
                        Param::Text(next_at),
                        Param::Text(truncate_error(&err_str)),
                        Param::Text(now_iso.clone()),
                    ],
                };
                d1::run(&db, &stmt).await?;
                report.retried += 1;
            }
            SendOutcome::Dead => {
                let err_str = err_msg.unwrap_or_else(|| {
                    format!("http_{}", http_status.unwrap_or(0))
                });
                let stmts = vec![
                    Statement {
                        sql: sql::QUEUE_MARK_RETRY_OR_DEAD,
                        params: vec![
                            Param::Text(ws.to_string()),
                            Param::Text(id.to_string()),
                            Param::Text("dead".to_string()),
                            Param::Int(i64::from(attempt_count)),
                            Param::Text(now_iso.clone()),
                            Param::Text(truncate_error(&err_str)),
                            Param::Text(now_iso.clone()),
                        ],
                    },
                    Statement {
                        sql: sql::EMAIL_EVENT_INSERT,
                        params: vec![
                            Param::Text(ws.to_string()),
                            Param::Text(site.to_string()),
                            Param::Text("failed".to_string()),
                            Param::Text(recipient_email.to_string()),
                            campaign_id.map_or(Param::Null, |c| Param::Text(c.to_string())),
                            automation_id.map_or(Param::Null, |a| Param::Text(a.to_string())),
                            Param::Text(json!({ "error": truncate_error(&err_str) }).to_string()),
                            Param::Text(now_iso.clone()),
                        ],
                    },
                ];
                d1::batch(&db, &stmts).await?;
                report.dead += 1;
            }
        }
    }

    Ok(report)
}
