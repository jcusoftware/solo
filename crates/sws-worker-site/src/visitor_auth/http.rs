//! WASM HTTP handlers and reusable session authenticator for visitor identity (`#128`, `#129`).

use std::time::Duration;

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::hash::to_hex;
use sws_assets::time::utc_text;
use sws_security::headers::API_CACHE_CONTROL;
use sws_security::response::error_body;
use sws_security::worker_utils::{json_response, read_fields, secret, var, verify_turnstile, with_timeout};
use worker::js_sys::global;
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::web_sys::WorkerGlobalScope;
use worker::{
    AbortSignal, ByteStream, Date, Env, Fetch, Headers, Method, Request, RequestInit,
    RequestRedirect, Response, Result, console_error, console_warn,
};

use super::cookie::{
    OAUTH_MAX_AGE_SECS, SESSION_MAX_AGE_SECS, VISITOR_OAUTH_COOKIE, VISITOR_SESSION_COOKIE, clear,
    get as get_cookie, hash_token, set as set_cookie,
};
use super::magic_link::{
    MAGIC_LINK_TTL_SECS, build_resend_payload, build_verify_url, is_valid_token_format,
    parse_magic_link_fields, uniform_accepted_body,
};
use super::oauth::{
    OAuthProvider, OAuthProviderConfig, build_authorize_url, build_token_body, callback_url,
    encode_oauth_cookie, parse_access_token, parse_github_primary_verified_email, parse_profile,
    verify_oauth_cookie,
};
use super::policy::{VisitorAuthConfig, sanitize_return_to, verify_csrf_origin};
use super::sql;

const OUTBOUND_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OAUTH_BODY: usize = 64 * 1024;
const RESEND_URL: &str = "https://api.resend.com/emails";

#[derive(Debug, Clone, Deserialize)]
pub struct VisitorSession {
    pub session_id: String,
    pub visitor_id: String,
    pub email: String,
    pub display_name: String,
    pub expires_at: String,
}

#[derive(Deserialize)]
struct IdentityRow {
    id: String,
}

#[derive(Deserialize)]
struct ConsumedMagicLinkRow {
    email: String,
    return_to: String,
}

fn load_config(env: &Env) -> VisitorAuthConfig {
    VisitorAuthConfig::from_lookup(|k| secret(env, k).or_else(|| var(env, k)))
}

fn now_secs() -> u64 {
    Date::now().as_millis() / 1000
}

fn random_hex(num_bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; num_bytes];
    let scope = global()
        .dyn_into::<WorkerGlobalScope>()
        .map_err(|_| worker::Error::RustError("missing WorkerGlobalScope".into()))?;
    let crypto = scope
        .crypto()
        .map_err(|_| worker::Error::RustError("missing Web Crypto".into()))?;
    crypto
        .get_random_values_with_u8_array(&mut buf)
        .map_err(|_| worker::Error::RustError("get_random_values failed".into()))?;
    Ok(to_hex(&buf))
}

async fn read_bounded(stream: ByteStream, cap: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut s = stream;
    while let Some(chunk) = s.next().await {
        let bytes = chunk.ok()?;
        if out.len() + bytes.len() > cap {
            return None;
        }
        out.extend_from_slice(&bytes);
    }
    Some(out)
}

async fn oauth_post_form(url: &str, body: String) -> Option<Value> {
    let headers = Headers::new();
    headers.set("Accept", "application/json").ok()?;
    headers
        .set("Content-Type", "application/x-www-form-urlencoded")
        .ok()?;
    headers.set("User-Agent", "sws-worker-site").ok()?;
    let signal = AbortSignal::from(worker::web_sys::AbortSignal::timeout_with_u32(
        OUTBOUND_TIMEOUT.as_millis() as u32,
    ));
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_redirect(RequestRedirect::Manual)
        .with_body(Some(JsValue::from_str(&body)));
    let req = Request::new_with_init(url, &init).ok()?;
    let mut resp = with_timeout(OUTBOUND_TIMEOUT, Fetch::Request(req).send_with_signal(&signal))
        .await
        .ok()?
        .ok()?;
    if resp.status_code() != 200 {
        return None;
    }
    let bytes = read_bounded(resp.stream().ok()?, MAX_OAUTH_BODY).await?;
    serde_json::from_slice(&bytes).ok()
}

async fn oauth_get_json(url: &str, access_token: &str) -> Option<Value> {
    let headers = Headers::new();
    headers.set("Accept", "application/json").ok()?;
    headers
        .set("Authorization", &format!("Bearer {access_token}"))
        .ok()?;
    headers.set("User-Agent", "sws-worker-site").ok()?;
    let signal = AbortSignal::from(worker::web_sys::AbortSignal::timeout_with_u32(
        OUTBOUND_TIMEOUT.as_millis() as u32,
    ));
    let mut init = RequestInit::new();
    init.with_method(Method::Get)
        .with_headers(headers)
        .with_redirect(RequestRedirect::Manual);
    let req = Request::new_with_init(url, &init).ok()?;
    let mut resp = with_timeout(OUTBOUND_TIMEOUT, Fetch::Request(req).send_with_signal(&signal))
        .await
        .ok()?
        .ok()?;
    if resp.status_code() != 200 {
        return None;
    }
    let bytes = read_bounded(resp.stream().ok()?, MAX_OAUTH_BODY).await?;
    serde_json::from_slice(&bytes).ok()
}

fn redirect_response(location: &str, cookies: &[String]) -> Result<Response> {
    let resp = Response::empty()?.with_status(303);
    resp.headers().set("Location", location)?;
    resp.headers().set("Cache-Control", API_CACHE_CONTROL)?;
    for c in cookies {
        resp.headers().append("Set-Cookie", c)?;
    }
    Ok(resp)
}

async fn create_session_cookie(
    env: &Env,
    tenant_slug: &str,
    visitor_id: &str,
) -> Result<String> {
    let raw_token = random_hex(32)?;
    let token_hash = hash_token(&raw_token);
    let session_id = format!("vs_{}", random_hex(16)?);
    let now = now_secs();
    let created_at = utc_text(now);
    let expires_at = utc_text(now + SESSION_MAX_AGE_SECS as u64);
    env.d1("DB")?
        .prepare(sql::CREATE_SESSION)
        .bind(&[
            JsValue::from_str(tenant_slug),
            JsValue::from_str(&session_id),
            JsValue::from_str(visitor_id),
            JsValue::from_str(&token_hash),
            JsValue::from_str(&created_at),
            JsValue::from_str(&expires_at),
        ])?
        .run()
        .await?;
    Ok(set_cookie(
        VISITOR_SESSION_COOKIE,
        &raw_token,
        SESSION_MAX_AGE_SECS,
    ))
}

async fn upsert_visitor(
    env: &Env,
    tenant_slug: &str,
    email: &str,
    display_name: &str,
) -> Result<IdentityRow> {
    let new_id = format!("vi_{}", random_hex(16)?);
    let now_txt = utc_text(now_secs());
    let row = env
        .d1("DB")?
        .prepare(sql::UPSERT_IDENTITY)
        .bind(&[
            JsValue::from_str(tenant_slug),
            JsValue::from_str(&new_id),
            JsValue::from_str(email),
            JsValue::from_str(display_name),
            JsValue::from_str(&now_txt),
        ])?
        .first::<IdentityRow>(None)
        .await?
        .ok_or_else(|| worker::Error::RustError("upsert_identity returned no row".into()))?;
    Ok(row)
}

/// Reusable visitor session lookup for cart, orders, reviews, and account routes.
pub async fn authenticate_visitor(req: &Request, env: &Env) -> Result<Option<VisitorSession>> {
    let cfg = load_config(env);
    let cookie_hdr = req.headers().get("Cookie")?;
    let Some(raw_token) = get_cookie(cookie_hdr.as_deref(), VISITOR_SESSION_COOKIE) else {
        return Ok(None);
    };
    let token_hash = hash_token(raw_token);
    let now_txt = utc_text(now_secs());
    let session = env
        .d1("DB")?
        .prepare(sql::FIND_SESSION_BY_HASH)
        .bind(&[
            JsValue::from_str(&cfg.tenant_slug),
            JsValue::from_str(&token_hash),
            JsValue::from_str(&now_txt),
        ])?
        .first::<VisitorSession>(None)
        .await?;
    Ok(session)
}

/// `GET /api/auth/visitor/{provider}/start`
pub async fn handle_oauth_start(req: &Request, env: &Env, provider_slug: &str) -> Result<Response> {
    let Some(provider) = OAuthProvider::parse(provider_slug) else {
        return json_response(404, &error_body("not_found"));
    };
    let cfg = load_config(env);
    let (Some(origin), Some(prov_cfg)) = (cfg.public_origin.as_deref(), cfg.provider(provider))
    else {
        return json_response(404, &error_body("visitor_auth_disabled"));
    };
    let url = req.url()?;
    let return_to = sanitize_return_to(
        url.query_pairs()
            .find(|(k, _)| k == "return_to")
            .map(|(_, v)| v.into_owned())
            .as_deref(),
    );
    let state = random_hex(24)?;
    let verifier = random_hex(32)?;
    let redirect_uri = callback_url(origin, provider);
    let auth_url = build_authorize_url(prov_cfg, &redirect_uri, &state, &verifier);
    let cookie_val = encode_oauth_cookie(provider, &state, &verifier, &return_to);
    let oauth_cookie = set_cookie(VISITOR_OAUTH_COOKIE, &cookie_val, OAUTH_MAX_AGE_SECS);
    let resp = Response::empty()?.with_status(302);
    resp.headers().set("Location", &auth_url)?;
    resp.headers().set("Cache-Control", API_CACHE_CONTROL)?;
    resp.headers().append("Set-Cookie", &oauth_cookie)?;
    Ok(resp)
}

async fn fetch_oauth_profile(
    prov_cfg: &OAuthProviderConfig,
    access_token: &str,
) -> Option<super::oauth::VisitorProfile> {
    let profile_json = oauth_get_json(&prov_cfg.userinfo_url, access_token).await?;
    let mut fallback_email = None;
    if prov_cfg.provider == OAuthProvider::GitHub
        && profile_json.get("email").and_then(Value::as_str).is_none()
        && let Some(emails_url) = prov_cfg.github_emails_url.as_deref()
        && let Some(emails_json) = oauth_get_json(emails_url, access_token).await
    {
        fallback_email = parse_github_primary_verified_email(&emails_json);
    }
    parse_profile(prov_cfg.provider, &profile_json, fallback_email.as_deref())
}

/// `GET /api/auth/visitor/{provider}/callback`
pub async fn handle_oauth_callback(
    req: &Request,
    env: &Env,
    provider_slug: &str,
) -> Result<Response> {
    let Some(provider) = OAuthProvider::parse(provider_slug) else {
        return json_response(404, &error_body("not_found"));
    };
    let cfg = load_config(env);
    let (Some(origin), Some(prov_cfg)) = (cfg.public_origin.as_deref(), cfg.provider(provider))
    else {
        return json_response(404, &error_body("visitor_auth_disabled"));
    };
    let clear_oauth = clear(VISITOR_OAUTH_COOKIE);
    let url = req.url()?;
    let code = url
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    let state = url
        .query_pairs()
        .find(|(k, _)| k == "state")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    let cookie_hdr = req.headers().get("Cookie")?;
    let oauth_raw = get_cookie(cookie_hdr.as_deref(), VISITOR_OAUTH_COOKIE);
    let Some(binding) = verify_oauth_cookie(oauth_raw, provider, &state) else {
        let resp = json_response(400, &error_body("invalid_oauth_state"))?;
        resp.headers().append("Set-Cookie", &clear_oauth)?;
        return Ok(resp);
    };
    if code.is_empty() || code.len() > 1024 {
        let resp = json_response(400, &error_body("missing_oauth_code"))?;
        resp.headers().append("Set-Cookie", &clear_oauth)?;
        return Ok(resp);
    }

    let redirect_uri = callback_url(origin, provider);
    let body = build_token_body(prov_cfg, &code, &redirect_uri, &binding.verifier);
    let Some(token_json) = oauth_post_form(&prov_cfg.token_url, body).await else {
        let resp = json_response(502, &error_body("oauth_exchange_failed"))?;
        resp.headers().append("Set-Cookie", &clear_oauth)?;
        return Ok(resp);
    };
    let Some(access_token) = parse_access_token(&token_json) else {
        let resp = json_response(502, &error_body("oauth_exchange_failed"))?;
        resp.headers().append("Set-Cookie", &clear_oauth)?;
        return Ok(resp);
    };

    // Fetch profile and immediately discard `access_token` (never persisted).
    let profile_opt = fetch_oauth_profile(prov_cfg, &access_token).await;
    drop(access_token);
    let Some(profile) = profile_opt else {
        let resp = json_response(502, &error_body("oauth_profile_failed"))?;
        resp.headers().append("Set-Cookie", &clear_oauth)?;
        return Ok(resp);
    };

    let existing = env
        .d1("DB")?
        .prepare(sql::FIND_IDENTITY_BY_OAUTH)
        .bind(&[
            JsValue::from_str(&cfg.tenant_slug),
            JsValue::from_str(provider.as_str()),
            JsValue::from_str(&profile.provider_subject),
        ])?
        .first::<IdentityRow>(None)
        .await?;

    let visitor = match existing {
        Some(v) => v,
        None => {
            let v = upsert_visitor(env, &cfg.tenant_slug, &profile.email, &profile.display_name)
                .await?;
            let now_txt = utc_text(now_secs());
            env.d1("DB")?
                .prepare(sql::LINK_OAUTH)
                .bind(&[
                    JsValue::from_str(&cfg.tenant_slug),
                    JsValue::from_str(provider.as_str()),
                    JsValue::from_str(&profile.provider_subject),
                    JsValue::from_str(&v.id),
                    JsValue::from_str(&profile.email),
                    JsValue::from_str(&now_txt),
                ])?
                .run()
                .await?;
            v
        }
    };

    let session_cookie = create_session_cookie(env, &cfg.tenant_slug, &visitor.id).await?;
    redirect_response(&binding.return_to, &[clear_oauth, session_cookie])
}

async fn send_magic_link_email(env: &Env, from: &str, to: &str, verify_url: &str) -> bool {
    let Some(api_key) = secret(env, "RESEND_API_KEY") else {
        return false;
    };
    let payload = build_resend_payload(from, to, verify_url);
    let Ok(body) = serde_json::to_string(&payload) else {
        return false;
    };
    let headers = Headers::new();
    if headers.set("Authorization", &format!("Bearer {api_key}")).is_err()
        || headers.set("Content-Type", "application/json").is_err()
    {
        return false;
    }
    let signal = AbortSignal::from(worker::web_sys::AbortSignal::timeout_with_u32(
        OUTBOUND_TIMEOUT.as_millis() as u32,
    ));
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_redirect(RequestRedirect::Manual)
        .with_body(Some(JsValue::from_str(&body)));
    let Ok(req) = Request::new_with_init(RESEND_URL, &init) else {
        return false;
    };
    match with_timeout(OUTBOUND_TIMEOUT, Fetch::Request(req).send_with_signal(&signal)).await {
        Ok(Ok(resp)) => resp.status_code() < 300,
        _ => false,
    }
}

/// `POST /api/auth/visitor/magic-link`
pub async fn handle_magic_link_request(req: &mut Request, env: &Env) -> Result<Response> {
    let cfg = load_config(env);
    let Some(origin) = cfg.public_origin.as_deref() else {
        return json_response(404, &error_body("visitor_auth_disabled"));
    };
    if !cfg.magic_link_enabled {
        return json_response(404, &error_body("magic_link_disabled"));
    }
    let origin_hdr = req.headers().get("Origin")?;
    if !verify_csrf_origin(origin_hdr.as_deref(), origin) {
        return json_response(403, &error_body("forbidden_origin"));
    }

    // Apply edge rate limiter when bound.
    if let Ok(limiter) = env.rate_limiter("VISITOR_AUTH_LIMIT") {
        let ip = req
            .headers()
            .get("CF-Connecting-IP")?
            .unwrap_or_else(|| "unknown".into());
        let key = format!("visitor_magic:{}:{ip}", cfg.tenant_slug);
        if let Ok(outcome) = limiter.limit(key).await
            && !outcome.success
        {
            return json_response(429, &error_body("rate_limited"));
        }
    }

    let fields = match read_fields(req).await? {
        Ok(f) => f,
        Err(resp) => return Ok(resp),
    };
    let Some(parsed) = parse_magic_link_fields(&fields) else {
        return json_response(400, &error_body("invalid_email"));
    };
    if let Some(resp) =
        verify_turnstile(env, req, parsed.turnstile_token.as_deref(), "visitor_magic_link").await?
    {
        return Ok(resp);
    }

    // Store only SHA-256 hash of the single-use token.
    let raw_token = random_hex(32)?;
    let token_hash = hash_token(&raw_token);
    let now = now_secs();
    let created_at = utc_text(now);
    let expires_at = utc_text(now + MAGIC_LINK_TTL_SECS as u64);
    if let Err(e) = env
        .d1("DB")?
        .prepare(sql::INSERT_MAGIC_LINK)
        .bind(&[
            JsValue::from_str(&cfg.tenant_slug),
            JsValue::from_str(&token_hash),
            JsValue::from_str(&parsed.email),
            JsValue::from_str(&parsed.return_to),
            JsValue::from_str(&created_at),
            JsValue::from_str(&expires_at),
        ])?
        .run()
        .await
    {
        console_error!("magic link insert failed: {e}");
    } else if let Some(from) = var(env, "RESEND_FROM") {
        let verify_url = build_verify_url(origin, &raw_token);
        if !send_magic_link_email(env, &from, &parsed.email, &verify_url).await {
            console_warn!("magic link email dispatch failed");
        }
    }

    // Always return the uniform non-enumerating 202 response.
    json_response(202, &uniform_accepted_body())
}

/// `GET /api/auth/visitor/magic-link/verify`
pub async fn handle_magic_link_verify(req: &Request, env: &Env) -> Result<Response> {
    let cfg = load_config(env);
    if !cfg.magic_link_enabled {
        return json_response(404, &error_body("magic_link_disabled"));
    }
    let url = req.url()?;
    let raw_token = url
        .query_pairs()
        .find(|(k, _)| k == "token")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    if !is_valid_token_format(&raw_token) {
        return json_response(400, &error_body("invalid_or_expired_link"));
    }
    let token_hash = hash_token(&raw_token);
    let now_txt = utc_text(now_secs());
    let consumed = env
        .d1("DB")?
        .prepare(sql::CONSUME_MAGIC_LINK)
        .bind(&[
            JsValue::from_str(&cfg.tenant_slug),
            JsValue::from_str(&now_txt),
            JsValue::from_str(&token_hash),
        ])?
        .first::<ConsumedMagicLinkRow>(None)
        .await?;
    let Some(link) = consumed else {
        return json_response(400, &error_body("invalid_or_expired_link"));
    };

    let visitor = upsert_visitor(env, &cfg.tenant_slug, &link.email, "").await?;
    let session_cookie = create_session_cookie(env, &cfg.tenant_slug, &visitor.id).await?;
    let dest = sanitize_return_to(Some(&link.return_to));
    redirect_response(&dest, &[session_cookie])
}

/// `POST /api/auth/visitor/logout`
pub async fn handle_logout(req: &Request, env: &Env) -> Result<Response> {
    let cfg = load_config(env);
    if let Some(origin) = cfg.public_origin.as_deref() {
        let origin_hdr = req.headers().get("Origin")?;
        if !verify_csrf_origin(origin_hdr.as_deref(), origin) {
            return json_response(403, &error_body("forbidden_origin"));
        }
    }
    let cookie_hdr = req.headers().get("Cookie")?;
    if let Some(raw_token) = get_cookie(cookie_hdr.as_deref(), VISITOR_SESSION_COOKIE) {
        let token_hash = hash_token(raw_token);
        let _ = env
            .d1("DB")?
            .prepare(sql::DELETE_SESSION_BY_HASH)
            .bind(&[
                JsValue::from_str(&cfg.tenant_slug),
                JsValue::from_str(&token_hash),
            ])?
            .run()
            .await;
    }
    let clear_cookie = clear(VISITOR_SESSION_COOKIE);
    let resp = json_response(200, &json!({ "ok": true }))?;
    resp.headers().append("Set-Cookie", &clear_cookie)?;
    Ok(resp)
}

/// `GET /api/auth/visitor/me` — never sets cookies on GET.
pub async fn handle_me(req: &Request, env: &Env) -> Result<Response> {
    match authenticate_visitor(req, env).await? {
        Some(s) => json_response(
            200,
            &json!({
                "authenticated": true,
                "visitor": {
                    "id": s.visitor_id,
                    "email": s.email,
                    "display_name": s.display_name,
                }
            }),
        ),
        None => json_response(200, &json!({ "authenticated": false })),
    }
}
