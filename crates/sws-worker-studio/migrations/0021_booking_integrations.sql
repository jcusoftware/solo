-- Studio encrypted booking provider credentials and sync-failure queue (`#148`).
--
-- `sealed_payload` holds an AES-256-GCM envelope produced by `sws_security::seal`.
-- GET routes NEVER return `sealed_payload` or any secret material.

CREATE TABLE IF NOT EXISTS studio_booking_credentials (
    workspace_id TEXT NOT NULL,
    site_id TEXT NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('google_calendar', 'zoom')),
    resource_id TEXT NOT NULL DEFAULT 'default',
    sealed_payload TEXT NOT NULL CHECK (length(sealed_payload) BETWEEN 32 AND 16384),
    scopes TEXT NOT NULL CHECK (length(scopes) <= 1024),
    calendar_id TEXT CHECK (calendar_id IS NULL OR length(calendar_id) <= 254),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'error', 'revoked')),
    last_error TEXT CHECK (last_error IS NULL OR length(last_error) <= 500),
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (workspace_id, site_id, provider, resource_id)
);

CREATE TABLE IF NOT EXISTS studio_booking_sync_failures (
    id TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    site_id TEXT NOT NULL,
    booking_id TEXT NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('google_calendar', 'zoom')),
    action TEXT NOT NULL CHECK (action IN ('create', 'update', 'cancel')),
    status TEXT NOT NULL DEFAULT 'failed' CHECK (status IN ('pending', 'succeeded', 'failed', 'dead_letter')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_error TEXT CHECK (last_error IS NULL OR length(last_error) <= 500),
    next_attempt_at TEXT,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (workspace_id, site_id, id)
);

CREATE INDEX IF NOT EXISTS idx_studio_booking_sync_failures_site
    ON studio_booking_sync_failures (workspace_id, site_id, status, updated_at);
