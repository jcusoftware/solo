-- SWS Studio scheduled publishing v1 (#112): tenant-scoped publish schedules
-- targeting immutable `site_revisions` rows, driven by the Studio Cron Trigger
-- into the `#64` `publish_jobs` pipeline.
--
-- Retry-safety & idempotency:
-- - `UNIQUE (workspace_id, site_id, request_id)` makes schedule creation idempotent.
-- - Transitioning a schedule from `scheduled` to `dispatched`, `missed`, or
--   `cancelled` is conditional on `status = 'scheduled'`.
-- - Enqueueing the target `publish_jobs` row uses a deterministic `job_id` and
--   `request_id` derived from the schedule `id`, so retries never double-publish.
-- - Schedules whose `scheduled_for + window_secs < now` are marked `missed` and
--   never enqueued.

CREATE TABLE IF NOT EXISTS publish_schedules (
    id              TEXT    NOT NULL PRIMARY KEY
                            CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    workspace_id    TEXT    NOT NULL,
    site_id         TEXT    NOT NULL,
    revision_id     TEXT    NOT NULL,
    request_id      TEXT    NOT NULL
                            CHECK (length(request_id) BETWEEN 1 AND 64 AND request_id NOT GLOB '*[^a-z0-9_-]*'),
    scheduled_for   TEXT    NOT NULL
                            CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', scheduled_for) IS scheduled_for),
    window_secs     INTEGER NOT NULL DEFAULT 900 CHECK (window_secs BETWEEN 60 AND 86400),
    status          TEXT    NOT NULL DEFAULT 'scheduled'
                            CHECK (status IN ('scheduled', 'dispatched', 'missed', 'cancelled')),
    job_id          TEXT    CHECK (job_id IS NULL OR (length(job_id) BETWEEN 1 AND 64 AND job_id NOT GLOB '*[^a-z0-9_-]*')),
    origin          TEXT    NOT NULL DEFAULT 'cli' CHECK (origin IN ('cli', 'server')),
    auto_activate   INTEGER NOT NULL DEFAULT 0 CHECK (auto_activate IN (0, 1)),
    created_by      INTEGER NOT NULL REFERENCES users (id),
    created_at      TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', created_at) IS created_at),
    updated_at      TEXT    NOT NULL CHECK (strftime('%Y-%m-%dT%H:%M:%SZ', updated_at) IS updated_at),
    dispatched_at   TEXT    CHECK (dispatched_at IS NULL OR strftime('%Y-%m-%dT%H:%M:%SZ', dispatched_at) IS dispatched_at),
    missed_at       TEXT    CHECK (missed_at IS NULL OR strftime('%Y-%m-%dT%H:%M:%SZ', missed_at) IS missed_at),
    cancelled_at    TEXT    CHECK (cancelled_at IS NULL OR strftime('%Y-%m-%dT%H:%M:%SZ', cancelled_at) IS cancelled_at),
    FOREIGN KEY (workspace_id, site_id) REFERENCES sites (workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, site_id, revision_id)
        REFERENCES site_revisions (workspace_id, site_id, id) ON DELETE NO ACTION,
    UNIQUE (workspace_id, site_id, request_id),
    CHECK ((status = 'dispatched') = (job_id IS NOT NULL)),
    CHECK ((status = 'dispatched') = (dispatched_at IS NOT NULL)),
    CHECK ((status = 'missed') = (missed_at IS NOT NULL)),
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_publish_schedules_due
    ON publish_schedules (scheduled_for) WHERE status = 'scheduled';
CREATE INDEX IF NOT EXISTS idx_publish_schedules_site
    ON publish_schedules (workspace_id, site_id, scheduled_for);
