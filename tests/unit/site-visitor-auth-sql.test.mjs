import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const ROOT = path.resolve(import.meta.dirname, "../..");
const MIGRATION = path.join(
  ROOT,
  "crates/sws-worker-site/migrations/0007_visitor_identity.sql",
);

function loadSqlMap() {
  const out = execFileSync(
    "cargo",
    ["run", "-q", "-p", "sws-worker-site", "--example", "dump_site_sql", "--", "--visitor-auth"],
    { cwd: ROOT, encoding: "utf8" },
  );
  const rows = JSON.parse(out);
  return Object.fromEntries(rows.map((r) => [r.name, r.sql]));
}

function makeDb() {
  const db = new DatabaseSync(":memory:");
  db.exec("PRAGMA foreign_keys = ON;");
  db.exec(fs.readFileSync(MIGRATION, "utf8"));
  return db;
}

test("0007_visitor_identity has no password column in any table", () => {
  const db = makeDb();
  const tables = db
    .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'visitor_%'")
    .all()
    .map((r) => r.name);
  assert.ok(tables.includes("visitor_identities"));
  assert.ok(tables.includes("visitor_oauth_links"));
  assert.ok(tables.includes("visitor_sessions"));
  assert.ok(tables.includes("visitor_magic_links"));
  for (const t of tables) {
    const cols = db.prepare(`PRAGMA table_info(${t})`).all().map((c) => c.name.toLowerCase());
    assert.ok(!cols.some((c) => c.includes("password") || c.includes("passhash")), `${t} must not store passwords`);
  }
});

test("visitor auth SQL enforces tenant isolation, session lifecycle, and single-use magic links", () => {
  const SQL = loadSqlMap();
  const db = makeDb();
  const now = "2026-12-27T12:00:00Z";
  const future = "2027-01-10T12:00:00Z";
  const past = "2026-12-01T12:00:00Z";

  // Tenant A and Tenant B can each hold the same email independently.
  const a = db.prepare(SQL.UPSERT_IDENTITY).get("tenant-a", "vi_a1", "alice@example.com", "Alice A", now);
  const b = db.prepare(SQL.UPSERT_IDENTITY).get("tenant-b", "vi_b1", "alice@example.com", "Alice B", now);
  assert.equal(a.id, "vi_a1");
  assert.equal(b.id, "vi_b1");

  // OAuth link lookup is tenant-scoped.
  db.prepare(SQL.LINK_OAUTH).run("tenant-a", "github", "42", a.id, a.email, now);
  assert.equal(db.prepare(SQL.FIND_IDENTITY_BY_OAUTH).get("tenant-a", "github", "42").id, "vi_a1");
  assert.equal(db.prepare(SQL.FIND_IDENTITY_BY_OAUTH).get("tenant-b", "github", "42"), undefined);

  // Session creation, lookup, tenant isolation, and logout.
  const hash = "a".repeat(64);
  db.prepare(SQL.CREATE_SESSION).run("tenant-a", "vs_1", a.id, hash, now, future);
  assert.equal(db.prepare(SQL.FIND_SESSION_BY_HASH).get("tenant-a", hash, now).visitor_id, "vi_a1");
  assert.equal(db.prepare(SQL.FIND_SESSION_BY_HASH).get("tenant-b", hash, now), undefined);
  assert.equal(db.prepare(SQL.FIND_SESSION_BY_HASH).get("tenant-a", hash, future), undefined);
  db.prepare(SQL.DELETE_SESSION_BY_HASH).run("tenant-a", hash);
  assert.equal(db.prepare(SQL.FIND_SESSION_BY_HASH).get("tenant-a", hash, now), undefined);

  // Single-use magic link: first consume succeeds, second returns undefined.
  const mlHash = "b".repeat(64);
  db.prepare(SQL.INSERT_MAGIC_LINK).run("tenant-a", mlHash, "alice@example.com", "/account", now, future);
  assert.equal(db.prepare(SQL.CONSUME_MAGIC_LINK).get("tenant-b", now, mlHash), undefined);
  const consumed = db.prepare(SQL.CONSUME_MAGIC_LINK).get("tenant-a", now, mlHash);
  assert.equal(consumed.email, "alice@example.com");
  assert.equal(db.prepare(SQL.CONSUME_MAGIC_LINK).get("tenant-a", now, mlHash), undefined);

  // Expired magic link cannot be consumed.
  const expHash = "c".repeat(64);
  db.prepare(SQL.INSERT_MAGIC_LINK).run("tenant-a", expHash, "bob@example.com", "/account", past, past);
  assert.equal(db.prepare(SQL.CONSUME_MAGIC_LINK).get("tenant-a", now, expHash), undefined);
});
