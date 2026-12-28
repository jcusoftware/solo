//! HTTP handlers for Studio product review moderation (`#144`).

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use sws_assets::time::utc_text;
use worker::{Env, Request, Response, Result};

use super::{ReviewsRoute, sql};
use crate::auth::policy::{self, Permission};
use crate::bounds::{self, BodyLimiter, MAX_URL_BYTES};
use crate::publish::ok;
use crate::repo::{self, Param, Statement};
use crate::respond::{self, Resp};
use crate::{d1, publish};

fn to_response(r: Resp) -> Result<Response> {
    crate::session::http::to_response(r)
}

#[derive(Deserialize)]
struct ModerateBody {
    decision: String,
}

async fn read_json<T: for<'de> Deserialize<'de>>(req: &mut Request, cap: usize) -> Result<Option<T>> {
    let mut lim = BodyLimiter::new(cap);
    let mut buf = Vec::new();
    let Ok(mut stream) = req.stream() else {
        return Ok(None);
    };
    while let Some(chunk) = stream.next().await {
        let Ok(bytes) = chunk else {
            return Ok(None);
        };
        if lim.push(bytes.len()).is_err() {
            return Ok(None);
        }
        buf.extend_from_slice(&bytes);
    }
    Ok(serde_json::from_slice(&buf).ok())
}

pub async fn handle(mut req: Request, env: &Env, route: ReviewsRoute) -> Result<Response> {
    let method = req.method().to_string();
    let allowed = matches!(
        (&route, method.as_str()),
        (ReviewsRoute::Queue { .. }, "GET") | (ReviewsRoute::Moderate { .. }, "POST")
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
    if let Err(rej) = bounds::check_request_with_cap(
        &method,
        url_len,
        headers.get("Content-Length")?.as_deref(),
        headers.get("Transfer-Encoding")?.as_deref(),
        headers.get("Content-Type")?.as_deref(),
        4 * 1024,
    ) {
        return to_response(respond::reject(rej));
    }

    let (ws, site) = route.ids();
    let Some(principal) = crate::auth_http::authenticate(&req, env).await? else {
        return to_response(respond::json_error(401, "unauthenticated", &[]));
    };
    let db = d1::database(env)?;
    let role = crate::auth_http::role_in(&db, ws, principal.user_id).await?;

    match &route {
        ReviewsRoute::Queue { .. } => {
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Read) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            if d1::first(&db, &repo::site_get(ws, site)).await?.is_none() {
                return to_response(respond::json_error(404, "site_not_found", &[]));
            }
            let status = url
                .query_pairs()
                .find(|(k, _)| k == "status")
                .map(|(_, v)| v.into_owned());
            let rows = match status {
                Some(st) if matches!(st.as_str(), "pending" | "approved" | "rejected" | "spam") => {
                    d1::all(
                        &db,
                        &Statement {
                            sql: sql::REVIEW_LIST_BY_STATUS,
                            params: vec![
                                Param::Text(ws.to_string()),
                                Param::Text(site.to_string()),
                                Param::Text(st),
                                Param::Int(100),
                            ],
                        },
                    )
                    .await?
                }
                Some(_) => return to_response(respond::json_error(400, "invalid_status", &[])),
                None => {
                    d1::all(
                        &db,
                        &Statement {
                            sql: sql::REVIEW_LIST_ALL,
                            params: vec![
                                Param::Text(ws.to_string()),
                                Param::Text(site.to_string()),
                                Param::Int(100),
                            ],
                        },
                    )
                    .await?
                }
            };
            to_response(ok(200, json!({ "ok": true, "reviews": rows })))
        }
        ReviewsRoute::Moderate { review_id, .. } => {
            if !crate::auth_http::csrf_ok(&req, env, &principal, &method) {
                return to_response(respond::json_error(403, "forbidden_origin", &[]));
            }
            if let Err(d) = policy::authorize(&principal.credential, role, ws, Permission::Publish) {
                return to_response(respond::json_error(d.status(), d.code(), &[]));
            }
            let Some(body) = read_json::<ModerateBody>(&mut req, 4 * 1024).await? else {
                return to_response(respond::json_error(400, "invalid_body", &[]));
            };
            if !matches!(body.decision.as_str(), "approved" | "rejected" | "spam") {
                return to_response(respond::json_error(400, "invalid_decision", &[]));
            }
            let now = utc_text(publish::drive::real_now());
            let actor = principal.user_id.to_string();
            d1::run(
                &db,
                &Statement {
                    sql: sql::REVIEW_MODERATE,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(review_id.clone()),
                        Param::Text(body.decision.clone()),
                        Param::Text(actor.clone()),
                        Param::Text(now.clone()),
                    ],
                },
            )
            .await?;
            let _ = d1::first(
                &db,
                &Statement {
                    sql: sql::REVIEW_AUDIT_INSERT,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(review_id.clone()),
                        Param::Text(body.decision.clone()),
                        Param::Text(actor),
                        Param::Text(now),
                    ],
                },
            )
            .await?;
            to_response(ok(200, json!({ "ok": true, "review_id": review_id, "status": body.decision })))
        }
    }
}
