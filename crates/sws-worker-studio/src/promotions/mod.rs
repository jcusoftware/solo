//! Studio promotions management (discount codes & gift cards ledger, `#137`).
//!
//! Tenant-scoped by `(workspace_id, site_id)` with `#65` RBAC:
//! - `GET /api/sites/{ws}/{site}/promotions/discounts` — Editor+ (`Permission::Read`)
//! - `PUT /api/sites/{ws}/{site}/promotions/discounts/{code}` — Publisher/Owner (`Permission::Publish`)
//! - `GET /api/sites/{ws}/{site}/promotions/gift-cards` — Editor+ (`Permission::Read`)
//! - `POST /api/sites/{ws}/{site}/promotions/gift-cards` — Publisher/Owner (`Permission::Publish`)

pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromotionsRoute {
    DiscountsList {
        workspace_id: String,
        site_id: String,
    },
    DiscountUpsert {
        workspace_id: String,
        site_id: String,
        code: String,
    },
    GiftCardsList {
        workspace_id: String,
        site_id: String,
    },
    GiftCardCreate {
        workspace_id: String,
        site_id: String,
    },
}

impl PromotionsRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            Self::DiscountsList { workspace_id, site_id }
            | Self::DiscountUpsert { workspace_id, site_id, .. }
            | Self::GiftCardsList { workspace_id, site_id }
            | Self::GiftCardCreate { workspace_id, site_id } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            Self::DiscountsList { .. } => "GET",
            Self::DiscountUpsert { .. } => "PUT",
            Self::GiftCardsList { .. } | Self::GiftCardCreate { .. } => "GET, POST",
        }
    }
}

pub fn method_not_allowed(route: &PromotionsRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Validate normalized uppercase promo code (`^[A-Z0-9_-]{3,32}$`).
pub fn is_valid_promo_code(code: &str) -> bool {
    (3..=32).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

#[must_use]
pub fn parse_route(path: &str) -> Option<PromotionsRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let section = parts.next()?;
    if section != "promotions" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (Some("discounts"), None, None) => Some(PromotionsRoute::DiscountsList {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("discounts"), Some(code), None) if is_valid_promo_code(code) => {
            Some(PromotionsRoute::DiscountUpsert {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                code: code.to_string(),
            })
        }
        (Some("gift-cards"), None, None) => Some(PromotionsRoute::GiftCardsList {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_and_code_validation() {
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/promotions/discounts"),
            Some(PromotionsRoute::DiscountsList {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/promotions/discounts/SAVE20"),
            Some(PromotionsRoute::DiscountUpsert {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                code: "SAVE20".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/promotions/discounts/bad"),
            None
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/promotions/gift-cards"),
            Some(PromotionsRoute::GiftCardsList {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
    }
}
