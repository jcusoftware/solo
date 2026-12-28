//! Customer account ownership helpers (`#142`).
//!
//! Ensures signed-in visitors see ONLY their own tenant-scoped orders while
//! guest checkout remains unaffected.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountOrderSummary {
    pub id: String,
    pub order_number: String,
    pub status: String,
    pub currency: String,
    pub total_minor: i64,
    pub created_at: String,
}

/// Strictly check ownership before returning an order detail or download links.
pub fn order_belongs_to_visitor(
    order_tenant: &str,
    order_visitor_id: Option<&str>,
    req_tenant: &str,
    req_visitor_id: &str,
) -> bool {
    !req_visitor_id.is_empty()
        && order_tenant == req_tenant
        && order_visitor_id == Some(req_visitor_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_strict_tenant_and_visitor_ownership() {
        assert!(order_belongs_to_visitor("shop", Some("vi_1"), "shop", "vi_1"));
        assert!(!order_belongs_to_visitor("shop", Some("vi_1"), "shop", "vi_2"));
        assert!(!order_belongs_to_visitor("shop", Some("vi_1"), "other", "vi_1"));
        assert!(!order_belongs_to_visitor("shop", None, "shop", "vi_1"));
        assert!(!order_belongs_to_visitor("shop", Some(""), "shop", ""));
    }
}
