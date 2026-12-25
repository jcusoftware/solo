import { describe, it, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG = resolve(ROOT, 'crates/sws-worker-studio/migrations');
const MIGRATIONS = ['0001_registry.sql', '0009_comment_moderation.sql'];
const T0 = '2026-12-01T12:00:00Z';
const T1 = '2026-12-01T12:05:00Z';

function loadSql() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_sql', '--', '--comments'],
    { cwd: ROOT, encoding: 'utf8' },
  );
  return Object.fromEntries(JSON.parse(out).map((r) => [r.name, r]));
}

describe('studio comment moderation migration + SQL (#113)', () => {
  let Q;
  let db;

  before(() => {
    Q = loadSql();
  });

  it('defaults comments to pending, moderates with audit, and blocks audit updates', () => {
    db = new DatabaseSync(':memory:');
    db.exec('PRAGMA foreign_keys = ON');
    for (const f of MIGRATIONS) db.exec(readFileSync(resolve(MIG, f), 'utf8'));

    db.exec(`
      INSERT INTO workspaces (id, name) VALUES ('ws-a', 'A');
      INSERT INTO users (github_id, github_login) VALUES (1001, 'alice');
      INSERT INTO memberships (workspace_id, user_id, role) VALUES ('ws-a', 1, 'publisher');
      INSERT INTO sites (workspace_id, id, slug, name) VALUES ('ws-a', 'site-1', 's1', 'S1');
    `);

    db.prepare(Q.COMMENT_INSERT.sql).run(
      'cmt-1',
      'ws-a',
      'site-1',
      'autumn-roast',
      'Jordan',
      'Great post!',
      T0,
    );

    const pending = db.prepare(Q.COMMENT_LIST_BY_STATUS.sql).all('ws-a', 'site-1', 'pending', 50);
    assert.equal(pending.length, 1);
    assert.equal(pending[0].status, 'pending');

    assert.equal(
      db.prepare(Q.COMMENT_MODERATE.sql).run('ws-a', 'site-1', 'cmt-1', 'approved', 1, T1).changes,
      1,
    );
    const audit = db
      .prepare(Q.COMMENT_MOD_AUDIT_INSERT.sql)
      .get('ws-a', 'site-1', 'cmt-1', 'approved', 1, T1);
    assert.equal(audit.id, 1);

    const approved = db.prepare(Q.COMMENT_LIST_BY_STATUS.sql).all('ws-a', 'site-1', 'approved', 50);
    assert.equal(approved.length, 1);
    assert.equal(approved[0].moderated_by, 1);

    assert.throws(() => db.exec("UPDATE comment_moderation_audit SET decision = 'spam'"));
  });
});
