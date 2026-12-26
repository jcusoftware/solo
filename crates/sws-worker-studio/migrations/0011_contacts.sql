-- Studio lightweight contacts, tags, and append-only audit log (D1 / SQLite, STRICT tables, #118).
-- Tenant-scoped: every table carries (workspace_id, site_id) with composite FK to sites(workspace_id, id).

CREATE TABLE IF NOT EXISTS site_contacts (
    id               TEXT NOT NULL PRIMARY KEY
                          CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    workspace_id     TEXT NOT NULL,
    site_id          TEXT NOT NULL,
    email_normalized TEXT NOT NULL CHECK (length(email_normalized) BETWEEN 3 AND 254),
    display_name     TEXT NOT NULL DEFAULT '' CHECK (length(display_name) <= 160),
    phone            TEXT NOT NULL DEFAULT '' CHECK (length(phone) <= 40),
    source           TEXT NOT NULL DEFAULT 'manual'
                          CHECK (source IN ('manual', 'submission', 'newsletter', 'import')),
    marketing_status TEXT NOT NULL DEFAULT 'unknown'
                          CHECK (marketing_status IN ('unknown', 'subscribed', 'unsubscribed', 'bounced')),
    notes            TEXT NOT NULL DEFAULT '' CHECK (length(notes) <= 4000),
    created_at       TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    updated_at       TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    UNIQUE (workspace_id, site_id, email_normalized),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_site_contacts_updated
    ON site_contacts (workspace_id, site_id, updated_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS site_contact_tags (
    workspace_id TEXT NOT NULL,
    site_id      TEXT NOT NULL,
    contact_id   TEXT NOT NULL REFERENCES site_contacts (id) ON DELETE CASCADE,
    tag          TEXT NOT NULL CHECK (length(tag) BETWEEN 1 AND 48 AND tag NOT GLOB '*[^a-z0-9_-]*'),
    PRIMARY KEY (workspace_id, site_id, contact_id, tag),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_site_contact_tags_tag
    ON site_contact_tags (workspace_id, site_id, tag);

CREATE TABLE IF NOT EXISTS contact_audit (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id       TEXT    NOT NULL,
    site_id            TEXT    NOT NULL,
    action             TEXT    NOT NULL CHECK (action IN ('merge', 'erase', 'import')),
    primary_contact_id TEXT    NOT NULL CHECK (length(primary_contact_id) BETWEEN 1 AND 64),
    merged_contact_id  TEXT    CHECK (merged_contact_id IS NULL OR length(merged_contact_id) BETWEEN 1 AND 64),
    actor_user_id      INTEGER NOT NULL REFERENCES users (id),
    details_json       TEXT    NOT NULL DEFAULT '{}'
                               CHECK (length(details_json) >= 2 AND json_valid(details_json)),
    at                 TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', at) IS at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE TRIGGER IF NOT EXISTS trg_contact_audit_no_update
BEFORE UPDATE ON contact_audit
BEGIN
    SELECT RAISE(ABORT, 'contact_audit rows are append-only');
END;
