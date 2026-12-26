import { describe, it, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG = resolve(ROOT, 'crates/sws-worker-studio/migrations');
const MIGRATIONS = ['0001_registry.sql', '0013_analytics_config.sql'];

const HEX_A = '0123456789abcdef0123456789abcdef';
const HEX_B = 'fedcba9876543210fedcba9876543210';
const T0 = '2026-12-01T12:00:00Z';
const T1 = '2026-12-02T12:00:00Z';

function loadSql() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_sql', '--', '--analytics'],
    { cwd: ROOT, encoding: 'utf8' },
  );
  return Object.fromEntries(JSON.parse(out).map((r) => [r.name, r]));
}

describe('studio analytics migration + SQL (#120)', () => {
  let Q;
  let db;

  before(() => {
    Q = loadSql();
  });

  it('supports settings upsert, daily traffic upsert, range totals, and tenant isolation', () => {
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

    // Upsert analytics settings for ws-a
    db.prepare(Q.ANALYTICS_SETTINGS_UPSERT.sql).run(
      'ws-a', 'site-1', HEX_A, HEX_B, HEX_A, 1, 1, T0,
    );
    db.prepare(Q.ANALYTICS_SETTINGS_UPSERT.sql).run(
      'ws-a', 'site-1', HEX_A, HEX_B, HEX_B, 1, 1, T1,
    );
    const settings = db.prepare(Q.ANALYTICS_SETTINGS_GET.sql).get('ws-a', 'site-1');
    assert.equal(settings.cf_beacon_token, HEX_B);
    assert.equal(settings.enabled, 1);

    // Tenant isolation on settings
    assert.equal(db.prepare(Q.ANALYTICS_SETTINGS_GET.sql).get('ws-b', 'site-b1'), undefined);

    // Reject invalid hex token at schema level
    assert.throws(() => {
      db.prepare(Q.ANALYTICS_SETTINGS_UPSERT.sql).run(
        'ws-a', 'site-1', HEX_A, HEX_B, 'not-hex', 1, 1, T1,
      );
    });

    // Upsert daily traffic summaries for ws-a and ws-b
    db.prepare(Q.TRAFFIC_DAILY_UPSERT.sql).run(
      'ws-a', 'site-1', '2026-12-01', 100, 70, '[{"path":"/","pageviews":100}]', T0,
    );
    db.prepare(Q.TRAFFIC_DAILY_UPSERT.sql).run(
      'ws-a', 'site-1', '2026-12-02', 150, 110, '[{"path":"/menu","pageviews":150}]', T1,
    );
    db.prepare(Q.TRAFFIC_DAILY_UPSERT.sql).run(
      'ws-b', 'site-b1', '2026-12-02', 999, 888, '[{"path":"/secret","pageviews":999}]', T1,
    );

    const list = db.prepare(Q.TRAFFIC_DAILY_LIST.sql).all('ws-a', 'site-1', '2026-12-01', 30);
    assert.deepEqual(list.map((r) => r.day_utc), ['2026-12-02', '2026-12-01']);

    const totals = db.prepare(Q.TRAFFIC_DAILY_TOTALS.sql).get('ws-a', 'site-1', '2026-12-01');
    assert.equal(totals.total_pageviews, 250);
    assert.equal(totals.total_visits, 180);
    assert.equal(totals.day_count, 2);
  });
});
