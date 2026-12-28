//! Bound-parameter, tenant-scoped SQL for Studio inventory (`migrations/0016_commerce_inventory.sql`).

pub const INVENTORY_LIST: &str = "SELECT variant_sku, stock_qty, track_inventory, updated_by, updated_at \
FROM site_inventory WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY variant_sku ASC LIMIT ?3";

pub const INVENTORY_GET: &str = "SELECT variant_sku, stock_qty, track_inventory, updated_by, updated_at \
FROM site_inventory WHERE workspace_id = ?1 AND site_id = ?2 AND variant_sku = ?3";

pub const INVENTORY_UPSERT: &str = "INSERT INTO site_inventory \
(workspace_id, site_id, variant_sku, stock_qty, track_inventory, updated_by, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
ON CONFLICT (workspace_id, site_id, variant_sku) DO UPDATE SET \
stock_qty = excluded.stock_qty, \
track_inventory = excluded.track_inventory, \
updated_by = excluded.updated_by, \
updated_at = excluded.updated_at";

pub const INVENTORY_ADJUST_ATOMIC: &str = "UPDATE site_inventory \
SET stock_qty = stock_qty + ?4, updated_by = ?5, updated_at = ?6 \
WHERE workspace_id = ?1 AND site_id = ?2 AND variant_sku = ?3 AND stock_qty + ?4 >= 0 \
RETURNING stock_qty, track_inventory";

pub const INVENTORY_AUDIT_INSERT: &str = "INSERT INTO site_inventory_audit \
(workspace_id, site_id, variant_sku, delta, reason, actor_id, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
RETURNING id";

pub const INVENTORY_AUDIT_LIST: &str = "SELECT id, variant_sku, delta, reason, actor_id, created_at \
FROM site_inventory_audit WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY id DESC LIMIT ?3";

pub const ALL: &[(&str, &str, bool)] = &[
    ("INVENTORY_LIST", INVENTORY_LIST, true),
    ("INVENTORY_GET", INVENTORY_GET, true),
    ("INVENTORY_UPSERT", INVENTORY_UPSERT, true),
    ("INVENTORY_ADJUST_ATOMIC", INVENTORY_ADJUST_ATOMIC, true),
    ("INVENTORY_AUDIT_INSERT", INVENTORY_AUDIT_INSERT, true),
    ("INVENTORY_AUDIT_LIST", INVENTORY_AUDIT_LIST, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_statements_are_tenant_scoped() {
        for (name, sql, tenant) in ALL {
            assert!(*tenant, "{name} must be tenant-scoped");
            assert!(
                sql.contains("workspace_id") && sql.contains("?1"),
                "{name} must bind workspace_id as ?1"
            );
            assert!(
                sql.contains("site_id") && sql.contains("?2"),
                "{name} must bind site_id as ?2"
            );
        }
    }
}
