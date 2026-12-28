-- SWS Studio product review moderation queue (#144).
-- Tenant-scoped by (workspace_id, site_id); moderation audit is strictly append-only.

CREATE TABLE IF NOT EXISTS site_product_reviews (
    workspace_id   TEXT    NOT NULL,
    site_id        TEXT    NOT NULL,
    id             TEXT    NOT NULL CHECK (length(id) BETWEEN 1 AND 64),
    product_slug   TEXT    NOT NULL CHECK (length(product_slug) BETWEEN 1 AND 120),
    author_name    TEXT    NOT NULL CHECK (length(author_name) BETWEEN 1 AND 100),
    rating         INTEGER NOT NULL CHECK (rating BETWEEN 1 AND 5),
    title          TEXT    NOT NULL DEFAULT '' CHECK (length(title) <= 140),
    body           TEXT    NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    verified_buyer INTEGER NOT NULL DEFAULT 0 CHECK (verified_buyer IN (0, 1)),
    status         TEXT    NOT NULL DEFAULT 'pending'
                           CHECK (status IN ('pending', 'approved', 'rejected', 'spam')),
    created_at     TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    moderated_by   TEXT    CHECK (moderated_by IS NULL OR length(moderated_by) <= 64),
    moderated_at   TEXT    CHECK (moderated_at IS NULL OR strftime('%Y-%m-%dT%H:%M:%SZ', moderated_at) IS moderated_at),
    PRIMARY KEY (workspace_id, site_id, id),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_site_product_reviews_queue
    ON site_product_reviews (workspace_id, site_id, status, created_at DESC);

CREATE TABLE IF NOT EXISTS site_review_moderation_audit (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id TEXT    NOT NULL,
    site_id      TEXT    NOT NULL,
    review_id    TEXT    NOT NULL,
    decision     TEXT    NOT NULL CHECK (decision IN ('approved', 'rejected', 'spam')),
    actor_id     TEXT    NOT NULL CHECK (length(actor_id) BETWEEN 1 AND 64),
    created_at   TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    FOREIGN KEY (workspace_id, site_id, review_id)
        REFERENCES site_product_reviews (workspace_id, site_id, id) ON DELETE CASCADE
) STRICT;

CREATE TRIGGER IF NOT EXISTS trg_site_review_mod_audit_no_update
BEFORE UPDATE ON site_review_moderation_audit
BEGIN
    SELECT RAISE(ABORT, 'site_review_moderation_audit rows are append-only');
END;

CREATE TRIGGER IF NOT EXISTS trg_site_review_mod_audit_no_delete
BEFORE DELETE ON site_review_moderation_audit
BEGIN
    SELECT RAISE(ABORT, 'site_review_moderation_audit rows are append-only');
END;
