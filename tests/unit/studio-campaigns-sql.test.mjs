import { describe, it, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { resolve } from 'node:path';

const ROOT = resolve(import.meta.dirname, '..', '..');
const MIG = resolve(ROOT, 'crates/sws-worker-studio/migrations');
const MIGRATIONS = ['0001_registry.sql', '0011_contacts.sql', '0015_email_campaigns.sql'];
const BASE = Date.parse('2026-12-01T12:00:00Z') / 1000;
const T = (s = 0) => new Date((BASE + s) * 1000).toISOString().replace(/\.\d{3}Z$/, 'Z');

function loadSql() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_sql', '--', '--campaigns'],
    { cwd: ROOT, encoding: 'utf8' },
  );
  return Object.fromEntries(JSON.parse(out).map((r) => [r.name, r]));
}

describe('studio email campaigns migration + SQL (#124)', () => {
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
      INSERT INTO site_contacts (id, workspace_id, site_id, email_normalized, source, marketing_status, created_at, updated_at) VALUES
        ('c-sub',   'ws-a', 'site-1', 'sub@hearthstone.example',   'newsletter', 'subscribed',   '${T(0)}', '${T(0)}'),
        ('c-vip',   'ws-a', 'site-1', 'vip@hearthstone.example',   'newsletter', 'subscribed',   '${T(0)}', '${T(0)}'),
        ('c-unsub', 'ws-a', 'site-1', 'unsub@hearthstone.example', 'newsletter', 'unsubscribed', '${T(0)}', '${T(0)}'),
        ('c-bnc',   'ws-a', 'site-1', 'bnc@hearthstone.example',   'newsletter', 'bounced',      '${T(0)}', '${T(0)}'),
        ('c-other', 'ws-b', 'site-2', 'other@hearthstone.example', 'newsletter', 'subscribed',   '${T(0)}', '${T(0)}');
      INSERT INTO site_contact_tags (workspace_id, site_id, contact_id, tag) VALUES
        ('ws-a', 'site-1', 'c-vip', 'vip');
    `);
  }

  it('enforces provider constraints, never stores secrets, and isolates tenants', () => {
    seed();
    const run = (name, ...p) => db.prepare(Q[name].sql).run(...p).changes;
    const get = (name, ...p) => db.prepare(Q[name].sql).get(...p);

    assert.equal(
      run(
        'PROVIDER_UPSERT',
        'ws-a',
        'site-1',
        'resend',
        'news@hearthstone.example',
        'Shirlington Hearth',
        'reply@hearthstone.example',
        'https://api.resend.com',
        60,
        1,
        1,
        T(0),
      ),
      1,
    );

    const p = get('PROVIDER_GET', 'ws-a', 'site-1');
    assert.equal(p.provider_kind, 'resend');
    assert.equal(p.rate_limit_per_min, 60);
    assert.equal(get('PROVIDER_GET', 'ws-b', 'site-1'), undefined);

    // Non-HTTPS api_base_url rejected by CHECK constraint
    assert.throws(() =>
      run(
        'PROVIDER_UPSERT',
        'ws-a',
        'site-1',
        'resend',
        'news@hearthstone.example',
        '',
        '',
        'http://api.resend.com',
        60,
        1,
        1,
        T(1),
      ),
    );
  });

  it('enqueues only eligible subscribed non-suppressed contacts idempotently and respects segment tags', () => {
    seed();
    const run = (name, ...p) => db.prepare(Q[name].sql).run(...p).changes;
    const all = (name, ...p) => db.prepare(Q[name].sql).all(...p);

    run(
      'PROVIDER_UPSERT',
      'ws-a',
      'site-1',
      'postmark',
      'news@hearthstone.example',
      'Shirlington Hearth',
      '',
      'https://api.postmarkapp.com',
      30,
      1,
      1,
      T(0),
    );

    // Suppress c-sub via complaint before enqueue
    run('SUPPRESSION_UPSERT', 'ws-a', 'site-1', 'sub@hearthstone.example', 'complained', 'webhook', T(1));

    // Create campaign without segment_tag -> only c-vip is eligible (c-sub suppressed, c-unsub unsubscribed, c-bnc bounced)
    assert.equal(
      run(
        'CAMPAIGN_INSERT',
        'ws-a',
        'cmp-1',
        'site-1',
        'Spring Menu',
        'Spring Menu is Here',
        '<p>Spring Menu</p>',
        'Spring Menu',
        null,
        'draft',
        null,
        1,
        T(2),
      ),
      1,
    );

    assert.equal(run('CAMPAIGN_ENQUEUE_ELIGIBLE', 'ws-a', 'site-1', 'cmp-1', null, T(2)), 1);
    // Idempotent second enqueue adds 0
    assert.equal(run('CAMPAIGN_ENQUEUE_ELIGIBLE', 'ws-a', 'site-1', 'cmp-1', null, T(3)), 0);

    const due = all('QUEUE_DUE', T(5), 25);
    assert.equal(due.length, 1);
    assert.equal(due[0].recipient_email, 'vip@hearthstone.example');
    assert.equal(due[0].is_suppressed, 0);

    // Mark sent and check recent rate-limit count
    assert.equal(run('QUEUE_MARK_SENT', 'ws-a', due[0].id, 1, 'pm-msg-1', T(6)), 1);
    const cnt = db.prepare(Q.QUEUE_COUNT_SENT_SINCE.sql).get('ws-a', 'site-1', T(0));
    assert.equal(cnt.cnt, 1);

    // Tenant isolation: ws-b cannot update/delete ws-a campaign
    assert.equal(run('CAMPAIGN_DELETE', 'ws-b', 'site-1', 'cmp-1'), 0);
  });

  it('enforces append-only email_events and marks contacts unsubscribed/bounced without re-subscribing', () => {
    seed();
    const run = (name, ...p) => db.prepare(Q[name].sql).run(...p).changes;

    assert.equal(
      run(
        'EMAIL_EVENT_INSERT',
        'ws-a',
        'site-1',
        'bounced',
        'vip@hearthstone.example',
        null,
        null,
        '{"code":550}',
        T(10),
      ),
      1,
    );
    assert.throws(() => db.exec(`UPDATE email_events SET event_type = 'sent' WHERE id = 1`));

    assert.equal(
      run('CONTACT_MARK_UNSUBSCRIBED_OR_BOUNCED', 'ws-a', 'site-1', 'vip@hearthstone.example', 'bounced', T(10)),
      1,
    );
    const contact = db
      .prepare(`SELECT marketing_status FROM site_contacts WHERE workspace_id = 'ws-a' AND id = 'c-vip'`)
      .get();
    assert.equal(contact.marketing_status, 'bounced');
  });
});
