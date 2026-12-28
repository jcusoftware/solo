//! Tenant-scoped bound-parameter SQL for Studio product review moderation (`migrations/0019_review_moderation.sql`).

pub const REVIEW_LIST_ALL: &str = "SELECT id, product_slug, author_name, rating, title, body, \
verified_buyer, status, created_at, moderated_by, moderated_at \
FROM site_product_reviews WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC LIMIT ?3";

pub const REVIEW_LIST_BY_STATUS: &str = "SELECT id, product_slug, author_name, rating, title, body, \
verified_buyer, status, created_at, moderated_by, moderated_at \
FROM site_product_reviews WHERE workspace_id = ?1 AND site_id = ?2 AND status = ?3 \
ORDER BY created_at DESC LIMIT ?4";

pub const REVIEW_MODERATE: &str = "UPDATE site_product_reviews \
SET status = ?4, moderated_by = ?5, moderated_at = ?6 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const REVIEW_AUDIT_INSERT: &str = "INSERT INTO site_review_moderation_audit \
(workspace_id, site_id, review_id, decision, actor_id, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6) RETURNING id";

pub const ALL: &[(&str, &str, bool)] = &[
    ("REVIEW_LIST_ALL", REVIEW_LIST_ALL, true),
    ("REVIEW_LIST_BY_STATUS", REVIEW_LIST_BY_STATUS, true),
    ("REVIEW_MODERATE", REVIEW_MODERATE, true),
    ("REVIEW_AUDIT_INSERT", REVIEW_AUDIT_INSERT, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_reviews_sql_is_tenant_scoped() {
        for (name, stmt, tenant) in ALL {
            assert!(*tenant, "{name} must be tenant-scoped");
            assert!(stmt.contains("workspace_id") && stmt.contains("?1"), "{name}");
            assert!(stmt.contains("site_id") && stmt.contains("?2"), "{name}");
        }
    }
}
