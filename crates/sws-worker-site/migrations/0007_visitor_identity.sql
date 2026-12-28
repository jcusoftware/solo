-- SWS worker-site shared visitor identity & opt-in magic links (#128, #129).
-- Strictly separate from Studio auth (separate D1 DB and cookie namespace).
-- OAuth-only by default: NO password column exists anywhere in these tables.

CREATE TABLE IF NOT EXISTS visitor_identities (
    id           TEXT PRIMARY KEY
                      CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    tenant_slug  TEXT NOT NULL
                      CHECK (length(tenant_slug) BETWEEN 1 AND 64
                         AND tenant_slug GLOB '[a-z0-9]*'
                         AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    email        TEXT NOT NULL CHECK (length(email) BETWEEN 3 AND 254),
    display_name TEXT NOT NULL DEFAULT '' CHECK (length(display_name) <= 120),
    created_at   TEXT NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    updated_at   TEXT NOT NULL CHECK (length(updated_at) = 20 AND updated_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    UNIQUE (tenant_slug, email)
) STRICT;

CREATE TABLE IF NOT EXISTS visitor_oauth_links (
    tenant_slug      TEXT NOT NULL
                          CHECK (length(tenant_slug) BETWEEN 1 AND 64),
    provider         TEXT NOT NULL CHECK (provider IN ('github', 'google', 'oidc')),
    provider_subject TEXT NOT NULL CHECK (length(provider_subject) BETWEEN 1 AND 255),
    visitor_id       TEXT NOT NULL REFERENCES visitor_identities (id) ON DELETE CASCADE,
    email            TEXT NOT NULL CHECK (length(email) BETWEEN 3 AND 254),
    created_at       TEXT NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    PRIMARY KEY (tenant_slug, provider, provider_subject)
) STRICT;

CREATE TABLE IF NOT EXISTS visitor_sessions (
    id           TEXT PRIMARY KEY
                      CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    tenant_slug  TEXT NOT NULL CHECK (length(tenant_slug) BETWEEN 1 AND 64),
    visitor_id   TEXT NOT NULL REFERENCES visitor_identities (id) ON DELETE CASCADE,
    token_hash   TEXT NOT NULL UNIQUE CHECK (length(token_hash) = 64),
    created_at   TEXT NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    expires_at   TEXT NOT NULL CHECK (length(expires_at) = 20 AND expires_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    last_seen_at TEXT NOT NULL CHECK (length(last_seen_at) = 20 AND last_seen_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')
) STRICT;

CREATE INDEX IF NOT EXISTS idx_visitor_sessions_tenant_visitor
    ON visitor_sessions (tenant_slug, visitor_id);
CREATE INDEX IF NOT EXISTS idx_visitor_sessions_expires
    ON visitor_sessions (expires_at);

CREATE TABLE IF NOT EXISTS visitor_magic_links (
    token_hash  TEXT PRIMARY KEY CHECK (length(token_hash) = 64),
    tenant_slug TEXT NOT NULL CHECK (length(tenant_slug) BETWEEN 1 AND 64),
    email       TEXT NOT NULL CHECK (length(email) BETWEEN 3 AND 254),
    return_to   TEXT NOT NULL DEFAULT '/account'
                     CHECK (length(return_to) BETWEEN 1 AND 256 AND substr(return_to, 1, 1) = '/'),
    created_at  TEXT NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    expires_at  TEXT NOT NULL CHECK (length(expires_at) = 20 AND expires_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    consumed_at TEXT CHECK (consumed_at IS NULL OR (length(consumed_at) = 20 AND consumed_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_visitor_magic_links_tenant_email
    ON visitor_magic_links (tenant_slug, email, created_at);
CREATE INDEX IF NOT EXISTS idx_visitor_magic_links_expires
    ON visitor_magic_links (expires_at);
