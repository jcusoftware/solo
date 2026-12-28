-- Generalized encrypted provider credentials and retryable booking sync jobs (issue #148).
--
-- `sealed_payload` holds an AES-256-GCM envelope produced by `sws_security::seal`
-- (`v1:<nonce>.<ct>`) with AAD `(tenant_slug, provider, resource_id)`.
-- Plaintext OAuth tokens are never stored in D1.

CREATE TABLE IF NOT EXISTS booking_provider_credentials (
    tenant_slug TEXT NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('google_calendar', 'zoom')),
    resource_id TEXT NOT NULL DEFAULT 'default',
    sealed_payload TEXT NOT NULL CHECK (length(sealed_payload) BETWEEN 32 AND 16384),
    scopes TEXT NOT NULL CHECK (length(scopes) <= 1024),
    calendar_id TEXT CHECK (calendar_id IS NULL OR length(calendar_id) <= 254),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'error', 'revoked')),
    last_error TEXT CHECK (last_error IS NULL OR length(last_error) <= 500),
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (tenant_slug, provider, resource_id)
);

CREATE TABLE IF NOT EXISTS booking_sync_jobs (
    id INTEGER PRIMARY KEY,
    tenant_slug TEXT NOT NULL,
    booking_id INTEGER NOT NULL,
    provider TEXT NOT NULL CHECK (provider IN ('google_calendar', 'zoom')),
    action TEXT NOT NULL CHECK (action IN ('create', 'update', 'cancel')),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'succeeded', 'failed', 'dead_letter')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    max_attempts INTEGER NOT NULL DEFAULT 5 CHECK (max_attempts BETWEEN 1 AND 10),
    next_attempt_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_error TEXT CHECK (last_error IS NULL OR length(last_error) <= 500),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX IF NOT EXISTS idx_booking_sync_jobs_due
    ON booking_sync_jobs (status, next_attempt_at);

CREATE INDEX IF NOT EXISTS idx_booking_sync_jobs_tenant_booking
    ON booking_sync_jobs (tenant_slug, booking_id);
