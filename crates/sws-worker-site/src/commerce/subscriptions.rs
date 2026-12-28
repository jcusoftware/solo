//! Stripe Billing recurring subscriptions and self-serve customer portal (`#140`).
//!
//! No card data touches Solo. Subscription state is driven ONLY by verified
//! Stripe webhooks; keys are strictly separated between test and live modes.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::payments::ProviderMode;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionWebhookUpdate {
    pub stripe_subscription_id: String,
    pub stripe_customer_id: Option<String>,
    pub visitor_id: Option<String>,
    pub customer_email: Option<String>,
    pub plan_sku: Option<String>,
    pub status: String,
    pub cancel_at_period_end: bool,
    pub current_period_end: Option<String>,
}

/// Build form-encoded body for `POST /v1/checkout/sessions` (`mode=subscription`).
pub fn build_subscription_checkout_form(
    price_id: &str,
    plan_sku: &str,
    tenant_slug: &str,
    visitor_id: Option<&str>,
    customer_email: &str,
    success_url: &str,
    cancel_url: &str,
) -> String {
    let mut pairs = vec![
        ("mode".to_string(), "subscription".to_string()),
        ("customer_email".to_string(), customer_email.to_string()),
        ("success_url".to_string(), success_url.to_string()),
        ("cancel_url".to_string(), cancel_url.to_string()),
        ("line_items[0][price]".to_string(), price_id.to_string()),
        ("line_items[0][quantity]".to_string(), "1".to_string()),
        ("subscription_data[metadata][tenant_slug]".to_string(), tenant_slug.to_string()),
        ("subscription_data[metadata][plan_sku]".to_string(), plan_sku.to_string()),
    ];
    if let Some(vid) = visitor_id {
        pairs.push(("client_reference_id".to_string(), vid.to_string()));
        pairs.push(("subscription_data[metadata][visitor_id]".to_string(), vid.to_string()));
    }
    let refs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    crate::visitor_auth::oauth::form_encode_pairs(&refs)
}

/// Build form-encoded body for `POST /v1/billing_portal/sessions` (self-serve cancel/manage).
pub fn build_portal_session_form(stripe_customer_id: &str, return_url: &str) -> String {
    crate::visitor_auth::oauth::form_encode_pairs(&[
        ("customer", stripe_customer_id),
        ("return_url", return_url),
    ])
}

/// Validate a Stripe Billing subscription status string.
pub fn normalize_status(raw: &str) -> Option<&'static str> {
    match raw {
        "incomplete" => Some("incomplete"),
        "trialing" => Some("trialing"),
        "active" => Some("active"),
        "past_due" => Some("past_due"),
        "canceled" | "cancelled" => Some("canceled"),
        "unpaid" => Some("unpaid"),
        _ => None,
    }
}

/// Parse a verified Stripe subscription webhook event payload.
pub fn parse_subscription_webhook(body: &[u8]) -> Option<SubscriptionWebhookUpdate> {
    let val: Value = serde_json::from_slice(body).ok()?;
    let ev_type = val.get("type").and_then(Value::as_str)?;
    if !matches!(
        ev_type,
        "customer.subscription.created"
            | "customer.subscription.updated"
            | "customer.subscription.deleted"
            | "invoice.payment_failed"
    ) {
        return None;
    }
    let obj = val.get("data")?.get("object")?;
    if ev_type == "invoice.payment_failed" {
        let sub_id = obj.get("subscription").and_then(Value::as_str)?;
        return Some(SubscriptionWebhookUpdate {
            stripe_subscription_id: sub_id.to_string(),
            stripe_customer_id: obj.get("customer").and_then(Value::as_str).map(str::to_string),
            visitor_id: None,
            customer_email: obj.get("customer_email").and_then(Value::as_str).map(str::to_string),
            plan_sku: None,
            status: "past_due".to_string(),
            cancel_at_period_end: false,
            current_period_end: None,
        });
    }
    let sub_id = obj.get("id").and_then(Value::as_str)?;
    let status = if ev_type == "customer.subscription.deleted" {
        "canceled"
    } else {
        normalize_status(obj.get("status").and_then(Value::as_str)?)?
    };
    let meta = obj.get("metadata");
    let current_period_end = obj
        .get("current_period_end")
        .and_then(Value::as_u64)
        .map(sws_assets::time::utc_text);
    Some(SubscriptionWebhookUpdate {
        stripe_subscription_id: sub_id.to_string(),
        stripe_customer_id: obj.get("customer").and_then(Value::as_str).map(str::to_string),
        visitor_id: meta
            .and_then(|m| m.get("visitor_id"))
            .and_then(Value::as_str)
            .map(str::to_string),
        customer_email: meta
            .and_then(|m| m.get("customer_email"))
            .and_then(Value::as_str)
            .map(str::to_string),
        plan_sku: meta
            .and_then(|m| m.get("plan_sku"))
            .and_then(Value::as_str)
            .map(str::to_string),
        status: status.to_string(),
        cancel_at_period_end: obj
            .get("cancel_at_period_end")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        current_period_end,
    })
}

/// Ensure the configured Stripe mode and key match before starting Billing calls.
pub fn validate_billing_key(key: &str, mode: ProviderMode) -> bool {
    super::payments::validate_stripe_key(key, mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_subscription_and_portal_forms_and_parses_webhooks() {
        let form = build_subscription_checkout_form(
            "price_123",
            "CLUB-MONTHLY",
            "shop",
            Some("vi_1"),
            "member@example.com",
            "https://shop.example/account",
            "https://shop.example/shop",
        );
        assert!(form.contains("mode=subscription"));
        assert!(form.contains("line_items%5B0%5D%5Bprice%5D=price_123"));
        assert!(form.contains("client_reference_id=vi_1"));

        let portal = build_portal_session_form("cus_abc", "https://shop.example/account");
        assert!(portal.contains("customer=cus_abc"));

        let ev = br#"{"type":"customer.subscription.updated","data":{"object":{"id":"sub_1","customer":"cus_abc","status":"active","cancel_at_period_end":true,"current_period_end":1798761600,"metadata":{"visitor_id":"vi_1","plan_sku":"CLUB-MONTHLY"}}}}"#;
        let parsed = parse_subscription_webhook(ev).expect("parse");
        assert_eq!(parsed.stripe_subscription_id, "sub_1");
        assert_eq!(parsed.status, "active");
        assert!(parsed.cancel_at_period_end);
        assert_eq!(parsed.visitor_id.as_deref(), Some("vi_1"));
    }
}
