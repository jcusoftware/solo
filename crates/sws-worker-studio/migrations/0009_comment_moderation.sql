-- SWS Studio comment moderation queue v1 (#113).
-- Tenant-scoped comment queue defaulting to 'pending', with an append-only
-- moderation audit trail.

CREATE TABLE IF NOT EXISTS site_comments (
    id           TEXT    NOT NULL PRIMARY KEY
                         CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    workspace_id TEXT    NOT NULL,
    site_id      TEXT    NOT NULL,
    post_slug    TEXT    NOT NULL CHECK (length(post_slug) BETWEEN 1 AND 120),
    author_name  TEXT    NOT NULL CHECK (length(author_name) BETWEEN 1 AND 100),
    body         TEXT    NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    status       TEXT    NOT NULL DEFAULT 'pending'
                         CHECK (status IN ('pending', 'approved', 'rejected', 'spam')),
    created_at   TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    moderated_by INTEGER REFERENCES users (id),
    moderated_at TEXT    CHECK (moderated_at IS NULL
                                OR strftime('%Y-%m-%dT%H:%M:%SZ', moderated_at) IS moderated_at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_site_comments_queue
    ON site_comments (workspace_id, site_id, status, created_at);

CREATE TABLE IF NOT EXISTS comment_moderation_audit (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id  TEXT    NOT NULL,
    site_id       TEXT    NOT NULL,
    comment_id    TEXT    NOT NULL,
    decision      TEXT    NOT NULL CHECK (decision IN ('approved', 'rejected', 'spam')),
    actor_user_id INTEGER NOT NULL REFERENCES users (id),
    at            TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', at) IS at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (comment_id) REFERENCES site_comments (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_comment_mod_audit_site
    ON comment_moderation_audit (workspace_id, site_id, id);

CREATE TRIGGER IF NOT EXISTS trg_comment_mod_audit_no_update
BEFORE UPDATE ON comment_moderation_audit
BEGIN
    SELECT RAISE(ABORT, 'comment_moderation_audit rows are append-only');
END;
