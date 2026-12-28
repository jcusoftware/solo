-- SWS worker-site digital product entitlements (#138).
-- Signed expiring download links consume download slots atomically from private storage.

CREATE TABLE IF NOT EXISTS digital_entitlements (
    id             TEXT    PRIMARY KEY
                           CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    tenant_slug    TEXT    NOT NULL
                           CHECK (length(tenant_slug) BETWEEN 1 AND 64
                              AND tenant_slug GLOB '[a-z0-9]*'
                              AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    order_id       TEXT    NOT NULL REFERENCES orders (id) ON DELETE CASCADE,
    variant_sku    TEXT    NOT NULL CHECK (length(variant_sku) BETWEEN 1 AND 64),
    asset_sha256   TEXT    NOT NULL CHECK (length(asset_sha256) = 64),
    filename       TEXT    NOT NULL CHECK (length(filename) BETWEEN 1 AND 200),
    max_downloads  INTEGER NOT NULL CHECK (max_downloads BETWEEN 1 AND 50),
    downloads_used INTEGER NOT NULL DEFAULT 0 CHECK (downloads_used >= 0 AND downloads_used <= max_downloads),
    expires_at     TEXT    NOT NULL CHECK (length(expires_at) = 20 AND expires_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    created_at     TEXT    NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')
) STRICT;

CREATE INDEX IF NOT EXISTS idx_digital_entitlements_order
    ON digital_entitlements (tenant_slug, order_id);
