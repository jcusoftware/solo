//! HTTP handlers and Cron sweep for Studio Form-Submission Inbox (`#117`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use sws_assets::time::utc_text;
use sws_security::headers::{HeaderProfile, with_profile_headers};
use worker::{Env, Request, Response, Result};

use super::html::{InboxPageParams, render_inbox_page};
use super::logic::{
    SubmissionRow, compute_expires_at, escape_like, format_submissions_csv,
};
use super::{
    DEFAULT_PAGE_LIMIT, DEFAULT_RETENTION_DAYS, InboxRoute, MAX_EXPORT_ROWS, MAX_PAGE_LIMIT,
    MAX_SUBMISSION_BODY, sql,
};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::publish::authz::require_publish;
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::{d1, publish};

const CRON_PURGE_BATCH: i64 = 500;

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct CreateSubmissionBody {
    kind: String,
    form_id: String,
    source_route: String,
    #[serde(default)]
    submitter_email: Option<String>,
    #[serde(default)]
    submitter_name: Option<String>,
    #[serde(default)]
    summary: String,
    payload: serde_json::Value,
}

#[derive(Deserialize)]
struct PatchStatusBody {
    status: String,
}

#[derive(Deserialize)]
struct UpdateSettingsBody {
    retention_days: u32,
}

async fn read_capped_body(req: &mut Request, cap: usize) -> Result<std::result::Result<Vec<u8>, Resp>> {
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

fn valid_status(s: &str) -> bool {
    matches!(s, "new" | "read" | "archived" | "spam")
}

fn valid_kind(s: &str) -> bool {
    matches!(s, "inquiry" | "booking" | "newsletter" | "form")
}

async fn get_retention_days(db: &worker::D1Database, ws: &str, site: &str) -> Result<u32> {
    let stmt = Statement {
        sql: sql::INBOX_SETTINGS_GET,
        params: vec![Param::Text(ws.to_string()), Param::Text(site.to_string())],
    };
    let row = d1::first(db, &stmt).await?;
    let days = row
        .and_then(|r| r.get("retention_days").and_then(|v| v.as_u64()))
        .and_then(|v| u32::try_from(v).ok())
        .map(|d| d.clamp(1, 3650))
        .unwrap_or(DEFAULT_RETENTION_DAYS);
    Ok(days)
}

pub async fn handle(mut req: Request, env: &Env, route: InboxRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (InboxRoute::ListCreate { .. }, "GET" | "POST")
            | (InboxRoute::Item { .. }, "GET" | "PATCH" | "DELETE")
            | (InboxRoute::Export { .. }, "GET")
            | (InboxRoute::Settings { .. }, "GET" | "PUT")
            | (InboxRoute::Ui { .. }, "GET")
            | (InboxRoute::Purge { .. }, "POST")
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
        MAX_SUBMISSION_BODY,
    ) {
        return to_response(respond::reject(rej));
    }

    let (ws, site) = route.ids();

    match &route {
        InboxRoute::ListCreate { .. } if method == "GET" => {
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
            let status_filter = url
                .query_pairs()
                .find(|(k, _)| k == "status")
                .map(|(_, v)| v.into_owned())
                .filter(|v| !v.is_empty());
            if let Some(st) = status_filter.as_deref()
                && !valid_status(st)
            {
                return to_response(respond::json_error(400, "invalid_status", &[]));
            }
            let q = url
                .query_pairs()
                .find(|(k, _)| k == "q")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default();
            let limit = url
                .query_pairs()
                .find(|(k, _)| k == "limit")
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(DEFAULT_PAGE_LIMIT)
                .clamp(1, MAX_PAGE_LIMIT);
            let page = url
                .query_pairs()
                .find(|(k, _)| k == "page")
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(1)
                .max(1);
            let offset = (page - 1).saturating_mul(limit);

            let rows = query_submissions(
                &db,
                ws,
                site,
                status_filter.as_deref(),
                &q,
                limit,
                offset,
            )
            .await?;
            to_response(ok(
                200,
                json!({
                    "ok": true,
                    "page": page,
                    "limit": limit,
                    "submissions": rows,
                }),
            ))
        }
        InboxRoute::ListCreate { .. } => {
            let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
                return to_response(respond::json_error(401, "unauthenticated", &[]));
            };
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            let db = d1::database(env)?;
            let role = crate::auth_http::role_in(&db, ws, principal.user_id).await?;
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Edit) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let body = match read_capped_body(&mut req, MAX_SUBMISSION_BODY).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(parsed) = serde_json::from_slice::<CreateSubmissionBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            if !valid_kind(&parsed.kind) {
                return to_response(respond::json_error(400, "invalid_kind", &[]));
            }
            let form_id = parsed.form_id.trim();
            let source_route = parsed.source_route.trim();
            if form_id.is_empty()
                || form_id.len() > 64
                || source_route.is_empty()
                || source_route.len() > 200
                || !source_route.starts_with('/')
            {
                return to_response(respond::json_error(400, "invalid_submission", &[]));
            }
            let email = parsed
                .submitter_email
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(e) = email
                && (e.len() < 3 || e.len() > 254)
            {
                return to_response(respond::json_error(400, "invalid_email", &[]));
            }
            let name = parsed
                .submitter_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(n) = name
                && n.len() > 160
            {
                return to_response(respond::json_error(400, "invalid_name", &[]));
            }
            let summary = parsed.summary.trim();
            if summary.len() > 500 {
                return to_response(respond::json_error(400, "invalid_summary", &[]));
            }
            let Ok(payload_json) = serde_json::to_string(&parsed.payload) else {
                return to_response(respond::json_error(400, "invalid_payload", &[]));
            };
            if payload_json.len() < 2 || payload_json.len() > MAX_SUBMISSION_BODY {
                return to_response(respond::json_error(400, "invalid_payload", &[]));
            }

            let retention_days = get_retention_days(&db, ws, site).await?;
            let now_secs = publish::drive::real_now();
            let now_iso = utc_text(now_secs);
            let expires_at = compute_expires_at(now_secs, retention_days);
            let rand = crate::auth_http::random_bytes::<10>()?;
            let id = format!("sub-{}", sws_assets::hash::to_hex(&rand));

            let stmt = Statement {
                sql: sql::SUBMISSION_INSERT,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(id.clone()),
                    Param::Text(parsed.kind),
                    Param::Text(form_id.to_string()),
                    Param::Text(source_route.to_string()),
                    email.map_or(Param::Null, |e| Param::Text(e.to_string())),
                    name.map_or(Param::Null, |n| Param::Text(n.to_string())),
                    Param::Text(summary.to_string()),
                    Param::Text(payload_json),
                    Param::Text(now_iso.clone()),
                    Param::Text(expires_at.clone()),
                    Param::Text(now_iso),
                ],
            };
            d1::run(&db, &stmt).await?;
            to_response(ok(
                201,
                json!({
                    "ok": true,
                    "id": id,
                    "status": "new",
                    "expires_at": expires_at,
                }),
            ))
        }
        InboxRoute::Item { submission_id, .. } if method == "GET" => {
            let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
                return to_response(respond::json_error(401, "unauthenticated", &[]));
            };
            let db = d1::database(env)?;
            let role = crate::auth_http::role_in(&db, ws, principal.user_id).await?;
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Read) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let stmt = Statement {
                sql: sql::SUBMISSION_GET,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(submission_id.clone()),
                ],
            };
            let Some(row) = d1::first(&db, &stmt).await? else {
                return to_response(respond::json_error(404, "submission_not_found", &[]));
            };
            to_response(ok(200, json!({ "ok": true, "submission": row })))
        }
        InboxRoute::Item { submission_id, .. } if method == "PATCH" => {
            let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
                return to_response(respond::json_error(401, "unauthenticated", &[]));
            };
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            let db = d1::database(env)?;
            let role = crate::auth_http::role_in(&db, ws, principal.user_id).await?;
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Edit) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let body = match read_capped_body(&mut req, MAX_SUBMISSION_BODY).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(parsed) = serde_json::from_slice::<PatchStatusBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            if !valid_status(&parsed.status) {
                return to_response(respond::json_error(400, "invalid_status", &[]));
            }
            let now_iso = utc_text(publish::drive::real_now());
            let stmt = Statement {
                sql: sql::SUBMISSION_UPDATE_STATUS,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(submission_id.clone()),
                    Param::Text(parsed.status.clone()),
                    Param::Text(now_iso),
                ],
            };
            if d1::run(&db, &stmt).await? == 0 {
                return to_response(respond::json_error(404, "submission_not_found", &[]));
            }
            to_response(ok(
                200,
                json!({ "ok": true, "id": submission_id, "status": parsed.status }),
            ))
        }
        InboxRoute::Item { submission_id, .. } => {
            let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
                return to_response(respond::json_error(401, "unauthenticated", &[]));
            };
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            let db = d1::database(env)?;
            let role = crate::auth_http::role_in(&db, ws, principal.user_id).await?;
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Edit) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let stmt = Statement {
                sql: sql::SUBMISSION_DELETE,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(submission_id.clone()),
                ],
            };
            if d1::run(&db, &stmt).await? == 0 {
                return to_response(respond::json_error(404, "submission_not_found", &[]));
            }
            to_response(ok(200, json!({ "ok": true, "deleted": submission_id })))
        }
        InboxRoute::Export { .. } => {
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
            let stmt = Statement {
                sql: sql::SUBMISSION_EXPORT,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Int(MAX_EXPORT_ROWS as i64),
                ],
            };
            let raw_rows = d1::all(&db, &stmt).await?;
            let rows: Vec<SubmissionRow> = raw_rows
                .into_iter()
                .filter_map(|v| serde_json::from_value(v).ok())
                .collect();
            let csv = format_submissions_csv(&rows);
            let resp = Response::from_bytes(csv.into_bytes())?.with_status(200);
            let h = resp.headers();
            h.set("Content-Type", "text/csv; charset=utf-8")?;
            h.set("Content-Disposition", "attachment; filename=\"inbox.csv\"")?;
            h.set("Cache-Control", "no-store")?;
            with_profile_headers(resp, HeaderProfile::Studio, None)
        }
        InboxRoute::Settings { .. } if method == "GET" => {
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
            let retention_days = get_retention_days(&db, ws, site).await?;
            to_response(ok(200, json!({ "ok": true, "retention_days": retention_days })))
        }
        InboxRoute::Settings { .. } => {
            let (principal, _role) = match require_publish(&req, env, &method, ws, site).await? {
                Ok(ok) => ok,
                Err(d) => return to_response(respond::json_error(d.status(), d.code(), &[])),
            };
            let body = match read_capped_body(&mut req, MAX_SUBMISSION_BODY).await? {
                Ok(b) => b,
                Err(resp) => return to_response(resp),
            };
            let Ok(parsed) = serde_json::from_slice::<UpdateSettingsBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            if !(1..=3650).contains(&parsed.retention_days) {
                return to_response(respond::json_error(400, "invalid_retention_days", &[]));
            }
            let db = d1::database(env)?;
            let now_iso = utc_text(publish::drive::real_now());
            let stmt = Statement {
                sql: sql::INBOX_SETTINGS_UPSERT,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Int(i64::from(parsed.retention_days)),
                    Param::Int(principal.user_id),
                    Param::Text(now_iso),
                ],
            };
            d1::run(&db, &stmt).await?;
            to_response(ok(
                200,
                json!({ "ok": true, "retention_days": parsed.retention_days }),
            ))
        }
        InboxRoute::Ui { .. } => {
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
            let status_filter = url
                .query_pairs()
                .find(|(k, _)| k == "status")
                .map(|(_, v)| v.into_owned())
                .filter(|v| valid_status(v));
            let q = url
                .query_pairs()
                .find(|(k, _)| k == "q")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default();
            let page = url
                .query_pairs()
                .find(|(k, _)| k == "page")
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(1)
                .max(1);
            let offset = (page - 1).saturating_mul(DEFAULT_PAGE_LIMIT);
            let raw_rows = query_submissions(
                &db,
                ws,
                site,
                status_filter.as_deref(),
                &q,
                DEFAULT_PAGE_LIMIT + 1,
                offset,
            )
            .await?;
            let mut rows: Vec<SubmissionRow> = raw_rows
                .into_iter()
                .filter_map(|v| serde_json::from_value(v).ok())
                .collect();
            let has_next = rows.len() > DEFAULT_PAGE_LIMIT;
            rows.truncate(DEFAULT_PAGE_LIMIT);
            let retention_days = get_retention_days(&db, ws, site).await?;
            let html = render_inbox_page(&InboxPageParams {
                workspace_id: ws,
                site_id: site,
                status_filter: status_filter.as_deref(),
                query: &q,
                page,
                has_next,
                retention_days,
                rows: &rows,
            });
            let resp = Response::from_html(html)?.with_status(200);
            let h = resp.headers();
            h.set("Content-Type", "text/html; charset=utf-8")?;
            h.set("Cache-Control", "no-store")?;
            with_profile_headers(resp, HeaderProfile::Studio, None)
        }
        InboxRoute::Purge { .. } => {
            if let Err(d) = require_publish(&req, env, &method, ws, site).await? {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let db = d1::database(env)?;
            let now_iso = utc_text(publish::drive::real_now());
            let stmt = Statement {
                sql: sql::SUBMISSION_PURGE_EXPIRED_SITE,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(now_iso),
                ],
            };
            let deleted = d1::run(&db, &stmt).await?;
            to_response(ok(200, json!({ "ok": true, "purged": deleted })))
        }
    }
}

async fn query_submissions(
    db: &worker::D1Database,
    ws: &str,
    site: &str,
    status_filter: Option<&str>,
    q: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<serde_json::Value>> {
    let q_trimmed = q.trim();
    let stmt = match (status_filter, q_trimmed.is_empty()) {
        (Some(st), false) => Statement {
            sql: sql::SUBMISSION_SEARCH_BY_STATUS,
            params: vec![
                Param::Text(ws.to_string()),
                Param::Text(site.to_string()),
                Param::Text(st.to_string()),
                Param::Text(format!("%{}%", escape_like(q_trimmed))),
                Param::Int(limit as i64),
                Param::Int(offset as i64),
            ],
        },
        (None, false) => Statement {
            sql: sql::SUBMISSION_SEARCH,
            params: vec![
                Param::Text(ws.to_string()),
                Param::Text(site.to_string()),
                Param::Text(format!("%{}%", escape_like(q_trimmed))),
                Param::Int(limit as i64),
                Param::Int(offset as i64),
            ],
        },
        (Some(st), true) => Statement {
            sql: sql::SUBMISSION_LIST_BY_STATUS,
            params: vec![
                Param::Text(ws.to_string()),
                Param::Text(site.to_string()),
                Param::Text(st.to_string()),
                Param::Int(limit as i64),
                Param::Int(offset as i64),
            ],
        },
        (None, true) => Statement {
            sql: sql::SUBMISSION_LIST_ALL,
            params: vec![
                Param::Text(ws.to_string()),
                Param::Text(site.to_string()),
                Param::Int(limit as i64),
                Param::Int(offset as i64),
            ],
        },
    };
    d1::all(db, &stmt).await
}

/// Cron sweep: delete up to `CRON_PURGE_BATCH` expired submissions globally.
pub async fn sweep_expired(env: &Env, now_secs: u64) -> Result<usize> {
    let db = d1::database(env)?;
    let now_iso = utc_text(now_secs);
    let stmt = Statement {
        sql: sql::SUBMISSION_PURGE_EXPIRED_GLOBAL,
        params: vec![Param::Text(now_iso), Param::Int(CRON_PURGE_BATCH)],
    };
    d1::run(&db, &stmt).await
}
