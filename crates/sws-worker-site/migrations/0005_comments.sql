-- SWS worker-site moderated comments schema (#113).
-- Comments default to 'pending' moderation; only 'approved' comments are
-- returned by public GET /api/comments.

CREATE TABLE IF NOT EXISTS comments (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    post_slug    TEXT    NOT NULL
                         CHECK (length(post_slug) BETWEEN 1 AND 120
                            AND post_slug GLOB '[a-z0-9]*'
                            AND post_slug NOT GLOB '*[^a-z0-9-]*'),
    author_name  TEXT    NOT NULL CHECK (length(author_name) BETWEEN 1 AND 100),
    author_email TEXT    CHECK (author_email IS NULL OR length(author_email) BETWEEN 3 AND 254),
    body         TEXT    NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    status       TEXT    NOT NULL DEFAULT 'pending'
                         CHECK (status IN ('pending', 'approved', 'rejected', 'spam')),
    source_route TEXT    NOT NULL
                         CHECK (length(source_route) BETWEEN 1 AND 200
                            AND substr(source_route, 1, 1) = '/'),
    created_at   TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
                         CHECK (length(created_at) = 20
                            AND substr(created_at, 5, 1) = '-'
                            AND substr(created_at, 8, 1) = '-'
                            AND substr(created_at, 11, 1) = 'T'
                            AND substr(created_at, 14, 1) = ':'
                            AND substr(created_at, 17, 1) = ':'
                            AND substr(created_at, 20, 1) = 'Z'),
    moderated_at TEXT    CHECK (moderated_at IS NULL OR length(moderated_at) = 20),
    moderated_by TEXT    CHECK (moderated_by IS NULL OR length(moderated_by) <= 64)
);

CREATE INDEX IF NOT EXISTS idx_comments_post_status_created
    ON comments (post_slug, status, created_at);
CREATE INDEX IF NOT EXISTS idx_comments_status_created
    ON comments (status, created_at);
