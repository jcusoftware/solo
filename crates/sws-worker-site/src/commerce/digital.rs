//! Signed, expiring, download-limited digital product delivery (`#138`).
//!
//! Uses pure-Rust RFC 2104 HMAC-SHA256 via `sws_assets::hash::hmac_sha256_hex`
//! and constant-time comparison. Assets are NEVER served from public static `ASSETS`.

use crate::visitor_auth::cookie::ct_eq;

pub const DEFAULT_DOWNLOAD_TTL_SECS: u64 = 7 * 24 * 3600; // 7 days
pub const DEFAULT_MAX_DOWNLOADS: i64 = 5;

fn canonical_message(
    tenant_slug: &str,
    entitlement_id: &str,
    asset_sha256: &str,
    expires_unix: u64,
) -> String {
    format!("{tenant_slug}\n{entitlement_id}\n{asset_sha256}\n{expires_unix}")
}

/// Produce a hex HMAC-SHA256 signature for a digital entitlement download link.
pub fn sign_download(
    secret: &str,
    tenant_slug: &str,
    entitlement_id: &str,
    asset_sha256: &str,
    expires_unix: u64,
) -> String {
    let msg = canonical_message(tenant_slug, entitlement_id, asset_sha256, expires_unix);
    sws_assets::hash::hmac_sha256_hex(secret.as_bytes(), msg.as_bytes())
}

/// Verify signature and expiry in constant time.
pub fn verify_download_signature(
    secret: &str,
    tenant_slug: &str,
    entitlement_id: &str,
    asset_sha256: &str,
    expires_unix: u64,
    provided_sig: &str,
    now_secs: u64,
) -> bool {
    if secret.is_empty() || provided_sig.len() != 64 || now_secs > expires_unix {
        return false;
    }
    let expected = sign_download(secret, tenant_slug, entitlement_id, asset_sha256, expires_unix);
    ct_eq(
        expected.as_bytes(),
        provided_sig.to_ascii_lowercase().as_bytes(),
    )
}

/// Sanitize a download filename for `Content-Disposition: attachment`.
pub fn safe_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    if cleaned.trim_matches('.').is_empty() {
        "download.bin".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_verifies_rejects_tamper_and_expiry() {
        let sha = "a".repeat(64);
        let sig = sign_download("secret-key", "shop", "ent_1", &sha, 2000);
        assert!(verify_download_signature("secret-key", "shop", "ent_1", &sha, 2000, &sig, 1500));
        assert!(!verify_download_signature("secret-key", "shop", "ent_1", &sha, 2000, &sig, 2001));
        assert!(!verify_download_signature("wrong-key", "shop", "ent_1", &sha, 2000, &sig, 1500));
        assert!(!verify_download_signature("secret-key", "other", "ent_1", &sha, 2000, &sig, 1500));
        assert_eq!(safe_filename("../../evil\"file.pdf"), ".._.._evil_file.pdf");
    }
}
