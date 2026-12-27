-- Aggregated daily conversion counts for published sites (#121).
-- Stores ONLY daily aggregates by (day_utc, event_type, event_key, source_route).
-- Zero PII: no IP addresses, user agents, cookies, emails, or visitor IDs.

CREATE TABLE IF NOT EXISTS conversion_daily_counts (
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
    PRIMARY KEY (day_utc, event_type, event_key, source_route)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_conversion_daily_counts_day_type
    ON conversion_daily_counts (day_utc DESC, event_type);
