-- Studio Cloudflare Web Analytics setup & traffic summary (#120)
-- Tenant-scoped configuration and cookieless daily traffic aggregates.
-- Zero visitor PII; CF_ANALYTICS_API_TOKEN stays in Worker secret.

CREATE TABLE IF NOT EXISTS site_analytics_settings (
    workspace_id    TEXT NOT NULL,
    site_id         TEXT NOT NULL,
    cf_account_id   TEXT CHECK (cf_account_id IS NULL OR (length(cf_account_id) = 32 AND cf_account_id NOT GLOB '*[^0-9a-f]*')),
    cf_site_tag     TEXT CHECK (cf_site_tag IS NULL OR (length(cf_site_tag) = 32 AND cf_site_tag NOT GLOB '*[^0-9a-f]*')),
    cf_beacon_token TEXT CHECK (cf_beacon_token IS NULL OR (length(cf_beacon_token) = 32 AND cf_beacon_token NOT GLOB '*[^0-9a-f]*')),
    enabled         INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    updated_by      INTEGER REFERENCES users(id),
    updated_at      TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    PRIMARY KEY (workspace_id, site_id),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites(workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE IF NOT EXISTS traffic_daily_summaries (
    workspace_id   TEXT NOT NULL,
    site_id        TEXT NOT NULL,
    day_utc        TEXT NOT NULL CHECK (strftime('%Y-%m-%d', day_utc) IS day_utc),
    pageviews      INTEGER NOT NULL DEFAULT 0 CHECK (pageviews >= 0),
    visits         INTEGER NOT NULL DEFAULT 0 CHECK (visits >= 0),
    top_paths_json TEXT NOT NULL DEFAULT '[]' CHECK (length(top_paths_json) BETWEEN 2 AND 16384 AND json_valid(top_paths_json)),
    synced_at      TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', synced_at) IS synced_at),
    PRIMARY KEY (workspace_id, site_id, day_utc),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites(workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_traffic_daily_summaries_site_day
    ON traffic_daily_summaries (workspace_id, site_id, day_utc DESC);
