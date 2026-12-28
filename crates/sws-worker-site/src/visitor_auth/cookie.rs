//! Cookie parsing, serialization, and token-hashing helpers for visitor auth (`#128`).
//!
//! Distinct from Studio cookies (`__Host-sws_session`, `__Host-sws_oauth`).
//! Both cookies use `__Host-` so browsers require `Secure`, `Path=/`, and no
//! `Domain` attribute. `HttpOnly` + `SameSite=Lax` prevents JS exfiltration
//! while letting top-level OAuth/magic-link navigations complete.

/// Opaque visitor session cookie (14-day lifetime).
pub const VISITOR_SESSION_COOKIE: &str = "__Host-sws_visitor";
/// Short-lived OAuth PKCE/state binding cookie (10-minute lifetime).
pub const VISITOR_OAUTH_COOKIE: &str = "__Host-sws_visitor_oauth";

pub const SESSION_MAX_AGE_SECS: i64 = 1_209_600; // 14 days
pub const OAUTH_MAX_AGE_SECS: i64 = 600; // 10 minutes
pub const MAX_COOKIE_HEADER: usize = 8 * 1024;

/// Parse cookie `name` from a `Cookie` header. Fails closed (`None`) on
/// oversized headers, duplicate cookies with the same name, or control bytes.
pub fn get<'a>(header: Option<&'a str>, name: &str) -> Option<&'a str> {
    let header = header?;
    if header.len() > MAX_COOKIE_HEADER {
        return None;
    }
    let mut found = None;
    for pair in header.split(';') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k.trim() == name {
            if found.is_some() {
                return None;
            }
            let val = v.trim().trim_matches('"');
            if val.bytes().any(|b| b <= 0x20 || b == 0x7f) {
                return None;
            }
            found = Some(val);
        }
    }
    found.filter(|v| !v.is_empty())
}

/// Format a hardened host-only `Set-Cookie` header value. Never sets `Domain`.
pub fn set(name: &str, value: &str, max_age_secs: i64) -> String {
    format!(
        "{name}={value}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Lax",
        max_age_secs.max(0)
    )
}

/// Format a `Set-Cookie` value that expires the cookie immediately.
pub fn clear(name: &str) -> String {
    set(name, "", 0)
}

/// Hash an opaque session or magic-link token with SHA-256 hex (pure Rust `sha2`).
pub fn hash_token(token: &str) -> String {
    sws_assets::hash::sha256_hex(token.as_bytes())
}

/// Constant-time byte-slice comparison.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_format_is_hardened_and_distinct_from_studio() {
        assert_ne!(VISITOR_SESSION_COOKIE, "__Host-sws_session");
        assert_ne!(VISITOR_OAUTH_COOKIE, "__Host-sws_oauth");
        let s = set(VISITOR_SESSION_COOKIE, "tok123", SESSION_MAX_AGE_SECS);
        assert_eq!(
            s,
            "__Host-sws_visitor=tok123; Path=/; Max-Age=1209600; HttpOnly; Secure; SameSite=Lax"
        );
        assert!(!s.to_ascii_lowercase().contains("domain="));
        assert_eq!(
            clear(VISITOR_OAUTH_COOKIE),
            "__Host-sws_visitor_oauth=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax"
        );
    }

    #[test]
    fn duplicate_and_hostile_cookies_fail_closed() {
        assert_eq!(
            get(Some("__Host-sws_visitor=abc; other=1"), VISITOR_SESSION_COOKIE),
            Some("abc")
        );
        assert_eq!(
            get(
                Some("__Host-sws_visitor=a; __Host-sws_visitor=b"),
                VISITOR_SESSION_COOKIE
            ),
            None
        );
        assert_eq!(
            get(Some("__Host-sws_visitor=a\nb"), VISITOR_SESSION_COOKIE),
            None
        );
        assert_eq!(
            get(Some("__Host-sws_visitor=a b"), VISITOR_SESSION_COOKIE),
            None
        );
        let big = format!("__Host-sws_visitor=ok; p={}", "x".repeat(MAX_COOKIE_HEADER));
        assert_eq!(get(Some(&big), VISITOR_SESSION_COOKIE), None);
    }

    #[test]
    fn ct_eq_and_hash_token_work() {
        assert!(ct_eq(b"secret", b"secret"));
        assert!(!ct_eq(b"secret", b"secreu"));
        assert!(!ct_eq(b"short", b"longer"));
        assert_eq!(hash_token("abc").len(), 64);
    }
}
