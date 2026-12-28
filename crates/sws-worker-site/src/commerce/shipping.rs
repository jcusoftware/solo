//! Flat, weight-based, free-over, and zone-based shipping rate rules (`#136`).
//!
//! Label printing is an external fulfilment integration, intentionally not built in.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ShippingRateKind {
    Flat {
        rate_minor: i64,
    },
    WeightBased {
        base_minor: i64,
        per_kg_minor: i64,
    },
    FreeOver {
        threshold_minor: i64,
        rate_minor: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShippingZone {
    pub id: String,
    pub label: String,
    pub countries: Vec<String>,
    #[serde(default)]
    pub rate: Option<ShippingRateKind>,
    #[serde(default)]
    pub flat_minor: Option<i64>,
}

impl ShippingZone {
    pub fn is_valid(&self) -> bool {
        !self.id.is_empty()
            && !self.countries.is_empty()
            && self
                .countries
                .iter()
                .all(|c| c == "*" || (c.len() == 2 && c.bytes().all(|b| b.is_ascii_alphabetic())))
    }

    pub fn matches_country(&self, country: &str) -> bool {
        let c = country.trim().to_ascii_uppercase();
        self.countries
            .iter()
            .any(|z| z == "*" || z.eq_ignore_ascii_case(&c))
    }

    pub fn compute_minor(&self, subtotal_minor: i64, total_weight_grams: i64) -> i64 {
        let rate = match &self.rate {
            Some(r) => r,
            None => return self.flat_minor.unwrap_or(0).max(0),
        };
        match rate {
            ShippingRateKind::Flat { rate_minor } => (*rate_minor).max(0),
            ShippingRateKind::WeightBased {
                base_minor,
                per_kg_minor,
            } => {
                let kg = (total_weight_grams.max(0) + 999) / 1000;
                (*base_minor).max(0).saturating_add(kg.saturating_mul((*per_kg_minor).max(0)))
            }
            ShippingRateKind::FreeOver {
                threshold_minor,
                rate_minor,
            } => {
                if subtotal_minor >= (*threshold_minor).max(0) {
                    0
                } else {
                    (*rate_minor).max(0)
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ShippingConfig {
    pub zones: Vec<ShippingZone>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShippingQuote {
    pub zone_id: String,
    pub method: String,
    pub amount_minor: i64,
}

impl ShippingConfig {
    pub fn from_json(raw: Option<&str>) -> Self {
        let zones = raw
            .and_then(|s| serde_json::from_str::<Vec<ShippingZone>>(s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(ShippingZone::is_valid)
            .collect();
        Self { zones }
    }

    /// Compute authoritative shipping quote; digital-only carts ship free.
    pub fn quote(
        &self,
        country: &str,
        subtotal_minor: i64,
        total_weight_grams: i64,
        all_digital: bool,
    ) -> ShippingQuote {
        if all_digital {
            return ShippingQuote {
                zone_id: "digital".into(),
                method: "digital_delivery".into(),
                amount_minor: 0,
            };
        }
        let zone = self
            .zones
            .iter()
            .find(|z| z.matches_country(country) && !z.countries.iter().any(|c| c == "*"))
            .or_else(|| self.zones.iter().find(|z| z.matches_country(country)));
        match zone {
            Some(z) => ShippingQuote {
                zone_id: z.id.clone(),
                method: z.label.clone(),
                amount_minor: z.compute_minor(subtotal_minor, total_weight_grams),
            },
            None => ShippingQuote {
                zone_id: "default".into(),
                method: "standard".into(),
                amount_minor: 0,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_flat_weight_free_over_and_digital_shipping() {
        let cfg = ShippingConfig::from_json(Some(
            r#"[
                {"id":"us-free","label":"US Free Over $50","countries":["US"],"rate":{"kind":"free_over","threshold_minor":5000,"rate_minor":800}},
                {"id":"eu-wt","label":"EU Weight","countries":["DE","FR"],"rate":{"kind":"weight_based","base_minor":1000,"per_kg_minor":500}},
                {"id":"intl","label":"International Flat","countries":["*"],"rate":{"kind":"flat","rate_minor":2500}}
            ]"#,
        ));
        assert_eq!(cfg.quote("US", 3000, 500, false).amount_minor, 800);
        assert_eq!(cfg.quote("US", 5000, 500, false).amount_minor, 0);
        // 1200g rounds up to 2 kg -> 1000 + 2*500 = 2000.
        assert_eq!(cfg.quote("DE", 2000, 1200, false).amount_minor, 2000);
        assert_eq!(cfg.quote("JP", 2000, 500, false).amount_minor, 2500);
        assert_eq!(cfg.quote("JP", 2000, 0, true).amount_minor, 0);
    }
}
