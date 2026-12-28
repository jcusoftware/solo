//! Visitor OAuth helpers (GitHub, Google, generic OIDC) with PKCE S256 (`#128`).
//!
//! Access tokens are used solely to fetch the visitor's profile and are
//! discarded immediately — never persisted in D1 or cookies.

use serde_json::Value;

use super::cookie::ct_eq;
use super::policy::{normalize_email, sanitize_return_to};

pub const DEFAULT_GITHUB_OAUTH_BASE: &str = "https://github.com";
pub const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";
pub const DEFAULT_GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const DEFAULT_GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const DEFAULT_GOOGLE_USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthProvider {
    GitHub,
    Google,
    Oidc,
}

impl OAuthProvider {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "github" => Some(Self::GitHub),
            "google" => Some(Self::Google),
            "oidc" => Some(Self::Oidc),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::Google => "google",
            Self::Oidc => "oidc",
        }
    }
}

#[derive(Debug, Clone)]
pub struct OAuthProviderConfig {
    pub provider: OAuthProvider,
    pub client_id: String,
    pub client_secret: String,
    pub auth_url: String,
    pub token_url: String,
    pub userinfo_url: String,
    pub scope: &'static str,
    pub github_emails_url: Option<String>,
}

fn is_safe_endpoint_url(raw: &str) -> bool {
    let Ok(u) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if !u.username().is_empty() || u.password().is_some() {
        return false;
    }
    match u.scheme() {
        "https" => true,
        "http" => matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "::1" | "[::1]")),
        _ => false,
    }
}

impl OAuthProviderConfig {
    pub fn github(
        client_id: String,
        client_secret: String,
        oauth_base: Option<String>,
        api_base: Option<String>,
    ) -> Self {
        let base = oauth_base
            .filter(|s| is_safe_endpoint_url(s))
            .unwrap_or_else(|| DEFAULT_GITHUB_OAUTH_BASE.to_string());
        let api = api_base
            .filter(|s| is_safe_endpoint_url(s))
            .unwrap_or_else(|| DEFAULT_GITHUB_API_BASE.to_string());
        let base = base.trim_end_matches('/');
        let api = api.trim_end_matches('/');
        Self {
            provider: OAuthProvider::GitHub,
            client_id,
            client_secret,
            auth_url: format!("{base}/login/oauth/authorize"),
            token_url: format!("{base}/login/oauth/access_token"),
            userinfo_url: format!("{api}/user"),
            scope: "read:user user:email",
            github_emails_url: Some(format!("{api}/user/emails")),
        }
    }

    pub fn google(
        client_id: String,
        client_secret: String,
        auth_url: Option<String>,
        token_url: Option<String>,
        userinfo_url: Option<String>,
    ) -> Self {
        Self {
            provider: OAuthProvider::Google,
            client_id,
            client_secret,
            auth_url: auth_url
                .filter(|s| is_safe_endpoint_url(s))
                .unwrap_or_else(|| DEFAULT_GOOGLE_AUTH_URL.to_string()),
            token_url: token_url
                .filter(|s| is_safe_endpoint_url(s))
                .unwrap_or_else(|| DEFAULT_GOOGLE_TOKEN_URL.to_string()),
            userinfo_url: userinfo_url
                .filter(|s| is_safe_endpoint_url(s))
                .unwrap_or_else(|| DEFAULT_GOOGLE_USERINFO_URL.to_string()),
            scope: "openid email profile",
            github_emails_url: None,
        }
    }

    pub fn oidc(
        client_id: String,
        client_secret: String,
        auth_url: String,
        token_url: String,
        userinfo_url: String,
    ) -> Option<Self> {
        if !is_safe_endpoint_url(&auth_url)
            || !is_safe_endpoint_url(&token_url)
            || !is_safe_endpoint_url(&userinfo_url)
        {
            return None;
        }
        Some(Self {
            provider: OAuthProvider::Oidc,
            client_id,
            client_secret,
            auth_url,
            token_url,
            userinfo_url,
            scope: "openid email profile",
            github_emails_url: None,
        })
    }
}

/// RFC 4648 base64url encoder without padding (pure, zero extra dependencies).
pub fn base64url_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i] as u32;
        let b1 = if i + 1 < input.len() { input[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        }
        if i + 2 < input.len() {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        }
        i += 3;
    }
    out
}

/// RFC 7636 PKCE S256 code challenge from a code verifier string.
pub fn pkce_s256_challenge(verifier: &str) -> String {
    let digest = sws_assets::hash::sha256_bytes(verifier.as_bytes());
    base64url_encode(&digest)
}

/// Percent-encode a query/form component (RFC 3986 unreserved pass through).
pub fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn form_encode_pairs(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", pct_encode(k), pct_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Callback URL `{public_origin}/api/auth/visitor/{provider}/callback`.
pub fn callback_url(public_origin: &str, provider: OAuthProvider) -> String {
    format!(
        "{}/api/auth/visitor/{}/callback",
        public_origin.trim_end_matches('/'),
        provider.as_str()
    )
}

/// Build the provider authorize URL including PKCE S256 challenge and state.
pub fn build_authorize_url(
    cfg: &OAuthProviderConfig,
    redirect_uri: &str,
    state: &str,
    code_verifier: &str,
) -> String {
    let challenge = pkce_s256_challenge(code_verifier);
    let sep = if cfg.auth_url.contains('?') { '&' } else { '?' };
    format!(
        "{}{sep}{}",
        cfg.auth_url,
        form_encode_pairs(&[
            ("response_type", "code"),
            ("client_id", &cfg.client_id),
            ("redirect_uri", redirect_uri),
            ("scope", cfg.scope),
            ("state", state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ])
    )
}

/// Build the token-exchange POST form body.
pub fn build_token_body(
    cfg: &OAuthProviderConfig,
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
) -> String {
    form_encode_pairs(&[
        ("grant_type", "authorization_code"),
        ("client_id", &cfg.client_id),
        ("client_secret", &cfg.client_secret),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", code_verifier),
    ])
}

/// Extract an access token from an OAuth token response (never log the return value).
pub fn parse_access_token(v: &Value) -> Option<String> {
    if v.get("error").is_some() {
        return None;
    }
    let tok = v.get("access_token").and_then(Value::as_str)?;
    if tok.is_empty() || tok.len() > 2048 || tok.bytes().any(|b| !b.is_ascii_graphic()) {
        return None;
    }
    Some(tok.to_string())
}

/// OAuth state binding stored in `__Host-sws_visitor_oauth`:
/// `{provider}:{state}:{verifier}:{pct_encoded_return_to}`.
pub fn encode_oauth_cookie(
    provider: OAuthProvider,
    state: &str,
    verifier: &str,
    return_to: &str,
) -> String {
    format!(
        "{}:{}:{}:{}",
        provider.as_str(),
        state,
        verifier,
        pct_encode(&sanitize_return_to(Some(return_to)))
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedOAuthBinding {
    pub verifier: String,
    pub return_to: String,
}

fn pct_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Verify the callback `provider` and `state` against `__Host-sws_visitor_oauth`
/// using constant-time state comparison.
pub fn verify_oauth_cookie(
    cookie: Option<&str>,
    expected_provider: OAuthProvider,
    query_state: &str,
) -> Option<VerifiedOAuthBinding> {
    if query_state.is_empty() || query_state.len() > 128 {
        return None;
    }
    let mut parts = cookie?.splitn(4, ':');
    let prov = parts.next()?;
    let state = parts.next()?;
    let verifier = parts.next()?;
    let ret_enc = parts.next()?;
    if OAuthProvider::parse(prov) != Some(expected_provider) {
        return None;
    }
    if verifier.len() < 32 || verifier.len() > 128 {
        return None;
    }
    if !ct_eq(state.as_bytes(), query_state.as_bytes()) {
        return None;
    }
    let decoded = pct_decode(ret_enc)?;
    Some(VerifiedOAuthBinding {
        verifier: verifier.to_string(),
        return_to: sanitize_return_to(Some(&decoded)),
    })
}

/// Normalized identity extracted from a provider's userinfo response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisitorProfile {
    pub provider_subject: String,
    pub email: String,
    pub display_name: String,
}

/// Normalize profile JSON from GitHub, Google, or generic OIDC.
pub fn parse_profile(
    provider: OAuthProvider,
    profile: &Value,
    fallback_email: Option<&str>,
) -> Option<VisitorProfile> {
    let subject = match provider {
        OAuthProvider::GitHub => profile
            .get("id")
            .and_then(|v| {
                v.as_i64()
                    .map(|n| n.to_string())
                    .or_else(|| v.as_str().map(str::to_string))
            })?,
        OAuthProvider::Google | OAuthProvider::Oidc => {
            profile.get("sub").and_then(Value::as_str)?.to_string()
        }
    };
    if subject.is_empty() || subject.len() > 255 {
        return None;
    }
    let email_raw = profile
        .get("email")
        .and_then(Value::as_str)
        .or(fallback_email)?;
    let email = normalize_email(email_raw)?;

    // Reject unverified OIDC/Google emails when the claim is explicitly false.
    if matches!(provider, OAuthProvider::Google | OAuthProvider::Oidc)
        && profile.get("email_verified").and_then(Value::as_bool) == Some(false)
    {
        return None;
    }

    let display_name = profile
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| profile.get("login").and_then(Value::as_str))
        .unwrap_or("")
        .trim()
        .chars()
        .take(120)
        .collect();

    Some(VisitorProfile {
        provider_subject: subject,
        email,
        display_name,
    })
}

/// Pick the primary verified email from GitHub's `/user/emails` response.
pub fn parse_github_primary_verified_email(emails: &Value) -> Option<String> {
    let arr = emails.as_array()?;
    let primary = arr.iter().find(|e| {
        e.get("primary").and_then(Value::as_bool) == Some(true)
            && e.get("verified").and_then(Value::as_bool) == Some(true)
    });
    let chosen = primary.or_else(|| {
        arr.iter()
            .find(|e| e.get("verified").and_then(Value::as_bool) == Some(true))
    })?;
    normalize_email(chosen.get("email").and_then(Value::as_str)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pkce_s256_matches_rfc7636_vector() {
        // RFC 7636 Appendix B test vector.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_s256_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn oauth_cookie_round_trips_and_rejects_mismatch() {
        let verifier = "v".repeat(43);
        let raw = encode_oauth_cookie(OAuthProvider::GitHub, "state123", &verifier, "/shop/beans");
        let ok = verify_oauth_cookie(Some(&raw), OAuthProvider::GitHub, "state123").unwrap();
        assert_eq!(ok.verifier, verifier);
        assert_eq!(ok.return_to, "/shop/beans");
        assert!(verify_oauth_cookie(Some(&raw), OAuthProvider::Google, "state123").is_none());
        assert!(verify_oauth_cookie(Some(&raw), OAuthProvider::GitHub, "wrong").is_none());
    }

    #[test]
    fn authorize_url_contains_pkce_and_state() {
        let cfg = OAuthProviderConfig::google("cid".into(), "csec".into(), None, None, None);
        let url = build_authorize_url(
            &cfg,
            "https://shop.example/api/auth/visitor/google/callback",
            "st",
            &"x".repeat(43),
        );
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=st"));
        assert!(url.contains("client_id=cid"));
    }

    #[test]
    fn profile_parser_enforces_verified_email_on_oidc() {
        let gh = parse_profile(
            OAuthProvider::GitHub,
            &json!({"id": 42, "login": "octo", "name": "Octo Cat"}),
            Some("octo@example.com"),
        )
        .unwrap();
        assert_eq!(gh.provider_subject, "42");
        assert_eq!(gh.email, "octo@example.com");

        let unverified = parse_profile(
            OAuthProvider::Google,
            &json!({"sub": "g-1", "email": "a@example.com", "email_verified": false}),
            None,
        );
        assert!(unverified.is_none());

        let verified = parse_profile(
            OAuthProvider::Oidc,
            &json!({"sub": "o-1", "email": "A@Example.com", "email_verified": true, "name": "A"}),
            None,
        )
        .unwrap();
        assert_eq!(verified.email, "a@example.com");
    }

    #[test]
    fn github_primary_verified_email_picks_verified_only() {
        let emails = json!([
            {"email": "unv@example.com", "primary": true, "verified": false},
            {"email": "ver@example.com", "primary": false, "verified": true}
        ]);
        assert_eq!(
            parse_github_primary_verified_email(&emails),
            Some("ver@example.com".into())
        );
    }
}
