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
  for (const f of ["0009_cart_and_orders.sql", "0010_discounts_and_gift_cards.sql", "0011_digital_fulfilment.sql"]) {
    db.exec(fs.readFileSync(path.join(MIG_DIR, f), "utf8"));
  }
  return db;
}

test("site commerce SQL enforces webhook idempotency, append-only gift card ledger, and download caps", () => {
  const SQL = loadSqlMap();
  const db = makeDb();
  const now = "2026-12-27T12:00:00Z";
  const future = "2027-01-27T12:00:00Z";

  // Cart & items lifecycle + tenant isolation.
  db.prepare(SQL.CART_CREATE).run("tenant-a", "cart_1", "a".repeat(64), null, "USD", now, future);
  db.prepare(SQL.CART_UPSERT_ITEM).run("tenant-a", "cart_1", "COFFEE-12OZ", 2);
  db.prepare(SQL.CART_UPSERT_ITEM).run("tenant-a", "cart_1", "COFFEE-12OZ", 1);
  assert.equal(db.prepare(SQL.CART_LIST_ITEMS).get("tenant-a", "cart_1").quantity, 3);
  assert.equal(db.prepare(SQL.CART_LIST_ITEMS).all("tenant-b", "cart_1").length, 0);

  // Order + webhook idempotency claim.
  db.prepare(SQL.ORDER_CREATE).run(
    "tenant-a", "ord_1", "SWS-1001", null, "buyer@example.com", "stripe", "test", "cs_1",
    "USD", 4800, 0, 0, 500, 288, 5588, "us", "flat", "VA", null, null, now,
  );
  assert.ok(db.prepare(SQL.WEBHOOK_CLAIM_EVENT).get("tenant-a", "stripe", "evt_1", "checkout.session.completed", now));
  assert.equal(db.prepare(SQL.WEBHOOK_CLAIM_EVENT).get("tenant-a", "stripe", "evt_1", "checkout.session.completed", now), undefined);

  // Discount redemption respects max_redemptions.
  db.prepare(
    "INSERT INTO discount_codes (tenant_slug, code, kind, value, min_subtotal_minor, max_redemptions, redemptions_used, active) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
  ).run("tenant-a", "ONCE10", "percent", 10, 0, 1, 0, 1);
  assert.equal(db.prepare(SQL.DISCOUNT_REDEEM).get("tenant-a", "ONCE10").redemptions_used, 1);
  assert.equal(db.prepare(SQL.DISCOUNT_REDEEM).get("tenant-a", "ONCE10"), undefined);

  // Gift card append-only ledger + atomic non-negative redemption.
  db.prepare(
    "INSERT INTO gift_cards (id, tenant_slug, code_hash, currency, initial_minor, active, created_at) VALUES (?, ?, ?, ?, ?, 1, ?)",
  ).run("gc_1", "tenant-a", "h".repeat(64), "USD", 2000, now);
  db.prepare(SQL.GIFT_CARD_INSERT_LEDGER).run("tenant-a", "gc_1", null, 2000, 2000, "issue_1", now);
  const red1 = db.prepare(SQL.GIFT_CARD_REDEEM_ATOMIC).get("tenant-a", "gc_1", "ord_1", 1200, "evt_gc_1", now);
  assert.equal(red1.balance_after_minor, 800);
  // Overdraft refused atomically.
  assert.equal(db.prepare(SQL.GIFT_CARD_REDEEM_ATOMIC).get("tenant-a", "gc_1", "ord_2", 1000, "evt_gc_2", now), undefined);
  // Idempotency key replay refused.
  assert.equal(db.prepare(SQL.GIFT_CARD_REDEEM_ATOMIC).get("tenant-a", "gc_1", "ord_1", 100, "evt_gc_1", now), undefined);
  // Append-only triggers block UPDATE and DELETE.
  assert.throws(() => db.prepare("UPDATE gift_card_ledger SET delta_minor = 9999").run());
  assert.throws(() => db.prepare("DELETE FROM gift_card_ledger").run());

  // Digital entitlement atomic download limit.
  db.prepare(SQL.DIGITAL_INSERT).run("tenant-a", "ent_1", "ord_1", "EBOOK-1", "f".repeat(64), "guide.pdf", 2, future, now);
  assert.equal(db.prepare(SQL.DIGITAL_CONSUME).get("tenant-a", "ent_1", now).downloads_used, 1);
  assert.equal(db.prepare(SQL.DIGITAL_CONSUME).get("tenant-a", "ent_1", now).downloads_used, 2);
  assert.equal(db.prepare(SQL.DIGITAL_CONSUME).get("tenant-a", "ent_1", now), undefined);
  assert.equal(db.prepare(SQL.DIGITAL_PEEK).get("tenant-b", "ent_1"), undefined);
});
