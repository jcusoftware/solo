//! Studio per-variant inventory management (`#131`).
//!
//! Tenant-scoped by `(workspace_id, site_id)` with `#65` RBAC:
//! - `GET /api/sites/{ws}/{site}/inventory` — Editor+ (`Permission::Read`)
//! - `PUT /api/sites/{ws}/{site}/inventory/{sku}` — Publisher/Owner (`Permission::Publish`)
//! - `POST /api/sites/{ws}/{site}/inventory/{sku}/adjust` — Publisher/Owner (`Permission::Publish`)

pub mod logic;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InventoryRoute {
    List {
        workspace_id: String,
        site_id: String,
    },
    SetStock {
        workspace_id: String,
        site_id: String,
        sku: String,
    },
    AdjustStock {
        workspace_id: String,
        site_id: String,
        sku: String,
    },
}

impl InventoryRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            InventoryRoute::List {
                workspace_id,
                site_id,
            }
            | InventoryRoute::SetStock {
                workspace_id,
                site_id,
                ..
            }
            | InventoryRoute::AdjustStock {
                workspace_id,
                site_id,
                ..
            } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            InventoryRoute::List { .. } => "GET",
            InventoryRoute::SetStock { .. } => "PUT",
            InventoryRoute::AdjustStock { .. } => "POST",
        }
    }
}

pub fn method_not_allowed(route: &InventoryRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/sites/{ws}/{site}/inventory[/{sku}[/adjust]]`.
#[must_use]
pub fn parse_route(path: &str) -> Option<InventoryRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let tail = parts.next()?;
    if tail != "inventory" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => Some(InventoryRoute::List {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some(sku), None, None) if logic::is_valid_sku(sku) => Some(InventoryRoute::SetStock {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
            sku: sku.to_string(),
        }),
        (Some(sku), Some("adjust"), None) if logic::is_valid_sku(sku) => {
            Some(InventoryRoute::AdjustStock {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                sku: sku.to_string(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_parsing() {
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/inventory"),
            Some(InventoryRoute::List {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/inventory/COFFEE-12OZ"),
            Some(InventoryRoute::SetStock {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                sku: "COFFEE-12OZ".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/inventory/COFFEE-12OZ/adjust"),
            Some(InventoryRoute::AdjustStock {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                sku: "COFFEE-12OZ".into(),
            })
        );
        assert_eq!(parse_route("/api/sites/ws-a/site_1/inventory/bad%20sku"), None);
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/inventory/SKU-1/other"),
            None
        );
    }
}
