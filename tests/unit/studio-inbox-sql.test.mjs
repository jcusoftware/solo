import { describe, it, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG = resolve(ROOT, 'crates/sws-worker-studio/migrations');
const MIGRATIONS = ['0001_registry.sql', '0010_inbox.sql'];
const T0 = '2026-12-01T12:00:00Z';
const T1 = '2026-12-02T12:00:00Z';
const T2 = '2026-12-03T12:00:00Z';
const EXP_PAST = '2026-12-02T00:00:00Z';
const EXP_FUTURE = '2027-03-01T12:00:00Z';

function loadSql() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_sql', '--', '--inbox'],
    { cwd: ROOT, encoding: 'utf8' },
  );
  return Object.fromEntries(JSON.parse(out).map((r) => [r.name, r]));
}

describe('studio inbox migration + SQL (#117)', () => {
  let Q;
  let db;

  before(() => {
    Q = loadSql();
  });

  it('supports insert, pagination, status filter, LIKE search, settings upsert, expiry purge, and tenant isolation', () => {
    db = new DatabaseSync(':memory:');
    db.exec('PRAGMA foreign_keys = ON');
    for (const f of MIGRATIONS) db.exec(readFileSync(resolve(MIG, f), 'utf8'));

    db.exec(`
      INSERT INTO workspaces (id, name) VALUES ('ws-a', 'A'), ('ws-b', 'B');
      INSERT INTO users (github_id, github_login) VALUES (1001, 'alice');
      INSERT INTO memberships (workspace_id, user_id, role) VALUES ('ws-a', 1, 'publisher');
      INSERT INTO sites (workspace_id, id, slug, name) VALUES
        ('ws-a', 'site-1', 's1', 'S1'),
        ('ws-b', 'site-b1', 's1', 'S1-B');
    `);

    // Insert 3 submissions in ws-a and 1 in ws-b
    db.prepare(Q.SUBMISSION_INSERT.sql).run(
      'ws-a', 'site-1', 'sub-1', 'inquiry', 'contact', '/contact',
      'a@example.com', 'Alice', '100% organic inquiry', '{"msg":"hi"}', T0, EXP_PAST, T0,
    );
    db.prepare(Q.SUBMISSION_INSERT.sql).run(
      'ws-a', 'site-1', 'sub-2', 'booking', 'reserve', '/reserve',
      'b@example.com', 'Bob', 'Table for four', '{"guests":4}', T1, EXP_FUTURE, T1,
    );
    db.prepare(Q.SUBMISSION_INSERT.sql).run(
      'ws-a', 'site-1', 'sub-3', 'newsletter', 'footer', '/',
      'c@example.com', null, 'Newsletter signup', '{"consent":true}', T2, EXP_FUTURE, T2,
    );
    db.prepare(Q.SUBMISSION_INSERT.sql).run(
      'ws-b', 'site-b1', 'sub-b1', 'inquiry', 'contact', '/contact',
      'other@example.com', 'Mallory', 'Other tenant', '{"msg":"secret"}', T2, EXP_FUTURE, T2,
    );

    // Pagination
    const p1 = db.prepare(Q.SUBMISSION_LIST_ALL.sql).all('ws-a', 'site-1', 2, 0);
    assert.deepEqual(p1.map((r) => r.id), ['sub-3', 'sub-2']);
    const p2 = db.prepare(Q.SUBMISSION_LIST_ALL.sql).all('ws-a', 'site-1', 2, 2);
    assert.deepEqual(p2.map((r) => r.id), ['sub-1']);

    // Tenant isolation
    assert.equal(db.prepare(Q.SUBMISSION_GET.sql).get('ws-a', 'site-1', 'sub-b1'), undefined);

    // Status update + status filter
    assert.equal(
      db.prepare(Q.SUBMISSION_UPDATE_STATUS.sql).run('ws-a', 'site-1', 'sub-2', 'read', T2).changes,
      1,
    );
    const readRows = db.prepare(Q.SUBMISSION_LIST_BY_STATUS.sql).all('ws-a', 'site-1', 'read', 25, 0);
    assert.deepEqual(readRows.map((r) => r.id), ['sub-2']);

    // LIKE search with escaped %
    const searchRows = db.prepare(Q.SUBMISSION_SEARCH.sql).all('ws-a', 'site-1', '%100\\%%', 25, 0);
    assert.deepEqual(searchRows.map((r) => r.id), ['sub-1']);

    // Settings upsert
    db.prepare(Q.INBOX_SETTINGS_UPSERT.sql).run('ws-a', 'site-1', 30, 1, T0);
    db.prepare(Q.INBOX_SETTINGS_UPSERT.sql).run('ws-a', 'site-1', 60, 1, T1);
    const settings = db.prepare(Q.INBOX_SETTINGS_GET.sql).get('ws-a', 'site-1');
    assert.equal(settings.retention_days, 60);

    // Expiry purge (site-scoped)
    const purged = db.prepare(Q.SUBMISSION_PURGE_EXPIRED_SITE.sql).run('ws-a', 'site-1', T1);
    assert.equal(purged.changes, 1);
    const remaining = db.prepare(Q.SUBMISSION_LIST_ALL.sql).all('ws-a', 'site-1', 25, 0);
    assert.deepEqual(remaining.map((r) => r.id), ['sub-3', 'sub-2']);
  });
});
