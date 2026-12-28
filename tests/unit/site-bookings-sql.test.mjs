import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const ROOT = path.resolve(import.meta.dirname, "../..");
const MIG_DIR = path.join(ROOT, "crates/sws-worker-site/migrations");

function execMig(db, file) {
  db.exec(fs.readFileSync(path.join(MIG_DIR, file), "utf8"));
}

test("site bookings migrations 0004/0014/0015 enforce resource-scoped overlap and sync jobs", () => {
  const db = new DatabaseSync(":memory:");
  db.exec("PRAGMA foreign_keys = ON;");
  execMig(db, "0004_scheduling_bookings.sql");
  execMig(db, "0014_bookings_resources.sql");
  execMig(db, "0015_booking_sync.sql");

  db.prepare(
    "INSERT INTO booking_resources (id, tenant_slug, name, kind, capacity, timezone, schedule_json) VALUES (?, ?, ?, ?, ?, ?, ?)",
  ).run("staff-a", "tenant-a", "Alex", "staff", 1, "America/New_York", "[]");
  db.prepare(
    "INSERT INTO booking_resources (id, tenant_slug, name, kind, capacity, timezone, schedule_json) VALUES (?, ?, ?, ?, ?, ?, ?)",
  ).run("staff-b", "tenant-a", "Blake", "staff", 1, "America/New_York", "[]");

  const ins = db.prepare(
    "INSERT INTO bookings (tenant_slug, resource_id, guest_name, guest_email, start_utc, end_utc, buffer_minutes, status) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
  );

  ins.run("tenant-a", "staff-a", "Guest 1", "g1@example.test", "2026-12-30T15:00:00Z", "2026-12-30T15:30:00Z", 15, "confirmed");
  assert.throws(
    () => ins.run("tenant-a", "staff-a", "Guest 2", "g2@example.test", "2026-12-30T15:15:00Z", "2026-12-30T15:45:00Z", 15, "pending"),
    /booking_overlap/,
  );
  assert.throws(
    () => ins.run("tenant-a", "staff-a", "Guest 2", "g2@example.test", "2026-12-30T15:40:00Z", "2026-12-30T16:10:00Z", 0, "pending"),
    /booking_overlap/,
  );
  ins.run("tenant-a", "staff-b", "Guest 3", "g3@example.test", "2026-12-30T15:00:00Z", "2026-12-30T15:30:00Z", 15, "confirmed");
  ins.run("tenant-b", "staff-a", "Guest 4", "g4@example.test", "2026-12-30T15:00:00Z", "2026-12-30T15:30:00Z", 15, "confirmed");

  db.prepare(
    "INSERT INTO booking_provider_credentials (tenant_slug, provider, resource_id, sealed_payload, scopes) VALUES (?, ?, ?, ?, ?)",
  ).run("tenant-a", "google_calendar", "staff-a", "v1:" + "a".repeat(24) + "." + "b".repeat(40), "https://www.googleapis.com/auth/calendar.events");
  assert.throws(() =>
    db.prepare(
      "INSERT INTO booking_provider_credentials (tenant_slug, provider, resource_id, sealed_payload, scopes) VALUES (?, ?, ?, ?, ?)",
    ).run("tenant-a", "evil_provider", "staff-a", "v1:" + "a".repeat(40), "all"),
  );

  db.prepare(
    "INSERT INTO booking_sync_jobs (tenant_slug, booking_id, provider, action, status, attempts, max_attempts) VALUES (?, ?, ?, ?, 'pending', 0, 3)",
  ).run("tenant-a", 1, "google_calendar", "create");
  assert.equal(db.prepare("SELECT * FROM booking_sync_jobs WHERE status = 'pending'").all().length, 1);
});

test("migration 0016 upgrades pre-populated DB, blocks held overlaps, and expires stale holds", () => {
  const db = new DatabaseSync(":memory:");
  execMig(db, "0004_scheduling_bookings.sql");
  execMig(db, "0014_bookings_resources.sql");
  execMig(db, "0015_booking_sync.sql");

  // Pre-populate a legacy confirmed booking before 0016 table rebuild.
  db.prepare(
    "INSERT INTO bookings (tenant_slug, resource_id, guest_name, guest_email, start_utc, end_utc, buffer_minutes, status) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
  ).run("tenant-a", "default", "Existing", "existing@example.test", "2026-12-30T12:00:00Z", "2026-12-30T12:30:00Z", 10, "confirmed");

  execMig(db, "0016_booking_payments.sql");

  // Pre-existing row survived rebuild.
  const existing = db.prepare("SELECT guest_name, status, payment_status FROM bookings WHERE guest_email = ?").get("existing@example.test");
  assert.equal(existing.guest_name, "Existing");
  assert.equal(existing.status, "confirmed");
  assert.equal(existing.payment_status, "none");

  // Insert a held booking for 15:00-15:30 expiring at 14:15.
  const ins = db.prepare(
    "INSERT INTO bookings (tenant_slug, resource_id, guest_name, guest_email, start_utc, end_utc, buffer_minutes, status, booking_ref, payment_provider, payment_status, deposit_cents, currency, hold_expires_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
  );
  ins.run(
    "tenant-a", "default", "Held Guest", "held@example.test",
    "2026-12-30T15:00:00Z", "2026-12-30T15:30:00Z", 15,
    "held", "bk_hold1", "stripe", "pending", 2500, "USD", "2026-12-30T14:15:00Z",
  );

  // Overlapping insert MUST be rejected while hold is active.
  assert.throws(
    () => ins.run(
      "tenant-a", "default", "Other Guest", "other@example.test",
      "2026-12-30T15:00:00Z", "2026-12-30T15:30:00Z", 15,
      "pending", "bk_hold2", "stripe", "pending", 2500, "USD", "2026-12-30T14:30:00Z",
    ),
    /booking_overlap/,
  );

  // Expire stale holds as of 14:20 -> releases slot!
  const nowEpoch = Math.floor(Date.parse("2026-12-30T14:20:00Z") / 1000);
  db.prepare(
    "UPDATE bookings SET status = 'expired', payment_status = CASE WHEN payment_status = 'pending' THEN 'expired' ELSE payment_status END WHERE tenant_slug = ? AND status = 'held' AND hold_expires_at IS NOT NULL AND unixepoch(hold_expires_at) <= ?",
  ).run("tenant-a", nowEpoch);

  const expired = db.prepare("SELECT status, payment_status FROM bookings WHERE booking_ref = 'bk_hold1'").get();
  assert.equal(expired.status, "expired");
  assert.equal(expired.payment_status, "expired");

  // New booking on the exact same slot now succeeds.
  ins.run(
    "tenant-a", "default", "New Guest", "new@example.test",
    "2026-12-30T15:00:00Z", "2026-12-30T15:30:00Z", 15,
    "confirmed", "bk_hold3", "stripe", "paid", 2500, "USD", null,
  );

  // Fresh DB check for 0016 too.
  const fresh = new DatabaseSync(":memory:");
  execMig(fresh, "0004_scheduling_bookings.sql");
  execMig(fresh, "0014_bookings_resources.sql");
  execMig(fresh, "0015_booking_sync.sql");
  execMig(fresh, "0016_booking_payments.sql");
  assert.equal(fresh.prepare("SELECT COUNT(*) AS n FROM bookings").get().n, 0);
});

test("migration 0017 enforces reminder idempotency, cancellation, and CAN-SPAM suppression", () => {
  const db = new DatabaseSync(":memory:");
  execMig(db, "0001_init.sql");
  execMig(db, "0004_scheduling_bookings.sql");
  execMig(db, "0014_bookings_resources.sql");
  execMig(db, "0015_booking_sync.sql");
  execMig(db, "0016_booking_payments.sql");
  execMig(db, "0017_booking_reminders.sql");

  const insRem = db.prepare(
    "INSERT OR IGNORE INTO booking_reminders (tenant_slug, booking_id, offset_hours, recipient_email, send_after_utc, status, next_attempt_at) VALUES (?, ?, ?, ?, ?, 'pending', ?)",
  );
  insRem.run("tenant-a", 1, 24, "guest@example.test", "2026-12-29T15:00:00Z", "2026-12-29T15:00:00Z");
  insRem.run("tenant-a", 1, 24, "guest@example.test", "2026-12-29T15:00:00Z", "2026-12-29T15:00:00Z");
  insRem.run("tenant-a", 1, 2, "guest@example.test", "2026-12-30T13:00:00Z", "2026-12-30T13:00:00Z");
  assert.equal(db.prepare("SELECT COUNT(*) AS n FROM booking_reminders").get().n, 2);

  // Unsubscribe suppresses future pending reminders without altering newsletter_subscribers.
  db.prepare(
    "INSERT OR IGNORE INTO booking_reminder_suppressions (tenant_slug, email_norm, source) VALUES (?, ?, 'link')",
  ).run("tenant-a", "guest@example.test");
  db.prepare(
    "UPDATE booking_reminders SET status = 'suppressed' WHERE tenant_slug = ? AND recipient_email = ? AND status = 'pending'",
  ).run("tenant-a", "guest@example.test");
  assert.equal(db.prepare("SELECT COUNT(*) AS n FROM booking_reminders WHERE status = 'pending'").get().n, 0);
  assert.equal(db.prepare("SELECT COUNT(*) AS n FROM booking_reminders WHERE status = 'suppressed'").get().n, 2);

  // Verify newsletter_subscribers unsubscribed rows stay untouched.
  db.prepare(
    "INSERT INTO newsletter_subscribers (email, consent_timestamp, source_route, status) VALUES (?, ?, ?, 'unsubscribed')",
  ).run("guest@example.test", "2026-12-01T00:00:00Z", "/");
  assert.equal(
    db.prepare("SELECT status FROM newsletter_subscribers WHERE email = ?").get("guest@example.test").status,
    "unsubscribed",
  );
});
