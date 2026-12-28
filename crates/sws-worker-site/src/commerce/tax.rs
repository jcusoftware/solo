//! Manual regional tax calculation in integer basis points + optional Stripe Tax (`#135`).
//!
//! NOTE: Tax rules provided here are software helpers only — not legal or tax
//! advice. Site owners are responsible for tax compliance in their jurisdictions.

use serde::{Deserialize, Serialize};

pub const MAX_TAX_RATE_BPS: i64 = 3_000; // 30.00%

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaxRule {
    pub country: String,
    #[serde(default)]
    pub region: Option<String>,
    /// Rate in basis points (100 bps = 1.00%).
    pub rate_bps: i64,
    #[serde(default)]
    pub shipping_taxable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TaxConfig {
    pub stripe_tax_enabled: bool,
    pub rules: Vec<TaxRule>,
}

impl TaxConfig {
    pub fn from_json(raw: Option<&str>, stripe_tax_enabled: bool) -> Self {
        let rules: Vec<TaxRule> = raw
            .and_then(|s| serde_json::from_str::<Vec<TaxRule>>(s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|r| {
                r.country.len() == 2
                    && r.country.bytes().all(|b| b.is_ascii_alphabetic())
                    && (0..=MAX_TAX_RATE_BPS).contains(&r.rate_bps)
            })
            .map(|mut r| {
                r.country = r.country.to_ascii_uppercase();
                r.region = r.region.map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty());
                r
            })
            .collect();
        Self {
            stripe_tax_enabled,
            rules,
        }
    }

    /// Find most-specific matching rule (`country + region` before `country` wildcard).
    pub fn match_rule(&self, country: &str, region: Option<&str>) -> Option<&TaxRule> {
        let c = country.trim().to_ascii_uppercase();
        let reg = region.map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty());
        if let Some(ref r) = reg
            && let Some(exact) = self
                .rules
                .iter()
                .find(|rule| rule.country == c && rule.region.as_deref() == Some(r.as_str()))
        {
            return Some(exact);
        }
        self.rules
            .iter()
            .find(|rule| rule.country == c && rule.region.is_none())
    }

    /// Compute tax in minor integer units using half-up integer rounding.
    pub fn compute_tax_minor(
        &self,
        taxable_subtotal_minor: i64,
        shipping_minor: i64,
        country: &str,
        region: Option<&str>,
    ) -> i64 {
        if self.stripe_tax_enabled {
            return 0; // Delegated to Stripe Tax during hosted checkout.
        }
        let Some(rule) = self.match_rule(country, region) else {
            return 0;
        };
        let base = taxable_subtotal_minor.max(0)
            + if rule.shipping_taxable {
                shipping_minor.max(0)
            } else {
                0
            };
        (base.saturating_mul(rule.rate_bps) + 5_000) / 10_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_exact_regional_and_country_tax_with_rounding() {
        let cfg = TaxConfig::from_json(
            Some(
                r#"[
                    {"country":"US","region":"VA","rate_bps":600,"shipping_taxable":false},
                    {"country":"US","rate_bps":500,"shipping_taxable":true}
                ]"#,
            ),
            false,
        );
        // VA overrides country default, shipping untaxed: 6% of 1000 = 60.
        assert_eq!(cfg.compute_tax_minor(1000, 500, "us", Some("va")), 60);
        // Other US state taxes subtotal + shipping: 5% of 1500 = 75.
        assert_eq!(cfg.compute_tax_minor(1000, 500, "US", Some("CA")), 75);
        // Half-up rounding: 99 * 600 / 10000 = 5.94 -> 6.
        assert_eq!(cfg.compute_tax_minor(99, 0, "US", Some("VA")), 6);
        // Unlisted country -> 0.
        assert_eq!(cfg.compute_tax_minor(1000, 500, "CA", None), 0);
    }

    #[test]
    fn drops_out_of_range_tax_rules() {
        let cfg = TaxConfig::from_json(
            Some(r#"[{"country":"US","rate_bps":9999}]"#),
            false,
        );
        assert!(cfg.rules.is_empty());
    }
}
