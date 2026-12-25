import { describe, it, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG = resolve(ROOT, 'crates/sws-worker-studio/migrations');
const MIGRATIONS = [
  '0001_registry.sql',
  '0002_asset_store.sql',
  '0004_publish_jobs.sql',
  '0007_publish_schedules.sql',
];
const H1 = 'a'.repeat(64);
const BASE = Date.parse('2026-12-01T12:00:00Z') / 1000;
const T = (s = 0) => new Date((BASE + s) * 1000).toISOString().replace(/\.\d{3}Z$/, 'Z');

function loadSql() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_sql', '--', '--schedule'],
    { cwd: ROOT, encoding: 'utf8' },
  );
  return Object.fromEntries(JSON.parse(out).map((r) => [r.name, r]));
}

describe('studio publish schedules migration + SQL (#112)', () => {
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
      INSERT INTO workspaces (id, name) VALUES ('ws-a', 'A');
      INSERT INTO users (github_id, github_login) VALUES (1001, 'alice');
      INSERT INTO memberships (workspace_id, user_id, role) VALUES ('ws-a', 1, 'publisher');
      INSERT INTO sites (workspace_id, id, slug, name) VALUES ('ws-a', 'site-1', 's1', 'S1');
      INSERT INTO site_revisions (workspace_id, site_id, id, revision, ir_sha256, byte_size, created_by)
      VALUES ('ws-a', 'site-1', 'rev-1', 1, '${H1}', 10, 1);
    `);
  }

  it('inserts idempotently, dispatches once without double-publishing, and marks missed windows', () => {
    seed();
    const run = (name, ...p) => db.prepare(Q[name].sql).run(...p).changes;
    const get = (name, ...p) => db.prepare(Q[name].sql).get(...p);
    const all = (name, ...p) => db.prepare(Q[name].sql).all(...p);

    // 1. Idempotent insert on (ws, site, request_id)
    assert.equal(
      run('SCHEDULE_INSERT', 'sch-1', 'ws-a', 'site-1', 'rev-1', 'req-1', T(60), 900, 'cli', 0, 1, T(0)),
      1,
    );
    assert.equal(
      run('SCHEDULE_INSERT', 'sch-1', 'ws-a', 'site-1', 'rev-1', 'req-1', T(60), 900, 'cli', 0, 1, T(0)),
      0,
    );

    // 2. Not due at T(0)
    assert.equal(all('SCHEDULE_DUE', T(0), 25).length, 0);

    // 3. Due at T(60): enqueue job + mark dispatched (retry-safe)
    const due = all('SCHEDULE_DUE', T(60), 25);
    assert.equal(due.length, 1);
    assert.equal(run('SCHEDULE_ENQUEUE_JOB', 'ws-a', 'site-1', 'sjob-1', 'rev-1', 'sched-sch-1', 'cli', T(60), 1), 1);
    // Retry enqueue is ignored (no double-publish)
    assert.equal(run('SCHEDULE_ENQUEUE_JOB', 'ws-a', 'site-1', 'sjob-1', 'rev-1', 'sched-sch-1', 'cli', T(61), 1), 0);
    assert.equal(run('SCHEDULE_MARK_DISPATCHED', 'ws-a', 'sch-1', 'sjob-1', T(60)), 1);
    // Second dispatch transition changes 0 rows
    assert.equal(run('SCHEDULE_MARK_DISPATCHED', 'ws-a', 'sch-1', 'sjob-1', T(61)), 0);

    const row = get('SCHEDULE_GET', 'ws-a', 'site-1', 'sch-1');
    assert.equal(row.status, 'dispatched');
    assert.equal(row.job_id, 'sjob-1');

    // 4. Missed window schedule
    assert.equal(
      run('SCHEDULE_INSERT', 'sch-2', 'ws-a', 'site-1', 'rev-1', 'req-2', T(100), 60, 'cli', 0, 1, T(0)),
      1,
    );
    assert.equal(run('SCHEDULE_MARK_MISSED', 'ws-a', 'sch-2', T(500)), 1);
    const missed = get('SCHEDULE_GET', 'ws-a', 'site-1', 'sch-2');
    assert.equal(missed.status, 'missed');
    assert.equal(missed.job_id, null);
    assert.equal(missed.missed_at, T(500));
  });
});
