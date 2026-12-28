//! Pure validation helpers for Studio inventory endpoints (`#131`).

pub const MAX_STOCK_QTY: i64 = 1_000_000;
pub const MAX_ADJUST_DELTA: i64 = 100_000;
pub const MAX_REASON_LEN: usize = 120;

/// Validate a variant SKU against `^[A-Za-z0-9_-]{1,64}$`.
#[must_use]
pub fn is_valid_sku(sku: &str) -> bool {
    let bytes = sku.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

#[must_use]
pub fn is_valid_stock_qty(qty: i64) -> bool {
    (0..=MAX_STOCK_QTY).contains(&qty)
}

#[must_use]
pub fn is_valid_delta(delta: i64) -> bool {
    delta != 0 && (-MAX_ADJUST_DELTA..=MAX_ADJUST_DELTA).contains(&delta)
}

#[must_use]
pub fn sanitize_reason(raw: Option<&str>, default: &str) -> String {
    let cleaned: String = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default)
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_REASON_LEN)
        .collect();
    if cleaned.is_empty() {
        default.to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_stock_and_deltas() {
        assert!(is_valid_sku("COFFEE-12OZ"));
        assert!(!is_valid_sku(""));
        assert!(!is_valid_sku("bad sku"));
        assert!(is_valid_stock_qty(0));
        assert!(is_valid_stock_qty(500));
        assert!(!is_valid_stock_qty(-1));
        assert!(is_valid_delta(5));
        assert!(is_valid_delta(-5));
        assert!(!is_valid_delta(0));
        assert_eq!(sanitize_reason(Some("  Restock\n "), "manual"), "Restock");
        assert_eq!(sanitize_reason(None, "manual"), "manual");
    }
}
