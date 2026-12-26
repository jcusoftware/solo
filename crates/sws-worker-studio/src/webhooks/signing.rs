//! Webhook secret derivation, HMAC-SHA256 signing, replay verification, and retry policy.

use sws_assets::hash::hmac_sha256_hex;

use super::MAX_ATTEMPTS;
use crate::auth::secret::{WEBHOOK_SECRET_PREFIX, ct_eq};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome {
    Delivered,
    Retry,
    Dead,
}

/// Derive a per-endpoint signing secret from the master `WEBHOOK_SECRET_KEY`.
pub fn derive_signing_secret(
    master_key: &str,
    ws: &str,
    site: &str,
    endpoint_id: &str,
    salt_hex: &str,
) -> String {
    let msg = format!("{ws}\0{site}\0{endpoint_id}\0{salt_hex}");
    format!(
        "{WEBHOOK_SECRET_PREFIX}{}",
        hmac_sha256_hex(master_key.as_bytes(), msg.as_bytes())
    )
}

/// Build the `X-Sws-Signature` header value: `t=<unix>,v1=<hmac_sha256_hex>`.
pub fn sign_payload(secret: &str, timestamp_secs: u64, payload: &str) -> String {
    let signed_msg = format!("{timestamp_secs}.{payload}");
    let sig = hmac_sha256_hex(secret.as_bytes(), signed_msg.as_bytes());
    format!("t={timestamp_secs},v1={sig}")
}

/// Verify `X-Sws-Signature` in constant time with replay-window enforcement.
pub fn verify_signature(
    secret: &str,
    header: &str,
    payload: &str,
    now_secs: u64,
    replay_window_secs: u64,
) -> bool {
    let mut ts: Option<u64> = None;
    let mut v1: Option<&str> = None;
    for part in header.split(',') {
        let part = part.trim();
        if let Some(val) = part.strip_prefix("t=") {
            if let Ok(parsed) = val.parse::<u64>() {
                ts = Some(parsed);
            } else {
                return false;
            }
        } else if let Some(val) = part.strip_prefix("v1=") {
            v1 = Some(val);
        }
    }
    let (Some(ts), Some(v1)) = (ts, v1) else {
        return false;
    };
    if v1.len() != 64 || !v1.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    if now_secs.abs_diff(ts) > replay_window_secs {
        return false;
    }
    let expected = hmac_sha256_hex(secret.as_bytes(), format!("{ts}.{payload}").as_bytes());
    ct_eq(v1.as_bytes(), expected.as_bytes())
}

/// Exponential-style backoff schedule in seconds for failed attempts.
pub fn backoff_secs(attempt: u32) -> u64 {
    match attempt {
        1 => 60,
        2 => 300,
        3 => 900,
        _ => 3600,
    }
}

/// Classify a delivery attempt result.
pub fn classify_delivery_outcome(http_status: Option<u16>, attempt_count: u32) -> DeliveryOutcome {
    if let Some(status) = http_status
        && (200..300).contains(&status)
    {
        return DeliveryOutcome::Delivered;
    }
    if attempt_count >= MAX_ATTEMPTS {
        return DeliveryOutcome::Dead;
    }
    if let Some(status) = http_status
        && (400..500).contains(&status)
        && !matches!(status, 408 | 429)
    {
        return DeliveryOutcome::Dead;
    }
    DeliveryOutcome::Retry
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webhooks::REPLAY_WINDOW_SECS;

    #[test]
    fn derive_sign_and_verify() {
        let secret = derive_signing_secret(
            "master-key",
            "ws-a",
            "site-1",
            "wh-1",
            &"a".repeat(64),
        );
        assert!(secret.starts_with("whsec_"));
        assert_eq!(secret.len(), 70);

        let payload = r#"{"event":"form.submitted"}"#;
        let header = sign_payload(&secret, 1_700_000_000, payload);
        assert!(verify_signature(
            &secret,
            &header,
            payload,
            1_700_000_100,
            REPLAY_WINDOW_SECS
        ));
        assert!(verify_signature(
            &secret,
            &header,
            payload,
            1_700_000_300,
            REPLAY_WINDOW_SECS
        ));
    }

    #[test]
    fn rejects_replay_and_tampering() {
        let secret = "whsec_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let payload = r#"{"id":"1"}"#;
        let header = sign_payload(secret, 1_700_000_000, payload);

        // Outside replay window (301s)
        assert!(!verify_signature(
            secret,
            &header,
            payload,
            1_700_000_301,
            REPLAY_WINDOW_SECS
        ));
        // Future outside replay window
        assert!(!verify_signature(
            secret,
            &header,
            payload,
            1_699_999_699,
            REPLAY_WINDOW_SECS
        ));
        // Tampered payload
        assert!(!verify_signature(
            secret,
            &header,
            r#"{"id":"2"}"#,
            1_700_000_010,
            REPLAY_WINDOW_SECS
        ));
        // Wrong secret
        assert!(!verify_signature(
            "whsec_ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            &header,
            payload,
            1_700_000_010,
            REPLAY_WINDOW_SECS
        ));
        // Malformed header
        assert!(!verify_signature(secret, "v1=abc", payload, 1_700_000_010, 300));
    }

    #[test]
    fn backoff_and_classification() {
        assert_eq!(backoff_secs(1), 60);
        assert_eq!(backoff_secs(2), 300);
        assert_eq!(backoff_secs(3), 900);
        assert_eq!(backoff_secs(4), 3600);
        assert_eq!(backoff_secs(5), 3600);

        assert_eq!(
            classify_delivery_outcome(Some(200), 1),
            DeliveryOutcome::Delivered
        );
        assert_eq!(
            classify_delivery_outcome(Some(204), 5),
            DeliveryOutcome::Delivered
        );
        assert_eq!(
            classify_delivery_outcome(Some(500), 1),
            DeliveryOutcome::Retry
        );
        assert_eq!(
            classify_delivery_outcome(Some(429), 1),
            DeliveryOutcome::Retry
        );
        assert_eq!(
            classify_delivery_outcome(Some(408), 1),
            DeliveryOutcome::Retry
        );
        assert_eq!(
            classify_delivery_outcome(None, 1),
            DeliveryOutcome::Retry
        );
        assert_eq!(
            classify_delivery_outcome(Some(400), 1),
            DeliveryOutcome::Dead
        );
        assert_eq!(
            classify_delivery_outcome(Some(404), 1),
            DeliveryOutcome::Dead
        );
        assert_eq!(
            classify_delivery_outcome(Some(500), 5),
            DeliveryOutcome::Dead
        );
        assert_eq!(classify_delivery_outcome(None, 5), DeliveryOutcome::Dead);
    }
}
