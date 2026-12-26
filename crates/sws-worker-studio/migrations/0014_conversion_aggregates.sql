-- Studio tenant-scoped daily conversion aggregates (#121).
-- Stores ONLY daily aggregates per site; zero visitor PII, IPs, UAs, or cookies.

CREATE TABLE IF NOT EXISTS site_conversion_daily (
    workspace_id TEXT NOT NULL,
    site_id      TEXT NOT NULL,
    day_utc      TEXT NOT NULL CHECK (strftime('%Y-%m-%d', day_utc) IS day_utc),
    event_type   TEXT NOT NULL CHECK (event_type IN (
                     'form_submit',
                     'cta_click',
                     'booking_created',
                     'newsletter_signup',
                     'checkout_started'
                 )),
    event_key    TEXT NOT NULL CHECK (length(event_key) BETWEEN 1 AND 64),
    source_route TEXT NOT NULL CHECK (length(source_route) BETWEEN 1 AND 200),
    count        INTEGER NOT NULL DEFAULT 0 CHECK (count >= 0),
    updated_at   TEXT NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    PRIMARY KEY (workspace_id, site_id, day_utc, event_type, event_key, source_route),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites(workspace_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_site_conversion_daily_site_day
    ON site_conversion_daily (workspace_id, site_id, day_utc DESC);
