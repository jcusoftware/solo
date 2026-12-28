//! Core bookings: pure slot math, multi-resource calendars, encrypted provider
//! sync, and Worker HTTP handlers (`#44`, `#146`, `#147`, `#148`, `#149`, `#150`).
//!
//! Pure logic stays outside `#[cfg(target_arch = "wasm32")]` per `AGENTS.md` §3.
//! All D1 queries use bound parameters and never `unwrap()` user input.

pub mod payments;
pub mod reminders;
pub mod slots;
pub mod sql;
pub mod sync;

#[cfg(target_arch = "wasm32")]
pub mod http;

#[cfg(target_arch = "wasm32")]
pub use http as wasm;

pub use slots::{capacity_allows, overlaps, slot_at, subtract_blackouts, subtract_intervals};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub start: i64,
    pub end: i64,
}

/// Workers rate-limit binding guarding `GET /api/bookings/slots`.
pub const SLOTS_LIMIT_BINDING: &str = "BOOKING_SLOTS_LIMIT";

/// Default resource identifier for legacy single-resource sites.
pub const DEFAULT_RESOURCE_ID: &str = "default";

/// Maps the slot-listing rate-limit check to a rejection (`status`, error code),
/// or `None` when the request may proceed. Fail closed if unavailable.
pub fn slots_limit_rejection(check: Option<bool>) -> Option<(u16, &'static str)> {
    match check {
        Some(true) => None,
        Some(false) => Some((429, "rate_limited")),
        None => Some((503, "rate_limit_unavailable")),
    }
}

/// Validate a resource or service identifier against `[a-z0-9][a-z0-9_-]{0,63}`.
pub fn is_valid_booking_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9')
        && bytes[1..]
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// Parse an optional party size (`1..=500`). Defaults to `1` when omitted/empty.
pub fn parse_party_size(raw: Option<&str>) -> Option<u16> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Some(1),
        Some(s) => s.parse::<u16>().ok().filter(|&n| (1..=500).contains(&n)),
    }
}

/// Generate a URL-safe opaque booking reference (`b<hex>`).
pub fn is_valid_booking_ref(r: &str) -> bool {
    let bytes = r.as_bytes();
    bytes.len() >= 4
        && bytes.len() <= 64
        && bytes.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ids_and_party_size() {
        assert!(is_valid_booking_id("default"));
        assert!(is_valid_booking_id("staff-1_a"));
        assert!(!is_valid_booking_id(""));
        assert!(!is_valid_booking_id("BAD"));
        assert!(!is_valid_booking_id("../x"));
        assert_eq!(parse_party_size(None), Some(1));
        assert_eq!(parse_party_size(Some("")), Some(1));
        assert_eq!(parse_party_size(Some("4")), Some(4));
        assert_eq!(parse_party_size(Some("0")), None);
        assert_eq!(parse_party_size(Some("501")), None);
        assert_eq!(parse_party_size(Some("abc")), None);
    }

    #[test]
    fn overlap_is_symmetric_and_buffer_is_half_open() {
        let a = Interval { start: 0, end: 1800 };
        let b = Interval { start: 1800, end: 3600 };
        assert!(!overlaps(a, b, 0));
        assert!(overlaps(a, b, 900));
        assert!(overlaps(b, a, 900));
        assert!(overlaps(a, Interval { start: 2699, end: 4499 }, 900));
        assert!(!overlaps(a, Interval { start: 2700, end: 4500 }, 900));
        assert!(overlaps(a, Interval { start: 600, end: 1200 }, 0));
    }

    #[test]
    fn slots_limit_fails_closed_when_the_binding_is_unavailable() {
        assert_eq!(slots_limit_rejection(Some(true)), None);
        assert_eq!(slots_limit_rejection(Some(false)), Some((429, "rate_limited")));
        assert_eq!(slots_limit_rejection(None), Some((503, "rate_limit_unavailable")));
    }

    #[test]
    fn wrangler_configs_declare_the_slots_limit_binding() {
        let needle = format!("\"name\": \"{SLOTS_LIMIT_BINDING}\"");
        for (path, config) in [
            ("wrangler.jsonc", include_str!("../../../../wrangler.jsonc")),
            (
                "deploy/cloudflare/wrangler.site.example.jsonc",
                include_str!("../../../../deploy/cloudflare/wrangler.site.example.jsonc"),
            ),
        ] {
            assert!(
                config.contains("\"ratelimits\"") && config.contains(&needle),
                "{path} must declare the {SLOTS_LIMIT_BINDING} ratelimits binding"
            );
        }
    }
}
