//! Abandoned-cart recovery helpers with CAN-SPAM consent & suppression (`#143`).
//!
//! Recovery emails go ONLY through a BYO provider (`RESEND_API_KEY` + `RESEND_FROM`),
//! require explicit prior consent, are strictly frequency-capped, and NEVER email
//! or re-subscribe contacts marked `unsubscribed`.

use serde_json::{Value, json};

use crate::visitor_auth::cookie::ct_eq;

pub const MAX_RECOVERY_SENDS: i64 = 1;
pub const ABANDON_AFTER_SECS: u64 = 3600; // 1 hour
pub const MIN_RESEND_INTERVAL_SECS: u64 = 86_400; // 24 hours

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryCandidate {
    pub consent_given: bool,
    pub unsubscribed: bool,
    pub newsletter_unsubscribed: bool,
    pub sent_count: i64,
    pub updated_at_secs: u64,
    pub last_sent_at_secs: Option<u64>,
}

/// Pure eligibility gate enforcing consent, unsubscribe suppression, and frequency cap.
pub fn is_eligible_for_recovery(c: &RecoveryCandidate, now_secs: u64) -> bool {
    if !c.consent_given || c.unsubscribed || c.newsletter_unsubscribed {
        return false;
    }
    if c.sent_count >= MAX_RECOVERY_SENDS {
        return false;
    }
    if now_secs.saturating_sub(c.updated_at_secs) < ABANDON_AFTER_SECS {
        return false;
    }
    if let Some(last) = c.last_sent_at_secs
        && now_secs.saturating_sub(last) < MIN_RESEND_INTERVAL_SECS
    {
        return false;
    }
    true
}

/// Generate signed HMAC-SHA256 unsubscribe token for a recovery cart.
pub fn sign_unsubscribe_token(secret: &str, tenant_slug: &str, cart_id: &str) -> String {
    let msg = format!("recovery-unsub\n{tenant_slug}\n{cart_id}");
    sws_assets::hash::hmac_sha256_hex(secret.as_bytes(), msg.as_bytes())
}

/// Constant-time verification of a recovery unsubscribe token.
pub fn verify_unsubscribe_token(
    secret: &str,
    tenant_slug: &str,
    cart_id: &str,
    provided_token: &str,
) -> bool {
    if secret.is_empty() || provided_token.len() != 64 {
        return false;
    }
    let expected = sign_unsubscribe_token(secret, tenant_slug, cart_id);
    ct_eq(
        expected.as_bytes(),
        provided_token.to_ascii_lowercase().as_bytes(),
    )
}

/// Build BYO Resend payload for an abandoned-cart reminder with unsubscribe link.
pub fn build_recovery_email_payload(
    from: &str,
    to: &str,
    cart_url: &str,
    unsubscribe_url: &str,
) -> Value {
    let text = format!(
        "You left items in your cart.\n\nReturn to your cart: {cart_url}\n\n\
         To stop receiving cart reminders, unsubscribe here: {unsubscribe_url}"
    );
    json!({
        "from": from,
        "to": [to],
        "subject": "You left items in your cart",
        "text": text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_consent_unsubscribe_and_frequency_cap() {
        let base = RecoveryCandidate {
            consent_given: true,
            unsubscribed: false,
            newsletter_unsubscribed: false,
            sent_count: 0,
            updated_at_secs: 1000,
            last_sent_at_secs: None,
        };
        assert!(is_eligible_for_recovery(&base, 5000));
        assert!(!is_eligible_for_recovery(&base, 2000)); // too soon
        assert!(!is_eligible_for_recovery(
            &RecoveryCandidate { consent_given: false, ..base.clone() },
            5000
        ));
        assert!(!is_eligible_for_recovery(
            &RecoveryCandidate { unsubscribed: true, ..base.clone() },
            5000
        ));
        assert!(!is_eligible_for_recovery(
            &RecoveryCandidate { newsletter_unsubscribed: true, ..base.clone() },
            5000
        ));
        assert!(!is_eligible_for_recovery(
            &RecoveryCandidate { sent_count: 1, ..base.clone() },
            5000
        ));

        let tok = sign_unsubscribe_token("sec", "shop", "cart_1");
        assert!(verify_unsubscribe_token("sec", "shop", "cart_1", &tok));
        assert!(!verify_unsubscribe_token("sec", "shop", "cart_2", &tok));
    }
}
