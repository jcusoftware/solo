//! Opt-in magic-link sign-in helpers with BYO email provider (`#129`).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::policy::{normalize_email, sanitize_return_to};

pub const MAGIC_LINK_TTL_SECS: i64 = 900; // 15 minutes
pub const UNIFORM_MAGIC_LINK_MESSAGE: &str =
    "If email sign-in is available, a sign-in link has been sent.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagicLinkRequest {
    pub email: String,
    pub return_to: String,
    pub turnstile_token: Option<String>,
}

/// Validate a magic-link request payload (JSON or form fields).
pub fn parse_magic_link_fields(fields: &BTreeMap<String, String>) -> Option<MagicLinkRequest> {
    let email = normalize_email(fields.get("email")?)?;
    let return_to = sanitize_return_to(fields.get("return_to").map(String::as_str));
    let turnstile_token = fields
        .get("cf-turnstile-response")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some(MagicLinkRequest {
        email,
        return_to,
        turnstile_token,
    })
}

/// Uniform non-enumerating `202 Accepted` body.
pub fn uniform_accepted_body() -> Value {
    json!({
        "ok": true,
        "message": UNIFORM_MAGIC_LINK_MESSAGE,
    })
}

/// Build the verification URL carried inside the magic-link email.
pub fn build_verify_url(public_origin: &str, raw_token: &str) -> String {
    format!(
        "{}/api/auth/visitor/magic-link/verify?token={}",
        public_origin.trim_end_matches('/'),
        super::oauth::pct_encode(raw_token)
    )
}

/// Build the BYO Resend email JSON payload for a magic link.
pub fn build_resend_payload(from: &str, to: &str, verify_url: &str) -> Value {
    let text = format!(
        "Use this single-use link to sign in (expires in 15 minutes):\n\n{verify_url}\n\n\
         If you did not request this email, you can safely ignore it."
    );
    let escaped_url = sws_security::validate::truncate_str(verify_url, 1024)
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let html = format!(
        "<p>Use this single-use link to sign in (expires in 15 minutes):</p>\
         <p><a href=\"{escaped_url}\">Sign in to your account</a></p>\
         <p>If you did not request this email, you can safely ignore it.</p>"
    );
    json!({
        "from": from,
        "to": [to],
        "subject": "Your sign-in link",
        "text": text,
        "html": html,
    })
}

/// Strictly validate a magic-link token from query params (hex/base64url chars, 32..=128).
pub fn is_valid_token_format(token: &str) -> bool {
    (32..=128).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_response_never_leaks_account_existence() {
        let body = uniform_accepted_body();
        assert_eq!(body["ok"], true);
        assert_eq!(body["message"], UNIFORM_MAGIC_LINK_MESSAGE);
    }

    #[test]
    fn magic_link_payload_and_token_validation() {
        let mut fields = BTreeMap::new();
        fields.insert("email".into(), "Buyer@Example.COM".into());
        fields.insert("return_to".into(), "//evil.example".into());
        fields.insert("cf-turnstile-response".into(), "ts-tok".into());
        let parsed = parse_magic_link_fields(&fields).unwrap();
        assert_eq!(parsed.email, "buyer@example.com");
        assert_eq!(parsed.return_to, "/account");
        assert_eq!(parsed.turnstile_token.as_deref(), Some("ts-tok"));

        let verify = build_verify_url("https://shop.example", "a".repeat(64).as_str());
        assert!(verify.starts_with("https://shop.example/api/auth/visitor/magic-link/verify?token="));
        let payload = build_resend_payload("Shop <noreply@shop.example>", &parsed.email, &verify);
        assert_eq!(payload["to"][0], "buyer@example.com");
        assert!(payload["text"].as_str().unwrap().contains(&verify));

        assert!(is_valid_token_format(&"a1b2".repeat(16)));
        assert!(!is_valid_token_format("short"));
        assert!(!is_valid_token_format(&"a b".repeat(20)));
    }
}
