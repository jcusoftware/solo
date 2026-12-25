-- SWS Studio site-wide restore points v1 (#114):
-- - `site_revision_blobs`: immutable IR snapshots keyed by (workspace_id, site_id, revision_id)
--   so any historical revision remains restorable beyond Durable Object snapshot pruning.
-- - `restore_audit`: append-only audit log of restore attempts (succeeded, refused, failed).
--
-- Restore NEVER rewrites or deletes `site_revisions` rows; it always creates a NEW
-- monotonically numbered revision row from the target historical snapshot.

CREATE TABLE IF NOT EXISTS site_revision_blobs (
    workspace_id TEXT    NOT NULL,
    site_id      TEXT    NOT NULL,
    revision_id  TEXT    NOT NULL,
    ir_json      TEXT    NOT NULL CHECK (length(ir_json) BETWEEN 2 AND 2097152 AND json_valid(ir_json)),
    ir_sha256    TEXT    NOT NULL CHECK (length(ir_sha256) = 64 AND ir_sha256 NOT GLOB '*[^0-9a-f]*'),
    byte_size    INTEGER NOT NULL CHECK (byte_size >= 2),
    created_at   TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
                         CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    PRIMARY KEY (workspace_id, site_id, revision_id),
    FOREIGN KEY (workspace_id, site_id, revision_id)
        REFERENCES site_revisions (workspace_id, site_id, id) ON DELETE CASCADE
) STRICT;

CREATE TRIGGER IF NOT EXISTS trg_site_revision_blobs_immutable
BEFORE UPDATE ON site_revision_blobs
BEGIN
    SELECT RAISE(ABORT, 'site_revision_blobs rows are immutable');
END;

CREATE TABLE IF NOT EXISTS restore_audit (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id       TEXT    NOT NULL,
    site_id            TEXT    NOT NULL,
    source_revision_id TEXT    NOT NULL CHECK (length(source_revision_id) BETWEEN 1 AND 64),
    new_revision_id    TEXT    CHECK (new_revision_id IS NULL OR length(new_revision_id) BETWEEN 1 AND 64),
    actor_user_id      INTEGER NOT NULL REFERENCES users (id),
    result             TEXT    NOT NULL CHECK (result IN ('succeeded', 'refused', 'failed')),
    error_code         TEXT    CHECK (error_code IS NULL OR (length(error_code) BETWEEN 1 AND 64
                                                             AND error_code NOT GLOB '*[^a-z0-9_]*')),
    reason             TEXT    NOT NULL DEFAULT '' CHECK (length(reason) <= 500),
    at                 TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', at) IS at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE,
    CHECK ((result = 'succeeded') = (new_revision_id IS NOT NULL)),
    CHECK ((result = 'succeeded') OR (error_code IS NOT NULL))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_restore_audit_site
    ON restore_audit (workspace_id, site_id, id);

CREATE TRIGGER IF NOT EXISTS trg_restore_audit_no_update
BEFORE UPDATE ON restore_audit
BEGIN
    SELECT RAISE(ABORT, 'restore_audit rows are append-only');
END;
