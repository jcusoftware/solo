//! HTTP handlers for Studio Cloudflare Web Analytics (`#120`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::time::utc_text;
use sws_security::headers::{HeaderProfile, with_profile_headers};
use sws_security::worker_utils::{secret, with_timeout};
use worker::{AbortController, Env, Fetch, Headers, Method, Request, RequestInit, Response, Result};

use super::html::{AnalyticsPageParams, render_analytics_page};
use super::logic::{
    AnalyticsSettings, CLOUDFLARE_GRAPHQL_URL, DailyTrafficRow, MAX_TOP_PATHS, TopPathCount,
    TrafficSummary, aggregate_top_paths, build_graphql_query, clamp_days, parse_graphql_response,
    since_day_utc, utc_day_string, validate_setup_input,
};
use super::{AnalyticsRoute, MAX_SETUP_BODY, sql};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::publish::authz::require_publish;
use crate::publish::drive::real_now;
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::d1;

const GRAPHQL_TIMEOUT_MS: u64 = 10_000;

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct UpdateSetupBody {
    #[serde(default)]
    cf_account_id: Option<String>,
    #[serde(default)]
    cf_site_tag: Option<String>,
    #[serde(default)]
    cf_beacon_token: Option<String>,
    #[serde(default)]
    enabled: bool,
}

async fn read_capped_body(
    req: &mut Request,
    cap: usize,
) -> Result<std::result::Result<Vec<u8>, Resp>> {
    let mut body = Vec::new();
    let mut limiter = BodyLimiter::new(cap);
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

async fn load_settings(db: &worker::D1Database, ws: &str, site: &str) -> Result<AnalyticsSettings> {
    let stmt = Statement {
        sql: sql::ANALYTICS_SETTINGS_GET,
        params: vec![Param::Text(ws.to_string()), Param::Text(site.to_string())],
    };
    let Some(row) = d1::first(db, &stmt).await? else {
        return Ok(AnalyticsSettings::default());
    };
    Ok(AnalyticsSettings {
        cf_account_id: row
            .get("cf_account_id")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        cf_site_tag: row
            .get("cf_site_tag")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        cf_beacon_token: row
            .get("cf_beacon_token")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        enabled: row.get("enabled").and_then(Value::as_i64).unwrap_or(0) == 1,
        updated_at: row
            .get("updated_at")
            .and_then(Value::as_str)
            .map(ToString::to_string),
    })
}

async fn load_summary(
    db: &worker::D1Database,
    ws: &str,
    site: &str,
    days: u32,
    now_secs: i64,
) -> Result<TrafficSummary> {
    let since = since_day_utc(now_secs, days);
    let totals_stmt = Statement {
        sql: sql::TRAFFIC_DAILY_TOTALS,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(site.to_string()),
            Param::Text(since.clone()),
        ],
    };
    let totals_row = d1::first(db, &totals_stmt).await?;
    let total_pageviews = totals_row
        .as_ref()
        .and_then(|r| r.get("total_pageviews"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total_visits = totals_row
        .as_ref()
        .and_then(|r| r.get("total_visits"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let last_synced_at = totals_row
        .as_ref()
        .and_then(|r| r.get("last_synced_at"))
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let list_stmt = Statement {
        sql: sql::TRAFFIC_DAILY_LIST,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(site.to_string()),
            Param::Text(since.clone()),
            Param::Int(i64::from(days)),
        ],
    };
    let rows = d1::all(db, &list_stmt).await?;
    let mut daily = Vec::with_capacity(rows.len());
    for r in rows {
        let Some(day_utc) = r.get("day_utc").and_then(Value::as_str) else {
            continue;
        };
        let pageviews = r.get("pageviews").and_then(Value::as_u64).unwrap_or(0);
        let visits = r.get("visits").and_then(Value::as_u64).unwrap_or(0);
        let top_paths: Vec<TopPathCount> = r
            .get("top_paths_json")
            .and_then(Value::as_str)
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let synced_at = r
            .get("synced_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        daily.push(DailyTrafficRow {
            day_utc: day_utc.to_string(),
            pageviews,
            visits,
            top_paths,
            synced_at,
        });
    }
    let top_paths = aggregate_top_paths(&daily, MAX_TOP_PATHS);
    Ok(TrafficSummary {
        days,
        since_day_utc: since,
        total_pageviews,
        total_visits,
        last_synced_at,
        daily,
        top_paths,
    })
}

async fn require_read(
    req: &Request,
    env: &Env,
    ws: &str,
    site: &str,
) -> Result<std::result::Result<worker::D1Database, Resp>> {
    let Some(principal) = crate::auth_http::authenticate(req, env).await? else {
        return Ok(Err(respond::json_error(401, "unauthenticated", &[])));
    };
    let db = d1::database(env)?;
    let role = crate::auth_http::role_in(&db, ws, principal.user_id).await?;
    if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Read) {
        return Ok(Err(respond::json_error(d.status(), d.code(), &[])));
    }
    if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
        return Ok(Err(respond::json_error(404, "site_not_found", &[])));
    }
    Ok(Ok(db))
}

pub async fn handle(mut req: Request, env: &Env, route: AnalyticsRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (AnalyticsRoute::Setup { .. }, "GET" | "PUT")
            | (AnalyticsRoute::Summary { .. }, "GET")
            | (AnalyticsRoute::Sync { .. }, "POST")
            | (AnalyticsRoute::Ui { .. }, "GET")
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
        MAX_SETUP_BODY,
    ) {
        return to_response(respond::reject(rej));
    }

    let (ws, site) = route.ids();
    let days_param = url
        .query_pairs()
        .find(|(k, _)| k == "days")
        .map(|(_, v)| v.into_owned());
    let days = clamp_days(days_param.as_deref());

    match &route {
        AnalyticsRoute::Setup { .. } if method == "GET" => {
            let db = match require_read(&req, env, ws, site).await? {
                Ok(db) => db,
                Err(resp) => return to_response(resp),
            };
            let settings = load_settings(&db, ws, site).await?;
            to_response(ok(200, json!({ "ok": true, "settings": settings })))
        }
        AnalyticsRoute::Setup { .. } if method == "PUT" => {
            let (principal, _role) = match require_publish(&req, env, &method, ws, site).await? {
                Ok(ok) => ok,
                Err(d) => return to_response(respond::json_error(d.status(), d.code(), &[])),
            };
            let body = match read_capped_body(&mut req, MAX_SETUP_BODY).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let parsed: UpdateSetupBody = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(_) => return to_response(respond::json_error(400, "invalid_json", &[])),
            };
            let validated = match validate_setup_input(
                parsed.cf_account_id.as_deref(),
                parsed.cf_site_tag.as_deref(),
                parsed.cf_beacon_token.as_deref(),
                parsed.enabled,
            ) {
                Ok(v) => v,
                Err(code) => return to_response(respond::json_error(400, code, &[])),
            };
            let db = d1::database(env)?;
            let now = real_now();
            let now_str = utc_text(now);
            let stmt = Statement {
                sql: sql::ANALYTICS_SETTINGS_UPSERT,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    validated
                        .cf_account_id
                        .clone()
                        .map(Param::Text)
                        .unwrap_or(Param::Null),
                    validated
                        .cf_site_tag
                        .clone()
                        .map(Param::Text)
                        .unwrap_or(Param::Null),
                    validated
                        .cf_beacon_token
                        .clone()
                        .map(Param::Text)
                        .unwrap_or(Param::Null),
                    Param::Int(if validated.enabled { 1 } else { 0 }),
                    Param::Int(principal.user_id),
                    Param::Text(now_str.clone()),
                ],
            };
            d1::run(&db, &stmt).await?;
            let settings = AnalyticsSettings {
                cf_account_id: validated.cf_account_id,
                cf_site_tag: validated.cf_site_tag,
                cf_beacon_token: validated.cf_beacon_token,
                enabled: validated.enabled,
                updated_at: Some(now_str),
            };
            to_response(ok(200, json!({ "ok": true, "settings": settings })))
        }
        AnalyticsRoute::Summary { .. } => {
            let db = match require_read(&req, env, ws, site).await? {
                Ok(db) => db,
                Err(resp) => return to_response(resp),
            };
            let now = i64::try_from(real_now()).unwrap_or(0);
            let summary = load_summary(&db, ws, site, days, now).await?;
            to_response(ok(200, json!({ "ok": true, "summary": summary })))
        }
        AnalyticsRoute::Ui { .. } => {
            let db = match require_read(&req, env, ws, site).await? {
                Ok(db) => db,
                Err(resp) => return to_response(resp),
            };
            let now = i64::try_from(real_now()).unwrap_or(0);
            let settings = load_settings(&db, ws, site).await?;
            let summary = load_summary(&db, ws, site, days, now).await?;
            let html = render_analytics_page(&AnalyticsPageParams {
                workspace_id: ws,
                site_id: site,
                settings: &settings,
                summary: &summary,
            });
            let resp = Response::from_html(html)?;
            resp.headers().set("Cache-Control", "no-store")?;
            with_profile_headers(resp, HeaderProfile::Studio, None)
        }
        AnalyticsRoute::Sync { .. } => {
            if let Err(d) = require_publish(&req, env, &method, ws, site).await? {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let db = d1::database(env)?;
            let settings = load_settings(&db, ws, site).await?;
            let (Some(account_id), Some(site_tag)) =
                (settings.cf_account_id.as_deref(), settings.cf_site_tag.as_deref())
            else {
                return to_response(respond::json_error(400, "analytics_not_configured", &[]));
            };
            let Some(api_token) = secret(env, "CF_ANALYTICS_API_TOKEN") else {
                return to_response(respond::json_error(
                    503,
                    "cf_analytics_api_token_missing",
                    &[],
                ));
            };

            let now = real_now();
            let now_i64 = i64::try_from(now).unwrap_or(0);
            let synced_at = utc_text(now);
            let since_day = since_day_utc(now_i64, days);
            let until_day = utc_day_string(now_i64);
            let payload = build_graphql_query(account_id, site_tag, &since_day, &until_day);
            let body_str = serde_json::to_string(&payload).unwrap_or_default();

            let out_headers = Headers::new();
            out_headers.set("Content-Type", "application/json")?;
            out_headers.set("Authorization", &format!("Bearer {api_token}"))?;
            let mut init = RequestInit::new();
            init.with_method(Method::Post);
            init.with_headers(out_headers);
            init.with_body(Some(body_str.into()));

            let outbound = Request::new_with_init(CLOUDFLARE_GRAPHQL_URL, &init)?;
            let controller = AbortController::default();
            let signal = controller.signal();
            let mut resp = match with_timeout(
                std::time::Duration::from_millis(GRAPHQL_TIMEOUT_MS),
                Fetch::Request(outbound).send_with_signal(&signal),
            )
            .await
            {
                Ok(Ok(r)) => r,
                Ok(Err(_)) | Err(()) => {
                    return to_response(respond::json_error(
                        502,
                        "cloudflare_analytics_unreachable",
                        &[],
                    ));
                }
            };
            if resp.status_code() >= 400 {
                return to_response(respond::json_error(
                    502,
                    "cloudflare_analytics_http_error",
                    &[],
                ));
            }
            let text = resp.text().await.unwrap_or_default();
            let rows = match parse_graphql_response(&text, &synced_at) {
                Ok(r) => r,
                Err(code) => return to_response(respond::json_error(502, code, &[])),
            };
            if !rows.is_empty() {
                let stmts: Vec<Statement> = rows
                    .iter()
                    .map(|r| {
                        let top_paths_json =
                            serde_json::to_string(&r.top_paths).unwrap_or_else(|_| "[]".into());
                        Statement {
                            sql: sql::TRAFFIC_DAILY_UPSERT,
                            params: vec![
                                Param::Text(ws.to_string()),
                                Param::Text(site.to_string()),
                                Param::Text(r.day_utc.clone()),
                                Param::Int(i64::try_from(r.pageviews).unwrap_or(i64::MAX)),
                                Param::Int(i64::try_from(r.visits).unwrap_or(i64::MAX)),
                                Param::Text(top_paths_json),
                                Param::Text(r.synced_at.clone()),
                            ],
                        }
                    })
                    .collect();
                d1::batch(&db, &stmts).await?;
            }
            let summary = load_summary(&db, ws, site, days, now_i64).await?;
            to_response(ok(
                200,
                json!({ "ok": true, "synced_days": rows.len(), "summary": summary }),
            ))
        }
        _ => to_response(super::method_not_allowed(&route)),
    }
}
