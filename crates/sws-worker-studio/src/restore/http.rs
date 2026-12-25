//! HTTP handlers for `/api/sites/{ws}/{site}/revisions`, `/restore`, and `/restore/audit` (`#114`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::time::utc_text;
use worker::{Env, Request, Response, Result};

use super::{RestoreRoute, sql};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::publish::authz::require_publish;
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::session::is_valid_id;
use crate::session::sha256::sha256_hex;
use crate::{d1, publish, session};

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct RestoreBody {
    source_revision_id: String,
    #[serde(default)]
    reason: Option<String>,
}

pub async fn handle(mut req: Request, env: &Env, route: RestoreRoute) -> Result<Response> {
    let method = req.method().to_string();
    if method != route.allow() {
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
    let max_body = 64 * 1024;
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

    if method == "GET" {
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
        return match route {
            RestoreRoute::Revisions { .. } => {
                let stmt = Statement {
                    sql: sql::REVISIONS_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(50),
                    ],
                };
                let rows = d1::all(&db, &stmt).await?;
                to_response(ok(200, json!({ "ok": true, "revisions": rows })))
            }
            RestoreRoute::Audit { .. } => {
                let stmt = Statement {
                    sql: sql::RESTORE_AUDIT_LIST,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Int(50),
                    ],
                };
                let rows = d1::all(&db, &stmt).await?;
                to_response(ok(200, json!({ "ok": true, "audit": rows })))
            }
            RestoreRoute::Restore { .. } => unreachable!(),
        };
    }

    // POST /api/sites/{ws}/{site}/restore: requires Publish scope + recent re-auth (#60).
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
    let Ok(parsed) = serde_json::from_slice::<RestoreBody>(&body) else {
        return to_response(respond::json_error(400, "invalid_json", &[]));
    };
    if !is_valid_id(&parsed.source_revision_id) {
        return to_response(respond::json_error(400, "invalid_revision_id", &[]));
    }
    let reason = parsed
        .reason
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .chars()
        .take(500)
        .collect::<String>();

    let db = d1::database(env)?;
    let now_secs = publish::drive::real_now();
    let now_iso = utc_text(now_secs);

    let Some(rev_row) = d1::first(&db, &repo::revision_get(ws, site, &parsed.source_revision_id)).await?
    else {
        let audit_stmt = Statement {
            sql: sql::RESTORE_AUDIT_INSERT,
            params: vec![
                Param::Text(ws.to_string()),
                Param::Text(site.to_string()),
                Param::Text(parsed.source_revision_id.clone()),
                Param::Null,
                Param::Int(principal.user_id),
                Param::Text("refused".to_string()),
                Param::Text("revision_not_found".to_string()),
                Param::Text(reason),
                Param::Text(now_iso),
            ],
        };
        let _ = d1::first(&db, &audit_stmt).await;
        return to_response(respond::json_error(404, "revision_not_found", &[]));
    };
    let expected_sha = rev_row
        .get("ir_sha256")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    // Load snapshot from site_revision_blobs first, then fall back to DO retention.
    let blob_stmt = Statement {
        sql: sql::BLOB_GET,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(site.to_string()),
            Param::Text(parsed.source_revision_id.clone()),
        ],
    };
    let ir_json = if let Some(blob) = d1::first(&db, &blob_stmt).await? {
        blob.get("ir_json")
            .and_then(Value::as_str)
            .map(str::to_string)
    } else {
        session::entry::fetch_revision(env, ws, site, &parsed.source_revision_id)
            .await?
            .and_then(|v| {
                v.get("doc")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| serde_json::to_string(&v).ok())
            })
    };

    let Some(ir_json) = ir_json else {
        let audit_stmt = Statement {
            sql: sql::RESTORE_AUDIT_INSERT,
            params: vec![
                Param::Text(ws.to_string()),
                Param::Text(site.to_string()),
                Param::Text(parsed.source_revision_id.clone()),
                Param::Null,
                Param::Int(principal.user_id),
                Param::Text("refused".to_string()),
                Param::Text("snapshot_unavailable".to_string()),
                Param::Text(reason),
                Param::Text(now_iso),
            ],
        };
        let _ = d1::first(&db, &audit_stmt).await;
        return to_response(respond::json_error(409, "snapshot_unavailable", &[]));
    };

    let actual_sha = sha256_hex(ir_json.as_bytes());
    if !expected_sha.is_empty() && actual_sha != expected_sha {
        let audit_stmt = Statement {
            sql: sql::RESTORE_AUDIT_INSERT,
            params: vec![
                Param::Text(ws.to_string()),
                Param::Text(site.to_string()),
                Param::Text(parsed.source_revision_id.clone()),
                Param::Null,
                Param::Int(principal.user_id),
                Param::Text("failed".to_string()),
                Param::Text("snapshot_digest_mismatch".to_string()),
                Param::Text(reason),
                Param::Text(now_iso),
            ],
        };
        let _ = d1::first(&db, &audit_stmt).await;
        return to_response(respond::json_error(500, "snapshot_digest_mismatch", &[]));
    }

    let id_seed = format!(
        "{ws}\0{site}\0{}\0{now_secs}\0{}",
        parsed.source_revision_id, principal.user_id
    );
    let new_rev_id = format!("rst-{}", &sha256_hex(id_seed.as_bytes())[..20]);
    let byte_size = ir_json.len() as i64;

    let rev_insert = Statement {
        sql: sql::RESTORE_REVISION_INSERT,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(site.to_string()),
            Param::Text(new_rev_id.clone()),
            Param::Text(actual_sha.clone()),
            Param::Int(byte_size),
            Param::Int(principal.user_id),
            Param::Text(now_iso.clone()),
        ],
    };
    let created = d1::first(&db, &rev_insert).await?;
    let new_rev_num = created
        .as_ref()
        .and_then(|r| r.get("revision"))
        .and_then(Value::as_i64)
        .unwrap_or(1);

    let blob_insert = Statement {
        sql: sql::BLOB_INSERT,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(site.to_string()),
            Param::Text(new_rev_id.clone()),
            Param::Text(ir_json),
            Param::Text(actual_sha.clone()),
            Param::Int(byte_size),
            Param::Text(now_iso.clone()),
        ],
    };
    d1::run(&db, &blob_insert).await?;

    let audit_insert = Statement {
        sql: sql::RESTORE_AUDIT_INSERT,
        params: vec![
            Param::Text(ws.to_string()),
            Param::Text(site.to_string()),
            Param::Text(parsed.source_revision_id.clone()),
            Param::Text(new_rev_id.clone()),
            Param::Int(principal.user_id),
            Param::Text("succeeded".to_string()),
            Param::Null,
            Param::Text(reason),
            Param::Text(now_iso),
        ],
    };
    let audit_row = d1::first(&db, &audit_insert).await?;
    let audit_id = audit_row
        .as_ref()
        .and_then(|r| r.get("id"))
        .and_then(Value::as_i64)
        .unwrap_or(0);

    to_response(ok(
        201,
        json!({
            "ok": true,
            "revision_id": new_rev_id,
            "revision": new_rev_num,
            "source_revision_id": parsed.source_revision_id,
            "ir_sha256": actual_sha,
            "byte_size": byte_size,
            "audit_id": audit_id,
        }),
    ))
}
