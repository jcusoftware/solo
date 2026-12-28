//! Deposits, expiring slot holds, and Stripe/PayPal webhook reconciliation for bookings (`#149`).
//!
//! No card data ever touches Solo. Paid bookings create a `held` row with a
//! `hold_expires_at` deadline and redirect the visitor to a hosted checkout
//! session. Verified webhooks transition `held -> confirmed` (`paid`),
//! `held -> expired` (releasing the slot), or late payment after expiry to
//! `uncertain` (`paid`) for operator reconciliation.

use crate::commerce::payments::{ProviderKind, VerifiedEventKind};

/// Prefix identifying a booking deposit reference inside payment metadata.
pub const BOOKING_REF_PREFIX: &str = "bk_";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepositDecision {
    Free,
    DepositRequired {
        amount_cents: u64,
        currency: String,
        provider: ProviderKind,
        hold_minutes: u16,
    },
}

/// Pure deposit resolution helper (service override takes precedence over site default).
pub fn resolve_deposit(
    enabled: bool,
    amount_cents: u64,
    currency: &str,
    provider_raw: &str,
    hold_minutes: u16,
) -> Option<DepositDecision> {
    if !enabled || amount_cents == 0 {
        return Some(DepositDecision::Free);
    }
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let provider = ProviderKind::parse(provider_raw)?;
    let clamped_hold = hold_minutes.clamp(5, 60);
    Some(DepositDecision::DepositRequired {
        amount_cents,
        currency: currency.to_string(),
        provider,
        hold_minutes: clamped_hold,
    })
}

/// True when a payment webhook reference refers to a booking deposit (`bk_*`).
pub fn is_booking_ref(s: &str) -> bool {
    let bytes = s.as_bytes();
    s.starts_with(BOOKING_REF_PREFIX)
        && bytes.len() >= 6
        && bytes.len() <= 64
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookingWebhookOutcome {
    Confirm,
    Expire,
    LatePaymentUncertain,
    RefundCancel,
    NoOp,
}

/// Pure state-machine transition for verified payment webhooks carrying a `booking_ref`.
pub fn reconcile_booking_payment_event(
    current_status: &str,
    current_payment_status: &str,
    event_kind: &VerifiedEventKind,
) -> BookingWebhookOutcome {
    match event_kind {
        VerifiedEventKind::PaymentSucceeded => match (current_status, current_payment_status) {
            ("held", _) => BookingWebhookOutcome::Confirm,
            ("confirmed", "paid") => BookingWebhookOutcome::NoOp,
            ("expired", _) | ("cancelled", _) => BookingWebhookOutcome::LatePaymentUncertain,
            ("pending", _) => BookingWebhookOutcome::Confirm,
            _ => BookingWebhookOutcome::NoOp,
        },
        VerifiedEventKind::PaymentFailed => match current_status {
            "held" => BookingWebhookOutcome::Expire,
            _ => BookingWebhookOutcome::NoOp,
        },
        VerifiedEventKind::Refunded => match current_payment_status {
            "refunded" => BookingWebhookOutcome::NoOp,
            "paid" => BookingWebhookOutcome::RefundCancel,
            _ => BookingWebhookOutcome::NoOp,
        },
        VerifiedEventKind::Ignored => BookingWebhookOutcome::NoOp,
    }
}

#[cfg(target_arch = "wasm32")]
pub mod wasm {
    use serde::Deserialize;
    use serde_json::json;
    use sws_security::validate::iso8601_utc;
    use sws_security::worker_utils::{secret, var};
    use worker::{D1Database, Env, Fetch, Headers, Method, Request, RequestInit, Result, Url};
    use worker::wasm_bindgen::JsValue;

    use super::{BookingWebhookOutcome, reconcile_booking_payment_event};
    use crate::bookings::sql;
    use crate::commerce::payments::{
        PayPalProvider, ProviderKind, ProviderMode, STRIPE_API_VERSION, StripeCheckoutParams,
        StripeProvider, VerifiedEventKind, VerifiedWebhookEvent, validate_stripe_key,
    };

    #[derive(Deserialize)]
    struct BookingPaymentRow {
        id: i64,
        guest_email: String,
        start_utc: String,
        status: String,
        payment_status: String,
    }

    pub struct DepositCheckoutReq<'a> {
        pub tenant: &'a str,
        pub booking_ref: &'a str,
        pub guest_email: &'a str,
        pub amount_cents: u64,
        pub currency: &'a str,
        pub provider: ProviderKind,
        pub origin: &'a str,
    }

    pub async fn create_deposit_checkout(
        env: &Env,
        p: DepositCheckoutReq<'_>,
    ) -> std::result::Result<(String, String), &'static str> {
        let DepositCheckoutReq {
            tenant,
            booking_ref,
            guest_email,
            amount_cents,
            currency,
            provider,
            origin,
        } = p;
        let mode = ProviderMode::parse(var(env, "COMMERCE_PAYMENT_MODE").as_deref());
        let success_url = format!("{origin}/book?status=paid&ref={booking_ref}");
        let cancel_url = format!("{origin}/book?status=cancelled&ref={booking_ref}");

        match provider {
            ProviderKind::Stripe => {
                let Some(api_key) = secret(env, "STRIPE_SECRET_KEY") else {
                    return Err("stripe_not_configured");
                };
                if !validate_stripe_key(&api_key, mode) {
                    return Err("stripe_key_mode_mismatch");
                }
                let form = StripeProvider::build_checkout_form(StripeCheckoutParams {
                    order_id: booking_ref,
                    tenant_slug: tenant,
                    currency,
                    charge_total_minor: amount_cents as i64,
                    customer_email: guest_email,
                    success_url: &success_url,
                    cancel_url: &cancel_url,
                    stripe_tax_enabled: false,
                });
                let headers = Headers::new();
                let _ = headers.set("Authorization", &format!("Bearer {api_key}"));
                let _ = headers.set("Content-Type", "application/x-www-form-urlencoded");
                let _ = headers.set("Stripe-Version", STRIPE_API_VERSION);
                let mut init = RequestInit::new();
                init.with_method(Method::Post)
                    .with_headers(headers)
                    .with_body(Some(JsValue::from_str(&form)));
                let req = Request::new_with_init("https://api.stripe.com/v1/checkout/sessions", &init)
                    .map_err(|_| "stripe_request_error")?;
                let mut resp = Fetch::Request(req)
                    .send()
                    .await
                    .map_err(|_| "stripe_network_error")?;
                if resp.status_code() < 200 || resp.status_code() >= 300 {
                    return Err("stripe_session_failed");
                }
                let body: serde_json::Value =
                    resp.json().await.map_err(|_| "stripe_bad_response")?;
                let id = body
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or("stripe_missing_id")?;
                let url = body
                    .get("url")
                    .and_then(|v| v.as_str())
                    .ok_or("stripe_missing_url")?;
                Ok((id.to_string(), url.to_string()))
            }
            ProviderKind::PayPal => {
                let (Some(client_id), Some(client_secret)) = (
                    secret(env, "PAYPAL_CLIENT_ID"),
                    secret(env, "PAYPAL_CLIENT_SECRET"),
                ) else {
                    return Err("paypal_not_configured");
                };
                let pp = PayPalProvider { mode };
                let token_url = format!("{}/v1/oauth2/token", pp.api_base());
                let basic_hdr = {
                    let scope = worker::js_sys::global();
                    let btoa = worker::js_sys::Reflect::get(&scope, &JsValue::from_str("btoa"))
                        .map_err(|_| "paypal_auth_error")?;
                    let func: worker::js_sys::Function =
                        worker::wasm_bindgen::JsCast::dyn_into(btoa)
                            .map_err(|_| "paypal_auth_error")?;
                    let encoded = func
                        .call1(&scope, &JsValue::from_str(&format!("{client_id}:{client_secret}")))
                        .map_err(|_| "paypal_auth_error")?
                        .as_string()
                        .ok_or("paypal_auth_error")?;
                    format!("Basic {encoded}")
                };
                let th = Headers::new();
                let _ = th.set("Authorization", &basic_hdr);
                let _ = th.set("Content-Type", "application/x-www-form-urlencoded");
                let mut tinit = RequestInit::new();
                tinit
                    .with_method(Method::Post)
                    .with_headers(th)
                    .with_body(Some(JsValue::from_str("grant_type=client_credentials")));
                let treq = Request::new_with_init(&token_url, &tinit)
                    .map_err(|_| "paypal_auth_error")?;
                let mut tresp = Fetch::Request(treq)
                    .send()
                    .await
                    .map_err(|_| "paypal_network_error")?;
                if tresp.status_code() < 200 || tresp.status_code() >= 300 {
                    return Err("paypal_auth_failed");
                }
                let tjson: serde_json::Value =
                    tresp.json().await.map_err(|_| "paypal_bad_response")?;
                let bearer = tjson
                    .get("access_token")
                    .and_then(|v| v.as_str())
                    .ok_or("paypal_missing_token")?;

                let payload = PayPalProvider::build_order_payload(
                    booking_ref,
                    currency,
                    amount_cents as i64,
                    &success_url,
                    &cancel_url,
                );
                let oh = Headers::new();
                let _ = oh.set("Authorization", &format!("Bearer {bearer}"));
                let _ = oh.set("Content-Type", "application/json");
                let order_url = format!("{}/v2/checkout/orders", pp.api_base());
                let mut oinit = RequestInit::new();
                oinit
                    .with_method(Method::Post)
                    .with_headers(oh)
                    .with_body(Some(JsValue::from_str(&payload.to_string())));
                let oreq = Request::new_with_init(&order_url, &oinit)
                    .map_err(|_| "paypal_request_error")?;
                let mut oresp = Fetch::Request(oreq)
                    .send()
                    .await
                    .map_err(|_| "paypal_network_error")?;
                if oresp.status_code() < 200 || oresp.status_code() >= 300 {
                    return Err("paypal_order_failed");
                }
                let ojson: serde_json::Value =
                    oresp.json().await.map_err(|_| "paypal_bad_response")?;
                let id = ojson
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or("paypal_missing_id")?;
                let approve = PayPalProvider::extract_approve_url(&ojson)
                    .ok_or("paypal_missing_approve_url")?;
                let parsed = Url::parse(&approve).map_err(|_| "paypal_bad_url")?;
                if parsed.scheme() != "https" {
                    return Err("paypal_bad_url");
                }
                Ok((id.to_string(), approve))
            }
        }
    }

    pub async fn expire_stale_holds(db: &D1Database, tenant: &str, now_secs: i64) -> Result<()> {
        db.prepare(sql::SQL_EXPIRE_STALE_HOLDS)
            .bind(&[tenant.into(), (now_secs as f64).into()])?
            .run()
            .await?;
        Ok(())
    }

    /// Reconcile a signature-verified Stripe or PayPal webhook event carrying a `bk_*` reference.
    pub async fn apply_booking_webhook(
        env: &Env,
        tenant: &str,
        booking_ref: &str,
        ev: &VerifiedWebhookEvent,
    ) -> Result<()> {
        let db = env.d1("DB")?;
        let now_secs = (worker::Date::now().as_millis() / 1000) as i64;
        let _ = expire_stale_holds(&db, tenant, now_secs).await;

        let Some(row) = db
            .prepare(
                "SELECT id, guest_email, start_utc, status, payment_status \
                 FROM bookings WHERE tenant_slug = ?1 AND booking_ref = ?2 LIMIT 1",
            )
            .bind(&[tenant.into(), booking_ref.into()])?
            .first::<BookingPaymentRow>(None)
            .await?
        else {
            return Ok(());
        };

        let outcome = reconcile_booking_payment_event(&row.status, &row.payment_status, &ev.kind);
        match outcome {
            BookingWebhookOutcome::Confirm => {
                db.prepare(
                    "UPDATE bookings SET status = 'confirmed', payment_status = 'paid' \
                     WHERE tenant_slug = ?1 AND id = ?2",
                )
                .bind(&[tenant.into(), JsValue::from_f64(row.id as f64)])?
                .run()
                .await?;
                let _ = db
                    .prepare(sql::SQL_ENQUEUE_SYNC_JOB)
                    .bind(&[
                        tenant.into(),
                        JsValue::from_f64(row.id as f64),
                        "google_calendar".into(),
                        "create".into(),
                    ])?
                    .run()
                    .await;
                if let Some(start_secs) = crate::timestamp::google_datetime_seconds(&row.start_utc) {
                    let _ = crate::bookings::reminders::wasm::schedule_for_booking(
                        &db,
                        tenant,
                        row.id,
                        &row.guest_email,
                        start_secs,
                        now_secs,
                        &[24, 2],
                    )
                    .await;
                }
            }
            BookingWebhookOutcome::Expire => {
                let pay_status = if ev.kind == VerifiedEventKind::PaymentFailed {
                    "failed"
                } else {
                    "expired"
                };
                db.prepare(
                    "UPDATE bookings SET status = 'expired', payment_status = ?3 \
                     WHERE tenant_slug = ?1 AND id = ?2 AND status = 'held'",
                )
                .bind(&[
                    tenant.into(),
                    JsValue::from_f64(row.id as f64),
                    pay_status.into(),
                ])?
                .run()
                .await?;
            }
            BookingWebhookOutcome::LatePaymentUncertain => {
                db.prepare(
                    "UPDATE bookings SET status = 'uncertain', payment_status = 'paid' \
                     WHERE tenant_slug = ?1 AND id = ?2",
                )
                .bind(&[tenant.into(), JsValue::from_f64(row.id as f64)])?
                .run()
                .await?;
                worker::console_error!("Late booking deposit requires review: {booking_ref}");
            }
            BookingWebhookOutcome::RefundCancel => {
                db.prepare(
                    "UPDATE bookings SET status = 'cancelled', payment_status = 'refunded' \
                     WHERE tenant_slug = ?1 AND id = ?2",
                )
                .bind(&[tenant.into(), JsValue::from_f64(row.id as f64)])?
                .run()
                .await?;
                let _ =
                    crate::bookings::reminders::wasm::cancel_for_booking(&db, tenant, row.id).await;
                let _ = db
                    .prepare(sql::SQL_ENQUEUE_SYNC_JOB)
                    .bind(&[
                        tenant.into(),
                        JsValue::from_f64(row.id as f64),
                        "google_calendar".into(),
                        "cancel".into(),
                    ])?
                    .run()
                    .await;
            }
            BookingWebhookOutcome::NoOp => {}
        }
        let _ = json!({ "ts": iso8601_utc(now_secs.max(0) as u64 * 1000) });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_deposit_and_validates_ref() {
        assert_eq!(resolve_deposit(false, 5000, "USD", "stripe", 15), Some(DepositDecision::Free));
        assert_eq!(
            resolve_deposit(true, 2500, "USD", "stripe", 99),
            Some(DepositDecision::DepositRequired {
                amount_cents: 2500,
                currency: "USD".into(),
                provider: ProviderKind::Stripe,
                hold_minutes: 60,
            })
        );
        assert_eq!(resolve_deposit(true, 2500, "usd", "stripe", 15), None);
        assert!(is_booking_ref("bk_abc123"));
        assert!(!is_booking_ref("ord_123"));
        assert!(!is_booking_ref("bk_"));
    }

    #[test]
    fn webhook_state_machine_handles_all_races() {
        assert_eq!(
            reconcile_booking_payment_event("held", "pending", &VerifiedEventKind::PaymentSucceeded),
            BookingWebhookOutcome::Confirm
        );
        assert_eq!(
            reconcile_booking_payment_event("confirmed", "paid", &VerifiedEventKind::PaymentSucceeded),
            BookingWebhookOutcome::NoOp
        );
        assert_eq!(
            reconcile_booking_payment_event("expired", "expired", &VerifiedEventKind::PaymentSucceeded),
            BookingWebhookOutcome::LatePaymentUncertain
        );
        assert_eq!(
            reconcile_booking_payment_event("held", "pending", &VerifiedEventKind::PaymentFailed),
            BookingWebhookOutcome::Expire
        );
        assert_eq!(
            reconcile_booking_payment_event("confirmed", "paid", &VerifiedEventKind::Refunded),
            BookingWebhookOutcome::RefundCancel
        );
        assert_eq!(
            reconcile_booking_payment_event("cancelled", "refunded", &VerifiedEventKind::Refunded),
            BookingWebhookOutcome::NoOp
        );
    }
}
