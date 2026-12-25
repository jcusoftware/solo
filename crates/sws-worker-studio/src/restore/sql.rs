//! Bound-parameter SQL for site-wide restore points (`migrations/0008_restore_points.sql`).

pub const BLOB_INSERT: &str = "INSERT OR IGNORE INTO site_revision_blobs \
(workspace_id, site_id, revision_id, ir_json, ir_sha256, byte_size, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";

pub const BLOB_GET: &str = "SELECT ir_json, ir_sha256, byte_size \
FROM site_revision_blobs WHERE workspace_id = ?1 AND site_id = ?2 AND revision_id = ?3";

pub const REVISIONS_LIST: &str = "SELECT r.id, r.revision, r.ir_sha256, r.byte_size, r.created_by, r.created_at, \
CASE WHEN b.revision_id IS NOT NULL THEN 1 ELSE 0 END AS has_snapshot \
FROM site_revisions r \
LEFT JOIN site_revision_blobs b ON b.workspace_id = r.workspace_id AND b.site_id = r.site_id AND b.revision_id = r.id \
WHERE r.workspace_id = ?1 AND r.site_id = ?2 \
ORDER BY r.revision DESC LIMIT ?3";

pub const RESTORE_REVISION_INSERT: &str = "INSERT INTO site_revisions \
(workspace_id, site_id, id, revision, ir_sha256, byte_size, created_by, created_at) \
SELECT ?1, ?2, ?3, COALESCE(MAX(revision), 0) + 1, ?4, ?5, ?6, ?7 \
FROM site_revisions WHERE workspace_id = ?1 AND site_id = ?2 \
RETURNING id, revision";

pub const RESTORE_AUDIT_INSERT: &str = "INSERT INTO restore_audit \
(workspace_id, site_id, source_revision_id, new_revision_id, actor_user_id, result, error_code, reason, at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
RETURNING id";

pub const RESTORE_AUDIT_LIST: &str = "SELECT id, source_revision_id, new_revision_id, actor_user_id, \
result, error_code, reason, at \
FROM restore_audit WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY id DESC LIMIT ?3";

pub const ALL: &[(&str, &str)] = &[
    ("BLOB_INSERT", BLOB_INSERT),
    ("BLOB_GET", BLOB_GET),
    ("REVISIONS_LIST", REVISIONS_LIST),
    ("RESTORE_REVISION_INSERT", RESTORE_REVISION_INSERT),
    ("RESTORE_AUDIT_INSERT", RESTORE_AUDIT_INSERT),
    ("RESTORE_AUDIT_LIST", RESTORE_AUDIT_LIST),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_are_tenant_scoped_and_never_rewrite_history() {
        for (name, sql) in ALL {
            assert!(sql.contains("?1"), "{name} must bind workspace_id as ?1");
            assert!(
                !sql.starts_with("UPDATE") && !sql.starts_with("DELETE"),
                "{name} must never mutate or delete revision history"
            );
        }
    }
}
