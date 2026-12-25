#!/usr/bin/env node
// Local Studio E2E verification for v0.5.0 (#112, #113, #114):
//   - #112: Scheduled publishing (publish scope, idempotency, Cron dispatch without double-publish, missed window)
//   - #113: Comment moderation queue (default pending, editor 403 refusal, publisher approval + audit)
//   - #114: Site-wide restore points (stale session 401 reauth_required, restore older revision -> NEW revision + audit, then enqueue publish)
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { mkdirSync, readFileSync, rmSync } from 'node:fs';
import { createConnection } from 'node:net';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const WRANGLER = join(ROOT, 'node_modules', '.bin', 'wrangler');
const CRATE = join(ROOT, 'crates', 'sws-worker-studio');
const STATE = join(ROOT, '.wrangler', 'studio-v050-e2e');
const PORT = 8816;
const INSPECTOR_PORT = 8817;
const ORIGIN = `http://127.0.0.1:${PORT}`;
const SHA = (s) => createHash('sha256').update(s).digest('hex');
const hex = (n) => randomBytes(n).toString('hex');
const isoAt = (secs) => new Date(secs * 1000).toISOString().replace(/\.\d{3}Z$/, 'Z');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function mintSession() {
  const id = hex(12);
  const value = `${id}.${hex(32)}`;
  return { id, value, hash: SHA(value) };
}

function d1Exec(sql) {
  const res = spawnSync(
    WRANGLER,
    ['d1', 'execute', 'STUDIO_DB', '--local', '-c', 'wrangler.studio.jsonc', '--persist-to', STATE, '--command', sql],
    { cwd: ROOT, encoding: 'utf8' },
  );
  assert.equal(res.status, 0, `d1 execute failed: ${res.stderr}\n${res.stdout}`);
}

async function waitForHealth() {
  for (let i = 0; i < 60; i++) {
    try {
      const r = await fetch(`${ORIGIN}/api/health`);
      if (r.ok) return;
    } catch {}
    await sleep(250);
  }
  throw new Error('Studio worker did not become healthy in time');
}

async function run() {
  rmSync(STATE, { recursive: true, force: true });
  mkdirSync(STATE, { recursive: true });

  // Build insecure-dev-auth wasm for local E2E (needed for /api/dev/schedule-drive)
  const build = spawnSync(
    'node',
    ['scripts/build-wasm.mjs', '--profile', 'dev', '--crate', 'crates/sws-worker-studio', '--features', 'insecure-dev-auth'],
    { cwd: ROOT, stdio: 'inherit' },
  );
  assert.equal(build.status, 0, 'studio dev wasm build failed');

  const mig = spawnSync(
    WRANGLER,
    ['d1', 'migrations', 'apply', 'STUDIO_DB', '--local', '-c', 'wrangler.studio.jsonc', '--persist-to', STATE],
    { cwd: ROOT, stdio: 'inherit' },
  );
  assert.equal(mig.status, 0, 'studio migrations apply failed');

  const pubSess = mintSession();
  const staleSess = mintSession();
  const edSess = mintSession();

  const docV1 = JSON.stringify({ schema_version: 1, slug: 'v050-e2e', name: 'Site V1', base_url: 'https://v050.example', pages: [] });
  const docV2 = JSON.stringify({ schema_version: 1, slug: 'v050-e2e', name: 'Site V2', base_url: 'https://v050.example', pages: [] });
  const h1 = SHA(docV1);
  const h2 = SHA(docV2);

  const nowSecs = Math.floor(Date.now() / 1000);
  const freshAt = isoAt(nowSecs - 60);
  const staleAt = isoAt(nowSecs - 3600);
  const expAt = isoAt(nowSecs + 86400);

  d1Exec(`
    INSERT INTO workspaces (id, name) VALUES ('ws-v050', 'V050 Studio');
    INSERT INTO users (github_id, github_login) VALUES (3001, 'pubuser'), (3002, 'eduser');
    INSERT INTO memberships (workspace_id, user_id, role) VALUES
      ('ws-v050', 1, 'publisher'),
      ('ws-v050', 2, 'editor');
    INSERT INTO sites (workspace_id, id, slug, name) VALUES ('ws-v050', 'site-v050', 'v050-e2e', 'V050 Site');
    INSERT INTO auth_sessions (id, user_id, session_hash, created_at, expires_at, last_seen_at, reauthenticated_at) VALUES
      ('${pubSess.id}', 1, '${pubSess.hash}', '${freshAt}', '${expAt}', '${freshAt}', '${freshAt}'),
      ('${staleSess.id}', 1, '${staleSess.hash}', '${staleAt}', '${expAt}', '${freshAt}', '${staleAt}'),
      ('${edSess.id}', 2, '${edSess.hash}', '${freshAt}', '${expAt}', '${freshAt}', '${freshAt}');
    INSERT INTO site_revisions (workspace_id, site_id, id, revision, ir_sha256, byte_size, created_by, created_at) VALUES
      ('ws-v050', 'site-v050', 'rev-1', 1, '${h1}', ${docV1.length}, 1, '${freshAt}'),
      ('ws-v050', 'site-v050', 'rev-2', 2, '${h2}', ${docV2.length}, 1, '${freshAt}');
    INSERT INTO site_revision_blobs (workspace_id, site_id, revision_id, ir_json, ir_sha256, byte_size, created_at) VALUES
      ('ws-v050', 'site-v050', 'rev-1', '${docV1}', '${h1}', ${docV1.length}, '${freshAt}'),
      ('ws-v050', 'site-v050', 'rev-2', '${docV2}', '${h2}', ${docV2.length}, '${freshAt}');
  `);

  const worker = spawn(
    WRANGLER,
    [
      'dev',
      '-c',
      'wrangler.studio.jsonc',
      '--persist-to',
      STATE,
      '--port',
      String(PORT),
      '--inspector-port',
      String(INSPECTOR_PORT),
      '--var',
      'SWS_INSECURE_DEV_AUTH:1',
    ],
    { cwd: ROOT, stdio: 'pipe' },
  );

  try {
    await waitForHealth();
    const pubHeaders = {
      Cookie: `sws_studio_session=${pubSess.value}`,
      Origin: ORIGIN,
      'Content-Type': 'application/json',
    };
    const staleHeaders = {
      Cookie: `sws_studio_session=${staleSess.value}`,
      Origin: ORIGIN,
      'Content-Type': 'application/json',
    };
    const edHeaders = {
      Cookie: `sws_studio_session=${edSess.value}`,
      Origin: ORIGIN,
      'Content-Type': 'application/json',
    };

    // --- #112 Scheduled publishing ---
    console.log('1. Testing #112 scheduled publishing...');
    const schedTime = isoAt(nowSecs + 120);
    const missedTime = isoAt(nowSecs - 2000);

    // Editor cannot schedule
    const edSched = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/schedules`, {
      method: 'POST',
      headers: edHeaders,
      body: JSON.stringify({ revision_id: 'rev-2', scheduled_for: schedTime, request_id: 'req-ed' }),
    });
    assert.equal(edSched.status, 403);

    // Publisher schedules rev-2
    const c1 = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/schedules`, {
      method: 'POST',
      headers: pubHeaders,
      body: JSON.stringify({ revision_id: 'rev-2', scheduled_for: schedTime, request_id: 'req-due' }),
    });
    assert.equal(c1.status, 201);
    const c1Json = await c1.json();
    assert.equal(c1Json.schedule.status, 'scheduled');

    // Idempotent retry returns 200 with same id
    const c1Retry = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/schedules`, {
      method: 'POST',
      headers: pubHeaders,
      body: JSON.stringify({ revision_id: 'rev-2', scheduled_for: schedTime, request_id: 'req-due' }),
    });
    assert.equal(c1Retry.status, 200);

    // Missed-window schedule
    const c2 = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/schedules`, {
      method: 'POST',
      headers: pubHeaders,
      body: JSON.stringify({ revision_id: 'rev-2', scheduled_for: missedTime, window_secs: 60, request_id: 'req-missed' }),
    });
    assert.equal(c2.status, 201);

    // Drive cron at nowSecs + 120: dispatches req-due, marks req-missed as missed
    const drive1 = await fetch(`${ORIGIN}/api/dev/schedule-drive?now=${nowSecs + 120}`);
    assert.equal(drive1.status, 200);
    const d1Json = await drive1.json();
    assert.equal(d1Json.dispatched, 1);
    assert.equal(d1Json.missed, 1);

    // Second drive is a no-op (never double-publishes)
    const drive2 = await fetch(`${ORIGIN}/api/dev/schedule-drive?now=${nowSecs + 130}`);
    assert.equal(drive2.status, 200);
    const d2Json = await drive2.json();
    assert.equal(d2Json.dispatched, 0);
    assert.equal(d2Json.missed, 0);

    const listSched = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/schedules`, { headers: pubHeaders });
    assert.equal(listSched.status, 200);
    const listSchedJson = await listSched.json();
    const byReq = Object.fromEntries(listSchedJson.schedules.map((s) => [s.request_id, s]));
    assert.equal(byReq['req-due'].status, 'dispatched');
    assert.ok(byReq['req-due'].job_id);
    assert.equal(byReq['req-missed'].status, 'missed');
    assert.equal(byReq['req-missed'].job_id, null);

    // --- #113 Comment moderation ---
    console.log('2. Testing #113 Studio comment moderation...');
    const addCmt = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/comments`, {
      method: 'POST',
      headers: edHeaders,
      body: JSON.stringify({ post_slug: 'autumn-roast', author_name: 'Jordan', body: 'Great loaf!' }),
    });
    assert.equal(addCmt.status, 201);
    const cmtJson = await addCmt.json();
    assert.equal(cmtJson.status, 'pending');

    // Editor refused moderation (403 forbidden_role)
    const edMod = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/comments/${cmtJson.id}/moderate`, {
      method: 'POST',
      headers: edHeaders,
      body: JSON.stringify({ decision: 'approved' }),
    });
    assert.equal(edMod.status, 403);

    // Publisher approves
    const pubMod = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/comments/${cmtJson.id}/moderate`, {
      method: 'POST',
      headers: pubHeaders,
      body: JSON.stringify({ decision: 'approved' }),
    });
    assert.equal(pubMod.status, 200);
    const pubModJson = await pubMod.json();
    assert.equal(pubModJson.status, 'approved');
    assert.ok(pubModJson.audit_id >= 1);

    // --- #114 Restore points ---
    console.log('3. Testing #114 site-wide restore points...');
    // Stale session gets 401 reauth_required
    const staleRestore = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/restore`, {
      method: 'POST',
      headers: staleHeaders,
      body: JSON.stringify({ source_revision_id: 'rev-1', reason: 'stale test' }),
    });
    assert.equal(staleRestore.status, 401);
    assert.equal((await staleRestore.json()).error, 'reauth_required');

    // Fresh publisher restores rev-1 -> creates NEW rev 3
    const doRestore = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/restore`, {
      method: 'POST',
      headers: pubHeaders,
      body: JSON.stringify({ source_revision_id: 'rev-1', reason: 'Restore V1' }),
    });
    assert.equal(doRestore.status, 201);
    const rstJson = await doRestore.json();
    assert.equal(rstJson.revision, 3);
    assert.equal(rstJson.source_revision_id, 'rev-1');
    assert.equal(rstJson.ir_sha256, h1);
    assert.ok(rstJson.audit_id >= 1);

    // Verify revision history still has rev-1, rev-2, and new rev 3
    const revList = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/revisions`, { headers: pubHeaders });
    assert.equal(revList.status, 200);
    const revListJson = await revList.json();
    assert.equal(revListJson.revisions.length, 3);
    assert.equal(revListJson.revisions[0].revision, 3);
    assert.equal(revListJson.revisions[0].id, rstJson.revision_id);

    // Enqueue a publish job for the newly restored revision
    const manifest = { files: [{ path: 'index.html', sha256: SHA('<h1>V1</h1>'), bytes: 11 }] };
    const pubRestored = await fetch(`${ORIGIN}/api/sites/ws-v050/site-v050/publish`, {
      method: 'POST',
      headers: pubHeaders,
      body: JSON.stringify({
        request_id: 'req-pub-restored',
        revision_id: rstJson.revision_id,
        revision_sha256: rstJson.ir_sha256,
        compiler_name: 'sws-compiler',
        compiler_version: '0.4.1',
        manifest,
      }),
    });
    assert.equal(pubRestored.status, 202);
    const pubRestoredJson = await pubRestored.json();
    assert.equal(pubRestoredJson.revision_id, rstJson.revision_id);

    console.log('All local Studio v0.5.0 E2E checks (#112, #113, #114) passed!');
  } finally {
    worker.kill('SIGTERM');
    rmSync(STATE, { recursive: true, force: true });
  }
}

run().catch((err) => {
  console.error(err);
  process.exit(1);
});
