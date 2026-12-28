//! Host-testable AES-256-GCM + HKDF-SHA256 authenticated encryption for
//! per-tenant OAuth provider tokens and credentials (`#148`).
//!
//! Envelope format: `v1:<24-hex-nonce>.<hex-ciphertext-with-tag>`.
//! AAD binds ciphertext to `(tenant_slug, provider, resource_id)` so encrypted
//! tokens cannot be transplanted across tenants, providers, or resources.

use std::fmt;

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

pub const ENVELOPE_PREFIX: &str = "v1:";
pub const NONCE_LEN: usize = 12;
const HKDF_INFO: &[u8] = b"sws-booking-token-v1";
const MIN_MASTER_KEY_LEN: usize = 16;

/// Associated-data binding context for a sealed credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealContext<'a> {
    pub tenant_slug: &'a str,
    pub provider: &'a str,
    pub resource_id: &'a str,
}

impl SealContext<'_> {
    fn aad_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            self.tenant_slug.len() + self.provider.len() + self.resource_id.len() + 2,
        );
        out.extend_from_slice(self.tenant_slug.as_bytes());
        out.push(b'\0');
        out.extend_from_slice(self.provider.as_bytes());
        out.push(b'\0');
        out.extend_from_slice(self.resource_id.as_bytes());
        out
    }
}

/// Safe error type that never includes key material or plaintext secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealError {
    WeakKey,
    InvalidEnvelope,
    DecryptFailed,
    EncryptFailed,
    RngUnavailable,
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::WeakKey => "encryption key missing or shorter than 16 bytes",
            Self::InvalidEnvelope => "malformed sealed secret envelope",
            Self::DecryptFailed => "failed to decrypt or authenticate secret",
            Self::EncryptFailed => "failed to encrypt secret",
            Self::RngUnavailable => "cryptographic RNG unavailable",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for SealError {}

fn derive_key(master_key: &str) -> Result<Zeroizing<[u8; 32]>, SealError> {
    if master_key.len() < MIN_MASTER_KEY_LEN {
        return Err(SealError::WeakKey);
    }
    let hk = Hkdf::<Sha256>::new(None, master_key.as_bytes());
    let mut okm = Zeroizing::new([0u8; 32]);
    hk.expand(HKDF_INFO, &mut *okm)
        .map_err(|_| SealError::EncryptFailed)?;
    Ok(okm)
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

fn from_hex(hex: &str) -> Result<Vec<u8>, SealError> {
    if hex.is_empty() || !hex.len().is_multiple_of(2) {
        return Err(SealError::InvalidEnvelope);
    }
    let nibble = |c: u8| -> Result<u8, SealError> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err(SealError::InvalidEnvelope),
        }
    };
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let (pairs, _) = bytes.as_chunks::<2>();
    for pair in pairs {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Ok(out)
}

/// Seal `plaintext` with an explicit 96-bit nonce (pure/deterministic for tests).
pub fn seal_secret(
    master_key: &str,
    ctx: &SealContext<'_>,
    plaintext: &str,
    nonce: [u8; NONCE_LEN],
) -> Result<String, SealError> {
    let key = derive_key(master_key)?;
    let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|_| SealError::EncryptFailed)?;
    let aad = ctx.aad_bytes();
    let ct = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plaintext.as_bytes(),
                aad: &aad,
            },
        )
        .map_err(|_| SealError::EncryptFailed)?;
    Ok(format!("{ENVELOPE_PREFIX}{}.{}", to_hex(&nonce), to_hex(&ct)))
}

/// Open and authenticate a `v1:<nonce>.<ct>` envelope, returning a [`Zeroizing<String>`].
pub fn open_secret(
    master_key: &str,
    ctx: &SealContext<'_>,
    sealed: &str,
) -> Result<Zeroizing<String>, SealError> {
    let rest = sealed
        .strip_prefix(ENVELOPE_PREFIX)
        .ok_or(SealError::InvalidEnvelope)?;
    let (nonce_hex, ct_hex) = rest.split_once('.').ok_or(SealError::InvalidEnvelope)?;
    let nonce_bytes = from_hex(nonce_hex)?;
    if nonce_bytes.len() != NONCE_LEN {
        return Err(SealError::InvalidEnvelope);
    }
    let nonce_arr: [u8; NONCE_LEN] = nonce_bytes
        .try_into()
        .map_err(|_| SealError::InvalidEnvelope)?;
    let ct = from_hex(ct_hex)?;
    let key = derive_key(master_key)?;
    let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|_| SealError::DecryptFailed)?;
    let aad = ctx.aad_bytes();
    let plain = Zeroizing::new(
        cipher
            .decrypt(&Nonce::from(nonce_arr), Payload { msg: &ct, aad: &aad })
            .map_err(|_| SealError::DecryptFailed)?,
    );
    let text = String::from_utf8(plain.to_vec()).map_err(|_| SealError::DecryptFailed)?;
    Ok(Zeroizing::new(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0123456789abcdef0123456789abcdef";
    const OTHER_KEY: &str = "fedcba9876543210fedcba9876543210";

    #[test]
    fn round_trip_and_aad_binding() {
        let ctx = SealContext {
            tenant_slug: "acme",
            provider: "google_calendar",
            resource_id: "staff-1",
        };
        let nonce = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let sealed = seal_secret(KEY, &ctx, "secret-refresh-token", nonce).unwrap();
        assert!(sealed.starts_with(ENVELOPE_PREFIX));
        assert!(!sealed.contains("secret-refresh-token"));

        let opened = open_secret(KEY, &ctx, &sealed).unwrap();
        assert_eq!(&*opened, "secret-refresh-token");

        // Wrong key fails
        assert_eq!(open_secret(OTHER_KEY, &ctx, &sealed), Err(SealError::DecryptFailed));

        // Mismatched tenant/provider/resource AAD fails
        for bad in [
            SealContext { tenant_slug: "other", ..ctx },
            SealContext { provider: "zoom", ..ctx },
            SealContext { resource_id: "staff-2", ..ctx },
        ] {
            assert_eq!(open_secret(KEY, &bad, &sealed), Err(SealError::DecryptFailed));
        }

        // Tampered ciphertext fails
        let mut tampered = sealed.clone();
        let last = tampered.pop().unwrap();
        tampered.push(if last == '0' { '1' } else { '0' });
        assert_eq!(open_secret(KEY, &ctx, &tampered), Err(SealError::DecryptFailed));

        // Malformed envelopes fail
        for bad in ["", "v2:00.00", "v1:abcd.ef", "v1:00112233445566778899aabb.zz"] {
            assert_eq!(open_secret(KEY, &ctx, bad), Err(SealError::InvalidEnvelope));
        }

        // Weak key fails
        assert_eq!(seal_secret("short", &ctx, "x", nonce), Err(SealError::WeakKey));
    }
}
