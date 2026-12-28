//! Multi-currency presentment with authoritative server-side prices (`#141`).
//!
//! No client-side conversion is trusted: requested currencies must have an
//! explicit per-SKU minor-unit price configured in `COMMERCE_CURRENCY_PRICES_JSON`
//! (or match the site's base currency).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrencyTable {
    pub base_currency: String,
    /// Map of UPPERCASE ISO-4217 currency -> (SKU -> authoritative minor units).
    pub prices: BTreeMap<String, BTreeMap<String, i64>>,
}

impl CurrencyTable {
    pub fn from_json(base_currency: &str, raw: Option<&str>) -> Self {
        let base = if is_iso4217(base_currency) {
            base_currency.to_ascii_uppercase()
        } else {
            "USD".to_string()
        };
        let parsed: BTreeMap<String, BTreeMap<String, i64>> = raw
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let mut prices = BTreeMap::new();
        for (curr, sku_map) in parsed {
            if !is_iso4217(&curr) {
                continue;
            }
            let valid_map: BTreeMap<String, i64> = sku_map
                .into_iter()
                .filter(|(_, p)| (0..=100_000_000).contains(p))
                .collect();
            if !valid_map.is_empty() {
                prices.insert(curr.to_ascii_uppercase(), valid_map);
            }
        }
        Self {
            base_currency: base,
            prices,
        }
    }

    pub fn supported_currencies(&self) -> Vec<String> {
        let mut out = vec![self.base_currency.clone()];
        for c in self.prices.keys() {
            if c != &self.base_currency {
                out.push(c.clone());
            }
        }
        out
    }

    /// Resolve authoritative minor-unit price for `(sku, requested_currency)`.
    /// Returns `None` if the currency is unsupported or lacks an explicit SKU price.
    pub fn resolve_price_minor(
        &self,
        sku: &str,
        base_price_minor: i64,
        requested_currency: &str,
    ) -> Option<i64> {
        let req = requested_currency.trim().to_ascii_uppercase();
        if !is_iso4217(&req) {
            return None;
        }
        if req == self.base_currency {
            return (base_price_minor >= 0).then_some(base_price_minor);
        }
        self.prices.get(&req)?.get(sku).copied()
    }
}

pub fn is_iso4217(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())
}

pub fn is_zero_decimal(currency: &str) -> bool {
    matches!(
        currency.to_ascii_uppercase().as_str(),
        "JPY" | "KRW" | "CLP" | "VND" | "ISK"
    )
}

fn group_thousands(digits: &str, sep: char) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(ch);
    }
    out
}

/// Locale-aware currency formatting supporting zero-decimal (`JPY`, `KRW`) and
/// 2-decimal currencies (`USD`, `EUR`, `GBP`, `CAD`, `AUD`).
pub fn format_minor_locale(minor: i64, currency: &str, locale: &str) -> String {
    let curr = currency.to_ascii_uppercase();
    let sign = if minor < 0 { "-" } else { "" };
    let abs = minor.unsigned_abs();
    let loc = locale.to_ascii_lowercase();
    let eu_style = loc.starts_with("de") || loc.starts_with("fr") || loc.starts_with("es");
    let (thousands, decimal) = if eu_style { ('.', ',') } else { (',', '.') };
    let symbol = match curr.as_str() {
        "USD" => "$",
        "GBP" => "£",
        "EUR" => "€",
        "JPY" => "¥",
        "CAD" => "CA$",
        "AUD" => "A$",
        _ => "",
    };

    let number = if is_zero_decimal(&curr) {
        group_thousands(&abs.to_string(), thousands)
    } else {
        let major = group_thousands(&(abs / 100).to_string(), thousands);
        format!("{major}{decimal}{:02}", abs % 100)
    };

    if symbol.is_empty() {
        format!("{sign}{number} {curr}")
    } else if loc.starts_with("fr") || loc.starts_with("de") {
        format!("{sign}{number} {symbol}")
    } else {
        format!("{sign}{symbol}{number}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_authoritative_currency_prices_and_formats_locale_aware() {
        let tbl = CurrencyTable::from_json(
            "USD",
            Some(r#"{"EUR":{"COFFEE-12OZ":1500},"JPY":{"COFFEE-12OZ":2400}}"#),
        );
        assert_eq!(tbl.resolve_price_minor("COFFEE-12OZ", 1600, "USD"), Some(1600));
        assert_eq!(tbl.resolve_price_minor("COFFEE-12OZ", 1600, "eur"), Some(1500));
        assert_eq!(tbl.resolve_price_minor("UNKNOWN-SKU", 1600, "EUR"), None);
        assert_eq!(tbl.resolve_price_minor("COFFEE-12OZ", 1600, "CHF"), None);

        assert_eq!(format_minor_locale(123456, "USD", "en-US"), "$1,234.56");
        assert_eq!(format_minor_locale(123456, "EUR", "de-DE"), "1.234,56 €");
        assert_eq!(format_minor_locale(2400, "JPY", "ja-JP"), "¥2,400");
        assert_eq!(format_minor_locale(5000, "CHF", "en-US"), "50.00 CHF");
    }
}
