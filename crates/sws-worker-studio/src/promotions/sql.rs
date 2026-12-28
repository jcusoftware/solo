//! Tenant-scoped bound-parameter SQL for Studio promotions (`migrations/0017_commerce_promotions.sql`).

pub const DISCOUNT_LIST: &str = "SELECT code, kind, value, min_subtotal_minor, max_redemptions, \
active, starts_at, expires_at, updated_by, updated_at \
FROM site_discount_codes WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY code ASC LIMIT ?3";

pub const DISCOUNT_UPSERT: &str = "INSERT INTO site_discount_codes \
(workspace_id, site_id, code, kind, value, min_subtotal_minor, max_redemptions, active, starts_at, expires_at, updated_by, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
ON CONFLICT (workspace_id, site_id, code) DO UPDATE SET \
kind = excluded.kind, value = excluded.value, min_subtotal_minor = excluded.min_subtotal_minor, \
max_redemptions = excluded.max_redemptions, active = excluded.active, \
starts_at = excluded.starts_at, expires_at = excluded.expires_at, \
updated_by = excluded.updated_by, updated_at = excluded.updated_at";

pub const GIFT_CARD_LIST: &str = "SELECT id, last4, currency, initial_minor, active, expires_at, created_by, created_at \
FROM site_gift_cards WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC LIMIT ?3";

pub const GIFT_CARD_INSERT: &str = "INSERT INTO site_gift_cards \
(workspace_id, site_id, id, code_hash, last4, currency, initial_minor, active, expires_at, created_by, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9, ?10)";

pub const GIFT_CARD_LEDGER_INSERT: &str = "INSERT INTO site_gift_card_ledger \
(workspace_id, site_id, gift_card_id, delta_minor, balance_after_minor, reason, actor_id, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) RETURNING id";

pub const GIFT_CARD_LEDGER_LIST: &str = "SELECT id, gift_card_id, delta_minor, balance_after_minor, reason, actor_id, created_at \
FROM site_gift_card_ledger WHERE workspace_id = ?1 AND site_id = ?2 AND gift_card_id = ?3 \
ORDER BY id DESC LIMIT ?4";

pub const ALL: &[(&str, &str, bool)] = &[
    ("DISCOUNT_LIST", DISCOUNT_LIST, true),
    ("DISCOUNT_UPSERT", DISCOUNT_UPSERT, true),
    ("GIFT_CARD_LIST", GIFT_CARD_LIST, true),
    ("GIFT_CARD_INSERT", GIFT_CARD_INSERT, true),
    ("GIFT_CARD_LEDGER_INSERT", GIFT_CARD_LEDGER_INSERT, true),
    ("GIFT_CARD_LEDGER_LIST", GIFT_CARD_LEDGER_LIST, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_promotions_sql_is_tenant_scoped() {
        for (name, stmt, tenant) in ALL {
            assert!(*tenant, "{name} must be tenant-scoped");
            assert!(
                stmt.contains("workspace_id") && stmt.contains("?1"),
                "{name} must bind workspace_id as ?1"
            );
            assert!(
                stmt.contains("site_id") && stmt.contains("?2"),
                "{name} must bind site_id as ?2"
            );
        }
    }
}
