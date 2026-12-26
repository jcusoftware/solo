//! Bound-parameter SQL for Studio Form-Submission Inbox (`migrations/0010_inbox.sql`).

pub const SUBMISSION_INSERT: &str = "INSERT INTO site_submissions \
(workspace_id, site_id, id, kind, form_id, source_route, submitter_email, submitter_name, \
summary, payload_json, status, created_at, expires_at, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'new', ?11, ?12, ?13)";

pub const SUBMISSION_GET: &str = "SELECT id, kind, form_id, source_route, submitter_email, \
submitter_name, summary, payload_json, status, created_at, expires_at, updated_at \
FROM site_submissions WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const SUBMISSION_LIST_ALL: &str = "SELECT id, kind, form_id, source_route, submitter_email, \
submitter_name, summary, status, created_at, expires_at, updated_at \
FROM site_submissions WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC, id DESC LIMIT ?3 OFFSET ?4";

pub const SUBMISSION_LIST_BY_STATUS: &str = "SELECT id, kind, form_id, source_route, submitter_email, \
submitter_name, summary, status, created_at, expires_at, updated_at \
FROM site_submissions WHERE workspace_id = ?1 AND site_id = ?2 AND status = ?3 \
ORDER BY created_at DESC, id DESC LIMIT ?4 OFFSET ?5";

pub const SUBMISSION_SEARCH: &str = "SELECT id, kind, form_id, source_route, submitter_email, \
submitter_name, summary, status, created_at, expires_at, updated_at \
FROM site_submissions WHERE workspace_id = ?1 AND site_id = ?2 \
AND (summary LIKE ?3 ESCAPE '\\' OR COALESCE(submitter_email, '') LIKE ?3 ESCAPE '\\' \
OR COALESCE(submitter_name, '') LIKE ?3 ESCAPE '\\' OR form_id LIKE ?3 ESCAPE '\\' \
OR source_route LIKE ?3 ESCAPE '\\') \
ORDER BY created_at DESC, id DESC LIMIT ?4 OFFSET ?5";

pub const SUBMISSION_SEARCH_BY_STATUS: &str = "SELECT id, kind, form_id, source_route, submitter_email, \
submitter_name, summary, status, created_at, expires_at, updated_at \
FROM site_submissions WHERE workspace_id = ?1 AND site_id = ?2 AND status = ?3 \
AND (summary LIKE ?4 ESCAPE '\\' OR COALESCE(submitter_email, '') LIKE ?4 ESCAPE '\\' \
OR COALESCE(submitter_name, '') LIKE ?4 ESCAPE '\\' OR form_id LIKE ?4 ESCAPE '\\' \
OR source_route LIKE ?4 ESCAPE '\\') \
ORDER BY created_at DESC, id DESC LIMIT ?5 OFFSET ?6";

pub const SUBMISSION_UPDATE_STATUS: &str = "UPDATE site_submissions \
SET status = ?4, updated_at = ?5 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const SUBMISSION_DELETE: &str = "DELETE FROM site_submissions \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const SUBMISSION_EXPORT: &str = "SELECT id, kind, form_id, source_route, submitter_email, \
submitter_name, summary, status, created_at, expires_at, updated_at \
FROM site_submissions WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC, id DESC LIMIT ?3";

pub const INBOX_SETTINGS_GET: &str = "SELECT retention_days, updated_by, updated_at \
FROM site_inbox_settings WHERE workspace_id = ?1 AND site_id = ?2";

pub const INBOX_SETTINGS_UPSERT: &str = "INSERT INTO site_inbox_settings \
(workspace_id, site_id, retention_days, updated_by, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5) \
ON CONFLICT (workspace_id, site_id) DO UPDATE SET \
retention_days = excluded.retention_days, \
updated_by = excluded.updated_by, \
updated_at = excluded.updated_at";

pub const SUBMISSION_PURGE_EXPIRED_SITE: &str = "DELETE FROM site_submissions \
WHERE workspace_id = ?1 AND site_id = ?2 AND expires_at <= ?3";

pub const SUBMISSION_PURGE_EXPIRED_GLOBAL: &str = "DELETE FROM site_submissions \
WHERE id IN (SELECT id FROM site_submissions WHERE expires_at <= ?1 LIMIT ?2)";

pub const ALL: &[(&str, &str, bool)] = &[
    ("SUBMISSION_INSERT", SUBMISSION_INSERT, true),
    ("SUBMISSION_GET", SUBMISSION_GET, true),
    ("SUBMISSION_LIST_ALL", SUBMISSION_LIST_ALL, true),
    ("SUBMISSION_LIST_BY_STATUS", SUBMISSION_LIST_BY_STATUS, true),
    ("SUBMISSION_SEARCH", SUBMISSION_SEARCH, true),
    ("SUBMISSION_SEARCH_BY_STATUS", SUBMISSION_SEARCH_BY_STATUS, true),
    ("SUBMISSION_UPDATE_STATUS", SUBMISSION_UPDATE_STATUS, true),
    ("SUBMISSION_DELETE", SUBMISSION_DELETE, true),
    ("SUBMISSION_EXPORT", SUBMISSION_EXPORT, true),
    ("INBOX_SETTINGS_GET", INBOX_SETTINGS_GET, true),
    ("INBOX_SETTINGS_UPSERT", INBOX_SETTINGS_UPSERT, true),
    ("SUBMISSION_PURGE_EXPIRED_SITE", SUBMISSION_PURGE_EXPIRED_SITE, true),
    ("SUBMISSION_PURGE_EXPIRED_GLOBAL", SUBMISSION_PURGE_EXPIRED_GLOBAL, false),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_scoped_statements_bind_workspace_as_param_1() {
        for (name, sql, tenant_scoped) in ALL {
            if *tenant_scoped {
                assert!(sql.contains("?1"), "{name} must bind workspace_id as ?1");
                assert!(
                    sql.contains("workspace_id"),
                    "{name} must reference workspace_id"
                );
            }
        }
    }
}
