import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG_PATH = resolve(
  ROOT,
  'crates/sws-worker-site/migrations/0006_conversion_aggregates.sql',
);
const RS_PATH = resolve(ROOT, 'crates/sws-worker-site/src/conversions.rs');

describe('site conversion aggregates migration + SQL (#121)', () => {
  it('stores only non-PII daily aggregates and increments counts on conflict', () => {
    const db = new DatabaseSync(':memory:');
    db.exec(readFileSync(MIG_PATH, 'utf8'));

    // Verify zero PII columns in schema
    const cols = db.prepare('PRAGMA table_info(conversion_daily_counts)').all().map((c) => c.name);
    assert.deepEqual(cols, [
      'day_utc',
      'event_type',
      'event_key',
      'source_route',
      'count',
      'updated_at',
    ]);
    for (const pii of ['ip', 'user_agent', 'cookie', 'email', 'visitor_id', 'session_id']) {
      assert.equal(cols.includes(pii), false, `unexpected PII column: ${pii}`);
    }

    const upsertSql = `INSERT INTO conversion_daily_counts
      (day_utc, event_type, event_key, source_route, count, updated_at)
      VALUES (?1, ?2, ?3, ?4, ?5, ?6)
      ON CONFLICT (day_utc, event_type, event_key, source_route)
      DO UPDATE SET count = count + ?5, updated_at = ?6`;

    db.prepare(upsertSql).run(
      '2026-12-01',
      'cta_click',
      'reserve-table',
      '/menu',
      2,
      '2026-12-01T12:00:00Z',
    );
    db.prepare(upsertSql).run(
      '2026-12-01',
      'cta_click',
      'reserve-table',
      '/menu',
      3,
      '2026-12-01T12:05:00Z',
    );

    const row = db
      .prepare(
        'SELECT count, updated_at FROM conversion_daily_counts WHERE day_utc = ?1 AND event_type = ?2 AND event_key = ?3 AND source_route = ?4',
      )
      .get('2026-12-01', 'cta_click', 'reserve-table', '/menu');
    assert.equal(row.count, 5);
    assert.equal(row.updated_at, '2026-12-01T12:05:00Z');

    // Reject invalid event_type, negative count, or malformed day_utc
    assert.throws(() => {
      db.prepare(upsertSql).run('2026-12-01', 'page_view', 'x', '/', 1, '2026-12-01T12:00:00Z');
    });
    assert.throws(() => {
      db.prepare(upsertSql).run('2026-12-01', 'cta_click', 'x', '/', -1, '2026-12-01T12:00:00Z');
    });
    assert.throws(() => {
      db.prepare(upsertSql).run('2026-13-45', 'cta_click', 'x', '/', 1, '2026-12-01T12:00:00Z');
    });
  });

  it('pins UPSERT_DAILY_COUNT_SQL in conversions.rs', () => {
    const rs = readFileSync(RS_PATH, 'utf8');
    assert.match(rs, /INSERT INTO conversion_daily_counts/);
    assert.match(rs, /DO UPDATE SET count = count \+ \?5/);
  });
});
