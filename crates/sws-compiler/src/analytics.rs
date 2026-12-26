//! Cookieless Cloudflare Web Analytics script emission (#120).
//!
//! By default, compiled sites emit zero analytics scripts and set zero cookies.
//! The Cloudflare Web Analytics beacon `<script>` is emitted ONLY when
//! `analytics.enabled` is `true` and `analytics.cloudflare_beacon_token` is a
//! valid 32-character lowercase hexadecimal token.

use sws_ir::types::AnalyticsConfig;

/// Cloudflare Web Analytics beacon script URL.
pub const CLOUDFLARE_BEACON_SRC: &str = "https://static.cloudflareinsights.com/beacon.min.js";

/// Validate a Cloudflare Web Analytics beacon token (`^[0-9a-f]{32}$`).
#[must_use]
pub fn is_valid_beacon_token(token: &str) -> bool {
    token.len() == 32 && token.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Render the cookieless Cloudflare Web Analytics `<script>` tag when explicitly
/// enabled and configured with a valid beacon token. Returns `None` otherwise.
#[must_use]
pub fn render_analytics_script(analytics: Option<&AnalyticsConfig>) -> Option<String> {
    let cfg = analytics?;
    if !cfg.enabled {
        return None;
    }
    let token = cfg.cloudflare_beacon_token.as_deref()?;
    if !is_valid_beacon_token(token) {
        return None;
    }
    Some(format!(
        "<script defer src=\"{CLOUDFLARE_BEACON_SRC}\" data-cf-beacon='{{\"token\":\"{token}\"}}'></script>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn default_none_emits_no_script() {
        assert_eq!(render_analytics_script(None), None);
    }

    #[test]
    fn disabled_config_emits_no_script() {
        let cfg = AnalyticsConfig {
            enabled: false,
            cloudflare_beacon_token: Some(VALID_TOKEN.to_string()),
            track_conversions: false,
        };
        assert_eq!(render_analytics_script(Some(&cfg)), None);
    }

    #[test]
    fn enabled_without_token_emits_no_script() {
        let cfg = AnalyticsConfig {
            enabled: true,
            cloudflare_beacon_token: None,
            track_conversions: false,
        };
        assert_eq!(render_analytics_script(Some(&cfg)), None);
    }

    #[test]
    fn invalid_token_fails_closed() {
        for bad in [
            "0123456789abcdef",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdef0123456789abcdeg",
            "0123456789abcdef'\"<script>",
        ] {
            let cfg = AnalyticsConfig {
                enabled: true,
                cloudflare_beacon_token: Some(bad.to_string()),
                track_conversions: false,
            };
            assert_eq!(render_analytics_script(Some(&cfg)), None, "token={bad}");
        }
    }

    #[test]
    fn valid_enabled_config_emits_cookieless_beacon() {
        let cfg = AnalyticsConfig {
            enabled: true,
            cloudflare_beacon_token: Some(VALID_TOKEN.to_string()),
            track_conversions: false,
        };
        let html = render_analytics_script(Some(&cfg)).expect("expected beacon script");
        assert!(html.contains(CLOUDFLARE_BEACON_SRC));
        assert!(html.contains(&format!("data-cf-beacon='{{\"token\":\"{VALID_TOKEN}\"}}'")));
        assert!(html.contains(" defer "));
        assert!(!html.contains("cookie"));
    }
}
