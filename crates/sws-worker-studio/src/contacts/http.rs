//! HTTP handlers for Studio lightweight contacts (`#118`).

use std::collections::{BTreeMap, HashSet};

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::time::utc_text;
use sws_security::headers::{API_CACHE_CONTROL, HeaderProfile};
use worker::{Env, Request, Response, Result};

use super::logic::{
    self, ContactExportRow, MAX_DISPLAY_NAME_CHARS, MAX_NOTES_CHARS, MAX_PHONE_CHARS,
};
use super::{
    ContactsRoute, MAX_EXPORT_ROWS, MAX_IMPORT_BYTES, MAX_IMPORT_ROWS, MAX_TAGS_PER_CONTACT, sql,
};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_BODY_BYTES, MAX_URL_BYTES};
use crate::publish::authz::require_publish;
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::session::sha256::sha256_hex;
use crate::{d1, publish};

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

fn str_field(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

fn is_csv_content_type(ct: Option<&str>) -> bool {
    let Some(ct) = ct else { return false };
    let media = ct.split(';').next().unwrap_or("").trim();
    media.eq_ignore_ascii_case("text/csv")
        || media.eq_ignore_ascii_case("text/plain")
        || media.eq_ignore_ascii_case("application/csv")
}

async fn read_body_capped(req: &mut Request, cap: usize) -> Result<std::result::Result<Vec<u8>, Resp>> {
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

#[derive(Deserialize)]
struct CreateContactBody {
    email: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    marketing_status: Option<String>,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct UpdateContactBody {
    display_name: Option<String>,
    phone: Option<String>,
    marketing_status: Option<String>,
    notes: Option<String>,
}

#[derive(Deserialize)]
struct PutTagsBody {
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct MergeBody {
    primary_id: String,
    secondary_id: String,
}

#[derive(Deserialize)]
struct ImportJsonBody {
    csv: String,
}

pub async fn handle(mut req: Request, env: &Env, route: ContactsRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (ContactsRoute::ListCreate { .. }, "GET" | "POST")
            | (ContactsRoute::Item { .. }, "GET" | "PATCH" | "DELETE")
            | (ContactsRoute::Tags { .. }, "PUT")
            | (ContactsRoute::Merge { .. }, "POST")
            | (ContactsRoute::Export { .. }, "GET")
            | (ContactsRoute::Import { .. }, "POST")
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

    let is_import = matches!(route, ContactsRoute::Import { .. });
    if is_import {
        if transfer_encoding.is_some() {
            return to_response(respond::reject(bounds::Reject::LengthRequired));
        }
        let Some(cl_raw) = content_length.as_deref() else {
            return to_response(respond::reject(bounds::Reject::LengthRequired));
        };
        let cl_trimmed = cl_raw.trim();
        if cl_trimmed.is_empty() || !cl_trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return to_response(respond::reject(bounds::Reject::BadRequest));
        }
        let Ok(cl) = cl_trimmed.parse::<usize>() else {
            return to_response(respond::reject(bounds::Reject::PayloadTooLarge));
        };
        if cl > MAX_IMPORT_BYTES {
            return to_response(respond::reject(bounds::Reject::PayloadTooLarge));
        }
        if cl > 0
            && !is_csv_content_type(content_type.as_deref())
            && !bounds::is_supported_content_type(content_type.as_deref())
        {
            return to_response(respond::reject(bounds::Reject::UnsupportedMediaType));
        }
    } else if let Err(rej) = bounds::check_request_with_cap(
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

    match &route {
        ContactsRoute::ListCreate { .. } if method == "GET" => {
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
            let limit = url
                .query_pairs()
                .find(|(k, _)| k == "limit")
                .and_then(|(_, v)| v.parse::<i64>().ok())
                .map_or(200, |n| n.clamp(1, 500));
            let rows = d1::all(
                &db,
                &Statement {
                    sql: sql::CONTACT_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(limit),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "contacts": rows })))
        }
        ContactsRoute::ListCreate { .. } => {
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
            let body = match read_body_capped(&mut req, MAX_BODY_BYTES).await? {
                Ok(b) => b,
                Err(r) => return to_response(r),
            };
            let Ok(parsed) = serde_json::from_slice::<CreateContactBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let Some(email_norm) = logic::normalize_email(&parsed.email) else {
                return to_response(respond::json_error(400, "invalid_email", &[]));
            };
            let source = parsed.source.as_deref().unwrap_or("manual");
            if !matches!(source, "manual" | "submission" | "newsletter" | "import") {
                return to_response(respond::json_error(400, "invalid_source", &[]));
            }
            let status = parsed.marketing_status.as_deref().unwrap_or("unknown");
            if !matches!(status, "unknown" | "subscribed" | "unsubscribed" | "bounced") {
                return to_response(respond::json_error(400, "invalid_marketing_status", &[]));
            }

            let mut norm_tags = Vec::new();
            let mut seen_tags = HashSet::new();
            for raw_tag in &parsed.tags {
                let Some(t) = logic::normalize_tag(raw_tag) else {
                    return to_response(respond::json_error(400, "invalid_tag", &[]));
                };
                if seen_tags.insert(t.clone()) {
                    norm_tags.push(t);
                }
            }
            if norm_tags.len() > MAX_TAGS_PER_CONTACT {
                return to_response(respond::json_error(400, "too_many_tags", &[]));
            }

            if let Some(existing) = d1::first(
                &db,
                &Statement {
                    sql: sql::CONTACT_GET_BY_EMAIL,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(email_norm.clone()),
                    ],
                },
            )
            .await?
            {
                let existing_id = str_field(&existing, "id");
                return to_response(ok(
                    409,
                    json!({
                        "ok": false,
                        "error": "duplicate_contact",
                        "existing_id": existing_id,
                    }),
                ));
            }

            let now_secs = publish::drive::real_now();
            let now_iso = utc_text(now_secs);
            let seed = format!("{ws}\0{site}\0{email_norm}\0{now_secs}");
            let id = format!("cnt-{}", &sha256_hex(seed.as_bytes())[..20]);
            let display_name = truncate_str(parsed.display_name.trim(), MAX_DISPLAY_NAME_CHARS);
            let phone = truncate_str(parsed.phone.trim(), MAX_PHONE_CHARS);
            let notes = truncate_str(parsed.notes.trim(), MAX_NOTES_CHARS);

            let mut stmts = Vec::with_capacity(1 + norm_tags.len());
            stmts.push(Statement {
                sql: sql::CONTACT_INSERT,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(id.clone()),
                    Param::Text(email_norm.clone()),
                    Param::Text(display_name),
                    Param::Text(phone),
                    Param::Text(source.to_string()),
                    Param::Text(status.to_string()),
                    Param::Text(notes),
                    Param::Text(now_iso.clone()),
                    Param::Text(now_iso),
                ],
            });
            for tag in &norm_tags {
                stmts.push(Statement {
                    sql: sql::CONTACT_TAG_UPSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(id.clone()),
                        Param::Text(tag.clone()),
                    ],
                });
            }
            d1::batch(&db, &stmts).await?;
            to_response(ok(
                201,
                json!({ "ok": true, "id": id, "email_normalized": email_norm }),
            ))
        }
        ContactsRoute::Item { contact_id, .. } if method == "GET" => {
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
            let Some(contact) = d1::first(
                &db,
                &Statement {
                    sql: sql::CONTACT_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(contact_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "contact_not_found", &[]));
            };
            let tag_rows = d1::all(
                &db,
                &Statement {
                    sql: sql::CONTACT_TAG_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(contact_id.clone()),
                    ],
                },
            )
            .await?;
            let tags: Vec<String> = tag_rows
                .iter()
                .filter_map(|r| r.get("tag").and_then(|v| v.as_str()).map(String::from))
                .collect();
            to_response(ok(200, json!({ "ok": true, "contact": contact, "tags": tags })))
        }
        ContactsRoute::Item { contact_id, .. } if method == "PATCH" => {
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
            let body = match read_body_capped(&mut req, MAX_BODY_BYTES).await? {
                Ok(b) => b,
                Err(r) => return to_response(r),
            };
            let Ok(parsed) = serde_json::from_slice::<UpdateContactBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let Some(existing) = d1::first(
                &db,
                &Statement {
                    sql: sql::CONTACT_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(contact_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "contact_not_found", &[]));
            };

            let current_status = str_field(&existing, "marketing_status");
            let next_status = if let Some(ref next) = parsed.marketing_status {
                if !matches!(
                    next.as_str(),
                    "unknown" | "subscribed" | "unsubscribed" | "bounced"
                ) {
                    return to_response(respond::json_error(400, "invalid_marketing_status", &[]));
                }
                if !logic::can_update_marketing_status(&current_status, next) {
                    return to_response(respond::json_error(409, "cannot_resubscribe", &[]));
                }
                next.clone()
            } else {
                current_status
            };

            let display_name = parsed
                .display_name
                .as_deref()
                .map(|s| truncate_str(s.trim(), MAX_DISPLAY_NAME_CHARS))
                .unwrap_or_else(|| str_field(&existing, "display_name"));
            let phone = parsed
                .phone
                .as_deref()
                .map(|s| truncate_str(s.trim(), MAX_PHONE_CHARS))
                .unwrap_or_else(|| str_field(&existing, "phone"));
            let notes = parsed
                .notes
                .as_deref()
                .map(|s| truncate_str(s.trim(), MAX_NOTES_CHARS))
                .unwrap_or_else(|| str_field(&existing, "notes"));
            let now_iso = utc_text(publish::drive::real_now());

            d1::run(
                &db,
                &Statement {
                    sql: sql::CONTACT_UPDATE,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(contact_id.clone()),
                        Param::Text(display_name),
                        Param::Text(phone),
                        Param::Text(next_status),
                        Param::Text(notes),
                        Param::Text(now_iso),
                    ],
                },
            )
            .await?;

            to_response(ok(200, json!({ "ok": true, "id": contact_id })))
        }
        ContactsRoute::Item { contact_id, .. } => {
            // DELETE /contacts/{id}: destructive erasure, requires Publish permission.
            let (principal, _role) = match require_publish(&req, env, &method, ws, site).await? {
                Ok(ok) => ok,
                Err(d) => return to_response(respond::json_error(d.status(), d.code(), &[])),
            };
            let db = d1::database(env)?;
            let Some(existing) = d1::first(
                &db,
                &Statement {
                    sql: sql::CONTACT_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(contact_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "contact_not_found", &[]));
            };
            let email_norm = str_field(&existing, "email_normalized");
            let now_iso = utc_text(publish::drive::real_now());
            let stmts = [
                Statement {
                    sql: sql::CONTACT_TAG_DELETE_FOR_CONTACT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(contact_id.clone()),
                    ],
                },
                Statement {
                    sql: sql::CONTACT_DELETE,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(contact_id.clone()),
                    ],
                },
                Statement {
                    sql: sql::SUBMISSIONS_DELETE_BY_EMAIL,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(email_norm),
                    ],
                },
                Statement {
                    sql: sql::CONTACT_AUDIT_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text("erase".to_string()),
                        Param::Text(contact_id.clone()),
                        Param::Null,
                        Param::Int(principal.user_id),
                        Param::Text("{\"erased\":true}".to_string()),
                        Param::Text(now_iso),
                    ],
                },
            ];
            d1::batch(&db, &stmts).await?;
            to_response(ok(200, json!({ "ok": true, "erased": contact_id })))
        }
        ContactsRoute::Tags { contact_id, .. } => {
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
            let body = match read_body_capped(&mut req, MAX_BODY_BYTES).await? {
                Ok(b) => b,
                Err(r) => return to_response(r),
            };
            let Ok(parsed) = serde_json::from_slice::<PutTagsBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let mut norm_tags = Vec::new();
            let mut seen = HashSet::new();
            for raw in &parsed.tags {
                let Some(t) = logic::normalize_tag(raw) else {
                    return to_response(respond::json_error(400, "invalid_tag", &[]));
                };
                if seen.insert(t.clone()) {
                    norm_tags.push(t);
                }
            }
            if norm_tags.len() > MAX_TAGS_PER_CONTACT {
                return to_response(respond::json_error(400, "too_many_tags", &[]));
            }
            if d1::first(
                &db,
                &Statement {
                    sql: sql::CONTACT_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(contact_id.clone()),
                    ],
                },
            )
            .await?
            .is_none()
            {
                return to_response(respond::json_error(404, "contact_not_found", &[]));
            }

            let mut stmts = Vec::with_capacity(1 + norm_tags.len());
            stmts.push(Statement {
                sql: sql::CONTACT_TAG_DELETE_FOR_CONTACT,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(contact_id.clone()),
                ],
            });
            for tag in &norm_tags {
                stmts.push(Statement {
                    sql: sql::CONTACT_TAG_UPSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(contact_id.clone()),
                        Param::Text(tag.clone()),
                    ],
                });
            }
            d1::batch(&db, &stmts).await?;
            to_response(ok(200, json!({ "ok": true, "id": contact_id, "tags": norm_tags })))
        }
        ContactsRoute::Merge { .. } => {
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
            let body = match read_body_capped(&mut req, MAX_BODY_BYTES).await? {
                Ok(b) => b,
                Err(r) => return to_response(r),
            };
            let Ok(parsed) = serde_json::from_slice::<MergeBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            if parsed.primary_id == parsed.secondary_id {
                return to_response(respond::json_error(400, "same_contact", &[]));
            }

            let Some(primary) = d1::first(
                &db,
                &Statement {
                    sql: sql::CONTACT_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(parsed.primary_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "contact_not_found", &[]));
            };
            let Some(secondary) = d1::first(
                &db,
                &Statement {
                    sql: sql::CONTACT_GET,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(parsed.secondary_id.clone()),
                    ],
                },
            )
            .await?
            else {
                return to_response(respond::json_error(404, "contact_not_found", &[]));
            };

            let p_name = str_field(&primary, "display_name");
            let s_name = str_field(&secondary, "display_name");
            let display_name = if p_name.trim().is_empty() { s_name } else { p_name };

            let p_phone = str_field(&primary, "phone");
            let s_phone = str_field(&secondary, "phone");
            let phone = if p_phone.trim().is_empty() { s_phone } else { p_phone };

            let merged_status = logic::merge_marketing_status(
                &str_field(&primary, "marketing_status"),
                &str_field(&secondary, "marketing_status"),
            );
            let merged_notes = logic::merge_notes(
                &str_field(&primary, "notes"),
                &str_field(&secondary, "notes"),
            );
            let now_iso = utc_text(publish::drive::real_now());

            let stmts = [
                Statement {
                    sql: sql::CONTACT_TAG_TRANSFER,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(parsed.secondary_id.clone()),
                        Param::Text(parsed.primary_id.clone()),
                    ],
                },
                Statement {
                    sql: sql::CONTACT_TAG_DELETE_FOR_CONTACT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(parsed.secondary_id.clone()),
                    ],
                },
                Statement {
                    sql: sql::CONTACT_UPDATE,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(parsed.primary_id.clone()),
                        Param::Text(display_name),
                        Param::Text(phone),
                        Param::Text(merged_status.to_string()),
                        Param::Text(merged_notes),
                        Param::Text(now_iso.clone()),
                    ],
                },
                Statement {
                    sql: sql::CONTACT_DELETE,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(parsed.secondary_id.clone()),
                    ],
                },
                Statement {
                    sql: sql::CONTACT_AUDIT_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text("merge".to_string()),
                        Param::Text(parsed.primary_id.clone()),
                        Param::Text(parsed.secondary_id.clone()),
                        Param::Int(principal.user_id),
                        Param::Text("{}".to_string()),
                        Param::Text(now_iso),
                    ],
                },
            ];
            d1::batch(&db, &stmts).await?;
            to_response(ok(
                200,
                json!({
                    "ok": true,
                    "primary_id": parsed.primary_id,
                    "merged_id": parsed.secondary_id,
                    "marketing_status": merged_status,
                }),
            ))
        }
        ContactsRoute::Export { .. } => {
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
            let contacts = d1::all(
                &db,
                &Statement {
                    sql: sql::CONTACT_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(MAX_EXPORT_ROWS as i64),
                    ],
                },
            )
            .await?;
            let tag_rows = d1::all(
                &db,
                &Statement {
                    sql: sql::CONTACT_TAG_LIST_SITE,
                    params: vec![Param::Text(ws.to_string()), Param::Text(site.to_string())],
                },
            )
            .await?;
            let mut tags_by_contact: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for row in tag_rows {
                let cid = str_field(&row, "contact_id");
                let tag = str_field(&row, "tag");
                if !cid.is_empty() && !tag.is_empty() {
                    tags_by_contact.entry(cid).or_default().push(tag);
                }
            }
            let export_rows: Vec<ContactExportRow> = contacts
                .iter()
                .map(|c| {
                    let cid = str_field(c, "id");
                    ContactExportRow {
                        email_normalized: str_field(c, "email_normalized"),
                        display_name: str_field(c, "display_name"),
                        phone: str_field(c, "phone"),
                        source: str_field(c, "source"),
                        marketing_status: str_field(c, "marketing_status"),
                        tags: tags_by_contact.remove(&cid).unwrap_or_default(),
                        notes: str_field(c, "notes"),
                        created_at: str_field(c, "created_at"),
                        updated_at: str_field(c, "updated_at"),
                    }
                })
                .collect();

            let csv_text = logic::format_contacts_csv(&export_rows);
            let resp = Response::from_bytes(csv_text.into_bytes())?.with_status(200);
            let headers = resp.headers();
            headers.set("Content-Type", "text/csv; charset=utf-8")?;
            headers.set(
                "Content-Disposition",
                "attachment; filename=\"contacts.csv\"",
            )?;
            headers.set("Cache-Control", API_CACHE_CONTROL)?;
            for (k, v) in HeaderProfile::Studio.headers() {
                headers.set(k, v)?;
            }
            Ok(resp)
        }
        ContactsRoute::Import { .. } => {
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
            let body = match read_body_capped(&mut req, MAX_IMPORT_BYTES).await? {
                Ok(b) => b,
                Err(r) => return to_response(r),
            };
            let csv_owned: String;
            let csv_str = if bounds::is_supported_content_type(content_type.as_deref()) {
                let Ok(parsed) = serde_json::from_slice::<ImportJsonBody>(&body) else {
                    return to_response(respond::json_error(400, "invalid_json", &[]));
                };
                csv_owned = parsed.csv;
                csv_owned.as_str()
            } else {
                let Ok(text) = std::str::from_utf8(&body) else {
                    return to_response(respond::json_error(400, "invalid_utf8", &[]));
                };
                text
            };

            let parsed_rows = match logic::parse_contacts_csv(csv_str, MAX_IMPORT_ROWS) {
                Ok(rows) => rows,
                Err(logic::CsvImportError::Empty) => {
                    return to_response(respond::json_error(400, "empty_csv", &[]));
                }
                Err(logic::CsvImportError::MissingEmailColumn) => {
                    return to_response(respond::json_error(400, "missing_email_column", &[]));
                }
                Err(logic::CsvImportError::TooManyRows { .. }) => {
                    return to_response(respond::json_error(400, "too_many_rows", &[]));
                }
                Err(logic::CsvImportError::MalformedCsv(_)) => {
                    return to_response(respond::json_error(400, "malformed_csv", &[]));
                }
            };

            let now_secs = publish::drive::real_now();
            let now_iso = utc_text(now_secs);
            let mut imported: usize = 0;
            let mut skipped: usize = 0;

            for (idx, row) in parsed_rows.iter().enumerate() {
                let exists = d1::first(
                    &db,
                    &Statement {
                        sql: sql::CONTACT_GET_BY_EMAIL,
                        params: vec![
                            Param::Text(ws.to_string()),
                            Param::Text(site.to_string()),
                            Param::Text(row.email_normalized.clone()),
                        ],
                    },
                )
                .await?
                .is_some();
                if exists {
                    skipped += 1;
                    continue;
                }
                let seed = format!(
                    "{ws}\0{site}\0{}\0{now_secs}\0{idx}",
                    row.email_normalized
                );
                let id = format!("cnt-{}", &sha256_hex(seed.as_bytes())[..20]);
                let mut stmts = Vec::with_capacity(1 + row.tags.len());
                stmts.push(Statement {
                    sql: sql::CONTACT_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(id.clone()),
                        Param::Text(row.email_normalized.clone()),
                        Param::Text(row.display_name.clone()),
                        Param::Text(row.phone.clone()),
                        Param::Text("import".to_string()),
                        Param::Text(row.marketing_status.clone()),
                        Param::Text(row.notes.clone()),
                        Param::Text(now_iso.clone()),
                        Param::Text(now_iso.clone()),
                    ],
                });
                for tag in &row.tags {
                    stmts.push(Statement {
                        sql: sql::CONTACT_TAG_UPSERT,
                        params: vec![
                            Param::Text(ws.to_string()),
                            Param::Text(site.to_string()),
                            Param::Text(id.clone()),
                            Param::Text(tag.clone()),
                        ],
                    });
                }
                d1::batch(&db, &stmts).await?;
                imported += 1;
            }

            let details_json = json!({ "imported": imported, "skipped": skipped }).to_string();
            d1::run(
                &db,
                &Statement {
                    sql: sql::CONTACT_AUDIT_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text("import".to_string()),
                        Param::Text("batch".to_string()),
                        Param::Null,
                        Param::Int(principal.user_id),
                        Param::Text(details_json),
                        Param::Text(now_iso),
                    ],
                },
            )
            .await?;

            to_response(ok(
                200,
                json!({ "ok": true, "imported": imported, "skipped": skipped }),
            ))
        }
    }
}
