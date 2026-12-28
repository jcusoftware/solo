-- SWS Studio discount codes and gift card ledger management (#137).
-- Tenant-scoped by (workspace_id, site_id); gift card ledger is strictly append-only.

CREATE TABLE IF NOT EXISTS site_discount_codes (
    workspace_id       TEXT    NOT NULL,
    site_id            TEXT    NOT NULL,
    code               TEXT    NOT NULL
                               CHECK (length(code) BETWEEN 3 AND 32
                                  AND code NOT GLOB '*[^A-Z0-9_-]*'),
    kind               TEXT    NOT NULL CHECK (kind IN ('percent', 'fixed_minor')),
    value              INTEGER NOT NULL CHECK (value > 0),
    min_subtotal_minor INTEGER NOT NULL DEFAULT 0 CHECK (min_subtotal_minor >= 0),
    max_redemptions    INTEGER CHECK (max_redemptions IS NULL OR max_redemptions > 0),
    active             INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    starts_at          TEXT    CHECK (starts_at IS NULL OR strftime('%Y-%m-%dT%H:%M:%SZ', starts_at) IS starts_at),
    expires_at         TEXT    CHECK (expires_at IS NULL OR strftime('%Y-%m-%dT%H:%M:%SZ', expires_at) IS expires_at),
    updated_by         TEXT    NOT NULL CHECK (length(updated_by) BETWEEN 1 AND 64),
    updated_at         TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    PRIMARY KEY (workspace_id, site_id, code),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS site_gift_cards (
    workspace_id  TEXT    NOT NULL,
    site_id       TEXT    NOT NULL,
    id            TEXT    NOT NULL
                          CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    code_hash     TEXT    NOT NULL UNIQUE CHECK (length(code_hash) = 64),
    last4         TEXT    NOT NULL CHECK (length(last4) = 4),
    currency      TEXT    NOT NULL CHECK (length(currency) = 3),
    initial_minor INTEGER NOT NULL CHECK (initial_minor > 0),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    expires_at    TEXT    CHECK (expires_at IS NULL OR strftime('%Y-%m-%dT%H:%M:%SZ', expires_at) IS expires_at),
    created_by    TEXT    NOT NULL CHECK (length(created_by) BETWEEN 1 AND 64),
    created_at    TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    PRIMARY KEY (workspace_id, site_id, id),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS site_gift_card_ledger (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id        TEXT    NOT NULL,
    site_id             TEXT    NOT NULL,
    gift_card_id        TEXT    NOT NULL,
    delta_minor         INTEGER NOT NULL,
    balance_after_minor INTEGER NOT NULL CHECK (balance_after_minor >= 0),
    reason              TEXT    NOT NULL CHECK (length(reason) BETWEEN 1 AND 120),
    actor_id            TEXT    NOT NULL CHECK (length(actor_id) BETWEEN 1 AND 64),
    created_at          TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    FOREIGN KEY (workspace_id, site_id, gift_card_id)
        REFERENCES site_gift_cards (workspace_id, site_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_site_gift_card_ledger_card
    ON site_gift_card_ledger (workspace_id, site_id, gift_card_id, id DESC);

CREATE TRIGGER IF NOT EXISTS trg_site_gift_card_ledger_no_update
BEFORE UPDATE ON site_gift_card_ledger
BEGIN
    SELECT RAISE(ABORT, 'site_gift_card_ledger rows are append-only');
END;

CREATE TRIGGER IF NOT EXISTS trg_site_gift_card_ledger_no_delete
BEFORE DELETE ON site_gift_card_ledger
BEGIN
    SELECT RAISE(ABORT, 'site_gift_card_ledger rows are append-only');
END;
