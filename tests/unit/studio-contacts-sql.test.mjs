import { describe, it, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG = resolve(ROOT, 'crates/sws-worker-studio/migrations');
const MIGRATIONS = ['0001_registry.sql', '0010_inbox.sql', '0011_contacts.sql'];
const T0 = '2026-12-01T12:00:00Z';
const T1 = '2026-12-01T12:05:00Z';

function loadSql() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_sql', '--', '--contacts'],
    { cwd: ROOT, encoding: 'utf8' },
  );
  return Object.fromEntries(JSON.parse(out).map((r) => [r.name, r]));
}

describe('studio contacts migration + SQL (#118)', () => {
  let Q;
  let db;

  before(() => {
    Q = loadSql();
  });

  it('creates contacts with normalized email uniqueness, tags, merges with audit, erases with submissions, and blocks audit updates', () => {
    db = new DatabaseSync(':memory:');
    db.exec('PRAGMA foreign_keys = ON');
    for (const f of MIGRATIONS) db.exec(readFileSync(resolve(MIG, f), 'utf8'));

    db.exec(`
      INSERT INTO workspaces (id, name) VALUES ('ws-a', 'A');
      INSERT INTO users (github_id, github_login) VALUES (1001, 'alice');
      INSERT INTO memberships (workspace_id, user_id, role) VALUES ('ws-a', 1, 'publisher');
      INSERT INTO sites (workspace_id, id, slug, name) VALUES ('ws-a', 'site-1', 's1', 'S1');
    `);

    // 1. Contact creation + normalized email uniqueness
    db.prepare(Q.CONTACT_INSERT.sql).run(
      'ws-a',
      'site-1',
      'cnt-1',
      'alice@example.com',
      'Alice',
      '555-0101',
      'manual',
      'subscribed',
      'Primary note',
      T0,
      T0,
    );
    assert.throws(() =>
      db.prepare(Q.CONTACT_INSERT.sql).run(
        'ws-a',
        'site-1',
        'cnt-dup',
        'alice@example.com',
        'Dup',
        '',
        'manual',
        'unknown',
        '',
        T0,
        T0,
      ),
    );

    db.prepare(Q.CONTACT_INSERT.sql).run(
      'ws-a',
      'site-1',
      'cnt-2',
      'alice.alt@example.com',
      'Alice Alt',
      '555-0102',
      'import',
      'unsubscribed',
      'Secondary note',
      T0,
      T0,
    );

    // 2. Tags
    db.prepare(Q.CONTACT_TAG_UPSERT.sql).run('ws-a', 'site-1', 'cnt-1', 'vip');
    db.prepare(Q.CONTACT_TAG_UPSERT.sql).run('ws-a', 'site-1', 'cnt-2', 'press');
    db.prepare(Q.CONTACT_TAG_UPSERT.sql).run('ws-a', 'site-1', 'cnt-2', 'vip');

    // 3. Merge cnt-2 -> cnt-1 + audit
    db.prepare(Q.CONTACT_TAG_TRANSFER.sql).run('ws-a', 'site-1', 'cnt-2', 'cnt-1');
    db.prepare(Q.CONTACT_TAG_DELETE_FOR_CONTACT.sql).run('ws-a', 'site-1', 'cnt-2');
    db.prepare(Q.CONTACT_UPDATE.sql).run(
      'ws-a',
      'site-1',
      'cnt-1',
      'Alice',
      '555-0101',
      'unsubscribed',
      'Primary note\n---\nSecondary note',
      T1,
    );
    db.prepare(Q.CONTACT_DELETE.sql).run('ws-a', 'site-1', 'cnt-2');
    const mergeAudit = db
      .prepare(Q.CONTACT_AUDIT_INSERT.sql)
      .get('ws-a', 'site-1', 'merge', 'cnt-1', 'cnt-2', 1, '{}', T1);
    assert.equal(mergeAudit.id, 1);

    const mergedTags = db
      .prepare(Q.CONTACT_TAG_LIST.sql)
      .all('ws-a', 'site-1', 'cnt-1')
      .map((r) => r.tag);
    assert.deepEqual(mergedTags, ['press', 'vip']);
    assert.equal(db.prepare(Q.CONTACT_GET.sql).get('ws-a', 'site-1', 'cnt-2'), undefined);

    // 4. Erasure removes contact + tags + matching site_submissions + writes audit
    db.exec(`
      INSERT INTO site_submissions (
        id, workspace_id, site_id, kind, form_id, source_route,
        submitter_email, payload_json, created_at, expires_at, updated_at
      )
      VALUES (
        'sub-1', 'ws-a', 'site-1', 'inquiry', 'contact', '/contact',
        'ALICE@example.com', '{"msg":"hi"}', '${T0}', '${T1}', '${T0}'
      );
    `);
    db.prepare(Q.CONTACT_TAG_DELETE_FOR_CONTACT.sql).run('ws-a', 'site-1', 'cnt-1');
    db.prepare(Q.CONTACT_DELETE.sql).run('ws-a', 'site-1', 'cnt-1');
    db.prepare(Q.SUBMISSIONS_DELETE_BY_EMAIL.sql).run('ws-a', 'site-1', 'alice@example.com');
    const eraseAudit = db
      .prepare(Q.CONTACT_AUDIT_INSERT.sql)
      .get('ws-a', 'site-1', 'erase', 'cnt-1', null, 1, '{"erased":true}', T1);
    assert.equal(eraseAudit.id, 2);

    assert.equal(db.prepare(Q.CONTACT_GET.sql).get('ws-a', 'site-1', 'cnt-1'), undefined);
    assert.equal(db.prepare(Q.CONTACT_TAG_LIST.sql).all('ws-a', 'site-1', 'cnt-1').length, 0);
    assert.equal(
      db.prepare("SELECT COUNT(*) AS n FROM site_submissions WHERE workspace_id = 'ws-a'").get().n,
      0,
    );

    // 5. Append-only audit trigger blocks UPDATE
    assert.throws(() => db.exec("UPDATE contact_audit SET action = 'import'"));
  });
});
