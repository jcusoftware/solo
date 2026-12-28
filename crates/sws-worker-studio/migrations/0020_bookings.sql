-- Studio bookings management, resources, blackouts, and audit trail (`#146`, `#147`).

CREATE TABLE IF NOT EXISTS studio_booking_resources (
    workspace_id TEXT NOT NULL,
    site_id TEXT NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    kind TEXT NOT NULL DEFAULT 'generic' CHECK (kind IN ('staff', 'room', 'equipment', 'table', 'generic')),
    capacity INTEGER NOT NULL DEFAULT 1 CHECK (capacity BETWEEN 1 AND 500),
    timezone TEXT NOT NULL CHECK (length(timezone) BETWEEN 1 AND 64),
    schedule_json TEXT NOT NULL DEFAULT '[]',
    calendar_id TEXT CHECK (calendar_id IS NULL OR length(calendar_id) <= 254),
    active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (workspace_id, site_id, id)
);

CREATE TABLE IF NOT EXISTS studio_booking_blackouts (
    id TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    site_id TEXT NOT NULL,
    resource_id TEXT,
    start_utc TEXT NOT NULL,
    end_utc TEXT NOT NULL,
    reason TEXT CHECK (reason IS NULL OR length(reason) <= 500),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (workspace_id, site_id, id),
    CHECK (unixepoch(start_utc) IS NOT NULL AND unixepoch(end_utc) IS NOT NULL
        AND unixepoch(start_utc) < unixepoch(end_utc))
);

CREATE TABLE IF NOT EXISTS studio_bookings (
    id TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    site_id TEXT NOT NULL,
    booking_ref TEXT NOT NULL,
    resource_id TEXT NOT NULL DEFAULT 'default',
    service_id TEXT,
    guest_name TEXT NOT NULL CHECK (length(guest_name) BETWEEN 1 AND 100),
    guest_email TEXT NOT NULL CHECK (length(guest_email) BETWEEN 3 AND 254),
    start_utc TEXT NOT NULL,
    end_utc TEXT NOT NULL,
    party_size INTEGER NOT NULL DEFAULT 1 CHECK (party_size BETWEEN 1 AND 500),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('held', 'pending', 'uncertain', 'confirmed', 'cancelled', 'expired')),
    payment_status TEXT NOT NULL DEFAULT 'none' CHECK (payment_status IN ('none', 'pending', 'paid', 'refunded', 'expired', 'failed')),
    deposit_cents INTEGER NOT NULL DEFAULT 0 CHECK (deposit_cents >= 0),
    currency TEXT NOT NULL DEFAULT 'USD' CHECK (length(currency) = 3),
    sync_status TEXT NOT NULL DEFAULT 'none' CHECK (sync_status IN ('none', 'pending', 'synced', 'failed', 'dead_letter')),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (workspace_id, site_id, id),
    UNIQUE (workspace_id, site_id, booking_ref)
);

CREATE INDEX IF NOT EXISTS idx_studio_bookings_site_start
    ON studio_bookings (workspace_id, site_id, start_utc, status);

CREATE TABLE IF NOT EXISTS studio_booking_audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id TEXT NOT NULL,
    site_id TEXT NOT NULL,
    booking_id TEXT NOT NULL,
    actor_user_id TEXT NOT NULL,
    action TEXT NOT NULL,
    prior_status TEXT,
    next_status TEXT,
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
