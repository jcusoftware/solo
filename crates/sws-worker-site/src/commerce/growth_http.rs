//! WASM HTTP handlers for v0.7.0 growth endpoints (`#140`–`#144`):
//! - `GET /api/commerce/currencies`
//! - `POST /api/commerce/subscriptions/checkout`
//! - `POST /api/commerce/subscriptions/portal`
//! - `GET /api/account/subscriptions`
//! - `GET /api/account/orders`
//! - `GET /api/account/orders/{order_id}`
//! - `POST /api/cart/recovery-consent`
//! - `GET /api/cart/recovery-unsubscribe`
//! - `GET /api/reviews?product={slug}`
//! - `POST /api/reviews`

use std::time::Duration;

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::hash::to_hex;
use sws_assets::time::utc_text;
use sws_security::response::error_body;
use sws_security::worker_utils::{json_response, read_fields, secret, var, verify_turnstile, with_timeout};
use worker::js_sys::global;
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::web_sys::WorkerGlobalScope;
use worker::{
    AbortSignal, ByteStream, Date, Env, Fetch, Headers, Method, Request, RequestInit,
    RequestRedirect, Response, Result,
};

use super::accounts::AccountOrderSummary;
use super::currency::CurrencyTable;
use super::digital::sign_download;
use super::payments::{ProviderMode, STRIPE_API_VERSION};
use super::recovery::verify_unsubscribe_token;
use super::reviews::{PublicReview, build_approved_reviews_json_ld, validate_review_submission};
use super::sql;
use super::subscriptions::{
    build_portal_session_form, build_subscription_checkout_form, validate_billing_key,
};
use crate::visitor_auth::cookie::{get as get_cookie, hash_token};
use crate::visitor_auth::http::authenticate_visitor;
use crate::visitor_auth::policy::{
    DEFAULT_TENANT_SLUG, is_valid_tenant_slug, normalize_email, normalize_public_origin,
};

const OUTBOUND_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESP_BYTES: usize = 64 * 1024;

fn tenant_slug(env: &Env) -> String {
    var(env, "TENANT_SLUG")
        .filter(|s| is_valid_tenant_slug(s))
        .unwrap_or_else(|| DEFAULT_TENANT_SLUG.to_string())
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

fn public_origin(env: &Env, req: &Request) -> String {
    var(env, "COMMERCE_ORIGIN")
        .or_else(|| var(env, "PUBLIC_ORIGIN"))
        .and_then(|v| normalize_public_origin(&v))
        .or_else(|| req.url().ok().map(|u| u.origin().ascii_serialization()))
        .unwrap_or_else(|| "https://127.0.0.1".to_string())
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

async fn stripe_post_form(url: &str, key: &str, body: String) -> Option<Value> {
    let headers = Headers::new();
    headers.set("Authorization", &format!("Bearer {key}")).ok()?;
    headers
        .set("Content-Type", "application/x-www-form-urlencoded")
        .ok()?;
    headers.set("Stripe-Version", STRIPE_API_VERSION).ok()?;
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
    if !(200..300).contains(&resp.status_code()) {
        return None;
    }
    let bytes = read_bounded(resp.stream().ok()?, MAX_RESP_BYTES).await?;
    serde_json::from_slice(&bytes).ok()
}

/// `GET /api/commerce/currencies`
pub async fn handle_currencies(_req: &Request, env: &Env) -> Result<Response> {
    let base = var(env, "COMMERCE_BASE_CURRENCY").unwrap_or_else(|| "USD".into());
    let tbl = CurrencyTable::from_json(&base, var(env, "COMMERCE_CURRENCY_PRICES_JSON").as_deref());
    json_response(
        200,
        &json!({
            "ok": true,
            "base_currency": tbl.base_currency,
            "currencies": tbl.supported_currencies(),
        }),
    )
}

/// `POST /api/commerce/subscriptions/checkout`
pub async fn handle_subscription_checkout(req: &mut Request, env: &Env) -> Result<Response> {
    let fields = match read_fields(req).await? {
        Ok(f) => f,
        Err(resp) => return Ok(resp),
    };
    let ts_tok = fields
        .get("cf-turnstile-response")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    if let Some(resp) = verify_turnstile(env, req, ts_tok, "subscription_checkout").await? {
        return Ok(resp);
    }
    let mode = ProviderMode::parse(var(env, "COMMERCE_PAYMENT_MODE").as_deref());
    let Some(key) = secret(env, "STRIPE_SECRET_KEY").filter(|k| validate_billing_key(k, mode))
    else {
        return json_response(503, &error_body("billing_not_configured"));
    };
    let plan_sku = fields.get("plan_sku").map(|s| s.trim()).unwrap_or("");
    let price_map: std::collections::BTreeMap<String, String> =
        var(env, "STRIPE_SUBSCRIPTION_PRICE_IDS")
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
    let Some(price_id) = price_map.get(plan_sku) else {
        return json_response(400, &error_body("unknown_plan"));
    };
    let Some(customer_email) = fields.get("customer_email").and_then(|s| normalize_email(s)) else {
        return json_response(400, &error_body("invalid_email"));
    };
    let visitor_id = authenticate_visitor(req, env)
        .await
        .ok()
        .flatten()
        .map(|v| v.visitor_id);
    let tenant = tenant_slug(env);
    let origin = public_origin(env, req);
    let form = build_subscription_checkout_form(
        price_id,
        plan_sku,
        &tenant,
        visitor_id.as_deref(),
        &customer_email,
        &format!("{origin}/account?subscription=pending"),
        &format!("{origin}/shop?subscription=cancelled"),
    );
    let Some(resp) = stripe_post_form(
        "https://api.stripe.com/v1/checkout/sessions",
        &key,
        form,
    )
    .await
    else {
        return json_response(502, &error_body("billing_provider_error"));
    };
    let Some(url) = resp.get("url").and_then(Value::as_str) else {
        return json_response(502, &error_body("billing_provider_error"));
    };
    json_response(200, &json!({ "ok": true, "checkout_url": url }))
}

#[derive(Deserialize)]
struct SubRow {
    id: String,
    stripe_customer_id: Option<String>,
    plan_sku: String,
    status: String,
    cancel_at_period_end: f64,
    current_period_end: Option<String>,
}

/// `GET /api/account/subscriptions`
pub async fn handle_account_subscriptions(req: &Request, env: &Env) -> Result<Response> {
    let Some(visitor) = authenticate_visitor(req, env).await? else {
        return json_response(401, &error_body("unauthenticated"));
    };
    let tenant = tenant_slug(env);
    let rows: Vec<SubRow> = env
        .d1("DB")?
        .prepare(sql::SUBSCRIPTION_LIST_BY_VISITOR)
        .bind(&[JsValue::from_str(&tenant), JsValue::from_str(&visitor.visitor_id)])?
        .all()
        .await?
        .results()?;
    let subs: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.id,
                "plan_sku": r.plan_sku,
                "status": r.status,
                "cancel_at_period_end": r.cancel_at_period_end as i64 != 0,
                "current_period_end": r.current_period_end,
            })
        })
        .collect();
    json_response(200, &json!({ "ok": true, "subscriptions": subs }))
}

/// `POST /api/commerce/subscriptions/portal` — self-serve cancellation/management link.
pub async fn handle_subscription_portal(req: &Request, env: &Env) -> Result<Response> {
    let Some(visitor) = authenticate_visitor(req, env).await? else {
        return json_response(401, &error_body("unauthenticated"));
    };
    let mode = ProviderMode::parse(var(env, "COMMERCE_PAYMENT_MODE").as_deref());
    let Some(key) = secret(env, "STRIPE_SECRET_KEY").filter(|k| validate_billing_key(k, mode))
    else {
        return json_response(503, &error_body("billing_not_configured"));
    };
    let tenant = tenant_slug(env);
    let rows: Vec<SubRow> = env
        .d1("DB")?
        .prepare(sql::SUBSCRIPTION_LIST_BY_VISITOR)
        .bind(&[JsValue::from_str(&tenant), JsValue::from_str(&visitor.visitor_id)])?
        .all()
        .await?
        .results()?;
    let Some(cust_id) = rows.into_iter().find_map(|r| r.stripe_customer_id) else {
        return json_response(404, &error_body("subscription_not_found"));
    };
    let origin = public_origin(env, req);
    let form = build_portal_session_form(&cust_id, &format!("{origin}/account"));
    let Some(resp) = stripe_post_form(
        "https://api.stripe.com/v1/billing_portal/sessions",
        &key,
        form,
    )
    .await
    else {
        return json_response(502, &error_body("billing_provider_error"));
    };
    let Some(url) = resp.get("url").and_then(Value::as_str) else {
        return json_response(502, &error_body("billing_provider_error"));
    };
    // Return JSON (not a cross-origin POST->303) so site-wide CSP stays tight.
    json_response(200, &json!({ "ok": true, "portal_url": url }))
}

/// `GET /api/account/orders` — strictly scoped to authenticated visitor.
pub async fn handle_account_orders(req: &Request, env: &Env) -> Result<Response> {
    let Some(visitor) = authenticate_visitor(req, env).await? else {
        return json_response(401, &error_body("unauthenticated"));
    };
    let tenant = tenant_slug(env);
    #[derive(Deserialize)]
    struct Row {
        id: String,
        order_number: String,
        status: String,
        currency: String,
        total_minor: f64,
        created_at: String,
    }
    let rows: Vec<Row> = env
        .d1("DB")?
        .prepare(sql::ORDER_LIST_BY_VISITOR)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&visitor.visitor_id),
            JsValue::from_f64(100.0),
        ])?
        .all()
        .await?
        .results()?;
    let orders: Vec<AccountOrderSummary> = rows
        .into_iter()
        .map(|r| AccountOrderSummary {
            id: r.id,
            order_number: r.order_number,
            status: r.status,
            currency: r.currency,
            total_minor: r.total_minor as i64,
            created_at: r.created_at,
        })
        .collect();
    json_response(200, &json!({ "ok": true, "orders": orders }))
}

/// `GET /api/account/orders/{order_id}` — returns 404 for another customer's order.
pub async fn handle_account_order_detail(
    req: &Request,
    env: &Env,
    order_id: &str,
) -> Result<Response> {
    let Some(visitor) = authenticate_visitor(req, env).await? else {
        return json_response(401, &error_body("unauthenticated"));
    };
    let tenant = tenant_slug(env);
    let db = env.d1("DB")?;
    let Some(order) = db
        .prepare(sql::ORDER_GET_FOR_VISITOR)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(order_id),
            JsValue::from_str(&visitor.visitor_id),
        ])?
        .first::<Value>(None)
        .await?
    else {
        return json_response(404, &error_body("order_not_found"));
    };
    let items: Vec<Value> = db
        .prepare(sql::ORDER_LIST_ITEMS)
        .bind(&[JsValue::from_str(&tenant), JsValue::from_str(order_id)])?
        .all()
        .await?
        .results()?;

    #[derive(Deserialize)]
    struct EntRow {
        id: String,
        variant_sku: String,
        asset_sha256: String,
        filename: String,
        downloads_used: f64,
        max_downloads: f64,
        expires_at: String,
    }
    let ents: Vec<EntRow> = db
        .prepare(sql::DIGITAL_LIST_BY_ORDER)
        .bind(&[JsValue::from_str(&tenant), JsValue::from_str(order_id)])?
        .all()
        .await?
        .results()?;
    let dl_secret = secret(env, "DIGITAL_DOWNLOAD_SECRET");
    let exp = now_secs() + 3600;
    let downloads: Vec<Value> = ents
        .into_iter()
        .map(|e| {
            let url = dl_secret.as_deref().map(|sec| {
                let sig = sign_download(sec, &tenant, &e.id, &e.asset_sha256, exp);
                format!("/api/commerce/downloads/{}?exp={exp}&sig={sig}", e.id)
            });
            json!({
                "id": e.id,
                "sku": e.variant_sku,
                "filename": e.filename,
                "downloads_used": e.downloads_used as i64,
                "max_downloads": e.max_downloads as i64,
                "expires_at": e.expires_at,
                "download_url": url,
            })
        })
        .collect();
    json_response(
        200,
        &json!({ "ok": true, "order": order, "items": items, "downloads": downloads }),
    )
}

/// `POST /api/cart/recovery-consent` — explicit opt-in for abandoned-cart reminders.
pub async fn handle_recovery_consent(req: &mut Request, env: &Env) -> Result<Response> {
    let fields = match read_fields(req).await? {
        Ok(f) => f,
        Err(resp) => return Ok(resp),
    };
    let consented = fields
        .get("consent")
        .is_some_and(|v| matches!(v.as_str(), "1" | "true" | "on" | "yes"));
    if !consented {
        return json_response(400, &error_body("consent_required"));
    }
    let Some(email) = fields.get("email").and_then(|s| normalize_email(s)) else {
        return json_response(400, &error_body("invalid_email"));
    };
    let cookie_hdr = req.headers().get("Cookie")?;
    let Some(raw_cart) = get_cookie(cookie_hdr.as_deref(), super::cart::CART_COOKIE) else {
        return json_response(400, &error_body("empty_cart"));
    };
    let tenant = tenant_slug(env);
    let now_txt = utc_text(now_secs());
    #[derive(Deserialize)]
    struct CartId {
        id: String,
    }
    let Some(cart) = env
        .d1("DB")?
        .prepare(sql::CART_GET_BY_HASH)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&hash_token(raw_cart)),
            JsValue::from_str(&now_txt),
        ])?
        .first::<CartId>(None)
        .await?
    else {
        return json_response(400, &error_body("empty_cart"));
    };
    env.d1("DB")?
        .prepare(sql::RECOVERY_UPSERT_CONSENT)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&cart.id),
            JsValue::from_str(&email),
            JsValue::from_str(&now_txt),
        ])?
        .run()
        .await?;
    json_response(200, &json!({ "ok": true }))
}

/// `GET /api/cart/recovery-unsubscribe?cart_id=...&token=...`
pub async fn handle_recovery_unsubscribe(req: &Request, env: &Env) -> Result<Response> {
    let Some(sec) = secret(env, "RECOVERY_UNSUB_SECRET").or_else(|| secret(env, "DIGITAL_DOWNLOAD_SECRET"))
    else {
        return json_response(503, &error_body("unsubscribe_unavailable"));
    };
    let url = req.url()?;
    let cart_id = url
        .query_pairs()
        .find(|(k, _)| k == "cart_id")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    let token = url
        .query_pairs()
        .find(|(k, _)| k == "token")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    let tenant = tenant_slug(env);
    if !verify_unsubscribe_token(&sec, &tenant, &cart_id, &token) {
        return json_response(400, &error_body("invalid_unsubscribe_token"));
    }
    let now_txt = utc_text(now_secs());
    env.d1("DB")?
        .prepare(sql::RECOVERY_UNSUBSCRIBE)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&cart_id),
            JsValue::from_str(&now_txt),
        ])?
        .run()
        .await?;
    json_response(200, &json!({ "ok": true, "unsubscribed": true }))
}

/// `GET /api/reviews?product={slug}` — approved reviews + approved-only JSON-LD.
pub async fn handle_reviews_get(req: &Request, env: &Env) -> Result<Response> {
    let url = req.url()?;
    let slug = url
        .query_pairs()
        .find(|(k, _)| k == "product")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    if !crate::comments::is_valid_post_slug(&slug) {
        return json_response(400, &error_body("invalid_product_slug"));
    }
    let tenant = tenant_slug(env);
    #[derive(Deserialize)]
    struct Row {
        id: String,
        author_name: String,
        rating: f64,
        title: String,
        body: String,
        verified_buyer: f64,
        status: String,
        created_at: String,
    }
    let rows: Vec<Row> = env
        .d1("DB")?
        .prepare(sql::REVIEW_LIST_APPROVED)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&slug),
            JsValue::from_f64(100.0),
        ])?
        .all()
        .await?
        .results()?;
    let reviews: Vec<PublicReview> = rows
        .into_iter()
        .map(|r| PublicReview {
            id: r.id,
            author_name: r.author_name,
            rating: r.rating as i64,
            title: r.title,
            body: r.body,
            verified_buyer: r.verified_buyer as i64 != 0,
            status: r.status,
            created_at: r.created_at,
        })
        .collect();
    let json_ld = build_approved_reviews_json_ld(&slug, &reviews);
    json_response(
        200,
        &json!({ "ok": true, "product": slug, "reviews": reviews, "json_ld": json_ld }),
    )
}

/// `POST /api/reviews` — Turnstile-protected, always defaults to `pending`.
pub async fn handle_reviews_post(req: &mut Request, env: &Env) -> Result<Response> {
    let fields = match read_fields(req).await? {
        Ok(f) => f,
        Err(resp) => return Ok(resp),
    };
    let parsed = match validate_review_submission(&fields) {
        Ok(r) => r,
        Err("honeypot") => return json_response(400, &error_body("submission_rejected")),
        Err(code) => return json_response(400, &error_body(code)),
    };
    if let Some(resp) =
        verify_turnstile(env, req, parsed.turnstile_token.as_deref(), "product_review").await?
    {
        return Ok(resp);
    }
    let tenant = tenant_slug(env);
    let visitor = authenticate_visitor(req, env).await.ok().flatten();
    let mut verified_buyer = 0.0f64;
    if let Some(ref v) = visitor {
        let pattern = format!("%{}%", parsed.product_slug.to_ascii_uppercase());
        let found = env
            .d1("DB")?
            .prepare(sql::ORDER_HAS_PAID_PRODUCT)
            .bind(&[
                JsValue::from_str(&tenant),
                JsValue::from_str(&v.visitor_id),
                JsValue::from_str(&pattern),
            ])?
            .first::<Value>(None)
            .await?;
        if found.is_some() {
            verified_buyer = 1.0;
        }
    }
    let id = format!("rev_{}", random_hex(10)?);
    let now_txt = utc_text(now_secs());
    env.d1("DB")?
        .prepare(sql::REVIEW_INSERT)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&id),
            JsValue::from_str(&parsed.product_slug),
            visitor.as_ref().map_or(JsValue::NULL, |v| JsValue::from_str(&v.visitor_id)),
            JsValue::from_str(&parsed.author_name),
            JsValue::from_f64(parsed.rating as f64),
            JsValue::from_str(&parsed.title),
            JsValue::from_str(&parsed.body),
            JsValue::from_f64(verified_buyer),
            JsValue::from_str(&now_txt),
        ])?
        .run()
        .await?;
    json_response(
        201,
        &json!({ "ok": true, "id": id, "status": "pending", "verified_buyer": verified_buyer > 0.0 }),
    )
}
