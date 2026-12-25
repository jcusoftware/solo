//! HTTP handlers for Studio comment moderation (`#113`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use sws_assets::time::utc_text;
use worker::{Env, Request, Response, Result};

use super::{CommentRoute, sql};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::publish::authz::require_publish;
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::session::sha256::sha256_hex;
use crate::{d1, publish};

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct EnqueueCommentBody {
    post_slug: String,
    author_name: String,
    body: String,
}

#[derive(Deserialize)]
struct ModerateBody {
    decision: String,
}

pub async fn handle(mut req: Request, env: &Env, route: CommentRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (CommentRoute::Queue { .. }, "GET" | "POST")
            | (CommentRoute::Moderate { .. }, "POST")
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
    let max_body = 16 * 1024;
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

    match &route {
        CommentRoute::Queue { .. } if method == "GET" => {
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
                .map(|(_, v)| v.into_owned());
            let rows = if let Some(st) = status_filter {
                if !matches!(st.as_str(), "pending" | "approved" | "rejected" | "spam") {
                    return to_response(respond::json_error(400, "invalid_status", &[]));
                }
                let stmt = Statement {
                    sql: sql::COMMENT_LIST_BY_STATUS,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(st),
                        Param::Int(100),
                    ],
                };
                d1::all(&db, &stmt).await?
            } else {
                let stmt = Statement {
                    sql: sql::COMMENT_LIST_ALL,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(100),
                    ],
                };
                d1::all(&db, &stmt).await?
            };
            to_response(ok(200, json!({ "ok": true, "comments": rows })))
        }
        CommentRoute::Queue { .. } => {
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
            let Ok(parsed) = serde_json::from_slice::<EnqueueCommentBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            let slug = parsed.post_slug.trim();
            let author = parsed.author_name.trim();
            let comment_body = parsed.body.trim();
            if slug.is_empty()
                || slug.len() > 120
                || author.is_empty()
                || author.len() > 100
                || comment_body.is_empty()
                || comment_body.len() > 2000
            {
                return to_response(respond::json_error(400, "invalid_comment", &[]));
            }
            let now_secs = publish::drive::real_now();
            let now_iso = utc_text(now_secs);
            let seed = format!("{ws}\0{site}\0{slug}\0{author}\0{now_secs}");
            let id = format!("cmt-{}", &sha256_hex(seed.as_bytes())[..20]);
            let stmt = Statement {
                sql: sql::COMMENT_INSERT,
                params: vec![
                    Param::Text(id.clone()),
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(slug.to_string()),
                    Param::Text(author.to_string()),
                    Param::Text(comment_body.to_string()),
                    Param::Text(now_iso),
                ],
            };
            d1::run(&db, &stmt).await?;
            to_response(ok(201, json!({ "ok": true, "id": id, "status": "pending" })))
        }
        CommentRoute::Moderate { comment_id, .. } => {
            let (principal, _role) = match require_publish(&req, env, &method, ws, site).await? {
                Ok(ok) => ok,
                Err(d) => return to_response(respond::json_error(d.status(), d.code(), &[])),
            };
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
            let Ok(parsed) = serde_json::from_slice::<ModerateBody>(&body) else {
                return to_response(respond::json_error(400, "invalid_json", &[]));
            };
            if !matches!(parsed.decision.as_str(), "approved" | "rejected" | "spam") {
                return to_response(respond::json_error(400, "invalid_decision", &[]));
            }
            let db = d1::database(env)?;
            let now_iso = utc_text(publish::drive::real_now());
            let mod_stmt = Statement {
                sql: sql::COMMENT_MODERATE,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(comment_id.clone()),
                    Param::Text(parsed.decision.clone()),
                    Param::Int(principal.user_id),
                    Param::Text(now_iso.clone()),
                ],
            };
            if d1::run(&db, &mod_stmt).await? == 0 {
                return to_response(respond::json_error(404, "comment_not_found", &[]));
            }
            let audit_stmt = Statement {
                sql: sql::COMMENT_MOD_AUDIT_INSERT,
                params: vec![
                    Param::Text(ws.to_string()),
                    Param::Text(site.to_string()),
                    Param::Text(comment_id.clone()),
                    Param::Text(parsed.decision.clone()),
                    Param::Int(principal.user_id),
                    Param::Text(now_iso),
                ],
            };
            let audit = d1::first(&db, &audit_stmt).await?;
            let audit_id = audit.and_then(|r| r.get("id").and_then(|v| v.as_i64())).unwrap_or(0);
            to_response(ok(
                200,
                json!({
                    "ok": true,
                    "comment_id": comment_id,
                    "status": parsed.decision,
                    "audit_id": audit_id,
                }),
            ))
        }
    }
}
