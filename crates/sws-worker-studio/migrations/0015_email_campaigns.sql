-- Studio BYO email campaigns, automations, send queue, suppressions, and append-only events (D1 / SQLite, STRICT tables, #124).
-- Tenant-scoped: every table carries (workspace_id, site_id) with composite FK to sites(workspace_id, id).
-- Provider API keys and unsubscribe signing secrets NEVER live in D1; they live in Worker secrets.

CREATE TABLE IF NOT EXISTS email_provider_settings (
    workspace_id       TEXT    NOT NULL,
    site_id            TEXT    NOT NULL,
    provider_kind      TEXT    NOT NULL CHECK (provider_kind IN ('resend', 'postmark', 'sendgrid', 'smtp_relay')),
    from_email         TEXT    NOT NULL CHECK (length(from_email) BETWEEN 3 AND 254),
    from_name          TEXT    NOT NULL DEFAULT '' CHECK (length(from_name) <= 160),
    reply_to           TEXT    NOT NULL DEFAULT '' CHECK (length(reply_to) <= 254),
    api_base_url       TEXT    NOT NULL CHECK (length(api_base_url) BETWEEN 12 AND 512 AND api_base_url LIKE 'https://%'),
    rate_limit_per_min INTEGER NOT NULL DEFAULT 60 CHECK (rate_limit_per_min BETWEEN 1 AND 600),
    enabled            INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    updated_by         INTEGER NOT NULL REFERENCES users (id),
    updated_at         TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    PRIMARY KEY (workspace_id, site_id),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS email_campaigns (
    id           TEXT    NOT NULL PRIMARY KEY
                     CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    workspace_id TEXT    NOT NULL,
    site_id      TEXT    NOT NULL,
    name         TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 160),
    subject      TEXT    NOT NULL CHECK (length(subject) BETWEEN 1 AND 240),
    body_html    TEXT    NOT NULL CHECK (length(body_html) BETWEEN 1 AND 100000),
    body_text    TEXT    NOT NULL CHECK (length(body_text) BETWEEN 1 AND 100000),
    segment_tag  TEXT    CHECK (segment_tag IS NULL OR (length(segment_tag) BETWEEN 1 AND 48 AND segment_tag NOT GLOB '*[^a-z0-9_-]*')),
    status       TEXT    NOT NULL DEFAULT 'draft'
                     CHECK (status IN ('draft', 'scheduled', 'sending', 'sent', 'paused', 'cancelled')),
    scheduled_at TEXT    CHECK (scheduled_at IS NULL OR strftime('%Y-%m-%dT%H:%M:%SZ', scheduled_at) IS scheduled_at),
    created_by   INTEGER NOT NULL REFERENCES users (id),
    created_at   TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    updated_at   TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_email_campaigns_site_updated
    ON email_campaigns (workspace_id, site_id, updated_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS email_automations (
    id            TEXT    NOT NULL PRIMARY KEY
                      CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    workspace_id  TEXT    NOT NULL,
    site_id       TEXT    NOT NULL,
    trigger_event TEXT    NOT NULL CHECK (trigger_event IN ('contact.subscribed', 'form.submitted')),
    delay_minutes INTEGER NOT NULL DEFAULT 0 CHECK (delay_minutes BETWEEN 0 AND 43200),
    subject       TEXT    NOT NULL CHECK (length(subject) BETWEEN 1 AND 240),
    body_html     TEXT    NOT NULL CHECK (length(body_html) BETWEEN 1 AND 100000),
    body_text     TEXT    NOT NULL CHECK (length(body_text) BETWEEN 1 AND 100000),
    enabled       INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at    TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    updated_at    TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_email_automations_trigger
    ON email_automations (workspace_id, site_id, trigger_event, enabled);

CREATE TABLE IF NOT EXISTS email_send_queue (
    id                  TEXT    NOT NULL PRIMARY KEY
                            CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    workspace_id        TEXT    NOT NULL,
    site_id             TEXT    NOT NULL,
    campaign_id         TEXT    REFERENCES email_campaigns (id) ON DELETE CASCADE,
    automation_id       TEXT    REFERENCES email_automations (id) ON DELETE CASCADE,
    contact_id          TEXT    NOT NULL REFERENCES site_contacts (id) ON DELETE CASCADE,
    recipient_email     TEXT    NOT NULL CHECK (length(recipient_email) BETWEEN 3 AND 254),
    status              TEXT    NOT NULL DEFAULT 'pending'
                            CHECK (status IN ('pending', 'sent', 'failed', 'suppressed', 'dead')),
    attempt_count       INTEGER NOT NULL DEFAULT 0 CHECK (attempt_count BETWEEN 0 AND 10),
    next_attempt_at     TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', next_attempt_at) IS next_attempt_at),
    provider_message_id TEXT,
    last_error          TEXT,
    created_at          TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    updated_at          TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    UNIQUE (workspace_id, campaign_id, contact_id),
    CHECK ((campaign_id IS NOT NULL) OR (automation_id IS NOT NULL)),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_email_send_queue_due
    ON email_send_queue (status, next_attempt_at, id);

CREATE INDEX IF NOT EXISTS idx_email_send_queue_campaign
    ON email_send_queue (workspace_id, site_id, campaign_id, status);

CREATE TABLE IF NOT EXISTS email_suppressions (
    workspace_id     TEXT NOT NULL,
    site_id          TEXT NOT NULL,
    email_normalized TEXT NOT NULL CHECK (length(email_normalized) BETWEEN 3 AND 254),
    reason           TEXT NOT NULL CHECK (reason IN ('unsubscribed', 'bounced', 'complained')),
    source           TEXT NOT NULL DEFAULT '' CHECK (length(source) <= 120),
    created_at       TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    PRIMARY KEY (workspace_id, site_id, email_normalized),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS email_events (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id     TEXT    NOT NULL,
    site_id          TEXT    NOT NULL,
    event_type       TEXT    NOT NULL
                         CHECK (event_type IN ('queued', 'sent', 'failed', 'suppressed', 'unsubscribed', 'bounced', 'complained')),
    email_normalized TEXT    NOT NULL CHECK (length(email_normalized) BETWEEN 3 AND 254),
    campaign_id      TEXT,
    automation_id    TEXT,
    details_json     TEXT    NOT NULL DEFAULT '{}'
                         CHECK (length(details_json) >= 2 AND json_valid(details_json)),
    at               TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', at) IS at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_email_events_site
    ON email_events (workspace_id, site_id, id DESC);

CREATE TRIGGER IF NOT EXISTS trg_email_events_no_update
BEFORE UPDATE ON email_events
BEGIN
    SELECT RAISE(ABORT, 'email_events rows are append-only');
END;
