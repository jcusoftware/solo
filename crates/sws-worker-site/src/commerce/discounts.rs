//! Discount codes and gift-card validation/calculation helpers (`#137`).

/// Normalize and validate a promo code (`^[A-Z0-9_-]{3,32}$`).
pub fn normalize_promo_code(raw: &str) -> Option<String> {
    let code = raw.trim().to_ascii_uppercase();
    if !(3..=32).contains(&code.len()) {
        return None;
    }
    if !code
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    Some(code)
}

/// Normalize and validate a gift card code (`^[A-Z0-9-]{6,64}$`).
pub fn normalize_gift_card_code(raw: &str) -> Option<String> {
    let code = raw.trim().to_ascii_uppercase();
    if !(6..=64).contains(&code.len()) {
        return None;
    }
    if !code
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
    {
        return None;
    }
    Some(code)
}

/// SHA-256 hash of a normalized gift card code (never stored in plaintext).
pub fn hash_gift_card_code(normalized_code: &str) -> String {
    sws_assets::hash::sha256_hex(normalized_code.as_bytes())
}

/// Compute discount in minor integer units, capped at `subtotal_minor`.
pub fn compute_discount_minor(kind: &str, value: i64, subtotal_minor: i64, min_subtotal_minor: i64) -> i64 {
    if subtotal_minor <= 0 || subtotal_minor < min_subtotal_minor.max(0) || value <= 0 {
        return 0;
    }
    let raw = match kind {
        "percent" => {
            let pct = value.min(100);
            (subtotal_minor.saturating_mul(pct) + 50) / 100
        }
        "fixed_minor" => value,
        _ => 0,
    };
    raw.min(subtotal_minor)
}

/// Compute gift-card amount to apply, capped at both available balance and remaining total.
pub fn compute_gift_card_apply(available_balance_minor: i64, remaining_total_minor: i64) -> i64 {
    if available_balance_minor <= 0 || remaining_total_minor <= 0 {
        return 0;
    }
    available_balance_minor.min(remaining_total_minor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_codes_and_caps_discounts() {
        assert_eq!(normalize_promo_code(" save20 "), Some("SAVE20".into()));
        assert_eq!(normalize_promo_code("ab"), None);
        assert_eq!(normalize_promo_code("bad code"), None);

        assert_eq!(compute_discount_minor("percent", 20, 1000, 500), 200);
        assert_eq!(compute_discount_minor("percent", 20, 400, 500), 0);
        assert_eq!(compute_discount_minor("fixed_minor", 5000, 1000, 0), 1000);
        assert_eq!(compute_gift_card_apply(1500, 800), 800);
        assert_eq!(compute_gift_card_apply(500, 800), 500);
    }
}
