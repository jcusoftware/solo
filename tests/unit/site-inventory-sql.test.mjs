import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const ROOT = path.resolve(import.meta.dirname, "../..");
const MIGRATION = path.join(
  ROOT,
  "crates/sws-worker-site/migrations/0008_inventory.sql",
);

function loadSqlMap() {
  const out = execFileSync(
    "cargo",
    ["run", "-q", "-p", "sws-worker-site", "--example", "dump_site_sql", "--", "--inventory"],
    { cwd: ROOT, encoding: "utf8" },
  );
  const rows = JSON.parse(out);
  return Object.fromEntries(rows.map((r) => [r.name, r.sql]));
}

function makeDb() {
  const db = new DatabaseSync(":memory:");
  db.exec(fs.readFileSync(MIGRATION, "utf8"));
  return db;
}

test("site inventory SQL enforces atomic non-negative decrement, tenant isolation, and ledger idempotency", () => {
  const SQL = loadSqlMap();
  const db = makeDb();
  const now = "2026-12-27T12:00:00Z";

  db.prepare(SQL.UPSERT_STOCK).run("tenant-a", "COFFEE-12OZ", 2, 1, now);
  db.prepare(SQL.UPSERT_STOCK).run("tenant-b", "COFFEE-12OZ", 10, 1, now);

  // First two decrements succeed, third is refused without going negative.
  assert.equal(db.prepare(SQL.DECREMENT_ATOMIC).get("tenant-a", "COFFEE-12OZ", 1, now).stock_qty, 1);
  assert.equal(db.prepare(SQL.DECREMENT_ATOMIC).get("tenant-a", "COFFEE-12OZ", 1, now).stock_qty, 0);
  assert.equal(db.prepare(SQL.DECREMENT_ATOMIC).get("tenant-a", "COFFEE-12OZ", 1, now), undefined);

  // Tenant B untouched.
  assert.equal(db.prepare(SQL.GET_AVAILABILITY_BY_SKU).get("tenant-b", "COFFEE-12OZ").stock_qty, 10);

  // CHECK constraint prevents negative stock even on direct update.
  assert.throws(() => {
    db.prepare("UPDATE variant_inventory SET stock_qty = -1 WHERE tenant_slug = 'tenant-a'").run();
  });

  // Claim-first ledger idempotency rejects duplicate (tenant_slug, idempotency_key, variant_sku).
  const first = db.prepare(SQL.INSERT_LEDGER).get("tenant-a", "COFFEE-12OZ", -1, "payment_verified", "evt_1", now);
  const dup = db.prepare(SQL.INSERT_LEDGER).get("tenant-a", "COFFEE-12OZ", -1, "payment_verified", "evt_1", now);
  assert.ok(first?.id);
  assert.equal(dup, undefined);
  assert.ok(db.prepare(SQL.CHECK_LEDGER_IDEMPOTENCY).get("tenant-a", "evt_1", "COFFEE-12OZ"));
  assert.equal(db.prepare(SQL.CHECK_LEDGER_IDEMPOTENCY).get("tenant-b", "evt_1", "COFFEE-12OZ"), undefined);

  // Rollback sequence: claim ledger row, fail DECREMENT_ATOMIC (out of stock), delete claim row.
  const failedClaim = db.prepare(SQL.INSERT_LEDGER).get("tenant-a", "COFFEE-12OZ", -1, "payment_verified", "evt_fail", now);
  assert.ok(failedClaim?.id);
  assert.equal(db.prepare(SQL.DECREMENT_ATOMIC).get("tenant-a", "COFFEE-12OZ", 1, now), undefined);
  db.prepare(SQL.DELETE_LEDGER_BY_ID).run("tenant-a", failedClaim.id);
  assert.equal(db.prepare(SQL.CHECK_LEDGER_IDEMPOTENCY).get("tenant-a", "evt_fail", "COFFEE-12OZ"), undefined);

  // Restock increments cleanly.
  assert.equal(db.prepare(SQL.INCREMENT_RESTOCK).get("tenant-a", "COFFEE-12OZ", 3, now).stock_qty, 3);
});
