-- Transactional booking reminders and CAN-SPAM suppression list (issue #150).
--
-- Reminders go only through a BYO email provider (Resend), are idempotent per
-- `(tenant_slug, booking_id, offset_hours)`, can be cancelled cleanly when a
-- booking is cancelled or refunded, and respect both reminder unsubscribes and
-- `newsletter_subscribers` rows marked `unsubscribed` (never re-subscribing).

CREATE TABLE IF NOT EXISTS booking_reminders (
    id INTEGER PRIMARY KEY,
    tenant_slug TEXT NOT NULL,
    booking_id INTEGER NOT NULL,
    offset_hours INTEGER NOT NULL CHECK (offset_hours BETWEEN 1 AND 168),
    recipient_email TEXT NOT NULL CHECK (length(recipient_email) BETWEEN 3 AND 254),
    send_after_utc TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'cancelled', 'suppressed', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    max_attempts INTEGER NOT NULL DEFAULT 3 CHECK (max_attempts BETWEEN 1 AND 10),
    next_attempt_at TEXT NOT NULL,
    sent_at TEXT,
    last_error TEXT CHECK (last_error IS NULL OR length(last_error) <= 500),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (tenant_slug, booking_id, offset_hours)
);

CREATE INDEX IF NOT EXISTS idx_booking_reminders_due
    ON booking_reminders (status, next_attempt_at);

CREATE INDEX IF NOT EXISTS idx_booking_reminders_tenant_booking
    ON booking_reminders (tenant_slug, booking_id);

CREATE TABLE IF NOT EXISTS booking_reminder_suppressions (
    tenant_slug TEXT NOT NULL,
    email_norm TEXT NOT NULL CHECK (length(email_norm) BETWEEN 3 AND 254),
    unsubscribed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    source TEXT NOT NULL DEFAULT 'link' CHECK (length(source) BETWEEN 1 AND 64),
    PRIMARY KEY (tenant_slug, email_norm)
);
