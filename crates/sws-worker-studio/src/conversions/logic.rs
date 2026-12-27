//! Pure, host-testable logic for Studio conversion analytics (#121).
//!
//! Zero visitor PII (IPs, user agents, cookies, visitor IDs) is ever
//! parsed, stored, or returned.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{DEFAULT_SUMMARY_DAYS, MAX_INGEST_ITEMS, MAX_SUMMARY_DAYS};

pub const MAX_TOP_ROUTES: usize = 15;
pub const MAX_EVENT_KEY_LEN: usize = 64;
pub const MAX_ROUTE_LEN: usize = 200;
pub const MAX_INGEST_COUNT: u64 = 100_000;

pub const ALLOWED_EVENT_TYPES: &[&str] = &[
    "form_submit",
    "cta_click",
    "booking_created",
    "newsletter_signup",
    "checkout_started",
];

#[derive(Debug, Clone, Deserialize)]
pub struct IngestItem {
    pub day_utc: String,
    pub event_type: String,
    pub event_key: String,
    #[serde(default)]
    pub source_route: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedConversionRow {
    pub day_utc: String,
    pub event_type: String,
    pub event_key: String,
    pub source_route: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversionTypeTotal {
    pub event_type: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyConversionPoint {
    pub day_utc: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopRouteConversion {
    pub source_route: String,
    pub event_type: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversionSummary {
    pub days: u32,
    pub since_day_utc: String,
    pub total_conversions: u64,
    pub by_type: Vec<ConversionTypeTotal>,
    pub daily: Vec<DailyConversionPoint>,
    pub top_routes: Vec<TopRouteConversion>,
}

#[must_use]
pub fn is_valid_event_type(s: &str) -> bool {
    ALLOWED_EVENT_TYPES.contains(&s)
}

#[must_use]
pub fn is_valid_day_utc(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..10].iter().all(u8::is_ascii_digit)
}

#[must_use]
pub fn sanitize_event_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_EVENT_KEY_LEN {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|b| matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-' | b'.' | b':'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Strip query strings and fragments from a route so no sensitive tokens or
/// PII query parameters are ever persisted.
#[must_use]
pub fn sanitize_route(raw: &str) -> String {
    let trimmed = raw.trim();
    let base = trimmed.split(['?', '#']).next().unwrap_or("/").trim();
    if base.is_empty() {
        return "/".to_string();
    }
    let prefixed = if base.starts_with('/') {
        base.to_string()
    } else {
        format!("/{base}")
    };
    prefixed.chars().take(MAX_ROUTE_LEN).collect()
}

/// Parse and clamp `?days=` query parameter (`1..=90`, default `30`).
#[must_use]
pub fn clamp_days(raw: Option<&str>) -> u32 {
    raw.and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(DEFAULT_SUMMARY_DAYS)
        .clamp(1, MAX_SUMMARY_DAYS)
}

/// Convert Unix epoch seconds to `YYYY-MM-DD` in UTC (proleptic Gregorian).
#[must_use]
pub fn utc_day_string(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}-{d:02}")
}

/// Compute the inclusive UTC start date (`YYYY-MM-DD`) for a `days`-day window.
#[must_use]
pub fn since_day_utc(now_secs: i64, days: u32) -> String {
    let span = i64::from(days.saturating_sub(1));
    utc_day_string(now_secs.saturating_sub(span * 86_400))
}

/// Validate and coalesce a batch of conversion ingest rows.
pub fn validate_ingest_items(
    items: Vec<IngestItem>,
) -> Result<Vec<ValidatedConversionRow>, &'static str> {
    if items.is_empty() {
        return Err("empty_events");
    }
    if items.len() > MAX_INGEST_ITEMS {
        return Err("too_many_events");
    }
    let mut buckets: BTreeMap<(String, String, String, String), u64> = BTreeMap::new();
    for item in items {
        let day_utc = item.day_utc.trim();
        if !is_valid_day_utc(day_utc) {
            return Err("invalid_day_utc");
        }
        let event_type = item.event_type.trim();
        if !is_valid_event_type(event_type) {
            return Err("invalid_event_type");
        }
        let Some(event_key) = sanitize_event_key(&item.event_key) else {
            return Err("invalid_event_key");
        };
        if item.count == 0 || item.count > MAX_INGEST_COUNT {
            return Err("invalid_event_count");
        }
        let source_route = sanitize_route(&item.source_route);
        let key = (
            day_utc.to_string(),
            event_type.to_string(),
            event_key,
            source_route,
        );
        let entry = buckets.entry(key).or_insert(0);
        *entry = entry.saturating_add(item.count);
    }
    Ok(buckets
        .into_iter()
        .map(
            |((day_utc, event_type, event_key, source_route), count)| ValidatedConversionRow {
                day_utc,
                event_type,
                event_key,
                source_route,
                count,
            },
        )
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_coalesces_ingest_items() {
        let rows = validate_ingest_items(vec![
            IngestItem {
                day_utc: "2026-12-01".into(),
                event_type: "form_submit".into(),
                event_key: "inquire".into(),
                source_route: "/contact?utm_source=x".into(),
                count: 2,
            },
            IngestItem {
                day_utc: "2026-12-01".into(),
                event_type: "form_submit".into(),
                event_key: "inquire".into(),
                source_route: "/contact".into(),
                count: 3,
            },
        ])
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source_route, "/contact");
        assert_eq!(rows[0].count, 5);
    }

    #[test]
    fn rejects_invalid_ingest_inputs() {
        assert_eq!(validate_ingest_items(vec![]), Err("empty_events"));
        assert_eq!(
            validate_ingest_items(vec![IngestItem {
                day_utc: "2026-12".into(),
                event_type: "form_submit".into(),
                event_key: "inquire".into(),
                source_route: "/".into(),
                count: 1,
            }]),
            Err("invalid_day_utc")
        );
        assert_eq!(
            validate_ingest_items(vec![IngestItem {
                day_utc: "2026-12-01".into(),
                event_type: "unknown_type".into(),
                event_key: "inquire".into(),
                source_route: "/".into(),
                count: 1,
            }]),
            Err("invalid_event_type")
        );
    }
}
