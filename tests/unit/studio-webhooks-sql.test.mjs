import { describe, it, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG = resolve(ROOT, 'crates/sws-worker-studio/migrations');
const MIGRATIONS = ['0001_registry.sql', '0012_webhooks.sql'];
const SALT = 'a'.repeat(64);
const HASH = 'b'.repeat(64);
const BASE = Date.parse('2026-12-01T12:00:00Z') / 1000;
const T = (s = 0) => new Date((BASE + s) * 1000).toISOString().replace(/\.\d{3}Z$/, 'Z');

function loadSql() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_sql', '--', '--webhooks'],
    { cwd: ROOT, encoding: 'utf8' },
  );
  return Object.fromEntries(JSON.parse(out).map((r) => [r.name, r]));
}

describe('studio webhooks migration + SQL (#119)', () => {
  let Q;
  let db;

  before(() => {
    Q = loadSql();
  });

  function seed() {
    db = new DatabaseSync(':memory:');
    db.exec('PRAGMA foreign_keys = ON');
    for (const f of MIGRATIONS) db.exec(readFileSync(resolve(MIG, f), 'utf8'));
    db.exec(`
      INSERT INTO workspaces (id, name) VALUES ('ws-a', 'A'), ('ws-b', 'B');
      INSERT INTO users (github_id, github_login) VALUES (1001, 'alice');
      INSERT INTO memberships (workspace_id, user_id, role) VALUES ('ws-a', 1, 'publisher'), ('ws-b', 1, 'publisher');
      INSERT INTO sites (workspace_id, id, slug, name) VALUES ('ws-a', 'site-1', 's1', 'S1'), ('ws-b', 'site-2', 's2', 'S2');
    `);
  }

  it('creates endpoints without exposing secret columns, enqueues idempotently, and isolates tenants', () => {
    seed();
    const run = (name, ...p) => db.prepare(Q[name].sql).run(...p).changes;
    const get = (name, ...p) => db.prepare(Q[name].sql).get(...p);
    const all = (name, ...p) => db.prepare(Q[name].sql).all(...p);

    // 1. Create endpoint in ws-a
    assert.equal(
      run(
        'WEBHOOK_ENDPOINT_INSERT',
        'ws-a',
        'wh-1',
        'site-1',
        'https://hooks.example.com/solo',
        '["form.submitted"]',
        SALT,
        HASH,
        1,
        1,
        T(0),
      ),
      1,
    );

    // 2. List & Get must not expose secret_salt or secret_hash
    const listed = all('WEBHOOK_ENDPOINT_LIST', 'ws-a', 'site-1', 50);
    assert.equal(listed.length, 1);
    assert.equal(listed[0].secret_salt, undefined);
    assert.equal(listed[0].secret_hash, undefined);

    const fetched = get('WEBHOOK_ENDPOINT_GET', 'ws-a', 'site-1', 'wh-1');
    assert.equal(fetched.url, 'https://hooks.example.com/solo');
    assert.equal(fetched.secret_salt, undefined);
    assert.equal(fetched.secret_hash, undefined);

    // 3. Tenant isolation: ws-b cannot read/update/delete ws-a endpoint
    assert.equal(get('WEBHOOK_ENDPOINT_GET', 'ws-b', 'site-1', 'wh-1'), undefined);
    assert.equal(
      run('WEBHOOK_ENDPOINT_UPDATE', 'ws-b', 'site-1', 'wh-1', 'https://evil.example.com/x', '["order.paid"]', 0, T(5)),
      0,
    );
    assert.equal(run('WEBHOOK_ENDPOINT_DELETE', 'ws-b', 'site-1', 'wh-1'), 0);

    // 4. Idempotent delivery enqueue on (ws, endpoint, event_id)
    assert.equal(
      run('DELIVERY_ENQUEUE', 'ws-a', 'del-1', 'site-1', 'wh-1', 'ev-1', 'form.submitted', '{"ok":true}', T(0)),
      1,
    );
    assert.equal(
      run('DELIVERY_ENQUEUE', 'ws-a', 'del-1-dup', 'site-1', 'wh-1', 'ev-1', 'form.submitted', '{"ok":true}', T(1)),
      0,
    );

    // 5. Due scan + retry/dead transitions
    const due = all('DELIVERY_DUE', T(0), 25);
    assert.equal(due.length, 1);
    assert.equal(due[0].id, 'del-1');
    assert.equal(due[0].secret_salt, SALT);
    assert.equal(due[0].secret_hash, HASH);

    assert.equal(
      run('DELIVERY_MARK_RETRY_OR_DEAD', 'ws-a', 'del-1', 'failed', 1, T(60), 500, 'http_500', T(1)),
      1,
    );
    // Not due at T(30)
    assert.equal(all('DELIVERY_DUE', T(30), 25).length, 0);
    // Due at T(60)
    assert.equal(all('DELIVERY_DUE', T(60), 25).length, 1);

    // Mark dead
    assert.equal(
      run('DELIVERY_MARK_RETRY_OR_DEAD', 'ws-a', 'del-1', 'dead', 2, T(60), 404, 'http_404', T(60)),
      1,
    );
    assert.equal(all('DELIVERY_DUE', T(120), 25).length, 0);
    // Tenant isolation on delivery update
    assert.equal(
      run('DELIVERY_MARK_DELIVERED', 'ws-b', 'del-1', 3, 200, T(61)),
      0,
    );
  });
});
