//! HTTP handlers for Studio conversion analytics (`#121`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::time::utc_text;
use sws_security::headers::{HeaderProfile, with_profile_headers};
use worker::{Env, Request, Response, Result};

use super::html::{ConversionsPageParams, render_conversions_page};
use super::logic::{
    ConversionSummary, ConversionTypeTotal, DailyConversionPoint, IngestItem, MAX_TOP_ROUTES,
    TopRouteConversion, clamp_days, since_day_utc, validate_ingest_items,
};
use super::{ConversionsRoute, MAX_INGEST_BODY, sql};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::d1;
use crate::publish::authz::require_publish;
use crate::publish::drive::real_now;
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct IngestBody {
    events: Vec<IngestItem>,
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

async fn load_summary(
    db: &worker::D1Database,
    ws: &str,
    site: &str,
    days: u32,
    now_secs: i64,
) -> Result<ConversionSummary> {
    let since = since_day_utc(now_secs, days);

    let type_stmt = Statement {
        sql: sql::CONVERSION_TOTALS_BY_TYPE,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(site.to_string()),
            Param::Text(since.clone()),
        ],
    };
    let type_rows = d1::all(db, &type_stmt).await?;
    let mut total_conversions = 0u64;
    let mut by_type = Vec::with_capacity(type_rows.len());
    for r in type_rows {
        let Some(event_type) = r.get("event_type").and_then(Value::as_str) else {
            continue;
        };
        let count = r.get("total_count").and_then(Value::as_u64).unwrap_or(0);
        total_conversions = total_conversions.saturating_add(count);
        by_type.push(ConversionTypeTotal {
            event_type: event_type.to_string(),
            count,
        });
    }

    let daily_stmt = Statement {
        sql: sql::CONVERSION_DAILY_SERIES,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(site.to_string()),
            Param::Text(since.clone()),
            Param::Int(i64::from(days)),
        ],
    };
    let daily_rows = d1::all(db, &daily_stmt).await?;
    let mut daily = Vec::with_capacity(daily_rows.len());
    for r in daily_rows {
        let Some(day_utc) = r.get("day_utc").and_then(Value::as_str) else {
            continue;
        };
        let count = r.get("total_count").and_then(Value::as_u64).unwrap_or(0);
        daily.push(DailyConversionPoint {
            day_utc: day_utc.to_string(),
            count,
        });
    }

    let routes_stmt = Statement {
        sql: sql::CONVERSION_TOP_ROUTES,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(site.to_string()),
            Param::Text(since.clone()),
            Param::Int(MAX_TOP_ROUTES as i64),
        ],
    };
    let route_rows = d1::all(db, &routes_stmt).await?;
    let mut top_routes = Vec::with_capacity(route_rows.len());
    for r in route_rows {
        let Some(source_route) = r.get("source_route").and_then(Value::as_str) else {
            continue;
        };
        let Some(event_type) = r.get("event_type").and_then(Value::as_str) else {
            continue;
        };
        let count = r.get("total_count").and_then(Value::as_u64).unwrap_or(0);
        top_routes.push(TopRouteConversion {
            source_route: source_route.to_string(),
            event_type: event_type.to_string(),
            count,
        });
    }

    Ok(ConversionSummary {
        days,
        since_day_utc: since,
        total_conversions,
        by_type,
        daily,
        top_routes,
    })
}

pub async fn handle(mut req: Request, env: &Env, route: ConversionsRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (ConversionsRoute::Ingest { .. }, "POST")
            | (ConversionsRoute::Summary { .. }, "GET")
            | (ConversionsRoute::Ui { .. }, "GET")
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
        MAX_INGEST_BODY,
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
        ConversionsRoute::Ingest { .. } => {
            if let Err(d) = require_publish(&req, env, &method, ws, site).await? {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let body = match read_capped_body(&mut req, MAX_INGEST_BODY).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let parsed: IngestBody = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(_) => return to_response(respond::json_error(400, "invalid_json", &[])),
            };
            let rows = match validate_ingest_items(parsed.events) {
                Ok(r) => r,
                Err(code) => return to_response(respond::json_error(400, code, &[])),
            };
            let db = d1::database(env)?;
            let now_str = utc_text(real_now());
            let stmts: Vec<Statement> = rows
                .iter()
                .map(|r| Statement {
                    sql: sql::CONVERSION_DAILY_UPSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(r.day_utc.clone()),
                        Param::Text(r.event_type.clone()),
                        Param::Text(r.event_key.clone()),
                        Param::Text(r.source_route.clone()),
                        Param::Int(i64::try_from(r.count).unwrap_or(i64::MAX)),
                        Param::Text(now_str.clone()),
                    ],
                })
                .collect();
            d1::batch(&db, &stmts).await?;
            to_response(ok(200, json!({ "ok": true, "ingested": stmts.len() })))
        }
        ConversionsRoute::Summary { .. } => {
            let db = match require_read(&req, env, ws, site).await? {
                Ok(db) => db,
                Err(resp) => return to_response(resp),
            };
            let now = i64::try_from(real_now()).unwrap_or(0);
            let summary = load_summary(&db, ws, site, days, now).await?;
            to_response(ok(200, json!({ "ok": true, "summary": summary })))
        }
        ConversionsRoute::Ui { .. } => {
            let db = match require_read(&req, env, ws, site).await? {
                Ok(db) => db,
                Err(resp) => return to_response(resp),
            };
            let now = i64::try_from(real_now()).unwrap_or(0);
            let summary = load_summary(&db, ws, site, days, now).await?;
            let html = render_conversions_page(&ConversionsPageParams {
                workspace_id: ws,
                site_id: site,
                summary: &summary,
            });
            let resp = Response::from_html(html)?;
            resp.headers().set("Cache-Control", "no-store")?;
            with_profile_headers(resp, HeaderProfile::Studio, None)
        }
    }
}
