import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const ROOT = path.resolve(import.meta.dirname, "../..");
const MIG_DIR = path.join(ROOT, "crates/sws-worker-studio/migrations");

test("studio bookings migrations 0020/0021 enforce tenant isolation and constraints", () => {
  const db = new DatabaseSync(":memory:");
  db.exec("PRAGMA foreign_keys = ON;");
  db.exec(fs.readFileSync(path.join(MIG_DIR, "0020_bookings.sql"), "utf8"));
  db.exec(fs.readFileSync(path.join(MIG_DIR, "0021_booking_integrations.sql"), "utf8"));

  db.prepare(
    "INSERT INTO studio_booking_resources (workspace_id, site_id, id, name, kind, capacity, timezone) VALUES (?, ?, ?, ?, ?, ?, ?)",
  ).run("ws-a", "site-1", "staff-1", "Alex", "staff", 1, "America/New_York");
  db.prepare(
    "INSERT INTO studio_bookings (id, workspace_id, site_id, booking_ref, resource_id, guest_name, guest_email, start_utc, end_utc, status, payment_status) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
  ).run("id_1", "ws-a", "site-1", "bk_1", "staff-1", "Guest", "guest@example.test", "2026-12-30T15:00:00Z", "2026-12-30T15:30:00Z", "confirmed", "paid");

  assert.equal(
    db.prepare("SELECT * FROM studio_bookings WHERE workspace_id = ? AND site_id = ?").all("ws-b", "site-1").length,
    0,
  );
  assert.throws(() =>
    db.prepare(
      "INSERT INTO studio_bookings (id, workspace_id, site_id, booking_ref, resource_id, guest_name, guest_email, start_utc, end_utc, status) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    ).run("id_2", "ws-a", "site-1", "bk_2", "staff-1", "Guest", "guest@example.test", "2026-12-30T16:00:00Z", "2026-12-30T16:30:00Z", "bogus"),
  );

  db.prepare(
    "INSERT INTO studio_booking_credentials (workspace_id, site_id, provider, resource_id, sealed_payload, scopes) VALUES (?, ?, ?, ?, ?, ?)",
  ).run("ws-a", "site-1", "zoom", "default", "v1:" + "a".repeat(24) + "." + "b".repeat(40), "meeting:write:meeting");
  db.prepare(
    "INSERT INTO studio_booking_sync_failures (id, workspace_id, site_id, booking_id, provider, action, status, attempts, last_error) VALUES (?, ?, ?, ?, ?, ?, 'failed', 1, 'timeout')",
  ).run("job_1", "ws-a", "site-1", "id_1", "zoom", "create");
  assert.equal(
    db.prepare("SELECT * FROM studio_booking_sync_failures WHERE workspace_id = ?").all("ws-a").length,
    1,
  );
});
