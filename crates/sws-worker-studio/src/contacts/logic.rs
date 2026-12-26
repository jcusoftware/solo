//! Pure, host-testable logic for contacts: normalization, CAN-SPAM guards,
//! merge rules, and formula-safe RFC 4180 CSV export/import.

use std::collections::HashSet;
use std::fmt;

use super::MAX_TAGS_PER_CONTACT;

pub const MAX_NOTES_CHARS: usize = 4000;
pub const MAX_DISPLAY_NAME_CHARS: usize = 160;
pub const MAX_PHONE_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactExportRow {
    pub email_normalized: String,
    pub display_name: String,
    pub phone: String,
    pub source: String,
    pub marketing_status: String,
    pub tags: Vec<String>,
    pub notes: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedContact {
    pub email_normalized: String,
    pub display_name: String,
    pub phone: String,
    pub marketing_status: String,
    pub notes: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CsvImportError {
    Empty,
    MissingEmailColumn,
    TooManyRows { max: usize },
    MalformedCsv(String),
}

impl fmt::Display for CsvImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CsvImportError::Empty => write!(f, "CSV input is empty"),
            CsvImportError::MissingEmailColumn => write!(f, "CSV header must include an email column"),
            CsvImportError::TooManyRows { max } => write!(f, "CSV exceeds maximum of {max} rows"),
            CsvImportError::MalformedCsv(msg) => write!(f, "malformed CSV: {msg}"),
        }
    }
}

/// Normalize an email address: trim, lowercase, 3..=254 chars, no whitespace or
/// control characters, single `@`, and a domain containing `.`.
#[must_use]
pub fn normalize_email(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.len() < 3 || trimmed.len() > 254 {
        return None;
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let (local, domain) = trimmed.split_once('@')?;
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return None;
    }
    if !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
    {
        return None;
    }
    Some(trimmed)
}

/// Normalize a contact tag: trim, lowercase, 1..=48 chars of `[a-z0-9_-]`.
#[must_use]
pub fn normalize_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 48 {
        return None;
    }
    if trimmed
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        Some(trimmed)
    } else {
        None
    }
}

fn marketing_rank(status: &str) -> u8 {
    match status {
        "bounced" => 3,
        "unsubscribed" => 2,
        "subscribed" => 1,
        _ => 0,
    }
}

fn canonical_marketing_status(status: &str) -> &'static str {
    match status {
        "bounced" => "bounced",
        "unsubscribed" => "unsubscribed",
        "subscribed" => "subscribed",
        _ => "unknown",
    }
}

/// CAN-SPAM-safe merge: `bounced` >= `unsubscribed` > `subscribed` > `unknown`.
#[must_use]
pub fn merge_marketing_status(a: &str, b: &str) -> &'static str {
    if marketing_rank(a) >= marketing_rank(b) {
        canonical_marketing_status(a)
    } else {
        canonical_marketing_status(b)
    }
}

/// CAN-SPAM guard: cannot change `unsubscribed` or `bounced` back to `subscribed`.
#[must_use]
pub fn can_update_marketing_status(current: &str, next: &str) -> bool {
    if !matches!(next, "unknown" | "subscribed" | "unsubscribed" | "bounced") {
        return false;
    }
    !(matches!(current, "unsubscribed" | "bounced") && next == "subscribed")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

/// Combine non-empty notes separated by `\n---\n`, capped at 4000 chars.
#[must_use]
pub fn merge_notes(primary: &str, secondary: &str) -> String {
    let p_empty = primary.trim().is_empty();
    let s_empty = secondary.trim().is_empty();
    match (p_empty, s_empty) {
        (true, true) => String::new(),
        (false, true) => truncate_chars(primary, MAX_NOTES_CHARS),
        (true, false) => truncate_chars(secondary, MAX_NOTES_CHARS),
        (false, false) => {
            let combined = format!("{primary}\n---\n{secondary}");
            truncate_chars(&combined, MAX_NOTES_CHARS)
        }
    }
}

/// Sanitize a CSV cell against formula injection (`=`, `+`, `-`, `@`, `\t`, `\r`,
/// including after leading whitespace) and quote per RFC 4180.
#[must_use]
pub fn escape_csv_cell(s: &str) -> String {
    let needs_prefix = s.starts_with(['=', '+', '-', '@', '\t', '\r'])
        || s.trim_start().starts_with(['=', '+', '-', '@', '\t', '\r']);
    let safe = if needs_prefix {
        format!("'{s}")
    } else {
        s.to_string()
    };
    if safe.contains([',', '"', '\n', '\r']) {
        let escaped = safe.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        safe
    }
}

/// Format contacts as a formula-safe RFC 4180 CSV document.
#[must_use]
pub fn format_contacts_csv(rows: &[ContactExportRow]) -> String {
    let mut out = String::from(
        "email,display_name,phone,source,marketing_status,tags,notes,created_at,updated_at\n",
    );
    for row in rows {
        let tags_joined = row.tags.join(",");
        let cells = [
            escape_csv_cell(&row.email_normalized),
            escape_csv_cell(&row.display_name),
            escape_csv_cell(&row.phone),
            escape_csv_cell(&row.source),
            escape_csv_cell(&row.marketing_status),
            escape_csv_cell(&tags_joined),
            escape_csv_cell(&row.notes),
            escape_csv_cell(&row.created_at),
            escape_csv_cell(&row.updated_at),
        ];
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

/// Parse RFC 4180 CSV records supporting quoted fields, `""` escapes, and `\r\n` or `\n`.
fn parse_csv_records(input: &str, max_records: usize) -> Result<Vec<Vec<String>>, CsvImportError> {
    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut field_started_quoted = false;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }

        match c {
            '"' => {
                if field.is_empty() && !field_started_quoted {
                    in_quotes = true;
                    field_started_quoted = true;
                } else {
                    return Err(CsvImportError::MalformedCsv(
                        "unexpected quote inside unquoted field".into(),
                    ));
                }
            }
            ',' => {
                current_row.push(std::mem::take(&mut field));
                field_started_quoted = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                current_row.push(std::mem::take(&mut field));
                field_started_quoted = false;
                if !(current_row.len() == 1 && current_row[0].trim().is_empty()) {
                    if records.len() >= max_records {
                        return Err(CsvImportError::TooManyRows {
                            max: max_records.saturating_sub(1),
                        });
                    }
                    records.push(std::mem::take(&mut current_row));
                } else {
                    current_row.clear();
                }
            }
            '\n' => {
                current_row.push(std::mem::take(&mut field));
                field_started_quoted = false;
                if !(current_row.len() == 1 && current_row[0].trim().is_empty()) {
                    if records.len() >= max_records {
                        return Err(CsvImportError::TooManyRows {
                            max: max_records.saturating_sub(1),
                        });
                    }
                    records.push(std::mem::take(&mut current_row));
                } else {
                    current_row.clear();
                }
            }
            other => {
                if field_started_quoted {
                    return Err(CsvImportError::MalformedCsv(
                        "unexpected character after closing quote".into(),
                    ));
                }
                field.push(other);
            }
        }
    }

    if in_quotes {
        return Err(CsvImportError::MalformedCsv("unterminated quoted field".into()));
    }

    if !field.is_empty() || !current_row.is_empty() || field_started_quoted {
        current_row.push(field);
        if !(current_row.len() == 1 && current_row[0].trim().is_empty()) {
            if records.len() >= max_records {
                return Err(CsvImportError::TooManyRows {
                    max: max_records.saturating_sub(1),
                });
            }
            records.push(current_row);
        }
    }

    Ok(records)
}

/// Parse bounded CSV contacts, deduplicating by normalized email within the batch.
pub fn parse_contacts_csv(
    csv_text: &str,
    max_rows: usize,
) -> Result<Vec<ImportedContact>, CsvImportError> {
    // Allow 1 header row + max_rows data rows.
    let records = parse_csv_records(csv_text, max_rows.saturating_add(1))?;
    let Some(header) = records.first() else {
        return Err(CsvImportError::Empty);
    };

    let mut email_col = None;
    let mut name_col = None;
    let mut phone_col = None;
    let mut status_col = None;
    let mut notes_col = None;
    let mut tags_col = None;

    for (idx, raw_col) in header.iter().enumerate() {
        match raw_col.trim().to_ascii_lowercase().as_str() {
            "email" | "email_normalized" => {
                if email_col.is_none() {
                    email_col = Some(idx);
                }
            }
            "display_name" | "name" => {
                if name_col.is_none() {
                    name_col = Some(idx);
                }
            }
            "phone" => {
                if phone_col.is_none() {
                    phone_col = Some(idx);
                }
            }
            "marketing_status" | "status" => {
                if status_col.is_none() {
                    status_col = Some(idx);
                }
            }
            "notes" if notes_col.is_none() => {
                notes_col = Some(idx);
            }
            "tags" if tags_col.is_none() => {
                tags_col = Some(idx);
            }
            _ => {}
        }
    }

    let Some(email_idx) = email_col else {
        return Err(CsvImportError::MissingEmailColumn);
    };

    let mut seen_emails = HashSet::new();
    let mut out = Vec::new();

    for row in records.iter().skip(1) {
        let Some(raw_email) = row.get(email_idx) else {
            continue;
        };
        let Some(email_normalized) = normalize_email(raw_email) else {
            continue;
        };
        if !seen_emails.insert(email_normalized.clone()) {
            continue;
        }
        let display_name = name_col
            .and_then(|i| row.get(i))
            .map(|s| truncate_chars(s.trim(), MAX_DISPLAY_NAME_CHARS))
            .unwrap_or_default();
        let phone = phone_col
            .and_then(|i| row.get(i))
            .map(|s| truncate_chars(s.trim(), MAX_PHONE_CHARS))
            .unwrap_or_default();
        let marketing_status = status_col
            .and_then(|i| row.get(i))
            .map(|s| canonical_marketing_status(&s.trim().to_ascii_lowercase()).to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let notes = notes_col
            .and_then(|i| row.get(i))
            .map(|s| truncate_chars(s.trim(), MAX_NOTES_CHARS))
            .unwrap_or_default();

        let mut tags = Vec::new();
        let mut seen_tags = HashSet::new();
        if let Some(raw_tags) = tags_col.and_then(|i| row.get(i)) {
            for part in raw_tags.split([',', ';']) {
                if tags.len() >= MAX_TAGS_PER_CONTACT {
                    break;
                }
                if let Some(tag) = normalize_tag(part)
                    && seen_tags.insert(tag.clone())
                {
                    tags.push(tag);
                }
            }
        }

        out.push(ImportedContact {
            email_normalized,
            display_name,
            phone,
            marketing_status,
            notes,
            tags,
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_normalization() {
        assert_eq!(
            normalize_email("  Alice.Example+tag@Example.COM "),
            Some("alice.example+tag@example.com".into())
        );
        assert_eq!(normalize_email("a@b.c"), Some("a@b.c".into()));
        assert_eq!(normalize_email(""), None);
        assert_eq!(normalize_email("no-at.example"), None);
        assert_eq!(normalize_email("@example.com"), None);
        assert_eq!(normalize_email("alice@"), None);
        assert_eq!(normalize_email("alice@localhost"), None);
        assert_eq!(normalize_email("alice@.example.com"), None);
        assert_eq!(normalize_email("alice@example.com."), None);
        assert_eq!(normalize_email("alice@example..com"), None);
        assert_eq!(normalize_email("ali ce@example.com"), None);
        assert_eq!(normalize_email("a@b@c.com"), None);
        let too_long = format!("{}@example.com", "a".repeat(250));
        assert_eq!(normalize_email(&too_long), None);
    }

    #[test]
    fn tag_normalization() {
        assert_eq!(normalize_tag(" VIP_Guest-1 "), Some("vip_guest-1".into()));
        assert_eq!(normalize_tag(""), None);
        assert_eq!(normalize_tag("bad tag"), None);
        assert_eq!(normalize_tag("bad/tag"), None);
        assert_eq!(normalize_tag(&"a".repeat(49)), None);
    }

    #[test]
    fn marketing_status_rules() {
        assert_eq!(merge_marketing_status("unknown", "subscribed"), "subscribed");
        assert_eq!(
            merge_marketing_status("subscribed", "unsubscribed"),
            "unsubscribed"
        );
        assert_eq!(
            merge_marketing_status("unsubscribed", "subscribed"),
            "unsubscribed"
        );
        assert_eq!(merge_marketing_status("unsubscribed", "bounced"), "bounced");
        assert_eq!(merge_marketing_status("bounced", "subscribed"), "bounced");

        assert!(can_update_marketing_status("unknown", "subscribed"));
        assert!(can_update_marketing_status("subscribed", "unsubscribed"));
        assert!(!can_update_marketing_status("unsubscribed", "subscribed"));
        assert!(!can_update_marketing_status("bounced", "subscribed"));
        assert!(can_update_marketing_status("unsubscribed", "bounced"));
        assert!(!can_update_marketing_status("unknown", "invalid"));
    }

    #[test]
    fn notes_merging() {
        assert_eq!(merge_notes("", ""), "");
        assert_eq!(merge_notes("  ", "note b"), "note b");
        assert_eq!(merge_notes("note a", "  "), "note a");
        assert_eq!(merge_notes("note a", "note b"), "note a\n---\nnote b");
        let big = "x".repeat(3000);
        let merged = merge_notes(&big, &big);
        assert_eq!(merged.chars().count(), MAX_NOTES_CHARS);
    }

    #[test]
    fn csv_formula_escaping_and_export() {
        assert_eq!(escape_csv_cell("hello"), "hello");
        assert_eq!(escape_csv_cell("=CMD()"), "'=CMD()");
        assert_eq!(escape_csv_cell("  +1234"), "'  +1234");
        assert_eq!(escape_csv_cell("-1+1"), "'-1+1");
        assert_eq!(escape_csv_cell("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(escape_csv_cell("\t=1"), "'\t=1");
        assert_eq!(escape_csv_cell("a,b"), "\"a,b\"");
        assert_eq!(escape_csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");

        let csv = format_contacts_csv(&[ContactExportRow {
            email_normalized: "alice@example.com".into(),
            display_name: "=Alice".into(),
            phone: "555-0100".into(),
            source: "manual".into(),
            marketing_status: "subscribed".into(),
            tags: vec!["vip".into(), "press".into()],
            notes: "Line 1\nLine 2".into(),
            created_at: "2026-12-01T12:00:00Z".into(),
            updated_at: "2026-12-01T12:00:00Z".into(),
        }]);
        assert!(csv.starts_with("email,display_name,"));
        assert!(csv.contains("'=Alice"));
        assert!(csv.contains("\"vip,press\""));
        assert!(csv.contains("\"Line 1\nLine 2\""));
    }

    #[test]
    fn csv_import_parsing_and_dedup() {
        let csv = "\u{feff}Email,Display_Name,Phone,Marketing_Status,Tags,Notes\r\n\
                   ALICE@example.com,\"Alice, A.\",555-0101,subscribed,\"vip, press, VIP\",\"Met at \"\"expo\"\"\"\r\n\
                   alice@example.com,Duplicate,,,other,ignored\r\n\
                   bad-email,Skip,,,,\r\n\
                   bob@example.com,Bob,555-0102,unsubscribed,newsletter,Opted out\r\n";
        let rows = parse_contacts_csv(csv, 500).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].email_normalized, "alice@example.com");
        assert_eq!(rows[0].display_name, "Alice, A.");
        assert_eq!(rows[0].tags, vec!["vip", "press"]);
        assert_eq!(rows[0].notes, "Met at \"expo\"");
        assert_eq!(rows[1].email_normalized, "bob@example.com");
        assert_eq!(rows[1].marketing_status, "unsubscribed");

        assert_eq!(parse_contacts_csv("", 10), Err(CsvImportError::Empty));
        assert_eq!(
            parse_contacts_csv("name,phone\nAlice,555\n", 10),
            Err(CsvImportError::MissingEmailColumn)
        );
        assert_eq!(
            parse_contacts_csv("email\na@b.co\nc@d.co\n", 1),
            Err(CsvImportError::TooManyRows { max: 1 })
        );
        assert!(matches!(
            parse_contacts_csv("email\n\"unclosed\n", 10),
            Err(CsvImportError::MalformedCsv(_))
        ));
    }
}
