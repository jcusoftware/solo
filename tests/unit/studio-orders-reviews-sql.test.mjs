import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const ROOT = path.resolve(import.meta.dirname, "../..");
const MIG_DIR = path.join(ROOT, "crates/sws-worker-studio/migrations");

function loadSqlMap(flag) {
  const out = execFileSync(
    "cargo",
    ["run", "-q", "-p", "sws-worker-studio", "--example", "dump_sql", "--", flag],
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

test("studio orders, refunds, aggregate reports, and review moderation SQL enforce tenant isolation and append-only audits", () => {
  const ORD = loadSqlMap("--orders");
  const REV = loadSqlMap("--reviews");
  const db = makeDb();
  const now = "2026-12-27T12:00:00Z";

  db.prepare(`
    INSERT INTO site_orders
    (workspace_id, site_id, id, order_number, customer_email, provider, provider_mode, payment_status,
     fulfilment_status, currency, subtotal_minor, discount_minor, shipping_minor, tax_minor, total_minor,
     refunded_minor, created_at, updated_at)
    VALUES ('ws-a', 'site-1', 'ord_1', 'SWS-1001', 'buyer@example.com', 'stripe', 'test', 'paid',
            'unfulfilled', 'USD', 5000, 500, 800, 270, 5570, 0, ?, ?)
  `).run(now, now);

  assert.equal(db.prepare(ORD.ORDER_LIST).all("ws-a", "site-1", 50).length, 1);
  assert.equal(db.prepare(ORD.ORDER_LIST).all("ws-b", "site-2", 50).length, 0);

  // Fulfilment update + append-only audit.
  db.prepare(ORD.ORDER_UPDATE_FULFILMENT).run("ws-a", "site-1", "ord_1", "shipped", now);
  const audit = db.prepare(ORD.ORDER_AUDIT_INSERT).get("ws-a", "site-1", "ord_1", "fulfilment", "shipped", "1", now);
  assert.ok(audit?.id);
  assert.throws(() => db.prepare("UPDATE site_order_audit SET detail = 'tampered'").run());
  assert.throws(() => db.prepare("DELETE FROM site_order_audit").run());

  // Refund request -> webhook reconciliation.
  db.prepare(ORD.REFUND_INSERT).run("ws-a", "site-1", "ref_1", "ord_1", 2000, "partial", null, "1", now);
  const rec = db.prepare(ORD.REFUND_MARK_SUCCEEDED).get("ws-a", "site-1", "ref_1", "re_123", now);
  assert.equal(rec.amount_minor, 2000);
  const applied = db.prepare(ORD.ORDER_APPLY_REFUND).get("ws-a", "site-1", "ord_1", 2000, now);
  assert.equal(applied.payment_status, "partially_refunded");
  assert.equal(applied.refunded_minor, 2000);

  // Aggregate sales report contains zero PII and accurate sums.
  const report = db.prepare(ORD.SALES_REPORT_AGGREGATE).all("ws-a", "site-1");
  assert.equal(report.length, 1);
  assert.equal(report[0].order_count, 1);
  assert.equal(report[0].total_minor, 5570);
  assert.equal(report[0].refunded_minor, 2000);
  assert.equal(report[0].customer_email, undefined);

  // Product review moderation queue + append-only audit.
  db.prepare(`
    INSERT INTO site_product_reviews
    (workspace_id, site_id, id, product_slug, author_name, rating, title, body, verified_buyer, status, created_at)
    VALUES ('ws-a', 'site-1', 'rev_1', 'hearth-roast', 'Alice', 5, 'Great', 'Awesome', 1, 'pending', ?)
  `).run(now);
  assert.equal(db.prepare(REV.REVIEW_LIST_BY_STATUS).all("ws-a", "site-1", "pending", 10).length, 1);
  db.prepare(REV.REVIEW_MODERATE).run("ws-a", "site-1", "rev_1", "approved", "1", now);
  db.prepare(REV.REVIEW_AUDIT_INSERT).run("ws-a", "site-1", "rev_1", "approved", "1", now);
  assert.throws(() => db.prepare("UPDATE site_review_moderation_audit SET decision = 'spam'").run());
  assert.throws(() => db.prepare("DELETE FROM site_review_moderation_audit").run());
});
