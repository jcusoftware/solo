import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const ROOT = path.resolve(import.meta.dirname, "../..");
const MIG_DIR = path.join(ROOT, "crates/sws-worker-studio/migrations");

function loadSqlMap() {
  const out = execFileSync(
    "cargo",
    ["run", "-q", "-p", "sws-worker-studio", "--example", "dump_sql", "--", "--promotions"],
    { cwd: ROOT, encoding: "utf8" },
  );
  const rows = JSON.parse(out);
  return Object.fromEntries(rows.map((r) => [r.name, r.sql]));
}

function makeDb() {
  const db = new DatabaseSync(":memory:");
  db.exec("PRAGMA foreign_keys = ON;");
  const files = fs.readdirSync(MIG_DIR).filter((f) => f.endsWith(".sql")).sort();
  for (const f of files) {
    db.exec(fs.readFileSync(path.join(MIG_DIR, f), "utf8"));
  }
  db.exec(`
    INSERT INTO workspaces (id, name) VALUES ('ws-a', 'WS A');
    INSERT INTO workspaces (id, name) VALUES ('ws-b', 'WS B');
    INSERT INTO sites (workspace_id, id, slug, name) VALUES ('ws-a', 'site-1', 'site-1', 'Site 1');
    INSERT INTO sites (workspace_id, id, slug, name) VALUES ('ws-b', 'site-2', 'site-2', 'Site 2');
  `);
  return db;
}

test("studio promotions SQL enforces tenant scoping and append-only gift card ledger", () => {
  const SQL = loadSqlMap();
  const db = makeDb();
  const now = "2026-12-27T12:00:00Z";

  db.prepare(SQL.DISCOUNT_UPSERT).run("ws-a", "site-1", "SAVE20", "percent", 20, 0, 100, 1, null, null, "1", now);
  db.prepare(SQL.DISCOUNT_UPSERT).run("ws-b", "site-2", "SAVE20", "fixed_minor", 500, 0, null, 1, null, null, "2", now);
  assert.equal(db.prepare(SQL.DISCOUNT_LIST).all("ws-a", "site-1", 50).length, 1);
  assert.equal(db.prepare(SQL.DISCOUNT_LIST).get("ws-a", "site-1", 50).kind, "percent");
  assert.equal(db.prepare(SQL.DISCOUNT_LIST).get("ws-b", "site-2", 50).kind, "fixed_minor");

  db.prepare(SQL.GIFT_CARD_INSERT).run("ws-a", "site-1", "gc-1", "c".repeat(64), "1234", "USD", 5000, null, "1", now);
  db.prepare(SQL.GIFT_CARD_LEDGER_INSERT).run("ws-a", "site-1", "gc-1", 5000, 5000, "issued", "1", now);
  assert.equal(db.prepare(SQL.GIFT_CARD_LIST).all("ws-a", "site-1", 50).length, 1);
  assert.equal(db.prepare(SQL.GIFT_CARD_LIST).all("ws-b", "site-2", 50).length, 0);
  assert.equal(db.prepare(SQL.GIFT_CARD_LEDGER_LIST).all("ws-a", "site-1", "gc-1", 10).length, 1);
  assert.throws(() => db.prepare("UPDATE site_gift_card_ledger SET delta_minor = 1").run());
  assert.throws(() => db.prepare("DELETE FROM site_gift_card_ledger").run());
});
