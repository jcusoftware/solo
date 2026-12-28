//! `PaymentProvider` trait with hosted Stripe Checkout (`#133`) and PayPal Orders v2 (`#134`).
//!
//! No card data ever touches Solo. All keys are secrets, test and live modes are
//! strictly separated, and order state transitions happen ONLY after verified webhooks.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::visitor_auth::cookie::ct_eq;

pub const STRIPE_WEBHOOK_TOLERANCE_SECS: u64 = 300;
pub const STRIPE_API_VERSION: &str = "2025-06-30.basil";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Stripe,
    PayPal,
}

impl ProviderKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "stripe" => Some(Self::Stripe),
            "paypal" => Some(Self::PayPal),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stripe => "stripe",
            Self::PayPal => "paypal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderMode {
    Test,
    Live,
}

impl ProviderMode {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("live") => Self::Live,
            _ => Self::Test,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Live => "live",
        }
    }
}

#[derive(Debug, Clone)]
pub struct WebhookHeaders {
    pub stripe_signature: Option<String>,
    pub paypal_transmission_id: Option<String>,
    pub paypal_transmission_time: Option<String>,
    pub paypal_transmission_sig: Option<String>,
    pub paypal_cert_url: Option<String>,
    pub paypal_auth_algo: Option<String>,
    pub paypal_hmac_sig: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifiedEventKind {
    PaymentSucceeded,
    PaymentFailed,
    Refunded,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedWebhookEvent {
    pub event_id: String,
    pub event_type: String,
    pub kind: VerifiedEventKind,
    pub order_id: Option<String>,
    pub provider_session_id: Option<String>,
    pub provider_payment_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookError {
    MissingSignature,
    InvalidSignature,
    TimestampOutOfRange,
    MalformedPayload,
}

/// Core payment provider trait (`#133`, `#134`).
pub trait PaymentProvider {
    fn kind(&self) -> ProviderKind;
    fn mode(&self) -> ProviderMode;
    fn verify_webhook(
        &self,
        headers: &WebhookHeaders,
        body: &[u8],
        secret: &str,
        now_secs: u64,
    ) -> Result<VerifiedWebhookEvent, WebhookError>;
}

/// Validate a Stripe secret key matches the declared mode (never mix test & live).
pub fn validate_stripe_key(key: &str, mode: ProviderMode) -> bool {
    match mode {
        ProviderMode::Test => key.starts_with("sk_test_") || key.starts_with("rk_test_"),
        ProviderMode::Live => key.starts_with("sk_live_") || key.starts_with("rk_live_"),
    }
}

/// Parse Stripe's `Stripe-Signature: t=...,v1=...` header and verify HMAC-SHA256.
pub fn verify_stripe_signature(
    header: &str,
    body: &[u8],
    secret: &str,
    now_secs: u64,
) -> Result<(), WebhookError> {
    if secret.is_empty() {
        return Err(WebhookError::MissingSignature);
    }
    let mut timestamp: Option<u64> = None;
    let mut v1_sigs: Vec<&str> = Vec::new();
    for part in header.split(',') {
        let Some((k, v)) = part.trim().split_once('=') else {
            continue;
        };
        match k {
            "t" => timestamp = v.parse::<u64>().ok(),
            "v1" if v.len() == 64 => v1_sigs.push(v),
            _ => {}
        }
    }
    let Some(ts) = timestamp else {
        return Err(WebhookError::MissingSignature);
    };
    if v1_sigs.is_empty() {
        return Err(WebhookError::MissingSignature);
    }
    if now_secs.abs_diff(ts) > STRIPE_WEBHOOK_TOLERANCE_SECS {
        return Err(WebhookError::TimestampOutOfRange);
    }
    let mut signed = Vec::with_capacity(body.len() + 32);
    signed.extend_from_slice(ts.to_string().as_bytes());
    signed.push(b'.');
    signed.extend_from_slice(body);
    let expected = sws_assets::hash::hmac_sha256_hex(secret.as_bytes(), &signed);
    if v1_sigs
        .iter()
        .any(|sig| ct_eq(expected.as_bytes(), sig.to_ascii_lowercase().as_bytes()))
    {
        Ok(())
    } else {
        Err(WebhookError::InvalidSignature)
    }
}

pub struct StripeProvider {
    pub mode: ProviderMode,
}

/// Parameters for creating a hosted Stripe Checkout session.
pub struct StripeCheckoutParams<'a> {
    pub order_id: &'a str,
    pub tenant_slug: &'a str,
    pub currency: &'a str,
    pub charge_total_minor: i64,
    pub customer_email: &'a str,
    pub success_url: &'a str,
    pub cancel_url: &'a str,
    pub stripe_tax_enabled: bool,
}

impl StripeProvider {
    /// Build form-encoded payload for `POST /v1/checkout/sessions`.
    pub fn build_checkout_form(p: StripeCheckoutParams<'_>) -> String {
        let StripeCheckoutParams {
            order_id,
            tenant_slug,
            currency,
            charge_total_minor,
            customer_email,
            success_url,
            cancel_url,
            stripe_tax_enabled,
        } = p;
        let mut pairs = vec![
            ("mode".to_string(), "payment".to_string()),
            ("client_reference_id".to_string(), order_id.to_string()),
            ("customer_email".to_string(), customer_email.to_string()),
            ("success_url".to_string(), success_url.to_string()),
            ("cancel_url".to_string(), cancel_url.to_string()),
            ("metadata[order_id]".to_string(), order_id.to_string()),
            ("metadata[tenant_slug]".to_string(), tenant_slug.to_string()),
            ("line_items[0][quantity]".to_string(), "1".to_string()),
            (
                "line_items[0][price_data][currency]".to_string(),
                currency.to_ascii_lowercase(),
            ),
            (
                "line_items[0][price_data][unit_amount]".to_string(),
                charge_total_minor.max(0).to_string(),
            ),
            (
                "line_items[0][price_data][product_data][name]".to_string(),
                format!("Order {order_id}"),
            ),
        ];
        if stripe_tax_enabled {
            pairs.push(("automatic_tax[enabled]".to_string(), "true".to_string()));
        }
        let refs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        crate::visitor_auth::oauth::form_encode_pairs(&refs)
    }
}

impl PaymentProvider for StripeProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Stripe
    }

    fn mode(&self) -> ProviderMode {
        self.mode
    }

    fn verify_webhook(
        &self,
        headers: &WebhookHeaders,
        body: &[u8],
        secret: &str,
        now_secs: u64,
    ) -> Result<VerifiedWebhookEvent, WebhookError> {
        let sig_hdr = headers
            .stripe_signature
            .as_deref()
            .ok_or(WebhookError::MissingSignature)?;
        verify_stripe_signature(sig_hdr, body, secret, now_secs)?;
        let val: Value = serde_json::from_slice(body).map_err(|_| WebhookError::MalformedPayload)?;
        let event_id = val
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or(WebhookError::MalformedPayload)?
            .to_string();
        let event_type = val
            .get("type")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or(WebhookError::MalformedPayload)?
            .to_string();
        let obj = val.get("data").and_then(|d| d.get("object"));
        let order_id = obj
            .and_then(|o| o.get("client_reference_id"))
            .and_then(Value::as_str)
            .or_else(|| {
                obj.and_then(|o| o.get("metadata"))
                    .and_then(|m| m.get("order_id"))
                    .and_then(Value::as_str)
            })
            .map(str::to_string);
        let provider_session_id = obj
            .and_then(|o| o.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let provider_payment_id = obj
            .and_then(|o| o.get("payment_intent"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let kind = match event_type.as_str() {
            "checkout.session.completed" | "checkout.session.async_payment_succeeded" => {
                VerifiedEventKind::PaymentSucceeded
            }
            "checkout.session.async_payment_failed"
            | "checkout.session.expired"
            | "payment_intent.payment_failed" => {
                VerifiedEventKind::PaymentFailed
            }
            "charge.refunded" => VerifiedEventKind::Refunded,
            _ => VerifiedEventKind::Ignored,
        };
        Ok(VerifiedWebhookEvent {
            event_id,
            event_type,
            kind,
            order_id,
            provider_session_id,
            provider_payment_id,
        })
    }
}

pub struct PayPalProvider {
    pub mode: ProviderMode,
}

impl PayPalProvider {
    pub const fn api_base(&self) -> &'static str {
        match self.mode {
            ProviderMode::Test => "https://api-m.sandbox.paypal.com",
            ProviderMode::Live => "https://api-m.paypal.com",
        }
    }

    /// Build PayPal Orders v2 JSON payload (`POST /v2/checkout/orders`).
    pub fn build_order_payload(
        order_id: &str,
        currency: &str,
        charge_total_minor: i64,
        success_url: &str,
        cancel_url: &str,
    ) -> Value {
        let abs = charge_total_minor.max(0) as u64;
        let value = format!("{}.{:02}", abs / 100, abs % 100);
        json!({
            "intent": "CAPTURE",
            "purchase_units": [{
                "reference_id": order_id,
                "custom_id": order_id,
                "amount": {
                    "currency_code": currency.to_ascii_uppercase(),
                    "value": value,
                }
            }],
            "application_context": {
                "return_url": success_url,
                "cancel_url": cancel_url,
                "user_action": "PAY_NOW"
            }
        })
    }

    /// Parse the hosted `approve` redirect URL from a PayPal Orders v2 response.
    pub fn extract_approve_url(resp: &Value) -> Option<String> {
        resp.get("links")?
            .as_array()?
            .iter()
            .find(|l| l.get("rel").and_then(Value::as_str) == Some("approve"))?
            .get("href")?
            .as_str()
            .filter(|u| u.starts_with("https://"))
            .map(str::to_string)
    }

    /// Build PayPal `/v1/notifications/verify-webhook-signature` request body.
    pub fn build_verify_webhook_body(
        headers: &WebhookHeaders,
        webhook_id: &str,
        event: &Value,
    ) -> Option<Value> {
        Some(json!({
            "transmission_id": headers.paypal_transmission_id.as_ref()?,
            "transmission_time": headers.paypal_transmission_time.as_ref()?,
            "cert_url": headers.paypal_cert_url.as_ref()?,
            "auth_algo": headers.paypal_auth_algo.as_ref()?,
            "transmission_sig": headers.paypal_transmission_sig.as_ref()?,
            "webhook_id": webhook_id,
            "webhook_event": event,
        }))
    }
}

impl PaymentProvider for PayPalProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::PayPal
    }

    fn mode(&self) -> ProviderMode {
        self.mode
    }

    /// Verifies PayPal webhook using HMAC shared-secret mode when `PAYPAL_HMAC_SIG`
    /// is supplied (deterministic offline/test verification). Live PayPal webhooks
    /// additionally call `/v1/notifications/verify-webhook-signature` in `http.rs`.
    fn verify_webhook(
        &self,
        headers: &WebhookHeaders,
        body: &[u8],
        secret: &str,
        _now_secs: u64,
    ) -> Result<VerifiedWebhookEvent, WebhookError> {
        let sig = headers
            .paypal_hmac_sig
            .as_deref()
            .ok_or(WebhookError::MissingSignature)?;
        if secret.is_empty() || sig.len() != 64 {
            return Err(WebhookError::InvalidSignature);
        }
        let expected = sws_assets::hash::hmac_sha256_hex(secret.as_bytes(), body);
        if !ct_eq(expected.as_bytes(), sig.to_ascii_lowercase().as_bytes()) {
            return Err(WebhookError::InvalidSignature);
        }
        parse_paypal_event(body)
    }
}

/// Parse a verified PayPal webhook event JSON body into [`VerifiedWebhookEvent`].
pub fn parse_paypal_event(body: &[u8]) -> Result<VerifiedWebhookEvent, WebhookError> {
    let val: Value = serde_json::from_slice(body).map_err(|_| WebhookError::MalformedPayload)?;
    let event_id = val
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(WebhookError::MalformedPayload)?
        .to_string();
    let event_type = val
        .get("event_type")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(WebhookError::MalformedPayload)?
        .to_string();
    let res = val.get("resource");
    let order_id = res
        .and_then(|r| r.get("custom_id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let provider_payment_id = res
        .and_then(|r| r.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let kind = match event_type.as_str() {
        "PAYMENT.CAPTURE.COMPLETED" | "CHECKOUT.ORDER.APPROVED" => {
            VerifiedEventKind::PaymentSucceeded
        }
        "PAYMENT.CAPTURE.DENIED" | "CHECKOUT.ORDER.VOIDED" => VerifiedEventKind::PaymentFailed,
        "PAYMENT.CAPTURE.REFUNDED" => VerifiedEventKind::Refunded,
        _ => VerifiedEventKind::Ignored,
    };
    Ok(VerifiedWebhookEvent {
        event_id,
        event_type,
        kind,
        order_id,
        provider_session_id: provider_payment_id.clone(),
        provider_payment_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_headers() -> WebhookHeaders {
        WebhookHeaders {
            stripe_signature: None,
            paypal_transmission_id: None,
            paypal_transmission_time: None,
            paypal_transmission_sig: None,
            paypal_cert_url: None,
            paypal_auth_algo: None,
            paypal_hmac_sig: None,
        }
    }

    #[test]
    fn stripe_key_mode_isolation_and_webhook_hmac() {
        assert!(validate_stripe_key("sk_test_123", ProviderMode::Test));
        assert!(!validate_stripe_key("sk_live_123", ProviderMode::Test));
        assert!(validate_stripe_key("sk_live_123", ProviderMode::Live));
        assert!(!validate_stripe_key("sk_test_123", ProviderMode::Live));

        let body = br#"{"id":"evt_1","type":"checkout.session.completed","data":{"object":{"id":"cs_1","client_reference_id":"ord_1","payment_intent":"pi_1"}}}"#;
        let ts = 1_700_000_000u64;
        let mut signed = format!("{ts}.").into_bytes();
        signed.extend_from_slice(body);
        let sig = sws_assets::hash::hmac_sha256_hex(b"whsec_test", &signed);

        let mut hdrs = empty_headers();
        hdrs.stripe_signature = Some(format!("t={ts},v1={sig}"));
        let stripe = StripeProvider { mode: ProviderMode::Test };
        let ev = stripe.verify_webhook(&hdrs, body, "whsec_test", ts + 10).expect("valid");
        assert_eq!(ev.event_id, "evt_1");
        assert_eq!(ev.order_id.as_deref(), Some("ord_1"));
        assert_eq!(ev.kind, VerifiedEventKind::PaymentSucceeded);

        // Stale timestamp rejected.
        assert_eq!(
            stripe.verify_webhook(&hdrs, body, "whsec_test", ts + 301),
            Err(WebhookError::TimestampOutOfRange)
        );
        // Wrong secret rejected.
        assert_eq!(
            stripe.verify_webhook(&hdrs, body, "whsec_wrong", ts + 10),
            Err(WebhookError::InvalidSignature)
        );
    }

    #[test]
    fn paypal_mode_urls_payload_and_webhook_verify() {
        let test_pp = PayPalProvider { mode: ProviderMode::Test };
        let live_pp = PayPalProvider { mode: ProviderMode::Live };
        assert!(test_pp.api_base().contains("sandbox"));
        assert!(!live_pp.api_base().contains("sandbox"));

        let payload = PayPalProvider::build_order_payload(
            "ord_9",
            "usd",
            2599,
            "https://shop.example/thanks",
            "https://shop.example/cart",
        );
        assert_eq!(payload["purchase_units"][0]["amount"]["value"], "25.99");
        assert_eq!(payload["purchase_units"][0]["amount"]["currency_code"], "USD");

        let body = br#"{"id":"WH-1","event_type":"PAYMENT.CAPTURE.COMPLETED","resource":{"id":"CAP-1","custom_id":"ord_9"}}"#;
        let sig = sws_assets::hash::hmac_sha256_hex(b"pp_secret", body);
        let mut hdrs = empty_headers();
        hdrs.paypal_hmac_sig = Some(sig);
        let ev = test_pp.verify_webhook(&hdrs, body, "pp_secret", 0).expect("valid");
        assert_eq!(ev.order_id.as_deref(), Some("ord_9"));
        assert_eq!(ev.kind, VerifiedEventKind::PaymentSucceeded);
    }
}
