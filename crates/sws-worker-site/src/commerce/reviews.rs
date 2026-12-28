//! Moderated product reviews with verified-buyer flag and approved-only JSON-LD (`#144`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_REVIEW_AUTHOR_CHARS: usize = 100;
pub const MAX_REVIEW_TITLE_CHARS: usize = 140;
pub const MAX_REVIEW_BODY_CHARS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedReview {
    pub product_slug: String,
    pub author_name: String,
    pub rating: i64,
    pub title: String,
    pub body: String,
    pub turnstile_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicReview {
    pub id: String,
    pub author_name: String,
    pub rating: i64,
    pub title: String,
    pub body: String,
    pub verified_buyer: bool,
    pub status: String,
    pub created_at: String,
}

/// Validate a public product review submission (`POST /api/reviews`).
pub fn validate_review_submission(fields: &BTreeMap<String, String>) -> Result<ValidatedReview, &'static str> {
    if fields
        .get("website")
        .is_some_and(|v| !v.trim().is_empty())
    {
        return Err("honeypot");
    }
    let product_slug = fields
        .get("product_slug")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if !crate::comments::is_valid_post_slug(&product_slug) {
        return Err("invalid_product_slug");
    }
    let author_name = fields
        .get("author_name")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if author_name.is_empty() || author_name.chars().count() > MAX_REVIEW_AUTHOR_CHARS {
        return Err("invalid_author_name");
    }
    let rating = fields
        .get("rating")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|r| (1..=5).contains(r))
        .ok_or("invalid_rating")?;
    let title = fields
        .get("title")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if title.chars().count() > MAX_REVIEW_TITLE_CHARS {
        return Err("title_too_long");
    }
    let body = fields
        .get("body")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if body.is_empty() || body.chars().count() > MAX_REVIEW_BODY_CHARS {
        return Err("invalid_body");
    }
    let turnstile_token = fields
        .get("cf-turnstile-response")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(ValidatedReview {
        product_slug,
        author_name,
        rating,
        title,
        body,
        turnstile_token,
    })
}

/// Emit schema.org `AggregateRating` + `Review` JSON-LD strictly for `approved` reviews.
/// Returns `None` when zero approved reviews exist.
pub fn build_approved_reviews_json_ld(product_name: &str, reviews: &[PublicReview]) -> Option<Value> {
    let approved: Vec<&PublicReview> = reviews
        .iter()
        .filter(|r| r.status == "approved" && (1..=5).contains(&r.rating))
        .collect();
    if approved.is_empty() {
        return None;
    }
    let sum: i64 = approved.iter().map(|r| r.rating).sum();
    let count = approved.len() as i64;
    let avg = format!("{:.2}", (sum as f64) / (count as f64));
    let review_nodes: Vec<Value> = approved
        .iter()
        .map(|r| {
            json!({
                "@type": "Review",
                "author": { "@type": "Person", "name": r.author_name },
                "datePublished": r.created_at,
                "name": r.title,
                "reviewBody": r.body,
                "reviewRating": {
                    "@type": "Rating",
                    "ratingValue": r.rating,
                    "bestRating": 5,
                    "worstRating": 1,
                }
            })
        })
        .collect();
    Some(json!({
        "@context": "https://schema.org",
        "@type": "Product",
        "name": product_name,
        "aggregateRating": {
            "@type": "AggregateRating",
            "ratingValue": avg,
            "reviewCount": count,
            "bestRating": 5,
            "worstRating": 1,
        },
        "review": review_nodes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_review_and_emits_approved_only_json_ld() {
        let mut fields = BTreeMap::new();
        fields.insert("product_slug".into(), "hearth-roast".into());
        fields.insert("author_name".into(), "Sam".into());
        fields.insert("rating".into(), "5".into());
        fields.insert("title".into(), "Great!".into());
        fields.insert("body".into(), "Smooth finish.".into());
        assert!(validate_review_submission(&fields).is_ok());

        fields.insert("rating".into(), "6".into());
        assert_eq!(validate_review_submission(&fields), Err("invalid_rating"));

        let pending = PublicReview {
            id: "r1".into(),
            author_name: "Pending".into(),
            rating: 1,
            title: "Hidden".into(),
            body: "Pending review".into(),
            verified_buyer: false,
            status: "pending".into(),
            created_at: "2026-12-27T12:00:00Z".into(),
        };
        assert!(build_approved_reviews_json_ld("Coffee", std::slice::from_ref(&pending)).is_none());

        let approved = PublicReview {
            id: "r2".into(),
            status: "approved".into(),
            rating: 5,
            verified_buyer: true,
            ..pending.clone()
        };
        let ld = build_approved_reviews_json_ld("Coffee", &[pending, approved]).expect("json-ld");
        assert_eq!(ld["aggregateRating"]["reviewCount"], 1);
        assert_eq!(ld["aggregateRating"]["ratingValue"], "5.00");
        assert_eq!(ld["review"].as_array().unwrap().len(), 1);
    }
}
