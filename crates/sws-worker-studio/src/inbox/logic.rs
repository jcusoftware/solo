//! Pure validation, CSV escaping, retention calculation, and PII log redaction
//! for the Studio Form-Submission Inbox (`#117`).

use serde::{Deserialize, Serialize};
use sws_assets::time::utc_text;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionRow {
    pub id: String,
    pub kind: String,
    pub form_id: String,
    pub source_route: String,
    pub submitter_email: Option<String>,
    pub submitter_name: Option<String>,
    pub summary: String,
    pub status: String,
    pub created_at: String,
    pub expires_at: String,
    pub updated_at: String,
}

/// Escape `\`, `%`, and `_` with `\` for SQLite `LIKE ? ESCAPE '\'`.
#[must_use]
pub fn escape_like(q: &str) -> String {
    let mut out = String::with_capacity(q.len());
    for c in q.chars() {
        match c {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// Compute `expires_at` ISO-8601 UTC timestamp from `created_secs` + `retention_days`.
/// Clamps `retention_days` to `1..=3650`.
#[must_use]
pub fn compute_expires_at(created_secs: u64, retention_days: u32) -> String {
    let days = u64::from(retention_days.clamp(1, 3650));
    utc_text(created_secs.saturating_add(days.saturating_mul(86_400)))
}

/// Redact potential PII (email addresses and JSON payload fragments) from log strings.
#[must_use]
pub fn redact_pii_for_log(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut in_braces = 0usize;
    for token in msg.split_inclusive(|c: char| c.is_whitespace()) {
        if token.contains('{') {
            in_braces += token.matches('{').count();
        }
        if in_braces > 0 {
            if token.contains('}') {
                in_braces = in_braces.saturating_sub(token.matches('}').count());
            }
            out.push_str("[redacted-payload]");
            if token.ends_with(char::is_whitespace)
                && let Some(ws) = token.chars().last()
            {
                out.push(ws);
            }
            continue;
        }
        let trimmed = token.trim_end();
        let trailing = &token[trimmed.len()..];
        if looks_like_email(trimmed) {
            out.push_str("[redacted-email]");
            out.push_str(trailing);
        } else {
            out.push_str(token);
        }
    }
    out
}

fn looks_like_email(s: &str) -> bool {
    let stripped = s.trim_matches(|c: char| matches!(c, '<' | '>' | '"' | '\'' | ',' | ';' | '(' | ')'));
    let Some((local, domain)) = stripped.split_once('@') else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

/// Escape a single CSV cell per RFC 4180 and neutralize spreadsheet formula injection
/// (`=`, `+`, `-`, `@`, `\t`, `\r`, including after leading whitespace) by prefixing `'`.
#[must_use]
pub fn escape_csv_cell(s: &str) -> String {
    let trimmed = s.trim_start();
    let needs_formula_prefix = s.starts_with(['=', '+', '-', '@', '\t', '\r'])
        || trimmed.starts_with(['=', '+', '-', '@']);
    let prefixed = if needs_formula_prefix {
        format!("'{s}")
    } else {
        s.to_string()
    };

    if prefixed.contains([',', '"', '\n', '\r']) {
        let mut out = String::with_capacity(prefixed.len() + 4);
        out.push('"');
        for c in prefixed.chars() {
            if c == '"' {
                out.push_str("\"\"");
            } else {
                out.push(c);
            }
        }
        out.push('"');
        out
    } else {
        prefixed
    }
}

/// Format `rows` as an RFC 4180 CSV document with formula-injection protection.
#[must_use]
pub fn format_submissions_csv(rows: &[SubmissionRow]) -> String {
    let mut out = String::from(
        "id,kind,form_id,source_route,submitter_email,submitter_name,summary,status,created_at,expires_at,updated_at\r\n",
    );
    for row in rows {
        let cells = [
            row.id.as_str(),
            row.kind.as_str(),
            row.form_id.as_str(),
            row.source_route.as_str(),
            row.submitter_email.as_deref().unwrap_or(""),
            row.submitter_name.as_deref().unwrap_or(""),
            row.summary.as_str(),
            row.status.as_str(),
            row.created_at.as_str(),
            row.expires_at.as_str(),
            row.updated_at.as_str(),
        ];
        for (i, cell) in cells.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&escape_csv_cell(cell));
        }
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_escaping() {
        assert_eq!(escape_like(r"100%_a\b"), r"100\%\_a\\b");
        assert_eq!(escape_like("hello"), "hello");
    }

    #[test]
    fn expires_at_calculation() {
        // 2026-12-01T00:00:00Z = 1796083200
        assert_eq!(
            compute_expires_at(1_796_083_200, 90),
            "2027-03-01T00:00:00Z"
        );
        // Clamps 0 -> 1 day
        assert_eq!(
            compute_expires_at(1_796_083_200, 0),
            "2026-12-02T00:00:00Z"
        );
    }

    #[test]
    fn csv_formula_injection_and_rfc4180() {
        assert_eq!(escape_csv_cell("=CMD()"), "'=CMD()");
        assert_eq!(escape_csv_cell("+1+2"), "'+1+2");
        assert_eq!(escape_csv_cell("-1+2"), "'-1+2");
        assert_eq!(escape_csv_cell("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(escape_csv_cell("\t=1"), "'\t=1");
        assert_eq!(escape_csv_cell("\r=1"), "\"'\r=1\"");
        assert_eq!(escape_csv_cell("  =HYPERLINK()"), "'  =HYPERLINK()");
        assert_eq!(escape_csv_cell("plain, \"quoted\""), "\"plain, \"\"quoted\"\"\"");
        assert_eq!(escape_csv_cell("normal"), "normal");
    }

    #[test]
    fn pii_redaction() {
        let msg = "failed for alice@example.com with {\"name\":\"Alice\"}";
        let red = redact_pii_for_log(msg);
        assert!(!red.contains("alice@example.com"));
        assert!(!red.contains("Alice"));
        assert!(red.contains("[redacted-email]"));
        assert!(red.contains("[redacted-payload]"));
    }

    #[test]
    fn csv_formatting() {
        let csv = format_submissions_csv(&[SubmissionRow {
            id: "sub-1".into(),
            kind: "inquiry".into(),
            form_id: "contact".into(),
            source_route: "/contact".into(),
            submitter_email: Some("guest@example.com".into()),
            submitter_name: Some("=EVIL()".into()),
            summary: "Hello, world".into(),
            status: "new".into(),
            created_at: "2026-12-01T12:00:00Z".into(),
            expires_at: "2027-03-01T12:00:00Z".into(),
            updated_at: "2026-12-01T12:00:00Z".into(),
        }]);
        assert!(csv.starts_with("id,kind,form_id,"));
        assert!(csv.contains("'=EVIL()"));
        assert!(csv.contains("\"Hello, world\""));
    }
}
