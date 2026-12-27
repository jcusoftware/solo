//! Pure, host-testable logic for BYO email campaigns, CAN-SPAM unsubscribe tokens,
//! accessible HTML + plain-text rendering, provider payload formatting, and retry policy.

use serde_json::json;
use sws_assets::hash::{hmac_sha256_hex, to_hex};

use super::MAX_ATTEMPTS;
use crate::auth::secret::ct_eq;
use crate::contacts::logic::normalize_email;
use crate::session::is_valid_id;
use crate::webhooks::ssrf::validate_webhook_url;

pub const MAX_NAME_CHARS: usize = 160;
pub const MAX_SUBJECT_CHARS: usize = 240;
pub const MAX_BODY_CHARS: usize = 100_000;
pub const MAX_RATE_LIMIT_PER_MIN: u32 = 600;
pub const MAX_DELAY_MINUTES: u32 = 43_200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    Resend,
    Postmark,
    Sendgrid,
    SmtpRelay,
}

impl ProviderKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "resend" => Some(Self::Resend),
            "postmark" => Some(Self::Postmark),
            "sendgrid" => Some(Self::Sendgrid),
            "smtp_relay" => Some(Self::SmtpRelay),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Resend => "resend",
            Self::Postmark => "postmark",
            Self::Sendgrid => "sendgrid",
            Self::SmtpRelay => "smtp_relay",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    Sent,
    Retry,
    Dead,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsubscribeClaims {
    pub workspace_id: String,
    pub site_id: String,
    pub contact_id: String,
    pub email_normalized: String,
    pub exp_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedEmail {
    pub html: String,
    pub text: String,
    pub list_unsubscribe: String,
    pub list_unsubscribe_post: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderHttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body_json: String,
}

pub fn validate_provider_url(raw: &str) -> Result<String, &'static str> {
    validate_webhook_url(raw).map_err(|e| e.code())
}

pub fn validate_rate_limit(v: i64) -> Option<u32> {
    if (1..=i64::from(MAX_RATE_LIMIT_PER_MIN)).contains(&v) {
        Some(v as u32)
    } else {
        None
    }
}

pub fn validate_delay_minutes(v: i64) -> Option<u32> {
    if (0..=i64::from(MAX_DELAY_MINUTES)).contains(&v) {
        Some(v as u32)
    } else {
        None
    }
}

pub fn validate_trigger_event(raw: &str) -> Option<&'static str> {
    match raw {
        "contact.subscribed" => Some("contact.subscribed"),
        "form.submitted" => Some("form.submitted"),
        _ => None,
    }
}

pub fn validate_campaign_text(s: &str, max_chars: usize) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.chars().count() > max_chars {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

/// Mint an HMAC-SHA256 signed CAN-SPAM unsubscribe token.
/// All characters are URL-safe `[a-z0-9_.-]`.
pub fn mint_unsubscribe_token(
    secret: &str,
    workspace_id: &str,
    site_id: &str,
    contact_id: &str,
    email_normalized: &str,
    exp_secs: u64,
) -> String {
    let email_hex = to_hex(email_normalized.as_bytes());
    let payload = format!("{workspace_id}.{site_id}.{contact_id}.{email_hex}.{exp_secs}");
    let sig = hmac_sha256_hex(secret.as_bytes(), payload.as_bytes());
    format!("{payload}.{sig}")
}

/// Verify an HMAC-SHA256 signed CAN-SPAM unsubscribe token in constant time.
pub fn verify_unsubscribe_token(
    secret: &str,
    token: &str,
    now_secs: u64,
) -> Option<UnsubscribeClaims> {
    let mut parts = token.split('.');
    let ws = parts.next()?;
    let site = parts.next()?;
    let contact_id = parts.next()?;
    let email_hex = parts.next()?;
    let exp_str = parts.next()?;
    let sig = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if !is_valid_id(ws) || !is_valid_id(site) || !is_valid_id(contact_id) {
        return None;
    }
    if sig.len() != 64 || !sig.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let exp_secs: u64 = exp_str.parse().ok()?;
    if now_secs > exp_secs {
        return None;
    }
    let email_bytes = from_hex(email_hex)?;
    let email_raw = String::from_utf8(email_bytes).ok()?;
    let email_normalized = normalize_email(&email_raw)?;

    let payload = format!("{ws}.{site}.{contact_id}.{email_hex}.{exp_secs}");
    let expected = hmac_sha256_hex(secret.as_bytes(), payload.as_bytes());
    if !ct_eq(sig.to_ascii_lowercase().as_bytes(), expected.as_bytes()) {
        return None;
    }

    Some(UnsubscribeClaims {
        workspace_id: ws.to_string(),
        site_id: site.to_string(),
        contact_id: contact_id.to_string(),
        email_normalized,
        exp_secs,
    })
}

pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Render an accessible HTML email + plain-text part with CAN-SPAM unsubscribe link & headers.
pub fn render_accessible_email(
    subject: &str,
    body_html: &str,
    body_text: &str,
    unsubscribe_url: &str,
) -> RenderedEmail {
    let esc_subject = escape_html(subject);
    let esc_unsub = escape_html(unsubscribe_url);
    let html = format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{esc_subject}</title>\n\
</head>\n\
<body style=\"margin:0;padding:24px;background:#ffffff;color:#241207;font-family:system-ui,-apple-system,sans-serif;line-height:1.5;\">\n\
<main style=\"max-width:600px;margin:0 auto;\">\n\
{body_html}\n\
</main>\n\
<footer style=\"max-width:600px;margin:24px auto 0;padding-top:16px;border-top:1px solid #d4cfc4;font-size:14px;color:#5a4636;\">\n\
<p>You are receiving this email because you subscribed to updates. \
<a href=\"{esc_unsub}\" style=\"color:#241207;text-decoration:underline;\">Unsubscribe</a></p>\n\
</footer>\n\
</body>\n\
</html>"
    );
    let text = format!("{body_text}\n\n---\nUnsubscribe: {unsubscribe_url}\n");
    RenderedEmail {
        html,
        text,
        list_unsubscribe: format!("<{unsubscribe_url}>"),
        list_unsubscribe_post: "List-Unsubscribe=One-Click".to_string(),
    }
}

/// Build an outbound HTTP request for the configured BYO email provider.
/// `api_key` is injected into headers only and never logged.
#[allow(clippy::too_many_arguments)]
pub fn build_provider_request(
    kind: ProviderKind,
    api_base_url: &str,
    api_key: &str,
    from_email: &str,
    from_name: &str,
    reply_to: &str,
    to_email: &str,
    subject: &str,
    rendered: &RenderedEmail,
) -> ProviderHttpRequest {
    let base = api_base_url.trim_end_matches('/');
    let from_header = if from_name.trim().is_empty() {
        from_email.to_string()
    } else {
        format!("{} <{}>", from_name.trim(), from_email)
    };

    match kind {
        ProviderKind::Resend => {
            let url = if base.ends_with("/emails") {
                base.to_string()
            } else {
                format!("{base}/emails")
            };
            let mut body = json!({
                "from": from_header,
                "to": [to_email],
                "subject": subject,
                "html": rendered.html,
                "text": rendered.text,
                "headers": {
                    "List-Unsubscribe": rendered.list_unsubscribe,
                    "List-Unsubscribe-Post": rendered.list_unsubscribe_post,
                }
            });
            if !reply_to.trim().is_empty() {
                body["reply_to"] = json!(reply_to.trim());
            }
            ProviderHttpRequest {
                url,
                headers: vec![
                    ("Content-Type".into(), "application/json".into()),
                    ("Authorization".into(), format!("Bearer {api_key}")),
                ],
                body_json: body.to_string(),
            }
        }
        ProviderKind::Postmark => {
            let url = if base.ends_with("/email") {
                base.to_string()
            } else {
                format!("{base}/email")
            };
            let mut body = json!({
                "From": from_header,
                "To": to_email,
                "Subject": subject,
                "HtmlBody": rendered.html,
                "TextBody": rendered.text,
                "Headers": [
                    { "Name": "List-Unsubscribe", "Value": rendered.list_unsubscribe },
                    { "Name": "List-Unsubscribe-Post", "Value": rendered.list_unsubscribe_post }
                ]
            });
            if !reply_to.trim().is_empty() {
                body["ReplyTo"] = json!(reply_to.trim());
            }
            ProviderHttpRequest {
                url,
                headers: vec![
                    ("Content-Type".into(), "application/json".into()),
                    ("X-Postmark-Server-Token".into(), api_key.to_string()),
                ],
                body_json: body.to_string(),
            }
        }
        ProviderKind::Sendgrid => {
            let url = if base.ends_with("/v3/mail/send") {
                base.to_string()
            } else {
                format!("{base}/v3/mail/send")
            };
            let mut from_obj = json!({ "email": from_email });
            if !from_name.trim().is_empty() {
                from_obj["name"] = json!(from_name.trim());
            }
            let mut body = json!({
                "personalizations": [{ "to": [{ "email": to_email }] }],
                "from": from_obj,
                "subject": subject,
                "content": [
                    { "type": "text/plain", "value": rendered.text },
                    { "type": "text/html", "value": rendered.html }
                ],
                "headers": {
                    "List-Unsubscribe": rendered.list_unsubscribe,
                    "List-Unsubscribe-Post": rendered.list_unsubscribe_post,
                }
            });
            if !reply_to.trim().is_empty() {
                body["reply_to"] = json!({ "email": reply_to.trim() });
            }
            ProviderHttpRequest {
                url,
                headers: vec![
                    ("Content-Type".into(), "application/json".into()),
                    ("Authorization".into(), format!("Bearer {api_key}")),
                ],
                body_json: body.to_string(),
            }
        }
        ProviderKind::SmtpRelay => {
            let url = if base.ends_with("/send") {
                base.to_string()
            } else {
                format!("{base}/send")
            };
            let mut body = json!({
                "from": from_header,
                "to": to_email,
                "subject": subject,
                "html": rendered.html,
                "text": rendered.text,
                "headers": {
                    "List-Unsubscribe": rendered.list_unsubscribe,
                    "List-Unsubscribe-Post": rendered.list_unsubscribe_post,
                }
            });
            if !reply_to.trim().is_empty() {
                body["reply_to"] = json!(reply_to.trim());
            }
            ProviderHttpRequest {
                url,
                headers: vec![
                    ("Content-Type".into(), "application/json".into()),
                    ("Authorization".into(), format!("Bearer {api_key}")),
                ],
                body_json: body.to_string(),
            }
        }
    }
}

/// Map a provider bounce/complaint/unsubscribe event to `(suppression_reason, contact_marketing_status)`.
pub fn classify_bounce_event(raw_event: &str) -> Option<(&'static str, &'static str)> {
    match raw_event.trim().to_ascii_lowercase().as_str() {
        "bounce" | "bounced" | "hard_bounce" | "email.bounced" => Some(("bounced", "bounced")),
        "complaint" | "complained" | "spam" | "email.complained" => {
            Some(("complained", "unsubscribed"))
        }
        "unsubscribe" | "unsubscribed" | "email.unsubscribed" => {
            Some(("unsubscribed", "unsubscribed"))
        }
        _ => None,
    }
}

pub fn backoff_secs(attempt: u32) -> u64 {
    match attempt {
        1 => 60,
        2 => 300,
        3 => 900,
        _ => 3600,
    }
}

pub fn classify_send_outcome(http_status: Option<u16>, attempt_count: u32) -> SendOutcome {
    if let Some(status) = http_status
        && (200..300).contains(&status)
    {
        return SendOutcome::Sent;
    }
    if attempt_count >= MAX_ATTEMPTS {
        return SendOutcome::Dead;
    }
    if let Some(status) = http_status
        && (400..500).contains(&status)
        && !matches!(status, 408 | 429)
    {
        return SendOutcome::Dead;
    }
    SendOutcome::Retry
}

fn html_shell(title: &str, body: &str) -> String {
    let esc_title = escape_html(title);
    format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{esc_title}</title>\n\
<style>\n\
body{{margin:0;padding:2rem 1rem;background:#E9E2D2;color:#241207;font-family:system-ui,-apple-system,sans-serif;line-height:1.5;}}\n\
main{{max-width:34rem;margin:0 auto;padding:2rem;background:#fff;border:1px solid #241207;border-radius:4px;}}\n\
button{{min-width:44px;min-height:44px;padding:0.65rem 1.25rem;background:#241207;color:#E9E2D2;border:2px solid #241207;font-size:1rem;font-weight:600;cursor:pointer;border-radius:4px;}}\n\
button:focus-visible{{outline:3px solid #241207;outline-offset:3px;}}\n\
</style>\n\
</head>\n\
<body>\n\
<main>\n\
{body}\n\
</main>\n\
</body>\n\
</html>"
    )
}

pub fn render_unsubscribe_confirm_html(email: &str, token: &str) -> String {
    let esc_email = escape_html(email);
    let esc_token = escape_html(token);
    html_shell(
        "Unsubscribe",
        &format!(
            "<h1>Unsubscribe</h1>\n\
<p>Confirm that you want to unsubscribe <strong>{esc_email}</strong> from future marketing emails.</p>\n\
<form method=\"POST\" action=\"/api/public/unsubscribe?token={esc_token}\">\n\
<button type=\"submit\">Confirm unsubscribe</button>\n\
</form>"
        ),
    )
}

pub fn render_unsubscribe_done_html(email: &str) -> String {
    let esc_email = escape_html(email);
    html_shell(
        "Unsubscribed",
        &format!(
            "<h1>You are unsubscribed</h1>\n\
<p><strong>{esc_email}</strong> has been unsubscribed and will not receive further marketing emails.</p>"
        ),
    )
}

pub fn render_unsubscribe_error_html(reason: &str) -> String {
    let esc_reason = escape_html(reason);
    html_shell(
        "Unsubscribe link invalid",
        &format!(
            "<h1>Unsubscribe link invalid</h1>\n\
<p>This unsubscribe link is invalid or has expired ({esc_reason}).</p>"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsubscribe_token_round_trip_and_tamper_rejection() {
        let secret = "test-unsubscribe-secret";
        let token = mint_unsubscribe_token(
            secret,
            "ws-a",
            "site-1",
            "c-1",
            "guest@hearthstone.example",
            2_000_000_000,
        );
        let claims = verify_unsubscribe_token(secret, &token, 1_900_000_000).expect("valid");
        assert_eq!(claims.workspace_id, "ws-a");
        assert_eq!(claims.site_id, "site-1");
        assert_eq!(claims.contact_id, "c-1");
        assert_eq!(claims.email_normalized, "guest@hearthstone.example");

        // Expired
        assert!(verify_unsubscribe_token(secret, &token, 2_000_000_001).is_none());
        // Wrong secret
        assert!(verify_unsubscribe_token("wrong", &token, 1_900_000_000).is_none());
        // Tampered
        let tampered = format!("{token}0");
        assert!(verify_unsubscribe_token(secret, &tampered, 1_900_000_000).is_none());
    }

    #[test]
    fn renders_accessible_html_and_plain_text_with_unsubscribe() {
        let rendered = render_accessible_email(
            "Spring Menu & Events",
            "<h1>Spring Menu</h1><p>Join us this weekend.</p>",
            "Spring Menu\nJoin us this weekend.",
            "https://studio.example/api/public/unsubscribe?token=abc",
        );
        assert!(rendered.html.contains("<!DOCTYPE html>"));
        assert!(rendered.html.contains("<html lang=\"en\">"));
        assert!(rendered.html.contains("<main"));
        assert!(rendered.html.contains("<footer"));
        assert!(rendered.html.contains("<title>Spring Menu &amp; Events</title>"));
        assert!(rendered
            .html
            .contains("href=\"https://studio.example/api/public/unsubscribe?token=abc\""));
        assert!(rendered
            .text
            .contains("Unsubscribe: https://studio.example/api/public/unsubscribe?token=abc"));
        assert_eq!(
            rendered.list_unsubscribe,
            "<https://studio.example/api/public/unsubscribe?token=abc>"
        );
        assert_eq!(rendered.list_unsubscribe_post, "List-Unsubscribe=One-Click");
    }

    #[test]
    fn builds_provider_requests_without_leaking_key_in_body() {
        let rendered = render_accessible_email(
            "Hello",
            "<p>Hi</p>",
            "Hi",
            "https://studio.example/api/public/unsubscribe?token=t",
        );
        for kind in [
            ProviderKind::Resend,
            ProviderKind::Postmark,
            ProviderKind::Sendgrid,
            ProviderKind::SmtpRelay,
        ] {
            let req = build_provider_request(
                kind,
                "https://api.provider.example",
                "secret-api-key-123",
                "news@hearthstone.example",
                "Shirlington Hearth",
                "reply@hearthstone.example",
                "guest@hearthstone.example",
                "Hello",
                &rendered,
            );
            assert!(req.url.starts_with("https://api.provider.example/"));
            assert!(!req.body_json.contains("secret-api-key-123"));
            assert!(req.body_json.contains("List-Unsubscribe"));
        }
    }

    #[test]
    fn classifies_bounce_and_complaint_events() {
        assert_eq!(classify_bounce_event("bounce"), Some(("bounced", "bounced")));
        assert_eq!(
            classify_bounce_event("complaint"),
            Some(("complained", "unsubscribed"))
        );
        assert_eq!(
            classify_bounce_event("unsubscribe"),
            Some(("unsubscribed", "unsubscribed"))
        );
        assert_eq!(classify_bounce_event("opened"), None);
    }

    #[test]
    fn unsubscribe_pages_are_semantic_and_escape_html() {
        let confirm = render_unsubscribe_confirm_html("<script>@a.example", "tok&1");
        assert!(confirm.contains("<h1>Unsubscribe</h1>"));
        assert!(confirm.contains("&lt;script&gt;@a.example"));
        assert!(confirm.contains("token=tok&amp;1"));
        assert!(!confirm.contains("<script>"));
    }
}
