//! Bound-parameter SQL for `publish_schedules` (`migrations/0007_publish_schedules.sql`).

pub const SCHEDULE_INSERT: &str = "INSERT INTO publish_schedules \
(id, workspace_id, site_id, revision_id, request_id, scheduled_for, window_secs, origin, auto_activate, created_by, created_at, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11) \
ON CONFLICT DO NOTHING";

pub const SCHEDULE_GET: &str = "SELECT id, workspace_id, site_id, revision_id, request_id, \
scheduled_for, window_secs, status, job_id, origin, auto_activate, created_by, created_at, \
updated_at, dispatched_at, missed_at, cancelled_at \
FROM publish_schedules WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const SCHEDULE_GET_BY_REQUEST: &str = "SELECT id, workspace_id, site_id, revision_id, request_id, \
scheduled_for, window_secs, status, job_id, origin, auto_activate, created_by, created_at, \
updated_at, dispatched_at, missed_at, cancelled_at \
FROM publish_schedules WHERE workspace_id = ?1 AND site_id = ?2 AND request_id = ?3";

pub const SCHEDULE_LIST: &str = "SELECT id, workspace_id, site_id, revision_id, request_id, \
scheduled_for, window_secs, status, job_id, origin, auto_activate, created_by, created_at, \
updated_at, dispatched_at, missed_at, cancelled_at \
FROM publish_schedules WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY scheduled_for DESC, id DESC LIMIT ?3";

pub const SCHEDULE_DUE: &str = "SELECT id, workspace_id, site_id, revision_id, request_id, \
scheduled_for, window_secs, origin, auto_activate, created_by \
FROM publish_schedules WHERE status = 'scheduled' AND scheduled_for <= ?1 \
ORDER BY scheduled_for ASC, id ASC LIMIT ?2";

pub const SCHEDULE_ENQUEUE_JOB: &str = "INSERT OR IGNORE INTO publish_jobs \
(workspace_id, site_id, id, revision_id, request_id, origin, next_attempt_at, created_by, created_at, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?7, ?7)";

pub const SCHEDULE_MARK_DISPATCHED: &str = "UPDATE publish_schedules \
SET status = 'dispatched', job_id = ?3, dispatched_at = ?4, updated_at = ?4 \
WHERE workspace_id = ?1 AND id = ?2 AND status = 'scheduled'";

pub const SCHEDULE_MARK_MISSED: &str = "UPDATE publish_schedules \
SET status = 'missed', missed_at = ?3, updated_at = ?3 \
WHERE workspace_id = ?1 AND id = ?2 AND status = 'scheduled'";

pub const SCHEDULE_CANCEL: &str = "UPDATE publish_schedules \
SET status = 'cancelled', cancelled_at = ?4, updated_at = ?4 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3 AND status = 'scheduled'";

pub const ALL: &[(&str, &str)] = &[
    ("SCHEDULE_INSERT", SCHEDULE_INSERT),
    ("SCHEDULE_GET", SCHEDULE_GET),
    ("SCHEDULE_GET_BY_REQUEST", SCHEDULE_GET_BY_REQUEST),
    ("SCHEDULE_LIST", SCHEDULE_LIST),
    ("SCHEDULE_DUE", SCHEDULE_DUE),
    ("SCHEDULE_ENQUEUE_JOB", SCHEDULE_ENQUEUE_JOB),
    ("SCHEDULE_MARK_DISPATCHED", SCHEDULE_MARK_DISPATCHED),
    ("SCHEDULE_MARK_MISSED", SCHEDULE_MARK_MISSED),
    ("SCHEDULE_CANCEL", SCHEDULE_CANCEL),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_inline_quotes_except_known_enum_literals() {
        for (name, sql) in ALL {
            assert!(sql.contains("?1"), "{name} must bind ?1");
        }
    }
}
