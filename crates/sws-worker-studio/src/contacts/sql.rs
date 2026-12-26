//! Bound-parameter SQL for Studio contacts (`migrations/0011_contacts.sql`).

pub const CONTACT_LIST: &str = "SELECT id, email_normalized, display_name, phone, source, \
marketing_status, notes, created_at, updated_at \
FROM site_contacts WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY updated_at DESC, id DESC LIMIT ?3";

pub const CONTACT_GET: &str = "SELECT id, email_normalized, display_name, phone, source, \
marketing_status, notes, created_at, updated_at \
FROM site_contacts WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const CONTACT_GET_BY_EMAIL: &str = "SELECT id, email_normalized, display_name, phone, source, \
marketing_status, notes, created_at, updated_at \
FROM site_contacts WHERE workspace_id = ?1 AND site_id = ?2 AND email_normalized = ?3";

pub const CONTACT_INSERT: &str = "INSERT INTO site_contacts \
(workspace_id, site_id, id, email_normalized, display_name, phone, source, marketing_status, notes, created_at, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)";

pub const CONTACT_UPDATE: &str = "UPDATE site_contacts \
SET display_name = ?4, phone = ?5, marketing_status = ?6, notes = ?7, updated_at = ?8 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const CONTACT_DELETE: &str = "DELETE FROM site_contacts \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const CONTACT_TAG_LIST: &str = "SELECT tag FROM site_contact_tags \
WHERE workspace_id = ?1 AND site_id = ?2 AND contact_id = ?3 ORDER BY tag";

pub const CONTACT_TAG_LIST_SITE: &str = "SELECT contact_id, tag FROM site_contact_tags \
WHERE workspace_id = ?1 AND site_id = ?2 ORDER BY contact_id, tag";

pub const CONTACT_TAG_UPSERT: &str = "INSERT OR IGNORE INTO site_contact_tags \
(workspace_id, site_id, contact_id, tag) VALUES (?1, ?2, ?3, ?4)";

pub const CONTACT_TAG_DELETE_FOR_CONTACT: &str = "DELETE FROM site_contact_tags \
WHERE workspace_id = ?1 AND site_id = ?2 AND contact_id = ?3";

pub const CONTACT_TAG_TRANSFER: &str = "INSERT OR IGNORE INTO site_contact_tags \
(workspace_id, site_id, contact_id, tag) \
SELECT workspace_id, site_id, ?4, tag FROM site_contact_tags \
WHERE workspace_id = ?1 AND site_id = ?2 AND contact_id = ?3";

pub const SUBMISSIONS_DELETE_BY_EMAIL: &str = "DELETE FROM site_submissions \
WHERE workspace_id = ?1 AND site_id = ?2 AND lower(submitter_email) = ?3";

pub const CONTACT_AUDIT_INSERT: &str = "INSERT INTO contact_audit \
(workspace_id, site_id, action, primary_contact_id, merged_contact_id, actor_user_id, details_json, at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
RETURNING id";

pub const CONTACT_AUDIT_LIST: &str = "SELECT id, action, primary_contact_id, merged_contact_id, \
actor_user_id, details_json, at \
FROM contact_audit WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY id DESC LIMIT ?3";

pub const ALL: &[(&str, &str, bool)] = &[
    ("CONTACT_LIST", CONTACT_LIST, true),
    ("CONTACT_GET", CONTACT_GET, true),
    ("CONTACT_GET_BY_EMAIL", CONTACT_GET_BY_EMAIL, true),
    ("CONTACT_INSERT", CONTACT_INSERT, true),
    ("CONTACT_UPDATE", CONTACT_UPDATE, true),
    ("CONTACT_DELETE", CONTACT_DELETE, true),
    ("CONTACT_TAG_LIST", CONTACT_TAG_LIST, true),
    ("CONTACT_TAG_LIST_SITE", CONTACT_TAG_LIST_SITE, true),
    ("CONTACT_TAG_UPSERT", CONTACT_TAG_UPSERT, true),
    (
        "CONTACT_TAG_DELETE_FOR_CONTACT",
        CONTACT_TAG_DELETE_FOR_CONTACT,
        true,
    ),
    ("CONTACT_TAG_TRANSFER", CONTACT_TAG_TRANSFER, true),
    ("SUBMISSIONS_DELETE_BY_EMAIL", SUBMISSIONS_DELETE_BY_EMAIL, true),
    ("CONTACT_AUDIT_INSERT", CONTACT_AUDIT_INSERT, true),
    ("CONTACT_AUDIT_LIST", CONTACT_AUDIT_LIST, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_statements_are_tenant_scoped() {
        for (name, sql, tenant_scoped) in ALL {
            assert!(tenant_scoped, "{name} must be tenant_scoped = true");
            assert!(sql.contains("?1"), "{name} must bind workspace_id as ?1");
        }
    }
}
