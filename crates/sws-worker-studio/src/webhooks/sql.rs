//! Bound-parameter SQL for `webhook_endpoints` and `webhook_deliveries` (`migrations/0012_webhooks.sql`).

pub const WEBHOOK_ENDPOINT_INSERT: &str = "INSERT INTO webhook_endpoints \
(id, workspace_id, site_id, url, events_json, secret_salt, secret_hash, enabled, created_by, created_at, updated_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)";

pub const WEBHOOK_ENDPOINT_COUNT: &str = "SELECT COUNT(*) AS cnt FROM webhook_endpoints \
WHERE workspace_id = ?1 AND site_id = ?2";

pub const WEBHOOK_ENDPOINT_LIST: &str = "SELECT id, workspace_id, site_id, url, events_json, \
enabled, created_by, created_at, updated_at \
FROM webhook_endpoints WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC, id DESC LIMIT ?3";

pub const WEBHOOK_ENDPOINT_GET: &str = "SELECT id, workspace_id, site_id, url, events_json, \
enabled, created_by, created_at, updated_at \
FROM webhook_endpoints WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const WEBHOOK_ENDPOINT_UPDATE: &str = "UPDATE webhook_endpoints \
SET url = ?4, events_json = ?5, enabled = ?6, updated_at = ?7 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const WEBHOOK_ENDPOINT_DELETE: &str = "DELETE FROM webhook_endpoints \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const WEBHOOK_ENDPOINT_LIST_ENABLED: &str = "SELECT id, url, events_json \
FROM webhook_endpoints WHERE workspace_id = ?1 AND site_id = ?2 AND enabled = 1 \
ORDER BY created_at ASC, id ASC LIMIT ?3";

pub const DELIVERY_ENQUEUE: &str = "INSERT OR IGNORE INTO webhook_deliveries \
(id, workspace_id, site_id, endpoint_id, event_id, event_type, payload_json, status, attempt_count, next_attempt_at, created_at, updated_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?7, 'pending', 0, ?8, ?8, ?8)";

pub const DELIVERY_LIST: &str = "SELECT id, workspace_id, site_id, endpoint_id, event_id, \
event_type, status, attempt_count, next_attempt_at, last_http_status, last_error, created_at, updated_at \
FROM webhook_deliveries WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC, id DESC LIMIT ?3";

pub const DELIVERY_DUE: &str = "SELECT d.id, d.workspace_id, d.site_id, d.endpoint_id, \
d.event_id, d.event_type, d.payload_json, d.attempt_count, e.url, e.secret_salt, e.secret_hash, e.enabled \
FROM webhook_deliveries d \
JOIN webhook_endpoints e ON e.id = d.endpoint_id AND e.workspace_id = d.workspace_id AND e.site_id = d.site_id \
WHERE d.status IN ('pending', 'failed') AND d.next_attempt_at <= ?1 \
ORDER BY d.next_attempt_at ASC, d.id ASC LIMIT ?2";

pub const DELIVERY_MARK_DELIVERED: &str = "UPDATE webhook_deliveries \
SET status = 'delivered', attempt_count = ?3, last_http_status = ?4, last_error = NULL, updated_at = ?5 \
WHERE workspace_id = ?1 AND id = ?2 AND status IN ('pending', 'failed')";

pub const DELIVERY_MARK_RETRY_OR_DEAD: &str = "UPDATE webhook_deliveries \
SET status = ?3, attempt_count = ?4, next_attempt_at = ?5, last_http_status = ?6, last_error = ?7, updated_at = ?8 \
WHERE workspace_id = ?1 AND id = ?2 AND status IN ('pending', 'failed')";

pub const ALL: &[(&str, &str, bool)] = &[
    ("WEBHOOK_ENDPOINT_INSERT", WEBHOOK_ENDPOINT_INSERT, true),
    ("WEBHOOK_ENDPOINT_COUNT", WEBHOOK_ENDPOINT_COUNT, true),
    ("WEBHOOK_ENDPOINT_LIST", WEBHOOK_ENDPOINT_LIST, true),
    ("WEBHOOK_ENDPOINT_GET", WEBHOOK_ENDPOINT_GET, true),
    ("WEBHOOK_ENDPOINT_UPDATE", WEBHOOK_ENDPOINT_UPDATE, true),
    ("WEBHOOK_ENDPOINT_DELETE", WEBHOOK_ENDPOINT_DELETE, true),
    ("WEBHOOK_ENDPOINT_LIST_ENABLED", WEBHOOK_ENDPOINT_LIST_ENABLED, true),
    ("DELIVERY_ENQUEUE", DELIVERY_ENQUEUE, true),
    ("DELIVERY_LIST", DELIVERY_LIST, true),
    ("DELIVERY_DUE", DELIVERY_DUE, false),
    ("DELIVERY_MARK_DELIVERED", DELIVERY_MARK_DELIVERED, true),
    ("DELIVERY_MARK_RETRY_OR_DEAD", DELIVERY_MARK_RETRY_OR_DEAD, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_scoped_statements_bind_workspace_as_first_param() {
        for (name, sql, tenant) in ALL {
            assert!(sql.contains("?1"), "{name} must bind ?1");
            if *tenant {
                assert!(
                    sql.contains("workspace_id"),
                    "{name} is tenant-scoped and must reference workspace_id"
                );
            }
        }
    }

    #[test]
    fn endpoint_reads_never_select_secret_columns() {
        for (name, sql) in [
            ("WEBHOOK_ENDPOINT_LIST", WEBHOOK_ENDPOINT_LIST),
            ("WEBHOOK_ENDPOINT_GET", WEBHOOK_ENDPOINT_GET),
            ("WEBHOOK_ENDPOINT_LIST_ENABLED", WEBHOOK_ENDPOINT_LIST_ENABLED),
        ] {
            assert!(!sql.contains("secret_salt"), "{name} must not select secret_salt");
            assert!(!sql.contains("secret_hash"), "{name} must not select secret_hash");
        }
    }
}
