//! Pure, host-testable logic for Studio Cloudflare Web Analytics (#120).
//!
//! No visitor PII (IP addresses, User-Agents, cookies, session IDs) is ever
//! parsed, stored, or returned.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{DEFAULT_SUMMARY_DAYS, MAX_SUMMARY_DAYS};

pub const CLOUDFLARE_GRAPHQL_URL: &str = "https://api.cloudflare.com/client/v4/graphql";
pub const MAX_TOP_PATHS: usize = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalyticsSettings {
    pub cf_account_id: Option<String>,
    pub cf_site_tag: Option<String>,
    pub cf_beacon_token: Option<String>,
    pub enabled: bool,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopPathCount {
    pub path: String,
    pub pageviews: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyTrafficRow {
    pub day_utc: String,
    pub pageviews: u64,
    pub visits: u64,
    pub top_paths: Vec<TopPathCount>,
    pub synced_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficSummary {
    pub days: u32,
    pub since_day_utc: String,
    pub total_pageviews: u64,
    pub total_visits: u64,
    pub last_synced_at: Option<String>,
    pub daily: Vec<DailyTrafficRow>,
    pub top_paths: Vec<TopPathCount>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedSetup {
    pub cf_account_id: Option<String>,
    pub cf_site_tag: Option<String>,
    pub cf_beacon_token: Option<String>,
    pub enabled: bool,
}

/// Validate a 32-character lowercase hexadecimal Cloudflare identifier
/// (account ID, site tag, or Web Analytics beacon token).
#[must_use]
pub fn is_valid_hex_32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn normalize_opt_hex_32(
    raw: Option<&str>,
    err_code: &'static str,
) -> Result<Option<String>, &'static str> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(val) if is_valid_hex_32(val) => Ok(Some(val.to_string())),
        Some(_) => Err(err_code),
    }
}

/// Validate `PUT /analytics/setup` input.
pub fn validate_setup_input(
    cf_account_id: Option<&str>,
    cf_site_tag: Option<&str>,
    cf_beacon_token: Option<&str>,
    enabled: bool,
) -> Result<ValidatedSetup, &'static str> {
    let cf_account_id = normalize_opt_hex_32(cf_account_id, "invalid_cf_account_id")?;
    let cf_site_tag = normalize_opt_hex_32(cf_site_tag, "invalid_cf_site_tag")?;
    let cf_beacon_token = normalize_opt_hex_32(cf_beacon_token, "invalid_cf_beacon_token")?;
    if enabled && cf_beacon_token.is_none() {
        return Err("beacon_token_required_when_enabled");
    }
    Ok(ValidatedSetup {
        cf_account_id,
        cf_site_tag,
        cf_beacon_token,
        enabled,
    })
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
    // Howard Hinnant's civil_from_days algorithm.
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

/// Strip query strings and fragments from a path so no sensitive tokens or
/// query parameters are ever persisted in `top_paths_json`.
#[must_use]
pub fn sanitize_path(raw: &str) -> String {
    let trimmed = raw.trim();
    let base = trimmed
        .split(['?', '#'])
        .next()
        .unwrap_or("/")
        .trim();
    if base.is_empty() {
        return "/".to_string();
    }
    let prefixed = if base.starts_with('/') {
        base.to_string()
    } else {
        format!("/{base}")
    };
    prefixed.chars().take(200).collect()
}

/// Aggregate top paths across daily rows, sorted by descending pageviews then path.
#[must_use]
pub fn aggregate_top_paths(rows: &[DailyTrafficRow], limit: usize) -> Vec<TopPathCount> {
    let mut totals: BTreeMap<String, u64> = BTreeMap::new();
    for row in rows {
        for tp in &row.top_paths {
            let clean = sanitize_path(&tp.path);
            let entry = totals.entry(clean).or_insert(0);
            *entry = entry.saturating_add(tp.pageviews);
        }
    }
    let mut out: Vec<TopPathCount> = totals
        .into_iter()
        .map(|(path, pageviews)| TopPathCount { path, pageviews })
        .collect();
    out.sort_by(|a, b| b.pageviews.cmp(&a.pageviews).then_with(|| a.path.cmp(&b.path)));
    out.truncate(limit);
    out
}

/// Build the Cloudflare GraphQL Analytics API request payload for cookieless
/// Web Analytics RUM pageload aggregates (`rumPageloadEventsAdaptiveGroups`).
#[must_use]
pub fn build_graphql_query(
    account_id: &str,
    site_tag: &str,
    since_day: &str,
    until_day: &str,
) -> Value {
    let query = "\
query SwsRumSummary($accountTag: String!, $siteTag: String!, $since: Date!, $until: Date!) {
  viewer {
    accounts(filter: { accountTag: $accountTag }) {
      rumPageloadEventsAdaptiveGroups(
        limit: 5000
        filter: { siteTag: $siteTag, date_geq: $since, date_leq: $until }
      ) {
        count
        sum { visits }
        dimensions { date requestPath }
      }
    }
  }
}";
    json!({
        "query": query,
        "variables": {
            "accountTag": account_id,
            "siteTag": site_tag,
            "since": since_day,
            "until": until_day,
        }
    })
}

fn is_valid_day_utc(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..10].iter().all(u8::is_ascii_digit)
}

#[derive(Default)]
struct DayBucket {
    pageviews: u64,
    visits: u64,
    paths: BTreeMap<String, u64>,
}

/// Parse a Cloudflare GraphQL `rumPageloadEventsAdaptiveGroups` response into
/// daily cookieless summary rows.
pub fn parse_graphql_response(
    body: &str,
    synced_at: &str,
) -> Result<Vec<DailyTrafficRow>, &'static str> {
    let root: Value = serde_json::from_str(body).map_err(|_| "invalid_graphql_json")?;
    if let Some(errs) = root.get("errors").and_then(Value::as_array)
        && !errs.is_empty()
    {
        return Err("cloudflare_graphql_error");
    }
    let groups = root
        .pointer("/data/viewer/accounts/0/rumPageloadEventsAdaptiveGroups")
        .and_then(Value::as_array)
        .ok_or("missing_analytics_groups")?;

    let mut by_day: BTreeMap<String, DayBucket> = BTreeMap::new();
    for g in groups {
        let Some(day) = g.pointer("/dimensions/date").and_then(Value::as_str) else {
            continue;
        };
        if !is_valid_day_utc(day) {
            continue;
        }
        let pageviews = g.get("count").and_then(Value::as_u64).unwrap_or(0);
        let visits = g
            .pointer("/sum/visits")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let path = g
            .pointer("/dimensions/requestPath")
            .and_then(Value::as_str)
            .map(sanitize_path)
            .unwrap_or_else(|| "/".to_string());

        let bucket = by_day.entry(day.to_string()).or_default();
        bucket.pageviews = bucket.pageviews.saturating_add(pageviews);
        bucket.visits = bucket.visits.saturating_add(visits);
        let path_entry = bucket.paths.entry(path).or_insert(0);
        *path_entry = path_entry.saturating_add(pageviews);
    }

    let mut rows: Vec<DailyTrafficRow> = by_day
        .into_iter()
        .map(|(day_utc, bucket)| {
            let mut top_paths: Vec<TopPathCount> = bucket
                .paths
                .into_iter()
                .map(|(path, pageviews)| TopPathCount { path, pageviews })
                .collect();
            top_paths.sort_by(|a, b| b.pageviews.cmp(&a.pageviews).then_with(|| a.path.cmp(&b.path)));
            top_paths.truncate(MAX_TOP_PATHS);
            DailyTrafficRow {
                day_utc,
                pageviews: bucket.pageviews,
                visits: bucket.visits,
                top_paths,
                synced_at: synced_at.to_string(),
            }
        })
        .collect();
    rows.sort_by(|a, b| b.day_utc.cmp(&a.day_utc));
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_HEX: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn validates_setup_inputs() {
        assert!(validate_setup_input(None, None, None, false).is_ok());
        assert_eq!(
            validate_setup_input(None, None, None, true),
            Err("beacon_token_required_when_enabled")
        );
        assert_eq!(
            validate_setup_input(Some("bad"), None, None, false),
            Err("invalid_cf_account_id")
        );
        assert_eq!(
            validate_setup_input(None, Some("BAD"), None, false),
            Err("invalid_cf_site_tag")
        );
        assert_eq!(
            validate_setup_input(None, None, Some("short"), false),
            Err("invalid_cf_beacon_token")
        );
        let ok = validate_setup_input(
            Some(VALID_HEX),
            Some(VALID_HEX),
            Some(VALID_HEX),
            true,
        )
        .expect("valid setup");
        assert!(ok.enabled);
        assert_eq!(ok.cf_beacon_token.as_deref(), Some(VALID_HEX));
    }

    #[test]
    fn clamps_days_and_computes_utc_dates() {
        assert_eq!(clamp_days(None), 30);
        assert_eq!(clamp_days(Some("0")), 1);
        assert_eq!(clamp_days(Some("7")), 7);
        assert_eq!(clamp_days(Some("999")), 90);
        assert_eq!(clamp_days(Some("abc")), 30);

        // 2026-12-01T00:00:00Z = 1796083200
        assert_eq!(utc_day_string(1_796_083_200), "2026-12-01");
        assert_eq!(since_day_utc(1_796_083_200, 1), "2026-12-01");
        assert_eq!(since_day_utc(1_796_083_200, 7), "2026-11-25");
    }

    #[test]
    fn sanitizes_paths_without_query_or_fragment() {
        assert_eq!(sanitize_path("/menu?token=secret#drinks"), "/menu");
        assert_eq!(sanitize_path("about"), "/about");
        assert_eq!(sanitize_path(""), "/");
    }

    #[test]
    fn parses_graphql_response_and_aggregates_top_paths() {
        let payload = r#"{
          "data": {
            "viewer": {
              "accounts": [{
                "rumPageloadEventsAdaptiveGroups": [
                  {
                    "count": 120,
                    "sum": { "visits": 85 },
                    "dimensions": { "date": "2026-12-02", "requestPath": "/?utm_source=x" }
                  },
                  {
                    "count": 40,
                    "sum": { "visits": 30 },
                    "dimensions": { "date": "2026-12-02", "requestPath": "/menu" }
                  },
                  {
                    "count": 60,
                    "sum": { "visits": 45 },
                    "dimensions": { "date": "2026-12-01", "requestPath": "/menu" }
                  }
                ]
              }]
            }
          }
        }"#;
        let rows = parse_graphql_response(payload, "2026-12-02T12:00:00Z").expect("parse");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].day_utc, "2026-12-02");
        assert_eq!(rows[0].pageviews, 160);
        assert_eq!(rows[0].visits, 115);
        assert_eq!(rows[1].day_utc, "2026-12-01");
        assert_eq!(rows[1].pageviews, 60);

        let top = aggregate_top_paths(&rows, 5);
        assert_eq!(top[0].path, "/");
        assert_eq!(top[0].pageviews, 120);
        assert_eq!(top[1].path, "/menu");
        assert_eq!(top[1].pageviews, 100);
    }

    #[test]
    fn rejects_graphql_error_payload() {
        let payload = r#"{"errors":[{"message":"unauthorized"}]}"#;
        assert_eq!(
            parse_graphql_response(payload, "2026-12-02T12:00:00Z"),
            Err("cloudflare_graphql_error")
        );
    }
}
