//! Visitor identity configuration, CSRF checks, and input normalization (`#128`, `#129`).

use super::oauth::{OAuthProvider, OAuthProviderConfig};

pub const DEFAULT_TENANT_SLUG: &str = "default";
pub const DEFAULT_RETURN_TO: &str = "/account";
pub const MAX_EMAIL_LEN: usize = 254;
pub const MAX_RETURN_TO_LEN: usize = 256;

/// Runtime configuration resolved from Worker env vars/secrets.
#[derive(Debug, Clone)]
pub struct VisitorAuthConfig {
    pub tenant_slug: String,
    pub public_origin: Option<String>,
    pub github: Option<OAuthProviderConfig>,
    pub google: Option<OAuthProviderConfig>,
    pub oidc: Option<OAuthProviderConfig>,
    pub magic_link_enabled: bool,
}

impl VisitorAuthConfig {
    /// True when at least one sign-in mechanism is configured and an origin is set.
    pub fn is_enabled(&self) -> bool {
        self.public_origin.is_some()
            && (self.github.is_some()
                || self.google.is_some()
                || self.oidc.is_some()
                || self.magic_link_enabled)
    }

    /// Fetch the config for a specific OAuth provider if enabled.
    pub fn provider(&self, provider: OAuthProvider) -> Option<&OAuthProviderConfig> {
        self.public_origin.as_ref()?;
        match provider {
            OAuthProvider::GitHub => self.github.as_ref(),
            OAuthProvider::Google => self.google.as_ref(),
            OAuthProvider::Oidc => self.oidc.as_ref(),
        }
    }

    /// Build from a closure reading env vars/secrets (host-testable).
    pub fn from_lookup<F>(mut get_var: F) -> Self
    where
        F: FnMut(&str) -> Option<String>,
    {
        let non_empty = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

        let tenant_slug = non_empty(get_var("TENANT_SLUG"))
            .filter(|s| is_valid_tenant_slug(s))
            .unwrap_or_else(|| DEFAULT_TENANT_SLUG.to_string());

        let public_origin = non_empty(get_var("VISITOR_AUTH_ORIGIN"))
            .or_else(|| non_empty(get_var("PUBLIC_ORIGIN")))
            .and_then(|raw| normalize_public_origin(&raw));

        let github = match (
            non_empty(get_var("VISITOR_GITHUB_CLIENT_ID")),
            non_empty(get_var("VISITOR_GITHUB_CLIENT_SECRET")),
        ) {
            (Some(id), Some(secret)) => Some(OAuthProviderConfig::github(
                id,
                secret,
                non_empty(get_var("VISITOR_GITHUB_OAUTH_BASE")),
                non_empty(get_var("VISITOR_GITHUB_API_BASE")),
            )),
            _ => None,
        };

        let google = match (
            non_empty(get_var("VISITOR_GOOGLE_CLIENT_ID")),
            non_empty(get_var("VISITOR_GOOGLE_CLIENT_SECRET")),
        ) {
            (Some(id), Some(secret)) => Some(OAuthProviderConfig::google(
                id,
                secret,
                non_empty(get_var("VISITOR_GOOGLE_AUTH_URL")),
                non_empty(get_var("VISITOR_GOOGLE_TOKEN_URL")),
                non_empty(get_var("VISITOR_GOOGLE_USERINFO_URL")),
            )),
            _ => None,
        };

        let oidc = match (
            non_empty(get_var("VISITOR_OIDC_CLIENT_ID")),
            non_empty(get_var("VISITOR_OIDC_CLIENT_SECRET")),
            non_empty(get_var("VISITOR_OIDC_AUTH_URL")),
            non_empty(get_var("VISITOR_OIDC_TOKEN_URL")),
            non_empty(get_var("VISITOR_OIDC_USERINFO_URL")),
        ) {
            (Some(id), Some(secret), Some(auth_url), Some(token_url), Some(userinfo_url)) => {
                OAuthProviderConfig::oidc(id, secret, auth_url, token_url, userinfo_url)
            }
            _ => None,
        };

        // Magic links are strictly opt-in AND require BYO email credentials.
        let magic_flag = non_empty(get_var("VISITOR_MAGIC_LINK_ENABLED"))
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let has_resend = non_empty(get_var("RESEND_API_KEY")).is_some()
            && non_empty(get_var("RESEND_FROM")).is_some();

        Self {
            tenant_slug,
            public_origin,
            github,
            google,
            oidc,
            magic_link_enabled: magic_flag && has_resend,
        }
    }
}

/// Validates a tenant slug against `[a-z0-9][a-z0-9_-]{0,63}`.
pub fn is_valid_tenant_slug(slug: &str) -> bool {
    let bytes = slug.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    let first = matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9');
    let rest = bytes[1..]
        .iter()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'));
    first && rest
}

/// Normalize a public origin (`https://host[:port]`, or `http://localhost|127.0.0.1[:port]`
/// for local testing). Rejects paths, queries, fragments, and credentials.
pub fn normalize_public_origin(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    if parsed.query().is_some() || parsed.fragment().is_some() || parsed.path() != "/" {
        return None;
    }
    let host = parsed.host_str()?;
    match parsed.scheme() {
        "https" => Some(parsed.origin().ascii_serialization()),
        "http" if matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]") => {
            Some(parsed.origin().ascii_serialization())
        }
        _ => None,
    }
}

/// Allow only same-origin relative paths starting with `/` (rejecting `//`, `\`,
/// control chars, or whitespace). Falls back to `/account`.
pub fn sanitize_return_to(raw: Option<&str>) -> String {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return DEFAULT_RETURN_TO.to_string();
    };
    if s.len() > MAX_RETURN_TO_LEN
        || !s.starts_with('/')
        || s.starts_with("//")
        || s.contains('\\')
        || s.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return DEFAULT_RETURN_TO.to_string();
    }
    s.to_string()
}

/// Exact-match CSRF `Origin` verification for state-changing POST endpoints.
pub fn verify_csrf_origin(origin_header: Option<&str>, expected_origin: &str) -> bool {
    let Some(actual) = origin_header.and_then(normalize_public_origin) else {
        return false;
    };
    let Some(expected) = normalize_public_origin(expected_origin) else {
        return false;
    };
    actual == expected
}

/// Trim, lowercase, and validate an email address (bounded <= 254 chars).
pub fn normalize_email(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.len() < 3 || s.len() > MAX_EMAIL_LEN {
        return None;
    }
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (local, domain) = s.split_once('@')?;
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
    {
        return None;
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn default_config_is_disabled_and_magic_link_requires_flag_and_resend() {
        let empty = VisitorAuthConfig::from_lookup(|_| None);
        assert!(!empty.is_enabled());
        assert!(!empty.magic_link_enabled);

        let flag_only = VisitorAuthConfig::from_lookup(|k| match k {
            "VISITOR_AUTH_ORIGIN" => Some("https://shop.example".into()),
            "VISITOR_MAGIC_LINK_ENABLED" => Some("true".into()),
            _ => None,
        });
        assert!(!flag_only.magic_link_enabled);
        assert!(!flag_only.is_enabled());

        let resend_only = VisitorAuthConfig::from_lookup(|k| match k {
            "VISITOR_AUTH_ORIGIN" => Some("https://shop.example".into()),
            "RESEND_API_KEY" => Some("re_test".into()),
            "RESEND_FROM" => Some("Shop <noreply@shop.example>".into()),
            _ => None,
        });
        assert!(!resend_only.magic_link_enabled);

        let mut map = BTreeMap::new();
        map.insert("VISITOR_AUTH_ORIGIN", "https://shop.example");
        map.insert("VISITOR_MAGIC_LINK_ENABLED", "true");
        map.insert("RESEND_API_KEY", "re_test");
        map.insert("RESEND_FROM", "Shop <noreply@shop.example>");
        let both = VisitorAuthConfig::from_lookup(|k| map.get(k).map(|v| (*v).to_string()));
        assert!(both.magic_link_enabled);
        assert!(both.is_enabled());
    }

    #[test]
    fn sanitize_return_to_blocks_open_redirects() {
        assert_eq!(sanitize_return_to(Some("/account/orders")), "/account/orders");
        assert_eq!(sanitize_return_to(Some("/shop?sort=asc")), "/shop?sort=asc");
        assert_eq!(sanitize_return_to(Some("//evil.example")), "/account");
        assert_eq!(sanitize_return_to(Some("https://evil.example")), "/account");
        assert_eq!(sanitize_return_to(Some("/\\evil.example")), "/account");
        assert_eq!(sanitize_return_to(Some("/ok\nSet-Cookie:x")), "/account");
        assert_eq!(sanitize_return_to(None), "/account");
    }

    #[test]
    fn csrf_origin_requires_exact_match() {
        assert!(verify_csrf_origin(
            Some("https://shop.example"),
            "https://shop.example"
        ));
        assert!(verify_csrf_origin(
            Some("http://127.0.0.1:8787"),
            "http://127.0.0.1:8787"
        ));
        assert!(!verify_csrf_origin(
            Some("https://evil.example"),
            "https://shop.example"
        ));
        assert!(!verify_csrf_origin(
            Some("http://shop.example"),
            "https://shop.example"
        ));
        assert!(!verify_csrf_origin(None, "https://shop.example"));
    }

    #[test]
    fn normalize_email_handles_valid_and_invalid() {
        assert_eq!(
            normalize_email("  Alice@Example.COM "),
            Some("alice@example.com".into())
        );
        assert_eq!(normalize_email("not-an-email"), None);
        assert_eq!(normalize_email("a@b@c.com"), None);
        assert_eq!(normalize_email("a@localhost"), None);
        assert_eq!(normalize_email("a@.example"), None);
        assert_eq!(normalize_email("a b@example.com"), None);
    }
}
