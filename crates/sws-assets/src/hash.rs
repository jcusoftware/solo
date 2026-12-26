//! SHA-256 helpers (pure Rust `sha2`).

use sha2::{Digest, Sha256};

pub fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub fn sha256_hex(data: &[u8]) -> String {
    to_hex(&sha256_bytes(data))
}

/// Pure RFC 2104 HMAC-SHA256 using `sha2::Sha256` (zero new dependencies).
pub fn hmac_sha256_bytes(key: &[u8], msg: &[u8]) -> [u8; 32] {
    const BLOCK_LEN: usize = 64;
    let mut k_block = [0u8; BLOCK_LEN];
    if key.len() > BLOCK_LEN {
        let digest = sha256_bytes(key);
        k_block[..32].copy_from_slice(&digest);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_LEN];
    let mut opad = [0x5cu8; BLOCK_LEN];
    for i in 0..BLOCK_LEN {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    outer.finalize().into()
}

/// Lowercase hex-encoded RFC 2104 HMAC-SHA256.
pub fn hmac_sha256_hex(key: &[u8], msg: &[u8]) -> String {
    to_hex(&hmac_sha256_bytes(key, msg))
}

/// Incremental SHA-256 for streamed bodies (hash while teeing, never buffer to hash).
#[derive(Default)]
pub struct StreamHasher(Sha256);

impl StreamHasher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    pub fn finish_hex(self) -> String {
        to_hex(&self.0.finalize())
    }
}

/// Deterministic, tenant-unique row id for an asset: a hash over
/// `workspace \0 site \0 sha256`, so no RNG is needed and two workspaces that
/// upload identical bytes never collide on the global `assets.id` primary key.
/// 48 hex chars, prefixed `a` (generated artifacts use `g`) to fit `[a-z0-9_-]{1,64}`.
pub fn asset_row_id(workspace_id: &str, site_id: &str, sha256: &str) -> String {
    format!(
        "a{}",
        &sha256_hex(format!("{workspace_id}\0{site_id}\0{sha256}").as_bytes())[..47]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_hasher_matches_one_shot_for_any_split() {
        let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        for split in [0, 1, 63, 64, 4999, 5000] {
            let mut h = StreamHasher::new();
            h.update(&data[..split]);
            h.update(&data[split..]);
            assert_eq!(h.finish_hex(), sha256_hex(&data), "split {split}");
        }
    }

    #[test]
    fn known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn row_ids_are_tenant_unique_and_valid() {
        let h = sha256_hex(b"x");
        let a = asset_row_id("ws-a", "s", &h);
        assert_ne!(a, asset_row_id("ws-b", "s", &h));
        assert_ne!(a, asset_row_id("ws-a", "t", &h));
        assert_eq!(a, asset_row_id("ws-a", "s", &h));
        assert_eq!(a.len(), 48);
        assert!(crate::validate::is_id(&a));
    }

    #[test]
    fn hmac_sha256_rfc4231_vectors() {
        // Test Case 1
        assert_eq!(
            hmac_sha256_hex(&[0x0b; 20], b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // Test Case 2
        assert_eq!(
            hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Test Case 3
        assert_eq!(
            hmac_sha256_hex(&[0xaa; 20], &[0xdd; 50]),
            "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe"
        );
        // Test Case 4
        let key4: Vec<u8> = (0x01u8..=0x19).collect();
        assert_eq!(
            hmac_sha256_hex(&key4, &[0xcd; 50]),
            "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b"
        );
        // Key > 64 bytes (Test Case 6)
        assert_eq!(
            hmac_sha256_hex(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            ),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }
}
