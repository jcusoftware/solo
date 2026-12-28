//! Tenant-scoped SQL statements for Studio bookings management (`#146`, `#147`, `#148`).

pub const BOOKING_LIST: &str = "\
SELECT id, booking_ref, resource_id, service_id, guest_name, guest_email, \
       start_utc, end_utc, party_size, status, payment_status, deposit_cents, currency, sync_status, updated_at \
FROM studio_bookings \
WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY start_utc DESC LIMIT ?3";

pub const BOOKING_GET_STATUS: &str = "\
SELECT status FROM studio_bookings WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3 LIMIT 1";

pub const BOOKING_UPDATE_STATUS: &str = "\
UPDATE studio_bookings SET status = ?4, updated_at = CURRENT_TIMESTAMP \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const BOOKING_AUDIT_INSERT: &str = "\
INSERT INTO studio_booking_audit (workspace_id, site_id, booking_id, actor_user_id, action, prior_status, next_status, note) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";

pub const RESOURCE_LIST: &str = "\
SELECT id, name, kind, capacity, timezone, schedule_json, calendar_id, active, updated_at \
FROM studio_booking_resources \
WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY kind, name, id LIMIT 200";

pub const RESOURCE_UPSERT: &str = "\
INSERT INTO studio_booking_resources \
  (workspace_id, site_id, id, name, kind, capacity, timezone, schedule_json, calendar_id, active, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, CURRENT_TIMESTAMP) \
ON CONFLICT (workspace_id, site_id, id) DO UPDATE SET \
  name = excluded.name, kind = excluded.kind, capacity = excluded.capacity, \
  timezone = excluded.timezone, schedule_json = excluded.schedule_json, \
  calendar_id = excluded.calendar_id, active = excluded.active, \
  updated_at = CURRENT_TIMESTAMP";

pub const RESOURCE_DELETE: &str = "\
DELETE FROM studio_booking_resources WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const BLACKOUT_LIST: &str = "\
SELECT id, resource_id, start_utc, end_utc, reason, created_at \
FROM studio_booking_blackouts \
WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY start_utc DESC LIMIT 200";

pub const BLACKOUT_INSERT: &str = "\
INSERT INTO studio_booking_blackouts (workspace_id, site_id, id, resource_id, start_utc, end_utc, reason) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";

pub const BLACKOUT_DELETE: &str = "\
DELETE FROM studio_booking_blackouts WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const CREDENTIAL_GET_META: &str = "\
SELECT provider, resource_id, scopes, calendar_id, status, last_error, updated_at \
FROM studio_booking_credentials \
WHERE workspace_id = ?1 AND site_id = ?2 AND provider = ?3 AND resource_id = ?4 LIMIT 1";

pub const CREDENTIAL_UPSERT: &str = "\
INSERT INTO studio_booking_credentials \
  (workspace_id, site_id, provider, resource_id, sealed_payload, scopes, calendar_id, status, last_error, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', NULL, CURRENT_TIMESTAMP) \
ON CONFLICT (workspace_id, site_id, provider, resource_id) DO UPDATE SET \
  sealed_payload = excluded.sealed_payload, scopes = excluded.scopes, \
  calendar_id = excluded.calendar_id, status = 'active', last_error = NULL, \
  updated_at = CURRENT_TIMESTAMP";

pub const CREDENTIAL_DELETE: &str = "\
DELETE FROM studio_booking_credentials \
WHERE workspace_id = ?1 AND site_id = ?2 AND provider = ?3 AND resource_id = ?4";

pub const SYNC_FAILURE_LIST: &str = "\
SELECT id, booking_id, provider, action, status, attempts, last_error, next_attempt_at, updated_at \
FROM studio_booking_sync_failures \
WHERE workspace_id = ?1 AND site_id = ?2 AND status IN ('failed', 'dead_letter', 'pending') \
ORDER BY updated_at DESC LIMIT 200";

pub const SYNC_FAILURE_RETRY: &str = "\
UPDATE studio_booking_sync_failures \
SET status = 'pending', next_attempt_at = CURRENT_TIMESTAMP, updated_at = CURRENT_TIMESTAMP \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";
