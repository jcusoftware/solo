import { describe, it, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';
import { createHash } from 'node:crypto';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG = resolve(ROOT, 'crates/sws-worker-studio/migrations');
const MIGRATIONS = ['0001_registry.sql', '0008_restore_points.sql'];
const T0 = '2026-12-01T12:00:00Z';
const T1 = '2026-12-01T12:05:00Z';

function sha256(s) {
  return createHash('sha256').update(s).digest('hex');
}

function loadSql() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_sql', '--', '--restore'],
    { cwd: ROOT, encoding: 'utf8' },
  );
  return Object.fromEntries(JSON.parse(out).map((r) => [r.name, r]));
}

describe('studio restore points migration + SQL (#114)', () => {
  let Q;
  let db;

  before(() => {
    Q = loadSql();
  });

  it('creates a new revision on restore without mutating history and records append-only audit', () => {
    db = new DatabaseSync(':memory:');
    db.exec('PRAGMA foreign_keys = ON');
    for (const f of MIGRATIONS) db.exec(readFileSync(resolve(MIG, f), 'utf8'));

    const doc1 = JSON.stringify({ slug: 'demo', version: 1 });
    const doc2 = JSON.stringify({ slug: 'demo', version: 2 });
    const h1 = sha256(doc1);
    const h2 = sha256(doc2);

    db.exec(`
      INSERT INTO workspaces (id, name) VALUES ('ws-a', 'A');
      INSERT INTO users (github_id, github_login) VALUES (1001, 'alice');
      INSERT INTO memberships (workspace_id, user_id, role) VALUES ('ws-a', 1, 'publisher');
      INSERT INTO sites (workspace_id, id, slug, name) VALUES ('ws-a', 'site-1', 's1', 'S1');
      INSERT INTO site_revisions (workspace_id, site_id, id, revision, ir_sha256, byte_size, created_by, created_at) VALUES
        ('ws-a', 'site-1', 'rev-1', 1, '${h1}', ${doc1.length}, 1, '${T0}'),
        ('ws-a', 'site-1', 'rev-2', 2, '${h2}', ${doc2.length}, 1, '${T0}');
    `);

    db.prepare(Q.BLOB_INSERT.sql).run('ws-a', 'site-1', 'rev-1', doc1, h1, doc1.length, T0);
    db.prepare(Q.BLOB_INSERT.sql).run('ws-a', 'site-1', 'rev-2', doc2, h2, doc2.length, T0);

    const revList = db.prepare(Q.REVISIONS_LIST.sql).all('ws-a', 'site-1', 50);
    assert.equal(revList.length, 2);
    assert.equal(revList[0].id, 'rev-2');
    assert.equal(revList[0].has_snapshot, 1);

    // Restore rev-1 -> creates rev 3 (rst-1), history rev-1 and rev-2 untouched
    const created = db
      .prepare(Q.RESTORE_REVISION_INSERT.sql)
      .get('ws-a', 'site-1', 'rst-1', h1, doc1.length, 1, T1);
    assert.equal(created.id, 'rst-1');
    assert.equal(created.revision, 3);

    db.prepare(Q.BLOB_INSERT.sql).run('ws-a', 'site-1', 'rst-1', doc1, h1, doc1.length, T1);
    const audit = db
      .prepare(Q.RESTORE_AUDIT_INSERT.sql)
      .get('ws-a', 'site-1', 'rev-1', 'rst-1', 1, 'succeeded', null, 'Rollback bad edit', T1);
    assert.equal(audit.id, 1);

    const afterRevs = db.prepare(Q.REVISIONS_LIST.sql).all('ws-a', 'site-1', 50);
    assert.equal(afterRevs.length, 3);
    assert.equal(afterRevs[0].revision, 3);
    assert.equal(afterRevs[0].ir_sha256, h1);

    const audits = db.prepare(Q.RESTORE_AUDIT_LIST.sql).all('ws-a', 'site-1', 50);
    assert.equal(audits.length, 1);
    assert.equal(audits[0].source_revision_id, 'rev-1');
    assert.equal(audits[0].new_revision_id, 'rst-1');
    assert.equal(audits[0].result, 'succeeded');

    // Immutability triggers enforced
    assert.throws(() => db.exec("UPDATE site_revision_blobs SET ir_json = '{}'"));
    assert.throws(() => db.exec("UPDATE restore_audit SET result = 'failed'"));
  });
});
