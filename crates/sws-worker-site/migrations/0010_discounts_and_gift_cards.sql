-- SWS worker-site discount codes and stored-value gift cards with append-only ledger (#137).
-- Gift card balances are ALWAYS derived from gift_card_ledger and redeemed atomically.

CREATE TABLE IF NOT EXISTS discount_codes (
    tenant_slug        TEXT    NOT NULL
                               CHECK (length(tenant_slug) BETWEEN 1 AND 64
                                  AND tenant_slug GLOB '[a-z0-9]*'
                                  AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    code               TEXT    NOT NULL
                               CHECK (length(code) BETWEEN 3 AND 32
                                  AND code NOT GLOB '*[^A-Z0-9_-]*'),
    kind               TEXT    NOT NULL CHECK (kind IN ('percent', 'fixed_minor')),
    value              INTEGER NOT NULL CHECK (value > 0),
    min_subtotal_minor INTEGER NOT NULL DEFAULT 0 CHECK (min_subtotal_minor >= 0),
    max_redemptions    INTEGER CHECK (max_redemptions IS NULL OR max_redemptions > 0),
    redemptions_used   INTEGER NOT NULL DEFAULT 0 CHECK (redemptions_used >= 0),
    active             INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    starts_at          TEXT    CHECK (starts_at IS NULL OR (length(starts_at) = 20 AND starts_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')),
    expires_at         TEXT    CHECK (expires_at IS NULL OR (length(expires_at) = 20 AND expires_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')),
    PRIMARY KEY (tenant_slug, code)
) STRICT;

CREATE TABLE IF NOT EXISTS gift_cards (
    id            TEXT    PRIMARY KEY
                          CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    tenant_slug   TEXT    NOT NULL
                          CHECK (length(tenant_slug) BETWEEN 1 AND 64
                             AND tenant_slug GLOB '[a-z0-9]*'
                             AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    code_hash     TEXT    NOT NULL UNIQUE CHECK (length(code_hash) = 64),
    currency      TEXT    NOT NULL CHECK (length(currency) = 3),
    initial_minor INTEGER NOT NULL CHECK (initial_minor > 0),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    expires_at    TEXT    CHECK (expires_at IS NULL OR (length(expires_at) = 20 AND expires_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')),
    created_at    TEXT    NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')
) STRICT;

CREATE TABLE IF NOT EXISTS gift_card_ledger (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    tenant_slug         TEXT    NOT NULL CHECK (length(tenant_slug) BETWEEN 1 AND 64),
    gift_card_id        TEXT    NOT NULL REFERENCES gift_cards (id),
    order_id            TEXT    CHECK (order_id IS NULL OR length(order_id) <= 64),
    delta_minor         INTEGER NOT NULL,
    balance_after_minor INTEGER NOT NULL CHECK (balance_after_minor >= 0),
    idempotency_key     TEXT    NOT NULL CHECK (length(idempotency_key) BETWEEN 1 AND 128),
    created_at          TEXT    NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    UNIQUE (tenant_slug, gift_card_id, idempotency_key)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_gift_card_ledger_card
    ON gift_card_ledger (tenant_slug, gift_card_id, id DESC);

CREATE TRIGGER IF NOT EXISTS trg_gift_card_ledger_no_update
BEFORE UPDATE ON gift_card_ledger
BEGIN
    SELECT RAISE(ABORT, 'gift_card_ledger rows are append-only');
END;

CREATE TRIGGER IF NOT EXISTS trg_gift_card_ledger_no_delete
BEFORE DELETE ON gift_card_ledger
BEGIN
    SELECT RAISE(ABORT, 'gift_card_ledger rows are append-only');
END;
