import { describe, it, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG = resolve(ROOT, 'crates/sws-worker-studio/migrations');
const MIGRATIONS = ['0001_registry.sql', '0014_conversion_aggregates.sql'];

const T0 = '2026-12-01T12:00:00Z';
const T1 = '2026-12-02T12:00:00Z';

function loadSql() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_sql', '--', '--conversions'],
    { cwd: ROOT, encoding: 'utf8' },
  );
  return Object.fromEntries(JSON.parse(out).map((r) => [r.name, r]));
}

describe('studio conversions migration + SQL (#121)', () => {
  let Q;
  let db;

  before(() => {
    Q = loadSql();
  });

  it('supports tenant-scoped daily conversion upserts, totals by type, daily series, and top routes', () => {
    db = new DatabaseSync(':memory:');
    db.exec('PRAGMA foreign_keys = ON');
    for (const f of MIGRATIONS) db.exec(readFileSync(resolve(MIG, f), 'utf8'));

    db.exec(`
      INSERT INTO workspaces (id, name) VALUES ('ws-a', 'A'), ('ws-b', 'B');
      INSERT INTO sites (workspace_id, id, slug, name) VALUES
        ('ws-a', 'site-1', 's1', 'S1'),
        ('ws-b', 'site-b1', 's1', 'S1-B');
    `);

    db.prepare(Q.CONVERSION_DAILY_UPSERT.sql).run(
      'ws-a', 'site-1', '2026-12-01', 'cta_click', 'reserve', '/', 4, T0,
    );
    db.prepare(Q.CONVERSION_DAILY_UPSERT.sql).run(
      'ws-a', 'site-1', '2026-12-01', 'cta_click', 'reserve', '/', 6, T1,
    );
    db.prepare(Q.CONVERSION_DAILY_UPSERT.sql).run(
      'ws-a', 'site-1', '2026-12-02', 'form_submit', 'inquire', '/contact', 3, T1,
    );
    db.prepare(Q.CONVERSION_DAILY_UPSERT.sql).run(
      'ws-b', 'site-b1', '2026-12-02', 'form_submit', 'inquire', '/secret', 99, T1,
    );

    const byType = db.prepare(Q.CONVERSION_TOTALS_BY_TYPE.sql).all('ws-a', 'site-1', '2026-12-01');
    assert.deepEqual(
      byType.map((r) => ({ event_type: r.event_type, total_count: r.total_count })),
      [
        { event_type: 'cta_click', total_count: 10 },
        { event_type: 'form_submit', total_count: 3 },
      ],
    );

    const series = db.prepare(Q.CONVERSION_DAILY_SERIES.sql).all('ws-a', 'site-1', '2026-12-01', 30);
    assert.deepEqual(
      series.map((r) => ({ day_utc: r.day_utc, total_count: r.total_count })),
      [
        { day_utc: '2026-12-02', total_count: 3 },
        { day_utc: '2026-12-01', total_count: 10 },
      ],
    );

    const topRoutes = db.prepare(Q.CONVERSION_TOP_ROUTES.sql).all('ws-a', 'site-1', '2026-12-01', 15);
    assert.deepEqual(
      topRoutes.map((r) => ({ source_route: r.source_route, total_count: r.total_count })),
      [
        { source_route: '/', total_count: 10 },
        { source_route: '/contact', total_count: 3 },
      ],
    );

    // Tenant isolation: ws-b data never leaks into ws-a
    const listA = db.prepare(Q.CONVERSION_DAILY_LIST.sql).all('ws-a', 'site-1', '2026-12-01', 50);
    assert.equal(listA.some((r) => r.source_route === '/secret'), false);
  });
});
