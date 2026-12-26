//! Bound-parameter, tenant-scoped SQL for Studio conversion analytics (`migrations/0014_conversion_aggregates.sql`).

pub const CONVERSION_DAILY_UPSERT: &str = "INSERT INTO site_conversion_daily \
(workspace_id, site_id, day_utc, event_type, event_key, source_route, count, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
ON CONFLICT (workspace_id, site_id, day_utc, event_type, event_key, source_route) \
DO UPDATE SET count = count + ?7, updated_at = ?8";

pub const CONVERSION_DAILY_LIST: &str = "SELECT day_utc, event_type, event_key, source_route, count, updated_at \
FROM site_conversion_daily \
WHERE workspace_id = ?1 AND site_id = ?2 AND day_utc >= ?3 \
ORDER BY day_utc DESC, count DESC, event_type ASC, event_key ASC \
LIMIT ?4";

pub const CONVERSION_TOTALS_BY_TYPE: &str = "SELECT event_type, COALESCE(SUM(count), 0) AS total_count \
FROM site_conversion_daily \
WHERE workspace_id = ?1 AND site_id = ?2 AND day_utc >= ?3 \
GROUP BY event_type \
ORDER BY total_count DESC, event_type ASC";

pub const CONVERSION_DAILY_SERIES: &str = "SELECT day_utc, COALESCE(SUM(count), 0) AS total_count \
FROM site_conversion_daily \
WHERE workspace_id = ?1 AND site_id = ?2 AND day_utc >= ?3 \
GROUP BY day_utc \
ORDER BY day_utc DESC \
LIMIT ?4";

pub const CONVERSION_TOP_ROUTES: &str = "SELECT source_route, event_type, COALESCE(SUM(count), 0) AS total_count \
FROM site_conversion_daily \
WHERE workspace_id = ?1 AND site_id = ?2 AND day_utc >= ?3 \
GROUP BY source_route, event_type \
ORDER BY total_count DESC, source_route ASC, event_type ASC \
LIMIT ?4";

pub const ALL: &[(&str, &str, bool)] = &[
    ("CONVERSION_DAILY_UPSERT", CONVERSION_DAILY_UPSERT, true),
    ("CONVERSION_DAILY_LIST", CONVERSION_DAILY_LIST, true),
    (
        "CONVERSION_TOTALS_BY_TYPE",
        CONVERSION_TOTALS_BY_TYPE,
        true,
    ),
    ("CONVERSION_DAILY_SERIES", CONVERSION_DAILY_SERIES, true),
    ("CONVERSION_TOP_ROUTES", CONVERSION_TOP_ROUTES, true),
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
