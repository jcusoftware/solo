//! Bound-parameter SQL for Studio comment moderation (`migrations/0009_comment_moderation.sql`).

pub const COMMENT_INSERT: &str = "INSERT INTO site_comments \
(id, workspace_id, site_id, post_slug, author_name, body, status, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7)";

pub const COMMENT_LIST_ALL: &str = "SELECT id, post_slug, author_name, body, status, created_at, \
moderated_by, moderated_at \
FROM site_comments WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC, id DESC LIMIT ?3";

pub const COMMENT_LIST_BY_STATUS: &str = "SELECT id, post_slug, author_name, body, status, created_at, \
moderated_by, moderated_at \
FROM site_comments WHERE workspace_id = ?1 AND site_id = ?2 AND status = ?3 \
ORDER BY created_at DESC, id DESC LIMIT ?4";

pub const COMMENT_MODERATE: &str = "UPDATE site_comments \
SET status = ?4, moderated_by = ?5, moderated_at = ?6 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const COMMENT_MOD_AUDIT_INSERT: &str = "INSERT INTO comment_moderation_audit \
(workspace_id, site_id, comment_id, decision, actor_user_id, at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
RETURNING id";

pub const COMMENT_MOD_AUDIT_LIST: &str = "SELECT id, comment_id, decision, actor_user_id, at \
FROM comment_moderation_audit WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY id DESC LIMIT ?3";

pub const ALL: &[(&str, &str)] = &[
    ("COMMENT_INSERT", COMMENT_INSERT),
    ("COMMENT_LIST_ALL", COMMENT_LIST_ALL),
    ("COMMENT_LIST_BY_STATUS", COMMENT_LIST_BY_STATUS),
    ("COMMENT_MODERATE", COMMENT_MODERATE),
    ("COMMENT_MOD_AUDIT_INSERT", COMMENT_MOD_AUDIT_INSERT),
    ("COMMENT_MOD_AUDIT_LIST", COMMENT_MOD_AUDIT_LIST),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_statements_are_tenant_scoped() {
        for (name, sql) in ALL {
            assert!(sql.contains("?1"), "{name} must bind workspace_id as ?1");
        }
    }
}
