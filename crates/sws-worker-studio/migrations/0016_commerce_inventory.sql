-- SWS Studio per-variant inventory management & append-only audit trail (#131).
-- Tenant-scoped by (workspace_id, site_id); non-negative stock_qty invariant.

CREATE TABLE IF NOT EXISTS site_inventory (
    workspace_id    TEXT    NOT NULL,
    site_id         TEXT    NOT NULL,
    variant_sku     TEXT    NOT NULL
                            CHECK (length(variant_sku) BETWEEN 1 AND 64
                               AND variant_sku NOT GLOB '*[^A-Za-z0-9_-]*'),
    stock_qty       INTEGER NOT NULL CHECK (stock_qty >= 0),
    track_inventory INTEGER NOT NULL DEFAULT 1 CHECK (track_inventory IN (0, 1)),
    updated_by      TEXT    NOT NULL CHECK (length(updated_by) BETWEEN 1 AND 64),
    updated_at      TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    PRIMARY KEY (workspace_id, site_id, variant_sku),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS site_inventory_audit (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id TEXT    NOT NULL,
    site_id      TEXT    NOT NULL,
    variant_sku  TEXT    NOT NULL
                         CHECK (length(variant_sku) BETWEEN 1 AND 64
                            AND variant_sku NOT GLOB '*[^A-Za-z0-9_-]*'),
    delta        INTEGER NOT NULL,
    reason       TEXT    NOT NULL CHECK (length(reason) BETWEEN 1 AND 120),
    actor_id     TEXT    NOT NULL CHECK (length(actor_id) BETWEEN 1 AND 64),
    created_at   TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_site_inventory_audit_site
    ON site_inventory_audit (workspace_id, site_id, id DESC);

CREATE TRIGGER IF NOT EXISTS trg_site_inventory_audit_no_update
BEFORE UPDATE ON site_inventory_audit
BEGIN
    SELECT RAISE(ABORT, 'site_inventory_audit rows are append-only');
END;
