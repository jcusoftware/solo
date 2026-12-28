-- SWS Studio orders dashboard, refunds, and aggregate sales reports (#139, #145).
-- Tenant-scoped by (workspace_id, site_id); audit trail is strictly append-only.

CREATE TABLE IF NOT EXISTS site_orders (
    workspace_id        TEXT    NOT NULL,
    site_id             TEXT    NOT NULL,
    id                  TEXT    NOT NULL CHECK (length(id) BETWEEN 1 AND 64),
    order_number        TEXT    NOT NULL CHECK (length(order_number) BETWEEN 4 AND 48),
    customer_email      TEXT    NOT NULL CHECK (length(customer_email) BETWEEN 3 AND 254),
    provider            TEXT    NOT NULL CHECK (provider IN ('stripe', 'paypal')),
    provider_mode       TEXT    NOT NULL CHECK (provider_mode IN ('test', 'live')),
    provider_payment_id TEXT    CHECK (provider_payment_id IS NULL OR length(provider_payment_id) <= 255),
    payment_status      TEXT    NOT NULL CHECK (payment_status IN (
                                    'pending',
                                    'paid',
                                    'failed',
                                    'cancelled',
                                    'refunded',
                                    'partially_refunded'
                                )),
    fulfilment_status   TEXT    NOT NULL DEFAULT 'unfulfilled'
                                CHECK (fulfilment_status IN ('unfulfilled', 'packed', 'shipped', 'delivered')),
    currency            TEXT    NOT NULL CHECK (length(currency) = 3),
    subtotal_minor      INTEGER NOT NULL CHECK (subtotal_minor >= 0),
    discount_minor      INTEGER NOT NULL DEFAULT 0 CHECK (discount_minor >= 0),
    shipping_minor      INTEGER NOT NULL DEFAULT 0 CHECK (shipping_minor >= 0),
    tax_minor           INTEGER NOT NULL DEFAULT 0 CHECK (tax_minor >= 0),
    total_minor         INTEGER NOT NULL CHECK (total_minor >= 0),
    refunded_minor      INTEGER NOT NULL DEFAULT 0 CHECK (refunded_minor >= 0),
    created_at          TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    updated_at          TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    PRIMARY KEY (workspace_id, site_id, id),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_site_orders_site_created
    ON site_orders (workspace_id, site_id, created_at DESC);

CREATE TABLE IF NOT EXISTS site_order_refunds (
    id                 TEXT    NOT NULL CHECK (length(id) BETWEEN 1 AND 64),
    workspace_id       TEXT    NOT NULL,
    site_id            TEXT    NOT NULL,
    order_id           TEXT    NOT NULL,
    amount_minor       INTEGER NOT NULL CHECK (amount_minor > 0),
    reason             TEXT    NOT NULL CHECK (length(reason) BETWEEN 1 AND 200),
    provider_refund_id TEXT    CHECK (provider_refund_id IS NULL OR length(provider_refund_id) <= 255),
    status             TEXT    NOT NULL CHECK (status IN ('pending', 'succeeded', 'failed')),
    actor_id           TEXT    NOT NULL CHECK (length(actor_id) BETWEEN 1 AND 64),
    created_at         TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    updated_at         TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    PRIMARY KEY (workspace_id, site_id, id),
    FOREIGN KEY (workspace_id, site_id, order_id)
        REFERENCES site_orders (workspace_id, site_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS site_order_audit (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id TEXT    NOT NULL,
    site_id      TEXT    NOT NULL,
    order_id     TEXT    NOT NULL,
    action       TEXT    NOT NULL CHECK (length(action) BETWEEN 1 AND 64),
    detail       TEXT    NOT NULL CHECK (length(detail) <= 500),
    actor_id     TEXT    NOT NULL CHECK (length(actor_id) BETWEEN 1 AND 64),
    created_at   TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    FOREIGN KEY (workspace_id, site_id, order_id)
        REFERENCES site_orders (workspace_id, site_id, id) ON DELETE CASCADE
) STRICT;

CREATE TRIGGER IF NOT EXISTS trg_site_order_audit_no_update
BEFORE UPDATE ON site_order_audit
BEGIN
    SELECT RAISE(ABORT, 'site_order_audit rows are append-only');
END;

CREATE TRIGGER IF NOT EXISTS trg_site_order_audit_no_delete
BEFORE DELETE ON site_order_audit
BEGIN
    SELECT RAISE(ABORT, 'site_order_audit rows are append-only');
END;
