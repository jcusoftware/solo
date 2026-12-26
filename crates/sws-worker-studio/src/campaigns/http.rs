//! HTTP handlers for BYO email campaigns, automations, suppressions, and public CAN-SPAM unsubscribe (`#124`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::hash::to_hex;
use sws_assets::time::utc_text;
use sws_security::headers::{API_CACHE_CONTROL, HeaderProfile};
use sws_security::worker_utils::secret;
use worker::{Env, Request, Response, Result};

use super::logic::{
    MAX_BODY_CHARS, MAX_NAME_CHARS, MAX_SUBJECT_CHARS, ProviderKind, classify_bounce_event,
    render_unsubscribe_confirm_html, render_unsubscribe_done_html, render_unsubscribe_error_html,
    validate_campaign_text, validate_delay_minutes, validate_provider_url, validate_rate_limit,
    validate_trigger_event, verify_unsubscribe_token,
};
use super::{CampaignRoute, EMAIL_UNSUBSCRIBE_SECRET, sql};
use crate::auth::policy::{self, Permission};
use crate::auth_http::random_bytes;
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::contacts::logic::{normalize_email, normalize_tag};
use crate::publish::authz::require_publish;
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::{d1, publish};

const MAX_BODY_BYTES: usize = 256 * 1024;

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

fn html_response(status: u16, html: String) -> Result<Response> {
    let resp = Response::from_html(html)?.with_status(status);
    let headers = resp.headers();
    headers.set("Cache-Control", API_CACHE_CONTROL)?;
    for (k, v) in HeaderProfile::Studio.headers() {
        headers.set(k, v)?;
    }
    Ok(resp)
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

fn query_param(url: &worker::Url, name: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

#[derive(Deserialize)]
struct PutProviderBody {
    provider_kind: String,
    from_email: String,
    #[serde(default)]
    from_name: String,
    #[serde(default)]
    reply_to: String,
    api_base_url: String,
    #[serde(default = "default_rate_limit")]
    rate_limit_per_min: i64,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_rate_limit() -> i64 {
    60
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct CreateCampaignBody {
    name: String,
    subject: String,
    body_html: String,
    body_text: String,
    #[serde(default)]
    segment_tag: Option<String>,
    #[serde(default)]
    scheduled_at: Option<String>,
}

#[derive(Deserialize)]
struct UpdateCampaignBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    body_html: Option<String>,
    #[serde(default)]
    body_text: Option<String>,
    #[serde(default)]
    segment_tag: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    scheduled_at: Option<String>,
}

#[derive(Deserialize)]
struct CreateAutomationBody {
    trigger_event: String,
    #[serde(default)]
    delay_minutes: i64,
    subject: String,
    body_html: String,
    body_text: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

#[derive(Deserialize)]
struct UpdateAutomationBody {
    #[serde(default)]
    trigger_event: Option<String>,
    #[serde(default)]
    delay_minutes: Option<i64>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    body_html: Option<String>,
    #[serde(default)]
    body_text: Option<String>,
    #[serde(default)]
    enabled: Option<bool>,
}

#[derive(Deserialize)]
struct CreateSuppressionBody {
    email: String,
    #[serde(default = "default_unsub_reason")]
    reason: String,
    #[serde(default)]
    source: String,
}

fn default_unsub_reason() -> String {
    "unsubscribed".to_string()
}

#[derive(Deserialize)]
struct BounceWebhookBody {
    event: String,
    email: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    details: Option<Value>,
}

async fn handle_public_unsubscribe(req: Request, env: &Env) -> Result<Response> {
    let method = req.method().to_string();
    if !matches!(method.as_str(), "GET" | "POST") {
        return to_response(super::method_not_allowed(&CampaignRoute::PublicUnsubscribe));
    }
    let url = req.url()?;
    let Some(token) = query_param(&url, "token") else {
        return html_response(400, render_unsubscribe_error_html("missing_token"));
    };
    let Some(secret_key) = secret(env, EMAIL_UNSUBSCRIBE_SECRET) else {
        return html_response(
            503,
            render_unsubscribe_error_html("unsubscribe_not_configured"),
        );
    };

    let now_secs = publish::drive::real_now();
    let Some(claims) = verify_unsubscribe_token(&secret_key, &token, now_secs) else {
        return html_response(400, render_unsubscribe_error_html("invalid_or_expired"));
    };

    if method == "GET" {
        return html_response(
            200,
            render_unsubscribe_confirm_html(&claims.email_normalized, &token),
        );
    }

    let db = d1::database(env)?;
    let now_iso = utc_text(now_secs);
    let stmts = vec![
        Statement {
            sql: sql::SUPPRESSION_UPSERT,
            params: vec![
                Param::Text(claims.workspace_id.clone()),
                Param::Text(claims.site_id.clone()),
                Param::Text(claims.email_normalized.clone()),
                Param::Text("unsubscribed".to_string()),
                Param::Text("public_unsubscribe".to_string()),
                Param::Text(now_iso.clone()),
            ],
        },
        Statement {
            sql: sql::CONTACT_MARK_UNSUBSCRIBED_OR_BOUNCED,
            params: vec![
                Param::Text(claims.workspace_id.clone()),
                Param::Text(claims.site_id.clone()),
                Param::Text(claims.email_normalized.clone()),
                Param::Text("unsubscribed".to_string()),
                Param::Text(now_iso.clone()),
            ],
        },
        Statement {
            sql: sql::EMAIL_EVENT_INSERT,
            params: vec![
                Param::Text(claims.workspace_id),
                Param::Text(claims.site_id),
                Param::Text("unsubscribed".to_string()),
                Param::Text(claims.email_normalized.clone()),
                Param::Null,
                Param::Null,
                Param::Text(json!({ "contact_id": claims.contact_id }).to_string()),
                Param::Text(now_iso),
            ],
        },
    ];
    d1::batch(&db, &stmts).await?;
    html_response(200, render_unsubscribe_done_html(&claims.email_normalized))
}

pub async fn handle(mut req: Request, env: &Env, route: CampaignRoute) -> Result<Response> {
    if matches!(route, CampaignRoute::PublicUnsubscribe) {
        return handle_public_unsubscribe(req, env).await;
    }

    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (CampaignRoute::Provider { .. }, "GET" | "PUT")
            | (CampaignRoute::Campaigns { .. }, "GET" | "POST")
            | (CampaignRoute::CampaignItem { .. }, "GET" | "PATCH" | "DELETE")
            | (
                CampaignRoute::CampaignSend { .. } | CampaignRoute::WebhookBounce { .. },
                "POST"
            )
            | (CampaignRoute::Automations { .. }, "GET" | "POST")
            | (CampaignRoute::AutomationItem { .. }, "PATCH" | "DELETE")
            | (CampaignRoute::Suppressions { .. }, "GET" | "POST")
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

    let Some((ws, site)) = route.ids() else {
        return to_response(respond::internal_error());
    };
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
            CampaignRoute::Provider { .. } => {
                let row = d1::first(
                    &db,
                    &Statement {
                        sql: sql::PROVIDER_GET,
                        params: vec![Param::Text(ws_owned), Param::Text(site_owned)],
                    },
                )
                .await?;
                match row {
                    Some(provider) => to_response(ok(200, json!({ "provider": provider }))),
                    None => to_response(ok(200, json!({ "provider": Value::Null }))),
                }
            }
            CampaignRoute::Campaigns { .. } => {
                let rows = d1::all(
                    &db,
                    &Statement {
                        sql: sql::CAMPAIGN_LIST,
                        params: vec![
                            Param::Text(ws_owned),
                            Param::Text(site_owned),
                            Param::Int(100),
                        ],
                    },
                )
                .await?;
                to_response(ok(200, json!({ "campaigns": rows })))
            }
            CampaignRoute::CampaignItem { campaign_id, .. } => {
                let Some(row) = d1::first(
                    &db,
                    &Statement {
                        sql: sql::CAMPAIGN_GET,
                        params: vec![
                            Param::Text(ws_owned),
                            Param::Text(site_owned),
                            Param::Text(campaign_id.clone()),
                        ],
                    },
                )
                .await?
                else {
                    return to_response(respond::json_error(404, "campaign_not_found", &[]));
                };
                to_response(ok(200, json!({ "campaign": row })))
            }
            CampaignRoute::Automations { .. } => {
                let rows = d1::all(
                    &db,
                    &Statement {
                        sql: sql::AUTOMATION_LIST,
                        params: vec![
                            Param::Text(ws_owned),
                            Param::Text(site_owned),
                            Param::Int(100),
                        ],
                    },
                )
                .await?;
                to_response(ok(200, json!({ "automations": rows })))
            }
            CampaignRoute::Suppressions { .. } => {
                let rows = d1::all(
                    &db,
                    &Statement {
                        sql: sql::SUPPRESSION_LIST,
                        params: vec![
                            Param::Text(ws_owned),
                            Param::Text(site_owned),
                            Param::Int(200),
                        ],
                    },
                )
                .await?;
                to_response(ok(200, json!({ "suppressions": rows })))
            }
            _ => to_response(super::method_not_allowed(&route)),
        };
    }

    let (principal, _role) = match require_publish(&req, env, &method, &ws_owned, &site_owned).await? {
        Ok(ok) => ok,
        Err(d) => return to_response(respond::json_error(d.status(), d.code(), &[])),
    };
    let db = d1::database(env)?;
    let now_iso = utc_text(publish::drive::real_now());

    match route {
        CampaignRoute::Provider { .. } => {
            let body_bytes = match read_body(&mut req).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(body) = serde_json::from_slice::<PutProviderBody>(&body_bytes) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let Some(kind) = ProviderKind::parse(&body.provider_kind) else {
                return to_response(respond::json_error(400, "invalid_provider_kind", &[]));
            };
            let Some(from_email) = normalize_email(&body.from_email) else {
                return to_response(respond::json_error(400, "invalid_from_email", &[]));
            };
            let reply_to = if body.reply_to.trim().is_empty() {
                String::new()
            } else {
                let Some(rt) = normalize_email(&body.reply_to) else {
                    return to_response(respond::json_error(400, "invalid_reply_to", &[]));
                };
                rt
            };
            let Ok(api_base_url) = validate_provider_url(&body.api_base_url) else {
                return to_response(respond::json_error(400, "invalid_api_base_url", &[]));
            };
            let Some(rate_limit) = validate_rate_limit(body.rate_limit_per_min) else {
                return to_response(respond::json_error(400, "invalid_rate_limit", &[]));
            };
            let from_name = body.from_name.trim().chars().take(160).collect::<String>();

            d1::run(
                &db,
                &Statement {
                    sql: sql::PROVIDER_UPSERT,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(site_owned),
                        Param::Text(kind.as_str().to_string()),
                        Param::Text(from_email),
                        Param::Text(from_name),
                        Param::Text(reply_to),
                        Param::Text(api_base_url),
                        Param::Int(i64::from(rate_limit)),
                        Param::Int(i64::from(body.enabled)),
                        Param::Int(principal.user_id),
                        Param::Text(now_iso),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true })))
        }
        CampaignRoute::Campaigns { .. } => {
            let body_bytes = match read_body(&mut req).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(body) = serde_json::from_slice::<CreateCampaignBody>(&body_bytes) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let Some(name) = validate_campaign_text(&body.name, MAX_NAME_CHARS) else {
                return to_response(respond::json_error(400, "invalid_name", &[]));
            };
            let Some(subject) = validate_campaign_text(&body.subject, MAX_SUBJECT_CHARS) else {
                return to_response(respond::json_error(400, "invalid_subject", &[]));
            };
            let Some(body_html) = validate_campaign_text(&body.body_html, MAX_BODY_CHARS) else {
                return to_response(respond::json_error(400, "invalid_body_html", &[]));
            };
            let Some(body_text) = validate_campaign_text(&body.body_text, MAX_BODY_CHARS) else {
                return to_response(respond::json_error(400, "invalid_body_text", &[]));
            };
            let segment_tag = match body.segment_tag {
                Some(ref raw) if !raw.trim().is_empty() => {
                    let Some(tag) = normalize_tag(raw) else {
                        return to_response(respond::json_error(400, "invalid_segment_tag", &[]));
                    };
                    Some(tag)
                }
                _ => None,
            };
            let status = if body.scheduled_at.is_some() {
                "scheduled"
            } else {
                "draft"
            };
            let id = format!("cmp-{}", to_hex(&random_bytes::<12>()?));
            d1::run(
                &db,
                &Statement {
                    sql: sql::CAMPAIGN_INSERT,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(id.clone()),
                        Param::Text(site_owned),
                        Param::Text(name),
                        Param::Text(subject),
                        Param::Text(body_html),
                        Param::Text(body_text),
                        segment_tag.map_or(Param::Null, Param::Text),
                        Param::Text(status.to_string()),
                        body.scheduled_at.map_or(Param::Null, Param::Text),
                        Param::Int(principal.user_id),
                        Param::Text(now_iso),
                    ],
                },
            )
            .await?;
            to_response(respond::Resp::new(201, Some(json!({ "id": id })), &[]))
        }
        CampaignRoute::CampaignItem { campaign_id, .. } => {
            if method == "DELETE" {
                let changed = d1::run(
                    &db,
                    &Statement {
                        sql: sql::CAMPAIGN_DELETE,
                        params: vec![ws_owned, site_owned, campaign_id]
                            .into_iter()
                            .map(Param::Text)
                            .collect(),
                    },
                )
                .await?;
                if changed == 0 {
                    return to_response(respond::json_error(404, "campaign_not_found", &[]));
                }
                return to_response(ok(200, json!({ "deleted": true })));
            }

            let body_bytes = match read_body(&mut req).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(body) = serde_json::from_slice::<UpdateCampaignBody>(&body_bytes) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let Some(existing) = d1::first(
                &db,
                &Statement {
                    sql: sql::CAMPAIGN_GET,
                    params: vec![
                        Param::Text(ws_owned.clone()),
                        Param::Text(site_owned.clone()),
                        Param::Text(campaign_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "campaign_not_found", &[]));
            };

            let name = match body.name {
                Some(ref s) => validate_campaign_text(s, MAX_NAME_CHARS)
                    .ok_or_else(|| respond::json_error(400, "invalid_name", &[])),
                None => Ok(existing["name"].as_str().unwrap_or("").to_string()),
            };
            let name = match name {
                Ok(v) => v,
                Err(e) => return to_response(e),
            };
            let subject = match body.subject {
                Some(ref s) => validate_campaign_text(s, MAX_SUBJECT_CHARS)
                    .ok_or_else(|| respond::json_error(400, "invalid_subject", &[])),
                None => Ok(existing["subject"].as_str().unwrap_or("").to_string()),
            };
            let subject = match subject {
                Ok(v) => v,
                Err(e) => return to_response(e),
            };
            let body_html = match body.body_html {
                Some(ref s) => validate_campaign_text(s, MAX_BODY_CHARS)
                    .ok_or_else(|| respond::json_error(400, "invalid_body_html", &[])),
                None => Ok(existing["body_html"].as_str().unwrap_or("").to_string()),
            };
            let body_html = match body_html {
                Ok(v) => v,
                Err(e) => return to_response(e),
            };
            let body_text = match body.body_text {
                Some(ref s) => validate_campaign_text(s, MAX_BODY_CHARS)
                    .ok_or_else(|| respond::json_error(400, "invalid_body_text", &[])),
                None => Ok(existing["body_text"].as_str().unwrap_or("").to_string()),
            };
            let body_text = match body_text {
                Ok(v) => v,
                Err(e) => return to_response(e),
            };
            let segment_tag = match body.segment_tag {
                Some(ref s) if s.trim().is_empty() => None,
                Some(ref s) => match normalize_tag(s) {
                    Some(t) => Some(t),
                    None => return to_response(respond::json_error(400, "invalid_segment_tag", &[])),
                },
                None => existing["segment_tag"].as_str().map(str::to_string),
            };
            let status = match body.status {
                Some(ref s)
                    if matches!(
                        s.as_str(),
                        "draft" | "scheduled" | "sending" | "sent" | "paused" | "cancelled"
                    ) =>
                {
                    s.clone()
                }
                Some(_) => return to_response(respond::json_error(400, "invalid_status", &[])),
                None => existing["status"].as_str().unwrap_or("draft").to_string(),
            };
            let scheduled_at = body
                .scheduled_at
                .or_else(|| existing["scheduled_at"].as_str().map(str::to_string));

            d1::run(
                &db,
                &Statement {
                    sql: sql::CAMPAIGN_UPDATE,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(site_owned),
                        Param::Text(campaign_id),
                        Param::Text(name),
                        Param::Text(subject),
                        Param::Text(body_html),
                        Param::Text(body_text),
                        segment_tag.map_or(Param::Null, Param::Text),
                        Param::Text(status),
                        scheduled_at.map_or(Param::Null, Param::Text),
                        Param::Text(now_iso),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "updated": true })))
        }
        CampaignRoute::CampaignSend { campaign_id, .. } => {
            let Some(camp) = d1::first(
                &db,
                &Statement {
                    sql: sql::CAMPAIGN_GET,
                    params: vec![
                        Param::Text(ws_owned.clone()),
                        Param::Text(site_owned.clone()),
                        Param::Text(campaign_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "campaign_not_found", &[]));
            };
            if d1::first(
                &db,
                &Statement {
                    sql: sql::PROVIDER_GET,
                    params: vec![Param::Text(ws_owned.clone()), Param::Text(site_owned.clone())],
                },
            )
            .await?
            .is_none()
            {
                return to_response(respond::json_error(400, "email_provider_not_configured", &[]));
            }
            let segment_tag = camp["segment_tag"].as_str().map(str::to_string);
            let enqueued = d1::run(
                &db,
                &Statement {
                    sql: sql::CAMPAIGN_ENQUEUE_ELIGIBLE,
                    params: vec![
                        Param::Text(ws_owned.clone()),
                        Param::Text(site_owned.clone()),
                        Param::Text(campaign_id.clone()),
                        segment_tag.map_or(Param::Null, Param::Text),
                        Param::Text(now_iso.clone()),
                    ],
                },
            )
            .await?;
            d1::run(
                &db,
                &Statement {
                    sql: sql::CAMPAIGN_SET_STATUS,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(site_owned),
                        Param::Text(campaign_id),
                        Param::Text("sending".to_string()),
                        Param::Text(now_iso),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "enqueued": enqueued })))
        }
        CampaignRoute::Automations { .. } => {
            let body_bytes = match read_body(&mut req).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(body) = serde_json::from_slice::<CreateAutomationBody>(&body_bytes) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let Some(trigger_event) = validate_trigger_event(&body.trigger_event) else {
                return to_response(respond::json_error(400, "invalid_trigger_event", &[]));
            };
            let Some(delay_minutes) = validate_delay_minutes(body.delay_minutes) else {
                return to_response(respond::json_error(400, "invalid_delay_minutes", &[]));
            };
            let Some(subject) = validate_campaign_text(&body.subject, MAX_SUBJECT_CHARS) else {
                return to_response(respond::json_error(400, "invalid_subject", &[]));
            };
            let Some(body_html) = validate_campaign_text(&body.body_html, MAX_BODY_CHARS) else {
                return to_response(respond::json_error(400, "invalid_body_html", &[]));
            };
            let Some(body_text) = validate_campaign_text(&body.body_text, MAX_BODY_CHARS) else {
                return to_response(respond::json_error(400, "invalid_body_text", &[]));
            };
            let id = format!("aut-{}", to_hex(&random_bytes::<12>()?));
            d1::run(
                &db,
                &Statement {
                    sql: sql::AUTOMATION_INSERT,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(id.clone()),
                        Param::Text(site_owned),
                        Param::Text(trigger_event.to_string()),
                        Param::Int(i64::from(delay_minutes)),
                        Param::Text(subject),
                        Param::Text(body_html),
                        Param::Text(body_text),
                        Param::Int(i64::from(body.enabled)),
                        Param::Text(now_iso),
                    ],
                },
            )
            .await?;
            to_response(respond::Resp::new(201, Some(json!({ "id": id })), &[]))
        }
        CampaignRoute::AutomationItem { automation_id, .. } => {
            if method == "DELETE" {
                let changed = d1::run(
                    &db,
                    &Statement {
                        sql: sql::AUTOMATION_DELETE,
                        params: vec![ws_owned, site_owned, automation_id]
                            .into_iter()
                            .map(Param::Text)
                            .collect(),
                    },
                )
                .await?;
                if changed == 0 {
                    return to_response(respond::json_error(404, "automation_not_found", &[]));
                }
                return to_response(ok(200, json!({ "deleted": true })));
            }

            let body_bytes = match read_body(&mut req).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(body) = serde_json::from_slice::<UpdateAutomationBody>(&body_bytes) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let Some(existing) = d1::first(
                &db,
                &Statement {
                    sql: sql::AUTOMATION_GET,
                    params: vec![
                        Param::Text(ws_owned.clone()),
                        Param::Text(site_owned.clone()),
                        Param::Text(automation_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "automation_not_found", &[]));
            };

            let trigger_event = match body.trigger_event {
                Some(ref t) => match validate_trigger_event(t) {
                    Some(v) => v.to_string(),
                    None => {
                        return to_response(respond::json_error(400, "invalid_trigger_event", &[]));
                    }
                },
                None => existing["trigger_event"]
                    .as_str()
                    .unwrap_or("contact.subscribed")
                    .to_string(),
            };
            let delay_minutes = match body.delay_minutes {
                Some(d) => match validate_delay_minutes(d) {
                    Some(v) => v,
                    None => {
                        return to_response(respond::json_error(400, "invalid_delay_minutes", &[]));
                    }
                },
                None => existing["delay_minutes"].as_i64().unwrap_or(0) as u32,
            };
            let subject = match body.subject {
                Some(ref s) => match validate_campaign_text(s, MAX_SUBJECT_CHARS) {
                    Some(v) => v,
                    None => return to_response(respond::json_error(400, "invalid_subject", &[])),
                },
                None => existing["subject"].as_str().unwrap_or("").to_string(),
            };
            let body_html = match body.body_html {
                Some(ref s) => match validate_campaign_text(s, MAX_BODY_CHARS) {
                    Some(v) => v,
                    None => return to_response(respond::json_error(400, "invalid_body_html", &[])),
                },
                None => existing["body_html"].as_str().unwrap_or("").to_string(),
            };
            let body_text = match body.body_text {
                Some(ref s) => match validate_campaign_text(s, MAX_BODY_CHARS) {
                    Some(v) => v,
                    None => return to_response(respond::json_error(400, "invalid_body_text", &[])),
                },
                None => existing["body_text"].as_str().unwrap_or("").to_string(),
            };
            let enabled = body
                .enabled
                .unwrap_or_else(|| existing["enabled"].as_i64().unwrap_or(1) != 0);

            d1::run(
                &db,
                &Statement {
                    sql: sql::AUTOMATION_UPDATE,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(site_owned),
                        Param::Text(automation_id),
                        Param::Text(trigger_event),
                        Param::Int(i64::from(delay_minutes)),
                        Param::Text(subject),
                        Param::Text(body_html),
                        Param::Text(body_text),
                        Param::Int(i64::from(enabled)),
                        Param::Text(now_iso),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "updated": true })))
        }
        CampaignRoute::Suppressions { .. } => {
            let body_bytes = match read_body(&mut req).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(body) = serde_json::from_slice::<CreateSuppressionBody>(&body_bytes) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let Some(email) = normalize_email(&body.email) else {
                return to_response(respond::json_error(400, "invalid_email", &[]));
            };
            if !matches!(
                body.reason.as_str(),
                "unsubscribed" | "bounced" | "complained"
            ) {
                return to_response(respond::json_error(400, "invalid_reason", &[]));
            }
            let contact_status = if body.reason == "bounced" {
                "bounced"
            } else {
                "unsubscribed"
            };
            let source = body.source.trim().chars().take(120).collect::<String>();
            let stmts = vec![
                Statement {
                    sql: sql::SUPPRESSION_UPSERT,
                    params: vec![
                        Param::Text(ws_owned.clone()),
                        Param::Text(site_owned.clone()),
                        Param::Text(email.clone()),
                        Param::Text(body.reason.clone()),
                        Param::Text(source),
                        Param::Text(now_iso.clone()),
                    ],
                },
                Statement {
                    sql: sql::CONTACT_MARK_UNSUBSCRIBED_OR_BOUNCED,
                    params: vec![
                        Param::Text(ws_owned.clone()),
                        Param::Text(site_owned.clone()),
                        Param::Text(email.clone()),
                        Param::Text(contact_status.to_string()),
                        Param::Text(now_iso.clone()),
                    ],
                },
                Statement {
                    sql: sql::EMAIL_EVENT_INSERT,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(site_owned),
                        Param::Text(body.reason),
                        Param::Text(email),
                        Param::Null,
                        Param::Null,
                        Param::Text("{}".to_string()),
                        Param::Text(now_iso),
                    ],
                },
            ];
            d1::batch(&db, &stmts).await?;
            to_response(ok(200, json!({ "suppressed": true })))
        }
        CampaignRoute::WebhookBounce { .. } => {
            let body_bytes = match read_body(&mut req).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(body) = serde_json::from_slice::<BounceWebhookBody>(&body_bytes) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let Some((reason, contact_status)) = classify_bounce_event(&body.event) else {
                return to_response(respond::json_error(400, "unsupported_bounce_event", &[]));
            };
            let Some(email) = normalize_email(&body.email) else {
                return to_response(respond::json_error(400, "invalid_email", &[]));
            };
            let source = if body.source.trim().is_empty() {
                "provider_webhook".to_string()
            } else {
                body.source.trim().chars().take(120).collect::<String>()
            };
            let details = body.details.unwrap_or_else(|| json!({})).to_string();

            let stmts = vec![
                Statement {
                    sql: sql::SUPPRESSION_UPSERT,
                    params: vec![
                        Param::Text(ws_owned.clone()),
                        Param::Text(site_owned.clone()),
                        Param::Text(email.clone()),
                        Param::Text(reason.to_string()),
                        Param::Text(source),
                        Param::Text(now_iso.clone()),
                    ],
                },
                Statement {
                    sql: sql::CONTACT_MARK_UNSUBSCRIBED_OR_BOUNCED,
                    params: vec![
                        Param::Text(ws_owned.clone()),
                        Param::Text(site_owned.clone()),
                        Param::Text(email.clone()),
                        Param::Text(contact_status.to_string()),
                        Param::Text(now_iso.clone()),
                    ],
                },
                Statement {
                    sql: sql::EMAIL_EVENT_INSERT,
                    params: vec![
                        Param::Text(ws_owned),
                        Param::Text(site_owned),
                        Param::Text(reason.to_string()),
                        Param::Text(email),
                        Param::Null,
                        Param::Null,
                        Param::Text(details),
                        Param::Text(now_iso),
                    ],
                },
            ];
            d1::batch(&db, &stmts).await?;
            to_response(ok(200, json!({ "suppressed": true, "reason": reason })))
        }
        CampaignRoute::PublicUnsubscribe => unreachable!(),
    }
}
