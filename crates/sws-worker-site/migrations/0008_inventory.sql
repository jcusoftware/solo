-- SWS worker-site per-variant atomic inventory & idempotent ledger (#131).
-- Stock decrements happen atomically ONLY after verified payment webhooks.

CREATE TABLE IF NOT EXISTS variant_inventory (
    tenant_slug     TEXT    NOT NULL
                            CHECK (length(tenant_slug) BETWEEN 1 AND 64
                               AND tenant_slug GLOB '[a-z0-9]*'
                               AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    variant_sku     TEXT    NOT NULL
                            CHECK (length(variant_sku) BETWEEN 1 AND 64
                               AND variant_sku NOT GLOB '*[^A-Za-z0-9_-]*'),
    stock_qty       INTEGER NOT NULL CHECK (stock_qty >= 0),
    track_inventory INTEGER NOT NULL DEFAULT 1 CHECK (track_inventory IN (0, 1)),
    updated_at      TEXT    NOT NULL CHECK (length(updated_at) = 20 AND updated_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    PRIMARY KEY (tenant_slug, variant_sku)
) STRICT;

CREATE TABLE IF NOT EXISTS inventory_ledger (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    tenant_slug     TEXT    NOT NULL
                            CHECK (length(tenant_slug) BETWEEN 1 AND 64),
    variant_sku     TEXT    NOT NULL
                            CHECK (length(variant_sku) BETWEEN 1 AND 64
                               AND variant_sku NOT GLOB '*[^A-Za-z0-9_-]*'),
    delta           INTEGER NOT NULL,
    reason          TEXT    NOT NULL CHECK (reason IN (
                                'payment_verified',
                                'refund_restock',
                                'studio_sync',
                                'manual_adjustment'
                            )),
    idempotency_key TEXT    NOT NULL CHECK (length(idempotency_key) BETWEEN 1 AND 128),
    created_at      TEXT    NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    UNIQUE (tenant_slug, idempotency_key, variant_sku)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_inventory_ledger_tenant_sku
    ON inventory_ledger (tenant_slug, variant_sku, id DESC);
