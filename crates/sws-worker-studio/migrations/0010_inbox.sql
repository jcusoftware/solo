-- Studio Form-Submission Inbox (#117)
-- Per-site retention settings and form submissions, strictly tenant-scoped.

CREATE TABLE IF NOT EXISTS site_inbox_settings (
    workspace_id   TEXT NOT NULL,
    site_id        TEXT NOT NULL,
    retention_days INTEGER NOT NULL DEFAULT 90 CHECK (retention_days BETWEEN 1 AND 3650),
    updated_by     INTEGER REFERENCES users(id),
    updated_at     TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    PRIMARY KEY (workspace_id, site_id),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites(workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS site_submissions (
    id              TEXT NOT NULL PRIMARY KEY CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    workspace_id    TEXT NOT NULL,
    site_id         TEXT NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('inquiry', 'booking', 'newsletter', 'form')),
    form_id         TEXT NOT NULL CHECK (length(form_id) BETWEEN 1 AND 64),
    source_route    TEXT NOT NULL CHECK (length(source_route) BETWEEN 1 AND 200 AND substr(source_route, 1, 1) = '/'),
    submitter_email TEXT CHECK (submitter_email IS NULL OR length(submitter_email) BETWEEN 3 AND 254),
    submitter_name  TEXT CHECK (submitter_name IS NULL OR length(submitter_name) <= 160),
    summary         TEXT NOT NULL DEFAULT '' CHECK (length(summary) <= 500),
    payload_json    TEXT NOT NULL CHECK (length(payload_json) BETWEEN 2 AND 16384 AND json_valid(payload_json)),
    status          TEXT NOT NULL DEFAULT 'new' CHECK (status IN ('new', 'read', 'archived', 'spam')),
    created_at      TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    expires_at      TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', expires_at) IS expires_at),
    updated_at      TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    CHECK (expires_at >= created_at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites(workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_site_submissions_list
    ON site_submissions (workspace_id, site_id, created_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS idx_site_submissions_status
    ON site_submissions (workspace_id, site_id, status, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_site_submissions_expires
    ON site_submissions (expires_at);
