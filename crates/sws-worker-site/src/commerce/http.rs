//! WASM HTTP handlers for cart, checkout, webhooks, and digital downloads (`#132`–`#138`).

use std::time::Duration;

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sws_assets::hash::{sha256_hex, to_hex};
use sws_assets::time::utc_text;
use sws_security::headers::API_CACHE_CONTROL;
use sws_security::response::error_body;
use sws_security::worker_utils::{json_response, read_fields, secret, var, verify_turnstile, with_timeout};
use worker::js_sys::global;
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::web_sys::WorkerGlobalScope;
use worker::{
    AbortSignal, ByteStream, Date, Env, Fetch, Headers, Method, Request, RequestInit,
    RequestRedirect, Response, Result, console_error,
};

use super::cart::{
    AppliedDiscount, CART_COOKIE, CART_MAX_AGE_SECS, CartLineInput, CartQuote, QuoteParams,
    compute_quote, render_nojs_cart_html,
};
use super::catalog::CatalogManifest;
use super::digital::{
    DEFAULT_DOWNLOAD_TTL_SECS, DEFAULT_MAX_DOWNLOADS, safe_filename, verify_download_signature,
};
use super::discounts::{hash_gift_card_code, normalize_gift_card_code, normalize_promo_code};
use super::payments::{
    PayPalProvider, PaymentProvider, ProviderKind, ProviderMode, STRIPE_API_VERSION,
    StripeCheckoutParams, StripeProvider, VerifiedEventKind, VerifiedWebhookEvent, WebhookHeaders,
    parse_paypal_event, validate_stripe_key,
};
use super::shipping::ShippingConfig;
use super::sql;
use super::tax::TaxConfig;
use crate::inventory::{self, DecrementLine};
use crate::visitor_auth::cookie::{get as get_cookie, set as set_cookie};
use crate::visitor_auth::policy::{
    DEFAULT_TENANT_SLUG, is_valid_tenant_slug, normalize_email, normalize_public_origin,
    sanitize_return_to,
};

const OUTBOUND_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY_BYTES: usize = 64 * 1024;

#[derive(Deserialize)]
struct CartRow {
    id: String,
    #[allow(dead_code)]
    visitor_id: Option<String>,
    currency: String,
    promo_code: Option<String>,
    gift_card_code: Option<String>,
    #[allow(dead_code)]
    shipping_zone: Option<String>,
    #[allow(dead_code)]
    shipping_method: Option<String>,
    tax_region: Option<String>,
}

#[derive(Deserialize)]
struct CartItemRow {
    variant_sku: String,
    quantity: f64,
}

#[derive(Deserialize)]
struct DiscountRow {
    code: String,
    kind: String,
    value: f64,
    min_subtotal_minor: f64,
    max_redemptions: Option<f64>,
    redemptions_used: f64,
    starts_at: Option<String>,
    expires_at: Option<String>,
}

#[derive(Deserialize)]
struct GiftCardRow {
    id: String,
    #[allow(dead_code)]
    currency: String,
    expires_at: Option<String>,
}

#[derive(Deserialize)]
struct BalanceRow {
    balance_after_minor: f64,
}

#[derive(Deserialize)]
struct OrderRow {
    #[allow(dead_code)]
    id: String,
    promo_code: Option<String>,
    gift_card_id: Option<String>,
    gift_card_minor: f64,
}

#[derive(Deserialize)]
struct OrderItemRow {
    variant_sku: String,
    title: String,
    quantity: f64,
    digital: f64,
    digital_asset_sha256: Option<String>,
}

#[derive(Deserialize)]
struct ConsumedEntitlementRow {
    asset_sha256: String,
    filename: String,
}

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

async fn load_catalog(env: &Env, origin: &str) -> Option<CatalogManifest> {
    let url = format!("{}/commerce-catalog.json", origin.trim_end_matches('/'));
    let mut resp = env.assets("ASSETS").ok()?.fetch(&url, None).await.ok()?;
    if resp.status_code() != 200 {
        return None;
    }
    let text = resp.text().await.ok()?;
    CatalogManifest::from_json(&text)
}

fn public_origin(env: &Env, req: &Request) -> String {
    var(env, "COMMERCE_ORIGIN")
        .or_else(|| var(env, "PUBLIC_ORIGIN"))
        .and_then(|v| normalize_public_origin(&v))
        .or_else(|| req.url().ok().map(|u| u.origin().ascii_serialization()))
        .unwrap_or_else(|| "https://127.0.0.1".to_string())
}

fn tax_config(env: &Env) -> TaxConfig {
    let stripe_tax = var(env, "COMMERCE_STRIPE_TAX_ENABLED")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
    TaxConfig::from_json(var(env, "COMMERCE_TAX_RATES_JSON").as_deref(), stripe_tax)
}

fn shipping_config(env: &Env) -> ShippingConfig {
    ShippingConfig::from_json(var(env, "COMMERCE_SHIPPING_ZONES_JSON").as_deref())
}

async fn load_or_create_cart(
    req: &Request,
    env: &Env,
    tenant: &str,
    default_currency: &str,
    create_if_missing: bool,
) -> Result<(Option<CartRow>, Option<String>)> {
    let db = env.d1("DB")?;
    let cookie_hdr = req.headers().get("Cookie")?;
    let now_s = now_secs();
    let now_txt = utc_text(now_s);
    if let Some(raw_token) = get_cookie(cookie_hdr.as_deref(), CART_COOKIE) {
        let token_hash = sha256_hex(raw_token.as_bytes());
        if let Some(row) = db
            .prepare(sql::CART_GET_BY_HASH)
            .bind(&[
                JsValue::from_str(tenant),
                JsValue::from_str(&token_hash),
                JsValue::from_str(&now_txt),
            ])?
            .first::<CartRow>(None)
            .await?
        {
            return Ok((Some(row), None));
        }
    }
    if !create_if_missing {
        return Ok((None, None));
    }
    let raw_token = random_hex(32)?;
    let token_hash = sha256_hex(raw_token.as_bytes());
    let cart_id = format!("cart_{}", random_hex(12)?);
    let expires_txt = utc_text(now_s + CART_MAX_AGE_SECS as u64);
    let visitor_id = crate::visitor_auth::http::authenticate_visitor(req, env)
        .await
        .ok()
        .flatten()
        .map(|v| v.visitor_id);
    db.prepare(sql::CART_CREATE)
        .bind(&[
            JsValue::from_str(tenant),
            JsValue::from_str(&cart_id),
            JsValue::from_str(&token_hash),
            visitor_id.as_deref().map_or(JsValue::NULL, JsValue::from_str),
            JsValue::from_str(default_currency),
            JsValue::from_str(&now_txt),
            JsValue::from_str(&expires_txt),
        ])?
        .run()
        .await?;
    let row = CartRow {
        id: cart_id,
        visitor_id,
        currency: default_currency.to_string(),
        promo_code: None,
        gift_card_code: None,
        shipping_zone: None,
        shipping_method: None,
        tax_region: None,
    };
    Ok((Some(row), Some(set_cookie(CART_COOKIE, &raw_token, CART_MAX_AGE_SECS))))
}

async fn resolve_discount(
    env: &Env,
    tenant: &str,
    code: Option<&str>,
    now_txt: &str,
) -> Result<Option<AppliedDiscount>> {
    let Some(raw) = code else { return Ok(None) };
    let Some(norm) = normalize_promo_code(raw) else {
        return Ok(None);
    };
    let row = env
        .d1("DB")?
        .prepare(sql::DISCOUNT_GET)
        .bind(&[JsValue::from_str(tenant), JsValue::from_str(&norm)])?
        .first::<DiscountRow>(None)
        .await?;
    let Some(d) = row else { return Ok(None) };
    if d.starts_at.as_deref().is_some_and(|s| s > now_txt)
        || d.expires_at.as_deref().is_some_and(|s| s <= now_txt)
        || d.max_redemptions.is_some_and(|m| d.redemptions_used >= m)
    {
        return Ok(None);
    }
    Ok(Some(AppliedDiscount {
        code: d.code,
        kind: d.kind,
        value: d.value as i64,
        min_subtotal_minor: d.min_subtotal_minor as i64,
    }))
}

async fn resolve_gift_card(
    env: &Env,
    tenant: &str,
    code_hash: Option<&str>,
    now_txt: &str,
) -> Result<Option<(String, i64)>> {
    let Some(h) = code_hash else { return Ok(None) };
    let db = env.d1("DB")?;
    let Some(card) = db
        .prepare(sql::GIFT_CARD_GET_BY_HASH)
        .bind(&[JsValue::from_str(tenant), JsValue::from_str(h)])?
        .first::<GiftCardRow>(None)
        .await?
    else {
        return Ok(None);
    };
    if card.expires_at.as_deref().is_some_and(|s| s <= now_txt) {
        return Ok(None);
    }
    let bal = db
        .prepare(sql::GIFT_CARD_BALANCE)
        .bind(&[JsValue::from_str(tenant), JsValue::from_str(&card.id)])?
        .first::<BalanceRow>(None)
        .await?
        .map(|b| b.balance_after_minor as i64)
        .unwrap_or(0);
    Ok(Some((card.id, bal)))
}

async fn build_cart_quote(
    env: &Env,
    tenant: &str,
    cart: &CartRow,
    manifest: &CatalogManifest,
    country: &str,
    region: Option<&str>,
) -> Result<(CartQuote, Option<String>)> {
    let idx = manifest.index_by_sku();
    let item_rows: Vec<CartItemRow> = env
        .d1("DB")?
        .prepare(sql::CART_LIST_ITEMS)
        .bind(&[JsValue::from_str(tenant), JsValue::from_str(&cart.id)])?
        .all()
        .await?
        .results()?;
    let lines: Vec<CartLineInput> = item_rows
        .into_iter()
        .map(|r| CartLineInput {
            sku: r.variant_sku,
            quantity: r.quantity as i64,
        })
        .collect();
    let now_txt = utc_text(now_secs());
    let disc = resolve_discount(env, tenant, cart.promo_code.as_deref(), &now_txt).await?;
    let gc = resolve_gift_card(env, tenant, cart.gift_card_code.as_deref(), &now_txt).await?;
    let gc_id = gc.as_ref().map(|(id, _)| id.clone());
    let gc_bal = gc.map(|(_, bal)| bal).unwrap_or(0);
    let quote = compute_quote(QuoteParams {
        currency: &cart.currency,
        lines: &lines,
        catalog: &idx,
        discount: disc.as_ref(),
        gift_card_balance_minor: gc_bal,
        country,
        region: region.or(cart.tax_region.as_deref()),
        shipping_cfg: &shipping_config(env),
        tax_cfg: &tax_config(env),
    })
    .map_err(|e| worker::Error::RustError(e.to_string()))?;
    Ok((quote, gc_id))
}

fn redirect_with_cookie(location: &str, cookie: Option<&str>) -> Result<Response> {
    let resp = Response::empty()?.with_status(303);
    resp.headers().set("Location", location)?;
    resp.headers().set("Cache-Control", API_CACHE_CONTROL)?;
    if let Some(c) = cookie {
        resp.headers().append("Set-Cookie", c)?;
    }
    Ok(resp)
}

/// `GET /api/cart` — returns JSON or server-rendered zero-JS HTML.
pub async fn handle_cart_get(req: &Request, env: &Env) -> Result<Response> {
    let origin = public_origin(env, req);
    let Some(manifest) = load_catalog(env, &origin).await else {
        return json_response(503, &error_body("catalog_unavailable"));
    };
    let tenant = tenant_slug(env);
    let (cart_opt, _) = load_or_create_cart(req, env, &tenant, &manifest.currency, false).await?;
    let url = req.url()?;
    let country = url
        .query_pairs()
        .find(|(k, _)| k == "country")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| "US".into());
    let region = url
        .query_pairs()
        .find(|(k, _)| k == "region")
        .map(|(_, v)| v.into_owned());
    let quote = match cart_opt {
        Some(ref c) => build_cart_quote(env, &tenant, c, &manifest, &country, region.as_deref()).await?.0,
        None => compute_quote(QuoteParams {
            currency: &manifest.currency,
            lines: &[],
            catalog: &manifest.index_by_sku(),
            discount: None,
            gift_card_balance_minor: 0,
            country: &country,
            region: region.as_deref(),
            shipping_cfg: &shipping_config(env),
            tax_cfg: &tax_config(env),
        })
        .map_err(|e| worker::Error::RustError(e.to_string()))?,
    };
    let accept = req.headers().get("Accept")?.unwrap_or_default();
    if accept.contains("text/html") && !accept.contains("application/json") {
        let html = render_nojs_cart_html(&quote, &manifest.shop_path, &manifest.cart_path);
        let resp = Response::from_html(html)?;
        resp.headers().set("Cache-Control", API_CACHE_CONTROL)?;
        return Ok(resp);
    }
    json_response(200, &serde_json::to_value(&quote).unwrap_or_else(|_| json!({})))
}

/// `POST /api/cart/items` — add item to cart (zero-JS 303 or JSON).
pub async fn handle_cart_add(req: &mut Request, env: &Env) -> Result<Response> {
    let origin = public_origin(env, req);
    let Some(manifest) = load_catalog(env, &origin).await else {
        return json_response(503, &error_body("catalog_unavailable"));
    };
    let fields = match read_fields(req).await? {
        Ok(f) => f,
        Err(resp) => return Ok(resp),
    };
    let sku = fields.get("sku").map(|s| s.trim().to_string()).unwrap_or_default();
    let qty = fields
        .get("quantity")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1)
        .clamp(1, 99);
    let idx = manifest.index_by_sku();
    if !inventory::is_valid_sku(&sku) || !idx.contains_key(&sku) {
        return json_response(400, &error_body("unknown_sku"));
    }
    let tenant = tenant_slug(env);
    let (cart_opt, set_c) = load_or_create_cart(req, env, &tenant, &manifest.currency, true).await?;
    let Some(cart) = cart_opt else {
        return json_response(500, &error_body("cart_error"));
    };
    env.d1("DB")?
        .prepare(sql::CART_UPSERT_ITEM)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&cart.id),
            JsValue::from_str(&sku),
            JsValue::from_f64(qty as f64),
        ])?
        .run()
        .await?;
    let dest = sanitize_return_to(fields.get("return_to").map(String::as_str).or(Some("/api/cart")));
    redirect_with_cookie(&dest, set_c.as_deref())
}

/// `POST /api/cart/update` — set item quantity (0 removes item).
pub async fn handle_cart_update(req: &mut Request, env: &Env) -> Result<Response> {
    let origin = public_origin(env, req);
    let Some(manifest) = load_catalog(env, &origin).await else {
        return json_response(503, &error_body("catalog_unavailable"));
    };
    let fields = match read_fields(req).await? {
        Ok(f) => f,
        Err(resp) => return Ok(resp),
    };
    let sku = fields.get("sku").map(|s| s.trim().to_string()).unwrap_or_default();
    let qty = fields.get("quantity").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    if !inventory::is_valid_sku(&sku) {
        return json_response(400, &error_body("invalid_sku"));
    }
    let tenant = tenant_slug(env);
    let (Some(cart), _) = load_or_create_cart(req, env, &tenant, &manifest.currency, false).await?
    else {
        return redirect_with_cookie("/api/cart", None);
    };
    if qty <= 0 {
        env.d1("DB")?
            .prepare(sql::CART_DELETE_ITEM)
            .bind(&[JsValue::from_str(&tenant), JsValue::from_str(&cart.id), JsValue::from_str(&sku)])?
            .run()
            .await?;
    } else {
        env.d1("DB")?
            .prepare(sql::CART_SET_ITEM_QTY)
            .bind(&[
                JsValue::from_str(&tenant),
                JsValue::from_str(&cart.id),
                JsValue::from_str(&sku),
                JsValue::from_f64(qty.min(99) as f64),
            ])?
            .run()
            .await?;
    }
    let dest = sanitize_return_to(fields.get("return_to").map(String::as_str).or(Some("/api/cart")));
    redirect_with_cookie(&dest, None)
}

/// `POST /api/cart/remove` — remove item from cart.
pub async fn handle_cart_remove(req: &mut Request, env: &Env) -> Result<Response> {
    let origin = public_origin(env, req);
    let Some(manifest) = load_catalog(env, &origin).await else {
        return json_response(503, &error_body("catalog_unavailable"));
    };
    let fields = match read_fields(req).await? {
        Ok(f) => f,
        Err(resp) => return Ok(resp),
    };
    let sku = fields.get("sku").map(|s| s.trim().to_string()).unwrap_or_default();
    if !inventory::is_valid_sku(&sku) {
        return json_response(400, &error_body("invalid_sku"));
    }
    let tenant = tenant_slug(env);
    if let (Some(cart), _) = load_or_create_cart(req, env, &tenant, &manifest.currency, false).await? {
        env.d1("DB")?
            .prepare(sql::CART_DELETE_ITEM)
            .bind(&[JsValue::from_str(&tenant), JsValue::from_str(&cart.id), JsValue::from_str(&sku)])?
            .run()
            .await?;
    }
    let dest = sanitize_return_to(fields.get("return_to").map(String::as_str).or(Some("/api/cart")));
    redirect_with_cookie(&dest, None)
}

/// `POST /api/cart/promo` — apply promo code or gift card (rate-limited against guessing).
pub async fn handle_cart_promo(req: &mut Request, env: &Env) -> Result<Response> {
    let tenant = tenant_slug(env);
    if let Ok(limiter) = env.rate_limiter("COMMERCE_CODE_LIMIT") {
        let ip = req
            .headers()
            .get("CF-Connecting-IP")?
            .unwrap_or_else(|| "unknown".into());
        if let Ok(out) = limiter.limit(format!("promo:{tenant}:{ip}")).await
            && !out.success
        {
            return json_response(429, &error_body("rate_limited"));
        }
    }
    let origin = public_origin(env, req);
    let Some(manifest) = load_catalog(env, &origin).await else {
        return json_response(503, &error_body("catalog_unavailable"));
    };
    let fields = match read_fields(req).await? {
        Ok(f) => f,
        Err(resp) => return Ok(resp),
    };
    let code = fields.get("code").map(|s| s.trim()).unwrap_or("");
    let (Some(cart), _) = load_or_create_cart(req, env, &tenant, &manifest.currency, false).await?
    else {
        return redirect_with_cookie(&manifest.cart_path, None);
    };
    let mut promo = cart.promo_code.clone();
    let mut gc_hash = cart.gift_card_code.clone();
    let now_txt = utc_text(now_secs());
    if let Some(gc_norm) = normalize_gift_card_code(code) {
        let h = hash_gift_card_code(&gc_norm);
        if resolve_gift_card(env, &tenant, Some(&h), &now_txt).await?.is_some() {
            gc_hash = Some(h);
        }
    }
    if promo.as_deref() != Some(code)
        && let Some(p_norm) = normalize_promo_code(code)
        && resolve_discount(env, &tenant, Some(&p_norm), &now_txt).await?.is_some()
    {
        promo = Some(p_norm);
    }
    env.d1("DB")?
        .prepare(sql::CART_SET_CODES)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&cart.id),
            promo.as_deref().map_or(JsValue::NULL, JsValue::from_str),
            gc_hash.as_deref().map_or(JsValue::NULL, JsValue::from_str),
            JsValue::from_str(&now_txt),
        ])?
        .run()
        .await?;
    redirect_with_cookie(&manifest.cart_path, None)
}

async fn provider_post_json_or_form(
    url: &str,
    auth_header: &str,
    content_type: &str,
    body: String,
    extra_header: Option<(&str, &str)>,
) -> Option<Value> {
    let headers = Headers::new();
    headers.set("Authorization", auth_header).ok()?;
    headers.set("Content-Type", content_type).ok()?;
    headers.set("Accept", "application/json").ok()?;
    if let Some((k, v)) = extra_header {
        headers.set(k, v).ok()?;
    }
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
    let bytes = read_bounded(resp.stream().ok()?, MAX_BODY_BYTES).await?;
    serde_json::from_slice(&bytes).ok()
}

/// `POST /api/commerce/checkout` — Turnstile-protected hosted checkout handoff.
pub async fn handle_checkout(req: &mut Request, env: &Env) -> Result<Response> {
    let fields = match read_fields(req).await? {
        Ok(f) => f,
        Err(resp) => return Ok(resp),
    };
    let ts_tok = fields
        .get("cf-turnstile-response")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    if let Some(resp) = verify_turnstile(env, req, ts_tok, "commerce_checkout").await? {
        return Ok(resp);
    }
    let Some(customer_email) = fields.get("customer_email").and_then(|s| normalize_email(s)) else {
        return json_response(400, &error_body("invalid_email"));
    };
    let country = fields
        .get("country")
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s.len() == 2)
        .unwrap_or_else(|| "US".into());
    let region = fields.get("region").map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    let origin = public_origin(env, req);
    let Some(manifest) = load_catalog(env, &origin).await else {
        return json_response(503, &error_body("catalog_unavailable"));
    };
    let tenant = tenant_slug(env);
    let (Some(cart), _) = load_or_create_cart(req, env, &tenant, &manifest.currency, false).await?
    else {
        return json_response(400, &error_body("empty_cart"));
    };
    let (quote, gc_id) = build_cart_quote(env, &tenant, &cart, &manifest, &country, region.as_deref()).await?;
    if quote.items.is_empty() {
        return json_response(400, &error_body("empty_cart"));
    }

    let provider_kind = var(env, "COMMERCE_PAYMENT_PROVIDER")
        .and_then(|s| ProviderKind::parse(&s))
        .unwrap_or(ProviderKind::Stripe);
    let mode = ProviderMode::parse(var(env, "COMMERCE_PAYMENT_MODE").as_deref());
    let order_id = format!("ord_{}", random_hex(12)?);
    let order_number = format!("SWS-{}", random_hex(4)?.to_ascii_uppercase());
    let now_txt = utc_text(now_secs());
    let visitor_id = crate::visitor_auth::http::authenticate_visitor(req, env)
        .await
        .ok()
        .flatten()
        .map(|v| v.visitor_id);

    let db = env.d1("DB")?;
    db.prepare(sql::ORDER_CREATE)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&order_id),
            JsValue::from_str(&order_number),
            visitor_id.as_deref().map_or(JsValue::NULL, JsValue::from_str),
            JsValue::from_str(&customer_email),
            JsValue::from_str(provider_kind.as_str()),
            JsValue::from_str(mode.as_str()),
            JsValue::NULL,
            JsValue::from_str(&quote.currency),
            JsValue::from_f64(quote.subtotal_minor as f64),
            JsValue::from_f64(quote.discount_minor as f64),
            JsValue::from_f64(quote.gift_card_minor as f64),
            JsValue::from_f64(quote.shipping_minor as f64),
            JsValue::from_f64(quote.tax_minor as f64),
            JsValue::from_f64(quote.total_minor as f64),
            JsValue::from_str(&quote.shipping.zone_id),
            JsValue::from_str(&quote.shipping.method),
            region.as_deref().map_or(JsValue::NULL, JsValue::from_str),
            cart.promo_code.as_deref().map_or(JsValue::NULL, JsValue::from_str),
            gc_id.as_deref().map_or(JsValue::NULL, JsValue::from_str),
            JsValue::from_str(&now_txt),
        ])?
        .run()
        .await?;

    for item in &quote.items {
        db.prepare(sql::ORDER_ITEM_INSERT)
            .bind(&[
                JsValue::from_str(&tenant),
                JsValue::from_str(&order_id),
                JsValue::from_str(&item.sku),
                JsValue::from_str(&item.title),
                JsValue::from_f64(item.quantity as f64),
                JsValue::from_f64(item.unit_price_minor as f64),
                JsValue::from_f64(item.line_total_minor as f64),
                JsValue::from_f64(if item.digital { 1.0 } else { 0.0 }),
                item.digital_asset_sha256.as_deref().map_or(JsValue::NULL, JsValue::from_str),
            ])?
            .run()
            .await?;
    }

    let success_url = format!("{origin}/cart?order={order_number}&status=pending");
    let cancel_url = format!("{origin}/cart?status=cancelled");

    let (session_id, redirect_url) = match provider_kind {
        ProviderKind::Stripe => {
            let Some(key) = secret(env, "STRIPE_SECRET_KEY")
                .filter(|k| validate_stripe_key(k, mode))
            else {
                return json_response(503, &error_body("payment_provider_not_configured"));
            };
            let form = StripeProvider::build_checkout_form(StripeCheckoutParams {
                order_id: &order_id,
                tenant_slug: &tenant,
                currency: &quote.currency,
                charge_total_minor: quote.total_minor,
                customer_email: &customer_email,
                success_url: &success_url,
                cancel_url: &cancel_url,
                stripe_tax_enabled: tax_config(env).stripe_tax_enabled,
            });
            let Some(resp) = provider_post_json_or_form(
                "https://api.stripe.com/v1/checkout/sessions",
                &format!("Bearer {key}"),
                "application/x-www-form-urlencoded",
                form,
                Some(("Stripe-Version", STRIPE_API_VERSION)),
            )
            .await
            else {
                return json_response(502, &error_body("payment_provider_error"));
            };
            let (Some(sid), Some(url)) = (
                resp.get("id").and_then(Value::as_str),
                resp.get("url").and_then(Value::as_str),
            ) else {
                return json_response(502, &error_body("payment_provider_error"));
            };
            (sid.to_string(), url.to_string())
        }
        ProviderKind::PayPal => {
            let (Some(cid), Some(csec)) = (
                secret(env, "PAYPAL_CLIENT_ID"),
                secret(env, "PAYPAL_CLIENT_SECRET"),
            ) else {
                return json_response(503, &error_body("payment_provider_not_configured"));
            };
            let pp = PayPalProvider { mode };
            let creds = crate::visitor_auth::oauth::base64url_encode(format!("{cid}:{csec}").as_bytes());
            let Some(tok_resp) = provider_post_json_or_form(
                &format!("{}/v1/oauth2/token", pp.api_base()),
                &format!("Basic {creds}"),
                "application/x-www-form-urlencoded",
                "grant_type=client_credentials".to_string(),
                None,
            )
            .await
            else {
                return json_response(502, &error_body("payment_provider_error"));
            };
            let Some(access_tok) = tok_resp.get("access_token").and_then(Value::as_str) else {
                return json_response(502, &error_body("payment_provider_error"));
            };
            let payload = PayPalProvider::build_order_payload(
                &order_id,
                &quote.currency,
                quote.total_minor,
                &success_url,
                &cancel_url,
            );
            let Some(ord_resp) = provider_post_json_or_form(
                &format!("{}/v2/checkout/orders", pp.api_base()),
                &format!("Bearer {access_tok}"),
                "application/json",
                payload.to_string(),
                None,
            )
            .await
            else {
                return json_response(502, &error_body("payment_provider_error"));
            };
            let (Some(sid), Some(approve)) = (
                ord_resp.get("id").and_then(Value::as_str),
                PayPalProvider::extract_approve_url(&ord_resp),
            ) else {
                return json_response(502, &error_body("payment_provider_error"));
            };
            (sid.to_string(), approve)
        }
    };

    let _ = db
        .prepare(sql::ORDER_SET_SESSION)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(&order_id),
            JsValue::from_str(&session_id),
            JsValue::from_str(&now_txt),
        ])?
        .run()
        .await;
    let _ = db
        .prepare(sql::CART_CLEAR_ITEMS)
        .bind(&[JsValue::from_str(&tenant), JsValue::from_str(&cart.id)])?
        .run()
        .await;

    // For PayPal, return a clean 200 OK HTML handoff page with a top-level GET link
    // so `form-action 'self' https://checkout.stripe.com` never blocks PayPal while
    // keeping site-wide CSP hardened (#134).
    if provider_kind == ProviderKind::PayPal {
        let escaped = redirect_url
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let html = format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
             <title>Continue to PayPal</title></head>\
             <body><a class=\"skip-link\" href=\"#main\">Skip to main content</a>\
             <header><p>Hosted checkout</p></header>\
             <main id=\"main\" tabindex=\"-1\"><h1>Continue to PayPal</h1>\
             <p>Order {order_number} is ready. Complete payment on PayPal's hosted page.</p>\
             <p><a class=\"sws-button\" href=\"{escaped}\">Continue to PayPal</a></p></main>\
             <footer><p>No card data touches Solo.</p></footer></body></html>"
        );
        let resp = Response::from_html(html)?;
        resp.headers().set("Cache-Control", API_CACHE_CONTROL)?;
        return Ok(resp);
    }

    redirect_with_cookie(&redirect_url, None)
}

async fn apply_verified_webhook(
    env: &Env,
    tenant: &str,
    provider: ProviderKind,
    ev: &VerifiedWebhookEvent,
) -> Result<()> {
    let db = env.d1("DB")?;
    let now_s = now_secs();
    let now_txt = utc_text(now_s);

    // Atomic webhook idempotency claim.
    let claimed = db
        .prepare(sql::WEBHOOK_CLAIM_EVENT)
        .bind(&[
            JsValue::from_str(tenant),
            JsValue::from_str(provider.as_str()),
            JsValue::from_str(&ev.event_id),
            JsValue::from_str(&ev.event_type),
            JsValue::from_str(&now_txt),
        ])?
        .first::<Value>(None)
        .await?;
    if claimed.is_none() {
        return Ok(());
    }

    let Some(order_id) = ev.order_id.as_deref() else {
        return Ok(());
    };
    if crate::bookings::payments::is_booking_ref(order_id) {
        return crate::bookings::payments::wasm::apply_booking_webhook(env, tenant, order_id, ev)
            .await;
    }
    let new_status = match ev.kind {
        VerifiedEventKind::PaymentSucceeded => "paid",
        VerifiedEventKind::PaymentFailed => "failed",
        VerifiedEventKind::Refunded => "refunded",
        VerifiedEventKind::Ignored => return Ok(()),
    };
    db.prepare(sql::ORDER_MARK_STATUS)
        .bind(&[
            JsValue::from_str(tenant),
            JsValue::from_str(order_id),
            JsValue::from_str(new_status),
            ev.provider_payment_id.as_deref().map_or(JsValue::NULL, JsValue::from_str),
            JsValue::from_str(&now_txt),
        ])?
        .run()
        .await?;

    if ev.kind != VerifiedEventKind::PaymentSucceeded {
        return Ok(());
    }

    let Some(order) = db
        .prepare(sql::ORDER_GET)
        .bind(&[JsValue::from_str(tenant), JsValue::from_str(order_id)])?
        .first::<OrderRow>(None)
        .await?
    else {
        return Ok(());
    };
    let items: Vec<OrderItemRow> = db
        .prepare(sql::ORDER_LIST_ITEMS)
        .bind(&[JsValue::from_str(tenant), JsValue::from_str(order_id)])?
        .all()
        .await?
        .results()?;

    let dec_lines: Vec<DecrementLine> = items
        .iter()
        .map(|it| DecrementLine {
            sku: it.variant_sku.clone(),
            qty: it.quantity as i64,
        })
        .collect();
    if !dec_lines.is_empty() {
        let _ = inventory::wasm::decrement_on_verified_payment(env, tenant, &ev.event_id, &dec_lines).await;
    }
    if let Some(promo) = order.promo_code.as_deref() {
        let _ = db
            .prepare(sql::DISCOUNT_REDEEM)
            .bind(&[JsValue::from_str(tenant), JsValue::from_str(promo)])?
            .first::<Value>(None)
            .await;
    }
    if let Some(gc_id) = order.gift_card_id.as_deref()
        && order.gift_card_minor > 0.0
    {
        let _ = db
            .prepare(sql::GIFT_CARD_REDEEM_ATOMIC)
            .bind(&[
                JsValue::from_str(tenant),
                JsValue::from_str(gc_id),
                JsValue::from_str(order_id),
                JsValue::from_f64(order.gift_card_minor),
                JsValue::from_str(&ev.event_id),
                JsValue::from_str(&now_txt),
            ])?
            .first::<Value>(None)
            .await;
    }

    let exp_txt = utc_text(now_s + DEFAULT_DOWNLOAD_TTL_SECS);
    for it in items {
        if it.digital as i64 != 0
            && let Some(sha) = it.digital_asset_sha256.as_deref()
        {
            let ent_id = format!("ent_{}", random_hex(12)?);
            let _ = db
                .prepare(sql::DIGITAL_INSERT)
                .bind(&[
                    JsValue::from_str(tenant),
                    JsValue::from_str(&ent_id),
                    JsValue::from_str(order_id),
                    JsValue::from_str(&it.variant_sku),
                    JsValue::from_str(sha),
                    JsValue::from_str(&safe_filename(&it.title)),
                    JsValue::from_f64(DEFAULT_MAX_DOWNLOADS as f64),
                    JsValue::from_str(&exp_txt),
                    JsValue::from_str(&now_txt),
                ])?
                .run()
                .await;
        }
    }
    Ok(())
}

/// `POST /api/webhooks/stripe`
pub async fn handle_stripe_webhook(req: &mut Request, env: &Env) -> Result<Response> {
    let Some(whsec) = secret(env, "STRIPE_WEBHOOK_SECRET") else {
        return json_response(503, &error_body("webhook_not_configured"));
    };
    let sig_hdr = req.headers().get("Stripe-Signature")?;
    let Some(body) = read_bounded(req.stream()?, MAX_BODY_BYTES).await else {
        return json_response(413, &error_body("body_too_large"));
    };
    let mode = ProviderMode::parse(var(env, "COMMERCE_PAYMENT_MODE").as_deref());
    let stripe = StripeProvider { mode };
    let hdrs = WebhookHeaders {
        stripe_signature: sig_hdr,
        paypal_transmission_id: None,
        paypal_transmission_time: None,
        paypal_transmission_sig: None,
        paypal_cert_url: None,
        paypal_auth_algo: None,
        paypal_hmac_sig: None,
    };
    let Ok(ev) = stripe.verify_webhook(&hdrs, &body, &whsec, now_secs()) else {
        return json_response(400, &error_body("invalid_webhook_signature"));
    };
    let tenant = tenant_slug(env);
    apply_verified_webhook(env, &tenant, ProviderKind::Stripe, &ev).await?;
    json_response(200, &json!({ "ok": true }))
}

/// `POST /api/webhooks/paypal`
pub async fn handle_paypal_webhook(req: &mut Request, env: &Env) -> Result<Response> {
    let hmac_secret = secret(env, "PAYPAL_WEBHOOK_SECRET");
    let mode = ProviderMode::parse(var(env, "COMMERCE_PAYMENT_MODE").as_deref());
    let pp = PayPalProvider { mode };
    let hdrs = WebhookHeaders {
        stripe_signature: None,
        paypal_transmission_id: req.headers().get("PAYPAL-TRANSMISSION-ID")?,
        paypal_transmission_time: req.headers().get("PAYPAL-TRANSMISSION-TIME")?,
        paypal_transmission_sig: req.headers().get("PAYPAL-TRANSMISSION-SIG")?,
        paypal_cert_url: req.headers().get("PAYPAL-CERT-URL")?,
        paypal_auth_algo: req.headers().get("PAYPAL-AUTH-ALGO")?,
        paypal_hmac_sig: req.headers().get("X-PayPal-Hmac-Sha256")?,
    };
    let Some(body) = read_bounded(req.stream()?, MAX_BODY_BYTES).await else {
        return json_response(413, &error_body("body_too_large"));
    };
    let ev = if let Some(sec) = hmac_secret.as_deref()
        && hdrs.paypal_hmac_sig.is_some()
    {
        match pp.verify_webhook(&hdrs, &body, sec, now_secs()) {
            Ok(e) => e,
            Err(_) => return json_response(400, &error_body("invalid_webhook_signature")),
        }
    } else if let (Some(wh_id), Some(cid), Some(csec)) = (
        var(env, "PAYPAL_WEBHOOK_ID"),
        secret(env, "PAYPAL_CLIENT_ID"),
        secret(env, "PAYPAL_CLIENT_SECRET"),
    ) {
        let Ok(event_json) = serde_json::from_slice::<Value>(&body) else {
            return json_response(400, &error_body("malformed_payload"));
        };
        let Some(verify_body) = PayPalProvider::build_verify_webhook_body(&hdrs, &wh_id, &event_json)
        else {
            return json_response(400, &error_body("invalid_webhook_signature"));
        };
        let creds = crate::visitor_auth::oauth::base64url_encode(format!("{cid}:{csec}").as_bytes());
        let Some(tok_resp) = provider_post_json_or_form(
            &format!("{}/v1/oauth2/token", pp.api_base()),
            &format!("Basic {creds}"),
            "application/x-www-form-urlencoded",
            "grant_type=client_credentials".into(),
            None,
        )
        .await
        else {
            return json_response(502, &error_body("webhook_verify_failed"));
        };
        let Some(access_tok) = tok_resp.get("access_token").and_then(Value::as_str) else {
            return json_response(502, &error_body("webhook_verify_failed"));
        };
        let Some(ver_resp) = provider_post_json_or_form(
            &format!("{}/v1/notifications/verify-webhook-signature", pp.api_base()),
            &format!("Bearer {access_tok}"),
            "application/json",
            verify_body.to_string(),
            None,
        )
        .await
        else {
            return json_response(400, &error_body("invalid_webhook_signature"));
        };
        if ver_resp.get("verification_status").and_then(Value::as_str) != Some("SUCCESS") {
            return json_response(400, &error_body("invalid_webhook_signature"));
        }
        match parse_paypal_event(&body) {
            Ok(e) => e,
            Err(_) => return json_response(400, &error_body("malformed_payload")),
        }
    } else {
        return json_response(503, &error_body("webhook_not_configured"));
    };
    let tenant = tenant_slug(env);
    apply_verified_webhook(env, &tenant, ProviderKind::PayPal, &ev).await?;
    json_response(200, &json!({ "ok": true }))
}

/// `GET /api/commerce/downloads/{entitlement_id}?exp=<unix>&sig=<hex>`
pub async fn handle_digital_download(
    req: &Request,
    env: &Env,
    entitlement_id: &str,
) -> Result<Response> {
    let Some(dl_secret) = secret(env, "DIGITAL_DOWNLOAD_SECRET") else {
        return json_response(503, &error_body("digital_downloads_not_configured"));
    };
    let url = req.url()?;
    let exp = url
        .query_pairs()
        .find(|(k, _)| k == "exp")
        .and_then(|(_, v)| v.parse::<u64>().ok())
        .unwrap_or(0);
    let sig = url
        .query_pairs()
        .find(|(k, _)| k == "sig")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    let now_s = now_secs();
    if exp == 0 || now_s > exp || sig.len() != 64 {
        return json_response(403, &error_body("invalid_or_expired_link"));
    }
    let tenant = tenant_slug(env);
    let now_txt = utc_text(now_s);
    let db = env.d1("DB")?;

    // Peek entitlement metadata to verify signature before consuming a download slot.
    #[derive(Deserialize)]
    struct PeekRow {
        asset_sha256: String,
    }
    let Some(peek) = db
        .prepare(sql::DIGITAL_PEEK)
        .bind(&[JsValue::from_str(&tenant), JsValue::from_str(entitlement_id)])?
        .first::<PeekRow>(None)
        .await?
    else {
        return json_response(404, &error_body("download_not_found"));
    };
    if !verify_download_signature(&dl_secret, &tenant, entitlement_id, &peek.asset_sha256, exp, &sig, now_s) {
        return json_response(403, &error_body("invalid_or_expired_link"));
    }

    // Atomically consume 1 download slot.
    let Some(ent) = db
        .prepare(sql::DIGITAL_CONSUME)
        .bind(&[
            JsValue::from_str(&tenant),
            JsValue::from_str(entitlement_id),
            JsValue::from_str(&now_txt),
        ])?
        .first::<ConsumedEntitlementRow>(None)
        .await?
    else {
        return json_response(403, &error_body("download_limit_exceeded"));
    };

    // Private R2 bucket ONLY (never public static ASSETS).
    let bucket = match env.bucket("DIGITAL_ASSETS") {
        Ok(b) => b,
        Err(_) => {
            console_error!("DIGITAL_ASSETS R2 binding missing");
            return json_response(503, &error_body("digital_storage_unavailable"));
        }
    };
    let Some(obj) = bucket.get(&ent.asset_sha256).execute().await? else {
        return json_response(404, &error_body("asset_not_found"));
    };
    let Some(body) = obj.body() else {
        return json_response(404, &error_body("asset_not_found"));
    };
    let bytes = body.bytes().await?;
    let resp = Response::from_bytes(bytes)?;
    let fname = safe_filename(&ent.filename);
    resp.headers()
        .set("Content-Disposition", &format!("attachment; filename=\"{fname}\""))?;
    resp.headers().set("Cache-Control", "private, no-store")?;
    resp.headers().set("X-Content-Type-Options", "nosniff")?;
    Ok(resp)
}
