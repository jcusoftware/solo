-- Multi-resource and staff calendars for core bookings (issue #147).
--
-- Adds tenant-scoped `booking_resources` and `booking_blackouts`, extends
-- `bookings` with `resource_id`, `service_id`, `party_size`, `timezone`, and
-- `cancel_token_hash`, and re-scopes the overlap triggers to `(tenant_slug,
-- resource_id)` so simultaneous bookings on distinct resources never collide.

CREATE TABLE IF NOT EXISTS booking_resources (
    id TEXT NOT NULL,
    tenant_slug TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    kind TEXT NOT NULL DEFAULT 'generic' CHECK (kind IN ('staff', 'room', 'equipment', 'table', 'generic')),
    capacity INTEGER NOT NULL DEFAULT 1 CHECK (capacity BETWEEN 1 AND 500),
    timezone TEXT NOT NULL CHECK (length(timezone) BETWEEN 1 AND 64),
    schedule_json TEXT NOT NULL DEFAULT '[]',
    calendar_id TEXT CHECK (calendar_id IS NULL OR length(calendar_id) <= 254),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (tenant_slug, id)
);

CREATE INDEX IF NOT EXISTS idx_booking_resources_tenant_active
    ON booking_resources (tenant_slug, active, kind);

CREATE TABLE IF NOT EXISTS booking_blackouts (
    id INTEGER PRIMARY KEY,
    tenant_slug TEXT NOT NULL,
    resource_id TEXT,
    start_utc TEXT NOT NULL,
    end_utc TEXT NOT NULL,
    reason TEXT CHECK (reason IS NULL OR length(reason) <= 500),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CHECK (unixepoch(start_utc) IS NOT NULL AND unixepoch(end_utc) IS NOT NULL
        AND unixepoch(start_utc) < unixepoch(end_utc))
);

CREATE INDEX IF NOT EXISTS idx_booking_blackouts_tenant_range
    ON booking_blackouts (tenant_slug, resource_id, start_utc, end_utc);

ALTER TABLE bookings ADD COLUMN resource_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE bookings ADD COLUMN service_id TEXT;
ALTER TABLE bookings ADD COLUMN party_size INTEGER NOT NULL DEFAULT 1 CHECK (party_size BETWEEN 1 AND 500);
ALTER TABLE bookings ADD COLUMN timezone TEXT;
ALTER TABLE bookings ADD COLUMN cancel_token_hash TEXT;

CREATE INDEX IF NOT EXISTS idx_bookings_tenant_resource_start
    ON bookings (tenant_slug, resource_id, start_utc, status);

-- Re-scope overlap triggers to `(tenant_slug, resource_id)`.
DROP TRIGGER IF EXISTS bookings_guard_insert;
DROP TRIGGER IF EXISTS bookings_guard_update;

CREATE TRIGGER bookings_guard_insert BEFORE INSERT ON bookings
WHEN NEW.status IN ('pending', 'uncertain', 'confirmed') AND EXISTS (
    SELECT 1 FROM bookings AS b
    WHERE b.tenant_slug = NEW.tenant_slug
      AND b.resource_id = NEW.resource_id
      AND b.status IN ('pending', 'uncertain', 'confirmed')
      AND unixepoch(NEW.start_utc) < unixepoch(b.end_utc) + 60 * max(b.buffer_minutes, NEW.buffer_minutes)
      AND unixepoch(b.start_utc) < unixepoch(NEW.end_utc) + 60 * max(b.buffer_minutes, NEW.buffer_minutes)
)
BEGIN
    SELECT RAISE(ABORT, 'booking_overlap');
END;

CREATE TRIGGER bookings_guard_update BEFORE UPDATE OF tenant_slug, resource_id, start_utc, end_utc, buffer_minutes, status ON bookings
WHEN NEW.status IN ('pending', 'uncertain', 'confirmed') AND EXISTS (
    SELECT 1 FROM bookings AS b
    WHERE b.id != OLD.id
      AND b.tenant_slug = NEW.tenant_slug
      AND b.resource_id = NEW.resource_id
      AND b.status IN ('pending', 'uncertain', 'confirmed')
      AND unixepoch(NEW.start_utc) < unixepoch(b.end_utc) + 60 * max(b.buffer_minutes, NEW.buffer_minutes)
      AND unixepoch(b.start_utc) < unixepoch(NEW.end_utc) + 60 * max(b.buffer_minutes, NEW.buffer_minutes)
)
BEGIN
    SELECT RAISE(ABORT, 'booking_overlap');
END;
