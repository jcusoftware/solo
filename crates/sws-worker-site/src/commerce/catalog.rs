//! Authoritative server-side product catalog loader (`commerce-catalog.json`, `#130`, `#132`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogVariant {
    pub sku: String,
    pub title: String,
    pub price_minor: i64,
    #[serde(default)]
    pub compare_at_minor: Option<i64>,
    pub currency: String,
    #[serde(default)]
    pub track_inventory: bool,
    #[serde(default = "default_true")]
    pub in_stock: bool,
    #[serde(default)]
    pub digital: bool,
    #[serde(default)]
    pub weight_grams: i64,
    #[serde(default)]
    pub digital_asset_sha256: Option<String>,
    #[serde(default)]
    pub digital_filename: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogProduct {
    pub slug: String,
    pub title: String,
    pub currency: String,
    pub variants: Vec<CatalogVariant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogManifest {
    pub currency: String,
    #[serde(default = "default_shop_path")]
    pub shop_path: String,
    #[serde(default = "default_cart_path")]
    pub cart_path: String,
    #[serde(default)]
    pub products: Vec<CatalogProduct>,
}

fn default_shop_path() -> String {
    "/shop".to_string()
}

fn default_cart_path() -> String {
    "/cart".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSku {
    pub product_slug: String,
    pub product_title: String,
    pub variant: CatalogVariant,
}

impl CatalogManifest {
    pub fn from_json(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok()
    }

    pub fn index_by_sku(&self) -> BTreeMap<String, ResolvedSku> {
        let mut map = BTreeMap::new();
        for p in &self.products {
            for v in &p.variants {
                map.insert(
                    v.sku.clone(),
                    ResolvedSku {
                        product_slug: p.slug.clone(),
                        product_title: p.title.clone(),
                        variant: v.clone(),
                    },
                );
            }
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_authoritative_sku_prices() {
        let raw = r#"{
            "currency": "USD",
            "shop_path": "/shop",
            "cart_path": "/cart",
            "products": [{
                "slug": "coffee",
                "title": "Coffee",
                "currency": "USD",
                "variants": [{"sku": "C-12", "title": "12 oz", "price_minor": 1600, "currency": "USD", "in_stock": true, "weight_grams": 340}]
            }]
        }"#;
        let manifest = CatalogManifest::from_json(raw).expect("parse");
        let idx = manifest.index_by_sku();
        assert_eq!(idx["C-12"].variant.price_minor, 1600);
        assert_eq!(idx["C-12"].variant.weight_grams, 340);
    }
}
