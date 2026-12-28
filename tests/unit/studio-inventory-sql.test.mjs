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
    ["run", "-q", "-p", "sws-worker-studio", "--example", "dump_sql", "--", "--inventory"],
    { cwd: ROOT, encoding: "utf8" },
  );
  const rows = JSON.parse(out);
  return Object.fromEntries(rows.map((r) => [r.name, r.sql]));
}

function makeDb() {
  const db = new DatabaseSync(":memory:");
  db.exec("PRAGMA foreign_keys = ON;");
  const files = fs
    .readdirSync(MIG_DIR)
    .filter((f) => f.endsWith(".sql"))
    .sort();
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

test("studio inventory SQL enforces tenant scoping, atomic adjustment, and append-only audit", () => {
  const SQL = loadSqlMap();
  const db = makeDb();
  const now = "2026-12-27T12:00:00Z";

  db.prepare(SQL.INVENTORY_UPSERT).run("ws-a", "site-1", "MUG-01", 5, 1, "1", now);
  db.prepare(SQL.INVENTORY_UPSERT).run("ws-b", "site-2", "MUG-01", 20, 1, "2", now);

  assert.equal(db.prepare(SQL.INVENTORY_LIST).all("ws-a", "site-1", 50).length, 1);
  assert.equal(db.prepare(SQL.INVENTORY_GET).get("ws-a", "site-1", "MUG-01").stock_qty, 5);
  assert.equal(db.prepare(SQL.INVENTORY_GET).get("ws-b", "site-2", "MUG-01").stock_qty, 20);
  assert.equal(db.prepare(SQL.INVENTORY_GET).get("ws-b", "site-1", "MUG-01"), undefined);

  // Atomic adjustment allows valid delta and refuses underflow.
  assert.equal(db.prepare(SQL.INVENTORY_ADJUST_ATOMIC).get("ws-a", "site-1", "MUG-01", -3, "1", now).stock_qty, 2);
  assert.equal(db.prepare(SQL.INVENTORY_ADJUST_ATOMIC).get("ws-a", "site-1", "MUG-01", -5, "1", now), undefined);
  assert.equal(db.prepare(SQL.INVENTORY_GET).get("ws-a", "site-1", "MUG-01").stock_qty, 2);

  // Audit log is append-only.
  const auditRow = db.prepare(SQL.INVENTORY_AUDIT_INSERT).get("ws-a", "site-1", "MUG-01", -3, "manual", "1", now);
  assert.ok(auditRow?.id);
  assert.equal(db.prepare(SQL.INVENTORY_AUDIT_LIST).all("ws-a", "site-1", 10).length, 1);
  assert.equal(db.prepare(SQL.INVENTORY_AUDIT_LIST).all("ws-b", "site-2", 10).length, 0);
  assert.throws(() => {
    db.prepare("UPDATE site_inventory_audit SET delta = 999 WHERE id = ?").run(auditRow.id);
  });
});
