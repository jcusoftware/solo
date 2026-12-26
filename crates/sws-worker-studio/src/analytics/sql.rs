//! Bound-parameter SQL for Studio Cloudflare Web Analytics (`migrations/0013_analytics_config.sql`).

pub const ANALYTICS_SETTINGS_GET: &str = "SELECT cf_account_id, cf_site_tag, cf_beacon_token, \
enabled, updated_by, updated_at \
FROM site_analytics_settings WHERE workspace_id = ?1 AND site_id = ?2";

pub const ANALYTICS_SETTINGS_UPSERT: &str = "INSERT INTO site_analytics_settings \
(workspace_id, site_id, cf_account_id, cf_site_tag, cf_beacon_token, enabled, updated_by, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
ON CONFLICT (workspace_id, site_id) DO UPDATE SET \
cf_account_id = excluded.cf_account_id, \
cf_site_tag = excluded.cf_site_tag, \
cf_beacon_token = excluded.cf_beacon_token, \
enabled = excluded.enabled, \
updated_by = excluded.updated_by, \
updated_at = excluded.updated_at";

pub const TRAFFIC_DAILY_UPSERT: &str = "INSERT INTO traffic_daily_summaries \
(workspace_id, site_id, day_utc, pageviews, visits, top_paths_json, synced_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
ON CONFLICT (workspace_id, site_id, day_utc) DO UPDATE SET \
pageviews = excluded.pageviews, \
visits = excluded.visits, \
top_paths_json = excluded.top_paths_json, \
synced_at = excluded.synced_at";

pub const TRAFFIC_DAILY_LIST: &str = "SELECT day_utc, pageviews, visits, top_paths_json, synced_at \
FROM traffic_daily_summaries \
WHERE workspace_id = ?1 AND site_id = ?2 AND day_utc >= ?3 \
ORDER BY day_utc DESC LIMIT ?4";

pub const TRAFFIC_DAILY_TOTALS: &str = "SELECT \
COALESCE(SUM(pageviews), 0) AS total_pageviews, \
COALESCE(SUM(visits), 0) AS total_visits, \
COUNT(*) AS day_count, \
MAX(synced_at) AS last_synced_at \
FROM traffic_daily_summaries \
WHERE workspace_id = ?1 AND site_id = ?2 AND day_utc >= ?3";

pub const ALL: &[(&str, &str, bool)] = &[
    ("ANALYTICS_SETTINGS_GET", ANALYTICS_SETTINGS_GET, true),
    ("ANALYTICS_SETTINGS_UPSERT", ANALYTICS_SETTINGS_UPSERT, true),
    ("TRAFFIC_DAILY_UPSERT", TRAFFIC_DAILY_UPSERT, true),
    ("TRAFFIC_DAILY_LIST", TRAFFIC_DAILY_LIST, true),
    ("TRAFFIC_DAILY_TOTALS", TRAFFIC_DAILY_TOTALS, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_statements_are_tenant_scoped_with_workspace_param_1() {
        for (name, sql, tenant_scoped) in ALL {
            assert!(*tenant_scoped, "{name} must be tenant-scoped");
            assert!(sql.contains("?1"), "{name} must bind workspace_id as ?1");
            assert!(sql.contains("?2"), "{name} must bind site_id as ?2");
            assert!(
                sql.contains("workspace_id"),
                "{name} must reference workspace_id"
            );
            assert!(sql.contains("site_id"), "{name} must reference site_id");
        }
    }
}
