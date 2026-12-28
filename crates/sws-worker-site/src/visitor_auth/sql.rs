//! Tenant-scoped, bound-parameter SQL for visitor identity (`migrations/0007_visitor_identity.sql`).

pub const UPSERT_IDENTITY: &str = "INSERT INTO visitor_identities \
(id, tenant_slug, email, display_name, created_at, updated_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?5) \
ON CONFLICT (tenant_slug, email) DO UPDATE SET \
display_name = CASE WHEN excluded.display_name != '' THEN excluded.display_name ELSE visitor_identities.display_name END, \
updated_at = excluded.updated_at \
RETURNING id, email, display_name";

pub const FIND_IDENTITY_BY_OAUTH: &str = "SELECT v.id, v.email, v.display_name \
FROM visitor_oauth_links l \
JOIN visitor_identities v ON v.id = l.visitor_id AND v.tenant_slug = l.tenant_slug \
WHERE l.tenant_slug = ?1 AND l.provider = ?2 AND l.provider_subject = ?3";

pub const LINK_OAUTH: &str = "INSERT INTO visitor_oauth_links \
(tenant_slug, provider, provider_subject, visitor_id, email, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
ON CONFLICT (tenant_slug, provider, provider_subject) DO UPDATE SET \
email = excluded.email";

pub const FIND_IDENTITY_BY_EMAIL: &str = "SELECT id, email, display_name \
FROM visitor_identities WHERE tenant_slug = ?1 AND email = ?2";

pub const CREATE_SESSION: &str = "INSERT INTO visitor_sessions \
(id, tenant_slug, visitor_id, token_hash, created_at, expires_at, last_seen_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?5)";

pub const FIND_SESSION_BY_HASH: &str = "SELECT s.id AS session_id, v.id AS visitor_id, v.email, v.display_name, s.expires_at \
FROM visitor_sessions s \
JOIN visitor_identities v ON v.id = s.visitor_id AND v.tenant_slug = s.tenant_slug \
WHERE s.tenant_slug = ?1 AND s.token_hash = ?2 AND s.expires_at > ?3";

pub const TOUCH_SESSION: &str = "UPDATE visitor_sessions \
SET last_seen_at = ?3 WHERE tenant_slug = ?1 AND id = ?2";

pub const DELETE_SESSION_BY_HASH: &str = "DELETE FROM visitor_sessions \
WHERE tenant_slug = ?1 AND token_hash = ?2";

pub const PURGE_EXPIRED_SESSIONS: &str = "DELETE FROM visitor_sessions \
WHERE tenant_slug = ?1 AND expires_at <= ?2";

pub const INSERT_MAGIC_LINK: &str = "INSERT INTO visitor_magic_links \
(token_hash, tenant_slug, email, return_to, created_at, expires_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6)";

pub const CONSUME_MAGIC_LINK: &str = "UPDATE visitor_magic_links \
SET consumed_at = ?2 \
WHERE tenant_slug = ?1 AND token_hash = ?3 AND consumed_at IS NULL AND expires_at > ?2 \
RETURNING email, return_to";

pub const PURGE_EXPIRED_MAGIC_LINKS: &str = "DELETE FROM visitor_magic_links \
WHERE tenant_slug = ?1 AND expires_at <= ?2";

pub const ALL: &[(&str, &str, bool)] = &[
    ("UPSERT_IDENTITY", UPSERT_IDENTITY, true),
    ("FIND_IDENTITY_BY_OAUTH", FIND_IDENTITY_BY_OAUTH, true),
    ("LINK_OAUTH", LINK_OAUTH, true),
    ("FIND_IDENTITY_BY_EMAIL", FIND_IDENTITY_BY_EMAIL, true),
    ("CREATE_SESSION", CREATE_SESSION, true),
    ("FIND_SESSION_BY_HASH", FIND_SESSION_BY_HASH, true),
    ("TOUCH_SESSION", TOUCH_SESSION, true),
    ("DELETE_SESSION_BY_HASH", DELETE_SESSION_BY_HASH, true),
    ("PURGE_EXPIRED_SESSIONS", PURGE_EXPIRED_SESSIONS, true),
    ("INSERT_MAGIC_LINK", INSERT_MAGIC_LINK, true),
    ("CONSUME_MAGIC_LINK", CONSUME_MAGIC_LINK, true),
    ("PURGE_EXPIRED_MAGIC_LINKS", PURGE_EXPIRED_MAGIC_LINKS, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_statements_are_tenant_scoped() {
        for (name, sql, tenant) in ALL {
            assert!(*tenant, "{name} must be marked tenant-scoped");
            assert!(
                sql.contains("tenant_slug") && sql.contains("?1"),
                "{name} must scope by tenant_slug = ?1"
            );
        }
    }
}
