import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const ROOT = path.resolve(import.meta.dirname, "../..");
const MIG_DIR = path.join(ROOT, "crates/sws-worker-site/migrations");

function loadSqlMap() {
  const out = execFileSync(
    "cargo",
    ["run", "-q", "-p", "sws-worker-site", "--example", "dump_site_sql", "--", "--commerce"],
    { cwd: ROOT, encoding: "utf8" },
  );
  const rows = JSON.parse(out);
  return Object.fromEntries(rows.map((r) => [r.name, r.sql]));
}

function makeDb() {
  const db = new DatabaseSync(":memory:");
  db.exec("PRAGMA foreign_keys = ON;");
  for (const f of [
    "0001_init.sql",
    "0009_cart_and_orders.sql",
    "0010_discounts_and_gift_cards.sql",
    "0011_digital_fulfilment.sql",
    "0012_subscriptions.sql",
    "0013_product_reviews.sql",
  ]) {
    db.exec(fs.readFileSync(path.join(MIG_DIR, f), "utf8"));
  }
  return db;
}

test("site growth SQL enforces customer isolation, subscriptions, unsubscribe suppression, and pending reviews", () => {
  const SQL = loadSqlMap();
  const db = makeDb();
  const now = "2026-12-27T12:00:00Z";
  const earlier = "2026-12-27T10:00:00Z";
  const future = "2027-01-27T12:00:00Z";

  // #142 Customer order isolation & guest checkout.
  db.prepare(SQL.ORDER_CREATE).run(
    "tenant-a", "ord_a", "SWS-1001", "vi_a", "a@example.com", "stripe", "test", "cs_a",
    "USD", 2000, 0, 0, 0, 0, 2000, "us", "flat", null, null, null, now,
  );
  db.prepare(SQL.ORDER_CREATE).run(
    "tenant-a", "ord_b", "SWS-1002", "vi_b", "b@example.com", "stripe", "test", "cs_b",
    "USD", 3000, 0, 0, 0, 0, 3000, "us", "flat", null, null, null, now,
  );
  db.prepare(SQL.ORDER_CREATE).run(
    "tenant-a", "ord_guest", "SWS-1003", null, "guest@example.com", "stripe", "test", "cs_g",
    "USD", 1500, 0, 0, 0, 0, 1500, "us", "flat", null, null, null, now,
  );
  assert.equal(db.prepare(SQL.ORDER_LIST_BY_VISITOR).all("tenant-a", "vi_a", 10).length, 1);
  assert.equal(db.prepare(SQL.ORDER_GET_FOR_VISITOR).get("tenant-a", "ord_b", "vi_a"), undefined);
  assert.ok(db.prepare(SQL.ORDER_GET_FOR_VISITOR).get("tenant-a", "ord_a", "vi_a"));
  assert.equal(db.prepare(SQL.ORDER_GET_FOR_VISITOR).get("tenant-a", "ord_guest", "vi_a"), undefined);

  // #140 Subscriptions upsert & lookup.
  db.prepare(SQL.SUBSCRIPTION_UPSERT).run(
    "tenant-a", "sub_row_1", "vi_a", "a@example.com", "cus_1", "sub_1", "CLUB", "active", 0, future, now,
  );
  assert.equal(db.prepare(SQL.SUBSCRIPTION_LIST_BY_VISITOR).all("tenant-a", "vi_a").length, 1);
  assert.equal(db.prepare(SQL.SUBSCRIPTION_LIST_BY_VISITOR).all("tenant-a", "vi_b").length, 0);

  // #143 Abandoned-cart recovery respects unsubscribe & newsletter suppression.
  db.prepare(SQL.CART_CREATE).run("tenant-a", "cart_1", "a".repeat(64), "vi_a", "USD", earlier, future);
  db.prepare(SQL.RECOVERY_UPSERT_CONSENT).run("tenant-a", "cart_1", "optin@example.com", earlier);
  assert.equal(db.prepare(SQL.RECOVERY_LIST_ELIGIBLE).all("tenant-a", now, 10).length, 1);
  db.prepare(SQL.RECOVERY_UNSUBSCRIBE).run("tenant-a", "cart_1", earlier);
  // Re-submitting consent MUST NOT override unsubscribed=1.
  db.prepare(SQL.RECOVERY_UPSERT_CONSENT).run("tenant-a", "cart_1", "optin@example.com", earlier);
  assert.equal(db.prepare(SQL.RECOVERY_LIST_ELIGIBLE).all("tenant-a", now, 10).length, 0);

  // Newsletter unsubscribed suppression.
  db.prepare(SQL.CART_CREATE).run("tenant-a", "cart_2", "b".repeat(64), null, "USD", earlier, future);
  db.prepare(SQL.RECOVERY_UPSERT_CONSENT).run("tenant-a", "cart_2", "unsub@example.com", earlier);
  db.prepare(
    "INSERT INTO newsletter_subscribers (email, status, consent_timestamp, source_route) VALUES (?, 'unsubscribed', ?, '/')",
  ).run("unsub@example.com", earlier);
  assert.equal(db.prepare(SQL.RECOVERY_LIST_ELIGIBLE).all("tenant-a", now, 10).length, 0);

  // #144 Reviews default to pending; approved-only hides pending.
  db.prepare(SQL.REVIEW_INSERT).run(
    "tenant-a", "rev_1", "hearth-roast", "vi_a", "Alice", 5, "Great", "Loved it", 1, now,
  );
  assert.equal(db.prepare(SQL.REVIEW_LIST_APPROVED).all("tenant-a", "hearth-roast", 10).length, 0);
  db.prepare("UPDATE product_reviews SET status = 'approved' WHERE id = 'rev_1'").run();
  assert.equal(db.prepare(SQL.REVIEW_LIST_APPROVED).all("tenant-a", "hearth-roast", 10).length, 1);
});
