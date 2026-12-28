//! Pure host-testable validation, scope checks, status transitions, and WCAG 2.2 AA
//! HTML rendering for Studio bookings management (`#146`, `#147`, `#148`).

use serde_json::{Value, json};

const ALLOWED_GOOGLE_SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/calendar.events",
    "https://www.googleapis.com/auth/calendar.freebusy",
];

const ALLOWED_ZOOM_SCOPES: &[&str] = &[
    "meeting:write:meeting",
    "meeting:write:admin",
    "meeting:delete:meeting",
];

pub fn is_valid_resource_kind(kind: &str) -> bool {
    matches!(kind, "staff" | "room" | "equipment" | "table" | "generic")
}

pub fn is_valid_status_transition(from: &str, to: &str) -> bool {
    matches!(
        (from, to),
        ("held", "confirmed" | "cancelled" | "expired")
            | ("pending", "confirmed" | "cancelled" | "uncertain")
            | ("uncertain", "confirmed" | "cancelled")
            | ("confirmed", "cancelled")
    )
}

pub fn validate_provider_scopes(provider: &str, scopes: &str) -> bool {
    let tokens: Vec<&str> = scopes.split_whitespace().collect();
    if tokens.is_empty() {
        return false;
    }
    match provider {
        "google_calendar" => tokens.iter().all(|s| ALLOWED_GOOGLE_SCOPES.contains(s)),
        "zoom" => tokens.iter().all(|s| ALLOWED_ZOOM_SCOPES.contains(s)),
        _ => false,
    }
}

/// Strip any secret material from integration metadata returned on `GET`.
pub fn redact_integration_row(row: &Value) -> Value {
    json!({
        "provider": row.get("provider").and_then(Value::as_str).unwrap_or(""),
        "resource_id": row.get("resource_id").and_then(Value::as_str).unwrap_or("default"),
        "scopes": row.get("scopes").and_then(Value::as_str).unwrap_or(""),
        "calendar_id": row.get("calendar_id").cloned().unwrap_or(Value::Null),
        "status": row.get("status").and_then(Value::as_str).unwrap_or("active"),
        "last_error": row.get("last_error").cloned().unwrap_or(Value::Null),
        "updated_at": row.get("updated_at").cloned().unwrap_or(Value::Null),
        "configured": true,
    })
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Render a minimal WCAG 2.2 AA HTML bookings table for Studio.
pub fn render_bookings_html(site_id: &str, rows: &[Value]) -> String {
    let mut trs = String::new();
    for r in rows {
        let g = |k: &str| esc_html(r.get(k).and_then(Value::as_str).unwrap_or(""));
        trs.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            g("booking_ref"),
            g("resource_id"),
            g("guest_name"),
            g("start_utc"),
            g("status"),
            g("payment_status"),
        ));
    }
    let body = if trs.is_empty() {
        "<p>No bookings yet.</p>".to_string()
    } else {
        format!(
            "<table><caption>Bookings for {}</caption><thead><tr>\
             <th scope=\"col\">Reference</th><th scope=\"col\">Resource</th>\
             <th scope=\"col\">Guest</th><th scope=\"col\">Start (UTC)</th>\
             <th scope=\"col\">Status</th><th scope=\"col\">Payment</th>\
             </tr></thead><tbody>{trs}</tbody></table>",
            esc_html(site_id)
        )
    };
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>Bookings — {}</title></head><body>\
         <main id=\"main\"><h1>Bookings</h1>{body}</main></body></html>",
        esc_html(site_id)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_transitions_scopes_and_redaction() {
        assert!(is_valid_status_transition("held", "confirmed"));
        assert!(is_valid_status_transition("confirmed", "cancelled"));
        assert!(!is_valid_status_transition("cancelled", "confirmed"));
        assert!(validate_provider_scopes(
            "google_calendar",
            "https://www.googleapis.com/auth/calendar.events"
        ));
        assert!(!validate_provider_scopes(
            "google_calendar",
            "https://www.googleapis.com/auth/calendar"
        ));
        assert!(validate_provider_scopes("zoom", "meeting:write:meeting"));
        assert!(!validate_provider_scopes("zoom", "user:write:admin"));

        let row = json!({
            "provider": "google_calendar",
            "resource_id": "staff-1",
            "sealed_payload": "v1:secret",
            "scopes": "https://www.googleapis.com/auth/calendar.events",
            "status": "active",
        });
        let redacted = redact_integration_row(&row);
        assert!(redacted.get("sealed_payload").is_none());
        assert_eq!(redacted["configured"], json!(true));
    }

    #[test]
    fn html_escapes_guest_fields() {
        let html = render_bookings_html(
            "site-1",
            &[json!({"booking_ref": "bk_1", "guest_name": "<script>x</script>", "status": "confirmed"})],
        );
        assert!(html.contains("&lt;script&gt;x&lt;/script&gt;"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("<h1>Bookings</h1>"));
    }
}
