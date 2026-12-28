//! Core booking SQL constants (host-testable, tenant-scoped, bound parameters only).

pub const SQL_EXPIRE_STALE_HOLDS: &str = "\
UPDATE bookings \
SET status = 'expired', \
    payment_status = CASE WHEN payment_status = 'pending' THEN 'expired' ELSE payment_status END \
WHERE tenant_slug = ?1 \
  AND status = 'held' \
  AND hold_expires_at IS NOT NULL \
  AND unixepoch(hold_expires_at) <= ?2";

pub const SQL_CONFLICTS_FOR_RESOURCE: &str = "\
SELECT unixepoch(start_utc) AS start, unixepoch(end_utc) AS end, buffer_minutes \
FROM bookings \
WHERE tenant_slug = ?1 \
  AND resource_id = ?2 \
  AND status IN ('held', 'pending', 'uncertain', 'confirmed') \
  AND unixepoch(start_utc) < ?4 + max(?5, 60 * buffer_minutes) \
  AND ?3 < unixepoch(end_utc) + max(?5, 60 * buffer_minutes) \
LIMIT 501";

pub const SQL_BLACKOUTS_FOR_RESOURCE: &str = "\
SELECT unixepoch(start_utc) AS start, unixepoch(end_utc) AS end \
FROM booking_blackouts \
WHERE tenant_slug = ?1 \
  AND (resource_id IS NULL OR resource_id = ?2) \
  AND unixepoch(start_utc) < ?4 \
  AND ?3 < unixepoch(end_utc) \
LIMIT 200";

pub const SQL_LIST_ACTIVE_RESOURCES: &str = "\
SELECT id, name, kind, capacity, timezone, schedule_json, calendar_id \
FROM booking_resources \
WHERE tenant_slug = ?1 AND active = 1 \
ORDER BY kind, name, id \
LIMIT 200";

pub const SQL_INSERT_ATOMIC_BOOKING: &str = "\
INSERT INTO bookings \
  (tenant_slug, resource_id, service_id, party_size, timezone, guest_name, guest_email, guest_notes, start_utc, end_utc, buffer_minutes, gcal_event_id, status) \
SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13 \
WHERE NOT EXISTS ( \
  SELECT 1 FROM bookings \
  WHERE tenant_slug = ?1 \
    AND resource_id = ?2 \
    AND status IN ('held', 'pending', 'uncertain', 'confirmed') \
    AND unixepoch(?9) < unixepoch(end_utc) + 60 * max(?11, buffer_minutes) \
    AND unixepoch(start_utc) < unixepoch(?10) + 60 * max(?11, buffer_minutes) \
) \
RETURNING id";

pub const SQL_ENQUEUE_SYNC_JOB: &str = "\
INSERT INTO booking_sync_jobs (tenant_slug, booking_id, provider, action, status, attempts, next_attempt_at) \
VALUES (?1, ?2, ?3, ?4, 'pending', 0, CURRENT_TIMESTAMP)";

pub const SQL_DUE_SYNC_JOBS: &str = "\
SELECT id, tenant_slug, booking_id, provider, action, attempts, max_attempts \
FROM booking_sync_jobs \
WHERE status IN ('pending', 'failed') \
  AND unixepoch(next_attempt_at) <= ?1 \
ORDER BY next_attempt_at ASC, id ASC \
LIMIT 25";

pub const SQL_MARK_SYNC_SUCCEEDED: &str = "\
UPDATE booking_sync_jobs \
SET status = 'succeeded', last_error = NULL, updated_at = CURRENT_TIMESTAMP \
WHERE id = ?1 AND tenant_slug = ?2";

pub const SQL_MARK_SYNC_FAILED: &str = "\
UPDATE booking_sync_jobs \
SET status = ?3, attempts = ?4, next_attempt_at = ?5, last_error = ?6, updated_at = CURRENT_TIMESTAMP \
WHERE id = ?1 AND tenant_slug = ?2";

pub const SQL_LOAD_PROVIDER_CREDENTIAL: &str = "\
SELECT sealed_payload, scopes, calendar_id, status \
FROM booking_provider_credentials \
WHERE tenant_slug = ?1 AND provider = ?2 AND resource_id = ?3 AND status = 'active' \
LIMIT 1";
