//! Studio orders dashboard, fulfilment, refunds, and aggregate sales reports (`#139`, `#145`).
//!
//! Tenant-scoped by `(workspace_id, site_id)` with `#65` RBAC:
//! - `GET /api/sites/{ws}/{site}/orders` — Editor+ (`Permission::Read`, JSON or WCAG 2.2 AA HTML)
//! - `POST /api/sites/{ws}/{site}/orders/{id}/fulfilment` — Publisher/Owner (`Permission::Publish`)
//! - `POST /api/sites/{ws}/{site}/orders/{id}/refund` — Publisher/Owner (`Permission::Publish`)
//! - `POST /api/sites/{ws}/{site}/orders/reconcile-refund` — Publisher/Owner (`Permission::Publish`)
//! - `GET /api/sites/{ws}/{site}/reports/sales.csv` — Editor+ (`Permission::Read`)
//! - `GET /api/sites/{ws}/{site}/reports/sales.json` — Editor+ (`Permission::Read`)

pub mod logic;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrdersRoute {
    List { workspace_id: String, site_id: String },
    Fulfilment { workspace_id: String, site_id: String, order_id: String },
    Refund { workspace_id: String, site_id: String, order_id: String },
    ReconcileRefund { workspace_id: String, site_id: String },
    SalesCsv { workspace_id: String, site_id: String },
    SalesJson { workspace_id: String, site_id: String },
}

impl OrdersRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            Self::List { workspace_id, site_id }
            | Self::Fulfilment { workspace_id, site_id, .. }
            | Self::Refund { workspace_id, site_id, .. }
            | Self::ReconcileRefund { workspace_id, site_id }
            | Self::SalesCsv { workspace_id, site_id }
            | Self::SalesJson { workspace_id, site_id } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            Self::List { .. } | Self::SalesCsv { .. } | Self::SalesJson { .. } => "GET",
            Self::Fulfilment { .. } | Self::Refund { .. } | Self::ReconcileRefund { .. } => "POST",
        }
    }
}

pub fn method_not_allowed(route: &OrdersRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

#[must_use]
pub fn parse_route(path: &str) -> Option<OrdersRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let section = parts.next()?;
    if !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (section, parts.next(), parts.next(), parts.next()) {
        ("orders", None, None, None) => Some(OrdersRoute::List {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        ("orders", Some("reconcile-refund"), None, None) => Some(OrdersRoute::ReconcileRefund {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        ("orders", Some(oid), Some("fulfilment"), None) if is_valid_id(oid) => {
            Some(OrdersRoute::Fulfilment {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                order_id: oid.to_string(),
            })
        }
        ("orders", Some(oid), Some("refund"), None) if is_valid_id(oid) => {
            Some(OrdersRoute::Refund {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                order_id: oid.to_string(),
            })
        }
        ("reports", Some("sales.csv"), None, None) => Some(OrdersRoute::SalesCsv {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        ("reports", Some("sales.json"), None, None) => Some(OrdersRoute::SalesJson {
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
    fn route_parsing() {
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/orders"),
            Some(OrdersRoute::List { workspace_id: "ws-a".into(), site_id: "site_1".into() })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/orders/ord_1/fulfilment"),
            Some(OrdersRoute::Fulfilment {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                order_id: "ord_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/orders/ord_1/refund"),
            Some(OrdersRoute::Refund {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                order_id: "ord_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/reports/sales.csv"),
            Some(OrdersRoute::SalesCsv { workspace_id: "ws-a".into(), site_id: "site_1".into() })
        );
    }
}
