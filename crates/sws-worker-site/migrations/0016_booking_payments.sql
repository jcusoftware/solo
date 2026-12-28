-- Paid bookings, deposits, and expiring slot holds (issue #149).
--
-- SQLite cannot alter column CHECK constraints in place, so we rebuild
-- `bookings` to allow `'held'` and `'expired'` statuses, add payment columns,
-- and recreate all indexes and resource-scoped overlap triggers.
-- Active slot-blocking statuses: ('held', 'pending', 'uncertain', 'confirmed').
-- `'cancelled'` and `'expired'` release the slot immediately.

CREATE TABLE bookings_new (
    id INTEGER PRIMARY KEY,
    tenant_slug TEXT NOT NULL,
    guest_name TEXT NOT NULL CHECK (length(guest_name) BETWEEN 1 AND 100),
    guest_email TEXT NOT NULL CHECK (length(guest_email) BETWEEN 3 AND 254),
    guest_notes TEXT CHECK (length(guest_notes) <= 4000),
    start_utc TEXT NOT NULL,
    end_utc TEXT NOT NULL,
    buffer_minutes INTEGER NOT NULL CHECK (buffer_minutes BETWEEN 0 AND 1440),
    zoom_meeting_id TEXT,
    zoom_join_url TEXT,
    gcal_event_id TEXT,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('held', 'pending', 'uncertain', 'confirmed', 'cancelled', 'expired')),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    resource_id TEXT NOT NULL DEFAULT 'default',
    service_id TEXT,
    party_size INTEGER NOT NULL DEFAULT 1 CHECK (party_size BETWEEN 1 AND 500),
    timezone TEXT,
    cancel_token_hash TEXT,
    booking_ref TEXT,
    payment_provider TEXT CHECK (payment_provider IS NULL OR payment_provider IN ('stripe', 'paypal')),
    payment_session_id TEXT,
    payment_status TEXT NOT NULL DEFAULT 'none' CHECK (payment_status IN ('none', 'pending', 'paid', 'refunded', 'expired', 'failed')),
    deposit_cents INTEGER NOT NULL DEFAULT 0 CHECK (deposit_cents >= 0),
    currency TEXT NOT NULL DEFAULT 'USD' CHECK (length(currency) = 3),
    hold_expires_at TEXT,
    CHECK (unixepoch(start_utc) IS NOT NULL AND unixepoch(end_utc) IS NOT NULL
        AND unixepoch(start_utc) < unixepoch(end_utc))
);

INSERT INTO bookings_new (
    id, tenant_slug, guest_name, guest_email, guest_notes, start_utc, end_utc,
    buffer_minutes, zoom_meeting_id, zoom_join_url, gcal_event_id, status, created_at,
    resource_id, service_id, party_size, timezone, cancel_token_hash
)
SELECT
    id, tenant_slug, guest_name, guest_email, guest_notes, start_utc, end_utc,
    buffer_minutes, zoom_meeting_id, zoom_join_url, gcal_event_id, status, created_at,
    resource_id, service_id, party_size, timezone, cancel_token_hash
FROM bookings;

DROP TABLE bookings;
ALTER TABLE bookings_new RENAME TO bookings;

CREATE INDEX idx_bookings_tenant_start_status
    ON bookings (tenant_slug, start_utc, status);

CREATE INDEX idx_bookings_tenant_resource_start
    ON bookings (tenant_slug, resource_id, start_utc, status);

CREATE UNIQUE INDEX idx_bookings_tenant_ref
    ON bookings (tenant_slug, booking_ref)
    WHERE booking_ref IS NOT NULL;

CREATE INDEX idx_bookings_held_expiry
    ON bookings (tenant_slug, status, hold_expires_at)
    WHERE status = 'held';

CREATE TRIGGER bookings_guard_insert BEFORE INSERT ON bookings
WHEN NEW.status IN ('held', 'pending', 'uncertain', 'confirmed') AND EXISTS (
    SELECT 1 FROM bookings AS b
    WHERE b.tenant_slug = NEW.tenant_slug
      AND b.resource_id = NEW.resource_id
      AND b.status IN ('held', 'pending', 'uncertain', 'confirmed')
      AND unixepoch(NEW.start_utc) < unixepoch(b.end_utc) + 60 * max(b.buffer_minutes, NEW.buffer_minutes)
      AND unixepoch(b.start_utc) < unixepoch(NEW.end_utc) + 60 * max(b.buffer_minutes, NEW.buffer_minutes)
)
BEGIN
    SELECT RAISE(ABORT, 'booking_overlap');
END;

CREATE TRIGGER bookings_guard_update BEFORE UPDATE OF tenant_slug, resource_id, start_utc, end_utc, buffer_minutes, status ON bookings
WHEN NEW.status IN ('held', 'pending', 'uncertain', 'confirmed') AND EXISTS (
    SELECT 1 FROM bookings AS b
    WHERE b.id != OLD.id
      AND b.tenant_slug = NEW.tenant_slug
      AND b.resource_id = NEW.resource_id
      AND b.status IN ('held', 'pending', 'uncertain', 'confirmed')
      AND unixepoch(NEW.start_utc) < unixepoch(b.end_utc) + 60 * max(b.buffer_minutes, NEW.buffer_minutes)
      AND unixepoch(b.start_utc) < unixepoch(NEW.end_utc) + 60 * max(b.buffer_minutes, NEW.buffer_minutes)
)
BEGIN
    SELECT RAISE(ABORT, 'booking_overlap');
END;
