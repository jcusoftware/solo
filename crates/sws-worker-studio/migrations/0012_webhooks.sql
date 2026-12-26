-- Issue #119: Signed outbound webhooks with safe retries (D1, STRICT tables).
--
-- Design invariants:
--   - `webhook_endpoints` never stores plaintext signing secrets: only a 32-byte
--     hex `secret_salt` and the SHA-256 `secret_hash` of the derived secret.
--   - `webhook_deliveries` enforces idempotency per `(workspace_id, endpoint_id, event_id)`
--     and caps `attempt_count` and `payload_json` size at the schema level.

CREATE TABLE webhook_endpoints (
    id TEXT NOT NULL PRIMARY KEY
        CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    workspace_id TEXT NOT NULL,
    site_id TEXT NOT NULL,
    url TEXT NOT NULL
        CHECK (length(url) BETWEEN 12 AND 512 AND url LIKE 'https://%'),
    events_json TEXT NOT NULL
        CHECK (length(events_json) >= 2 AND json_valid(events_json)),
    secret_salt TEXT NOT NULL
        CHECK (length(secret_salt) = 64 AND secret_salt NOT GLOB '*[^0-9a-f]*'),
    secret_hash TEXT NOT NULL
        CHECK (length(secret_hash) = 64 AND secret_hash NOT GLOB '*[^0-9a-f]*'),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_by INTEGER NOT NULL REFERENCES users(id),
    created_at TEXT NOT NULL
        CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    updated_at TEXT NOT NULL
        CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    FOREIGN KEY (workspace_id, site_id)
        REFERENCES sites(workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE webhook_deliveries (
    id TEXT NOT NULL PRIMARY KEY
        CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    workspace_id TEXT NOT NULL,
    site_id TEXT NOT NULL,
    endpoint_id TEXT NOT NULL REFERENCES webhook_endpoints(id) ON DELETE CASCADE,
    event_id TEXT NOT NULL
        CHECK (length(event_id) BETWEEN 1 AND 64 AND event_id NOT GLOB '*[^a-z0-9_-]*'),
    event_type TEXT NOT NULL
        CHECK (event_type IN ('form.submitted', 'order.paid', 'booking.created')),
    payload_json TEXT NOT NULL
        CHECK (length(payload_json) BETWEEN 2 AND 16384 AND json_valid(payload_json)),
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'delivered', 'failed', 'dead')),
    attempt_count INTEGER NOT NULL DEFAULT 0
        CHECK (attempt_count BETWEEN 0 AND 10),
    next_attempt_at TEXT NOT NULL
        CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', next_attempt_at) IS next_attempt_at),
    last_http_status INTEGER
        CHECK (last_http_status IS NULL OR (last_http_status BETWEEN 100 AND 599)),
    last_error TEXT
        CHECK (last_error IS NULL OR length(last_error) <= 200),
    created_at TEXT NOT NULL
        CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    updated_at TEXT NOT NULL
        CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    UNIQUE (workspace_id, endpoint_id, event_id),
    FOREIGN KEY (workspace_id, site_id)
        REFERENCES sites(workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX idx_webhook_deliveries_due
    ON webhook_deliveries (status, next_attempt_at);

CREATE INDEX idx_webhook_deliveries_site
    ON webhook_deliveries (workspace_id, site_id, created_at DESC, id DESC);
