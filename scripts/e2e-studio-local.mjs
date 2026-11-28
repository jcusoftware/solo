#!/usr/bin/env node
// Local end-to-end integration harness for the Studio control plane (#69).
// Ties together DO command sessions (#62), auth & revocation (#65), isolated
// draft previews (#67), Direct Upload publish & rollback (#66), security-header
// parity, and independent visitor serving.
//
// Ports (run under `flock /tmp/solo-studio-8806.lock npm run e2e:studio:local`):
//   8806  Studio Worker (127.0.0.1:8806 Studio surface, localhost:8806 Preview surface)
//   8807  Fake Cloudflare Direct Upload & Deployments API (tests/fakes/cloudflare/http.mjs)
//   8808  Local visitor static server (serves published bundle independently of Studio)
//   8809  Wrangler inspector
//
// Server-dependent: CI only (not part of `npm run verify`). Exit 0 = all passed.

import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import { createConnection } from 'node:net';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseRustConst } from '../core/tools/check-headers.mjs';
import { createFakeCloudflare } from '../tests/fakes/cloudflare/http.mjs';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const WRANGLER = join(ROOT, 'node_modules', '.bin', 'wrangler');
const CRATE = join(ROOT, 'crates', 'sws-worker-studio');
const STATE = join(ROOT, '.wrangler', 'studio-e2e-local');
const FIXTURE = readFileSync(join(CRATE, 'tests/fixtures/session-site.json'), 'utf8');

const STUDIO_PORT = 8806;
const CF_PORT = 8807;
const VISITOR_PORT = 8808;
const INSPECTOR_PORT = 8809;

const STUDIO_HOST = `127.0.0.1:${STUDIO_PORT}`;
const PREVIEW_HOST = `localhost:${STUDIO_PORT}`;
const STUDIO_ORIGIN = `http://${STUDIO_HOST}`;
const PREVIEW_ORIGIN = `http://${PREVIEW_HOST}`;
const WS_BASE = `ws://${STUDIO_HOST}`;

const ACCOUNT_ID = '0123456789abcdef0123456789abcdef';
const SCRIPT_NAME = 'hearth-site';
const CF_TOKEN = `cfat_e2e_${randomBytes(12).toString('hex')}`;

const HEADERS_RS = readFileSync(join(ROOT, 'crates/sws-security/src/headers.rs'), 'utf8');
const SITE_HEADERS = parseRustConst(HEADERS_RS, 'SECURITY_HEADERS');
const STUDIO_HEADERS = parseRustConst(HEADERS_RS, 'STUDIO_HEADERS');
const PREVIEW_RESOLVED = parseRustConst(HEADERS_RS, 'PREVIEW_HEADERS').map(([k, v]) =>
  k === 'Content-Security-Policy' ? [k, v.replace("frame-ancestors 'none'", `frame-ancestors ${STUDIO_ORIGIN}`)] : [k, v],
);

const SHA = (s) => createHash('sha256').update(s).digest('hex');
const hex = (n) => randomBytes(n).toString('hex');
const isoAgo = (secs) => new Date(Date.now() - secs * 1000).toISOString().replace(/\.\d{3}Z$/, 'Z');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const jobIdOf = (ws, site, req) => `j${SHA(`publish\0${ws}\0${site}\0${req}`).slice(0, 47)}`;

let opCounter = 0;
const opId = (tag) => `op-e2e-${tag}-${String(++opCounter).padStart(5, '0')}`;

function mintSession() {
  const id = hex(12);
  const value = `${id}.${hex(32)}`;
  return { id, value, hash: SHA(value) };
}

function mintToken() {
  const id = hex(12);
  const value = `swst_${id}_${hex(32)}`;
  return { id, value, hash: SHA(value) };
}

function buildPreviewBundle(files) {
  const sorted = Object.entries(files)
    .map(([p, b]) => [p, Buffer.isBuffer(b) ? b : Buffer.from(b)])
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  const head = ['sws-preview-bundle/1', ...sorted.map(([p, b]) => `${SHA(b)} ${b.length} ${p}`), '', ''].join('\n');
  return Buffer.concat([Buffer.from(head), ...sorted.map(([, b]) => b)]);
}

function buildPublishBundle({ revisionId, revisionSha, schemaLevel = 4, files }) {
  const sorted = [...files]
    .map(([path, data]) => {
      const buf = Buffer.isBuffer(data) ? data : Buffer.from(data, 'utf8');
      return { path, buf, sha256: SHA(buf), size: buf.length };
    })
    .sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  const totalBytes = sorted.reduce((acc, f) => acc + f.size, 0);
  const manifest = {
    format: 'sws-artifact-manifest/1',
    revision_id: revisionId,
    revision_sha256: revisionSha,
    compiler: { name: 'sws-cli', version: '0.2.0' },
    files: sorted.map((f) => ({ path: f.path, sha256: f.sha256, size: f.size })),
    file_count: sorted.length,
    total_bytes: totalBytes,
  };
  const manifestSha = SHA(JSON.stringify(manifest));
  const workerCode = Buffer.from('export default { fetch() { return new Response("ok"); } };', 'utf8');
  const headerObj = {
    revision_id: revisionId,
    revision_sha256: revisionSha,
    compiler: { name: 'sws-cli', version: '0.2.0' },
    schema_level: schemaLevel,
    worker: {
      main_module: 'index.js',
      modules: [{ name: 'index.js', content_type: 'application/javascript+module', size: workerCode.length }],
    },
    files: sorted.map((f) => ({ path: f.path, size: f.size })),
  };
  const headerBuf = Buffer.from(JSON.stringify(headerObj), 'utf8');
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(headerBuf.length, 0);
  const bundle = Buffer.concat([Buffer.from('SWSBNDL1', 'ascii'), lenBuf, headerBuf, workerCode, ...sorted.map((f) => f.buf)]);
  return { manifest, manifestSha, bundle };
}

function request(port, method, path, { host = STUDIO_HOST, headers = {}, body } = {}) {
  return new Promise((resolveP, reject) => {
    const h = { Host: host, ...headers };
    if (body !== undefined && h['Content-Length'] === undefined) h['Content-Length'] = Buffer.byteLength(body);
    const req = http.request({ host: '127.0.0.1', port, path, method, headers: h, agent: false }, (r) => {
      const chunks = [];
      r.on('data', (d) => chunks.push(d));
      r.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* non-json */ }
        const get = (name) => {
          const v = r.headers[name.toLowerCase()];
          return v === undefined ? null : [].concat(v).join(', ');
        };
        resolveP({ status: r.statusCode, text, json, rawHeaders: r.headers, headers: { get } });
      });
    });
    req.on('error', reject);
    req.setTimeout(30_000, () => req.destroy(new Error('timeout')));
    if (body !== undefined) req.write(body);
    req.end();
  });
}

function assertHeaders(res, profile, label) {
  for (const [k, v] of profile) {
    assert.equal(res.headers.get(k), v, `${k} mismatch on ${label}`);
  }
}

function wr(args) {
  const r = spawnSync(WRANGLER, args, {
    cwd: ROOT,
    encoding: 'utf8',
    env: { ...process.env, CI: '1', WRANGLER_SEND_METRICS: 'false' },
  });
  assert.equal(r.status, 0, `wrangler ${args.join(' ')} failed:\n${r.stdout}\n${r.stderr}`);
  return r.stdout;
}

function portOpen(port) {
  return new Promise((res) => {
    const s = createConnection({ host: '127.0.0.1', port });
    s.once('connect', () => (s.destroy(), res(true)));
    s.once('error', () => res(false));
  });
}

async function waitPortFree(port, ms = 30_000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (!(await portOpen(port))) return true;
    await sleep(300);
  }
  return false;
}

class WsClient {
  constructor(ws) {
    this.ws = ws;
    this.queue = [];
    this.waiters = [];
    this.closeInfo = null;
    this.closedP = new Promise((res) => (this.onClosed = res));
    ws.onmessage = (e) => {
      const m = JSON.parse(String(e.data));
      this.queue.push(m);
      this.flush();
    };
    ws.onclose = (e) => {
      this.closeInfo = { code: e.code, reason: e.reason };
      this.onClosed(this.closeInfo);
    };
  }

  static async connect(wsPath, tokenValue) {
    const ws = new WebSocket(`${WS_BASE}${wsPath}`, {
      headers: { Authorization: `Bearer ${tokenValue}` },
    });
    const c = new WsClient(ws);
    await new Promise((res, rej) => {
      ws.onopen = res;
      ws.addEventListener('error', () => rej(new Error('websocket error before open')), { once: true });
    });
    c.welcome = await c.next((m) => m.type === 'welcome');
    return c;
  }

  flush() {
    for (const w of [...this.waiters]) {
      const i = this.queue.findIndex(w.pred);
      if (i >= 0) {
        const [m] = this.queue.splice(i, 1);
        this.waiters.splice(this.waiters.indexOf(w), 1);
        w.res(m);
      }
    }
  }

  next(pred, ms = 12_000) {
    return new Promise((res, rej) => {
      const w = { pred, res };
      this.waiters.push(w);
      this.flush();
      setTimeout(() => {
        const i = this.waiters.indexOf(w);
        if (i >= 0) {
          this.waiters.splice(i, 1);
          rej(new Error(`timed out waiting for ws message; queued: ${JSON.stringify(this.queue).slice(0, 600)}`));
        }
      }, ms);
    });
  }

  send(obj) {
    this.ws.send(JSON.stringify({ v: 1, ...obj }));
  }

  async request(obj, pred, ms) {
    this.send(obj);
    return this.next(pred, ms);
  }

  close() {
    try { this.ws.close(); } catch { /* ignore */ }
  }
}

let studioChild = null;
let cfFake = null;
let visitorServer = null;

async function stopStudio() {
  if (!studioChild?.pid) return;
  const pid = studioChild.pid;
  studioChild = null;
  try { process.kill(-pid, 'SIGTERM'); } catch { /* gone */ }
  if (!(await waitPortFree(STUDIO_PORT))) {
    try { process.kill(-pid, 'SIGKILL'); } catch { /* gone */ }
    await waitPortFree(STUDIO_PORT, 10_000);
  }
}

function stopAllSync() {
  if (studioChild?.pid) {
    try { process.kill(-studioChild.pid, 'SIGTERM'); } catch { /* gone */ }
    studioChild = null;
  }
  if (cfFake?.server) {
    try { cfFake.server.close(); } catch { /* gone */ }
    cfFake = null;
  }
  if (visitorServer) {
    try { visitorServer.close(); } catch { /* gone */ }
    visitorServer = null;
  }
}

process.on('exit', stopAllSync);
process.on('SIGINT', () => { stopAllSync(); process.exit(1); });
process.on('SIGTERM', () => { stopAllSync(); process.exit(1); });

async function main() {
  if (typeof WebSocket === 'undefined') {
    throw new Error('e2e-studio-local requires Node 22+ (global WebSocket)');
  }
  for (const p of [STUDIO_PORT, CF_PORT, VISITOR_PORT, INSPECTOR_PORT]) {
    assert.equal(await portOpen(p), false, `port ${p} is already in use`);
  }

  rmSync(STATE, { recursive: true, force: true });
  mkdirSync(STATE, { recursive: true });

  console.log('1/7 building dev-auth Studio Worker and starting fake Cloudflare API...');
  const build = spawnSync(
    process.execPath,
    [join(ROOT, 'scripts', 'build-wasm.mjs'), '--profile', 'dev', '--crate', 'crates/sws-worker-studio', '--features', 'insecure-dev-auth'],
    { cwd: ROOT, encoding: 'utf8', env: { ...process.env, CARGO_TERM_COLOR: 'never' } },
  );
  assert.equal(build.status, 0, `worker-build failed:\n${build.stdout}\n${build.stderr}`);

  cfFake = createFakeCloudflare({ accountId: ACCOUNT_ID, scriptName: SCRIPT_NAME, token: CF_TOKEN });
  await new Promise((r) => cfFake.server.listen(CF_PORT, '127.0.0.1', r));

  const cfg = join(STATE, 'wrangler.jsonc');
  const persist = join(STATE, 'state');
  writeFileSync(
    cfg,
    JSON.stringify({
      name: 'sws-studio-e2e-local',
      main: join(CRATE, 'build-insecure-dev-auth', 'index.js'),
      compatibility_date: '2026-11-01',
      workers_dev: false,
      d1_databases: [
        {
          binding: 'STUDIO_DB',
          database_name: 'sws-studio-e2e-local',
          migrations_dir: join(CRATE, 'migrations'),
          database_id: '00000000-0000-0000-0000-000000000069',
        },
      ],
      durable_objects: {
        bindings: [{ name: 'SITE_SESSION', class_name: 'SiteSession' }],
      },
      migrations: [{ tag: 'v1-site-session', new_sqlite_classes: ['SiteSession'] }],
      vars: {
        STUDIO_VERSION: 'e2e-local',
        STUDIO_PUBLIC_ORIGIN: STUDIO_ORIGIN,
        STUDIO_PREVIEW_ORIGIN: PREVIEW_ORIGIN,
        STUDIO_BOOTSTRAP_WORKSPACE: 'ws-a',
      },
    }),
  );

  wr(['d1', 'migrations', 'apply', 'STUDIO_DB', '--local', '-c', cfg, '--persist-to', persist]);

  const creds = {
    ownerFresh: { ...mintSession(), user: 1, ageSecs: 60 },
    ownerPubTok: { ...mintToken(), user: 1, ws: 'ws-a', scope: 'publish' },
    editorEditTok: { ...mintToken(), user: 2, ws: 'ws-a', scope: 'edit' },
    revocableTok: { ...mintToken(), user: 2, ws: 'ws-a', scope: 'edit' },
    pubTok: { ...mintToken(), user: 3, ws: 'ws-a', scope: 'publish' },
    actTok: { ...mintToken(), user: 3, ws: 'ws-a', scope: 'activate' },
  };

  const BINDINGS = JSON.stringify([
    { type: 'd1', name: 'DB', id: '00000000-0000-0000-0000-000000000001' },
    { type: 'plain_text', name: 'TURNSTILE_SITE_KEY', text: '1x00000000000000000000AA' },
  ]);

  const seedLines = [
    `INSERT INTO workspaces (id, name) VALUES ('ws-a', 'Studio E2E A'), ('ws-b', 'Studio E2E B');`,
    `INSERT INTO users (github_id, github_login) VALUES (1001, 'owner-a'), (2002, 'editor-a'), (3003, 'publisher-a'), (4004, 'stranger-b');`,
    `INSERT INTO memberships (workspace_id, user_id, role) VALUES ('ws-a', 1, 'owner'), ('ws-a', 2, 'editor'), ('ws-a', 3, 'publisher'), ('ws-b', 4, 'owner');`,
    `INSERT INTO sites (workspace_id, id, slug, name) VALUES ('ws-a', 'site-a', 'hearth', 'Shirlington Hearth'), ('ws-b', 'site-b', 'other', 'Other');`,
    `INSERT INTO publish_targets (workspace_id, site_id, id, account_id, script_name, token_secret, bindings_json, compatibility_date, site_schema_level) VALUES ('ws-a', 'site-a', 'target-a', '${ACCOUNT_ID}', '${SCRIPT_NAME}', 'CLOUDFLARE_API_TOKEN', '${BINDINGS}', '2026-11-01', 4);`,
  ];
  for (const v of Object.values(creds)) {
    if (v.ageSecs !== undefined) {
      const created = isoAgo(v.ageSecs);
      seedLines.push(
        `INSERT INTO auth_sessions (id, user_id, secret_hash, created_at, last_seen_at, expires_at) VALUES ('${v.id}', ${v.user}, '${v.hash}', '${created}', '${isoAgo(30)}', '${isoAgo(v.ageSecs - 86_400)}');`,
      );
    } else {
      const created = isoAgo(60);
      seedLines.push(
        `INSERT INTO api_tokens (id, workspace_id, user_id, token_hash, scope, label, created_at, expires_at, chain_started_at) VALUES ('${v.id}', '${v.ws}', ${v.user}, '${v.hash}', '${v.scope}', 'e2e-local', '${created}', '${isoAgo(60 - 23 * 3600)}', '${created}');`,
      );
    }
  }
  const seedFile = join(STATE, 'seed.sql');
  writeFileSync(seedFile, seedLines.join('\n'));
  wr(['d1', 'execute', 'STUDIO_DB', '--local', '-c', cfg, '--persist-to', persist, '--file', seedFile]);

  const args = [
    'dev', '-c', cfg, '--port', String(STUDIO_PORT), '--ip', '127.0.0.1',
    '--inspector-port', String(INSPECTOR_PORT), '--persist-to', persist, '--test-scheduled',
    '--var', 'SWS_INSECURE_DEV_AUTH:1',
    '--var', `STUDIO_DEV_CF_API_BASE:http://127.0.0.1:${CF_PORT}/client/v4`,
    '--var', `CLOUDFLARE_API_TOKEN:${CF_TOKEN}`,
  ];
  studioChild = spawn(WRANGLER, args, {
    cwd: ROOT,
    detached: true,
    stdio: ['ignore', 'pipe', 'pipe'],
    env: { ...process.env, CI: '1', WRANGLER_SEND_METRICS: 'false' },
  });
  let serverLog = '';
  studioChild.stdout.on('data', (d) => (serverLog += d));
  studioChild.stderr.on('data', (d) => (serverLog += d));

  let ready = false;
  for (let i = 0; i < 90; i++) {
    try {
      const r = await request(STUDIO_PORT, 'GET', '/api/health');
      if (r.status === 200) { ready = true; break; }
    } catch { /* wait */ }
    await sleep(1000);
  }
  assert.ok(ready, `Studio Worker failed to start:\n${serverLog}`);

  const d1Json = (sql) => {
    const out = wr(['d1', 'execute', 'STUDIO_DB', '--local', '-c', cfg, '--persist-to', persist, '--json', '--command', sql]);
    return JSON.parse(out.slice(out.indexOf('['))).flatMap((p) => p.results ?? []);
  };
  const d1Exec = (sql) => wr(['d1', 'execute', 'STUDIO_DB', '--local', '-c', cfg, '--persist-to', persist, '--command', sql]);
  const tokHdr = (t) => ({ Authorization: `Bearer ${t.value}` });
  const cookieHdr = (s) => ({ Cookie: `__Host-sws_session=${s.value}`, Origin: STUDIO_ORIGIN });

  // 2/7: Two reference sync clients editing concurrently + stale structural conflict + hibernation.
  console.log('2/7 testing concurrent two-client sync, stale structural conflict, and DO hibernation...');
  const clientA = await WsClient.connect('/api/sites/ws-a/site-a/session', creds.ownerPubTok.value);
  const clientB = await WsClient.connect('/api/sites/ws-a/site-a/session', creds.editorEditTok.value);
  const initialInstanceId = clientA.welcome.instance_id;

  const seeded = await clientA.request({ type: 'seed', document: FIXTURE }, (m) => m.type === 'state');
  assert.equal(seeded.head_seq, 0);
  await clientB.next((m) => m.type === 'state');

  const ack1 = await clientA.request(
    { type: 'batch', op_id: opId('a'), base_seq: 0, batch: { version: 1, commands: [{ op: 'set_text', uid: 'home.title-text', value: 'Hearth E2E Title' }] } },
    (m) => m.type === 'ack',
  );
  assert.equal(ack1.seq, 1);
  await clientB.next((m) => m.type === 'entry' && m.seq === 1);

  const ack2 = await clientB.request(
    { type: 'batch', op_id: opId('b'), base_seq: 0, batch: { version: 1, commands: [{ op: 'set_text', uid: 'home.menu-p-text', value: 'E2E Soup' }] } },
    (m) => m.type === 'ack',
  );
  assert.deepEqual([ack2.seq, ack2.rebased], [2, true]);
  await clientA.next((m) => m.type === 'entry' && m.seq === 2);

  // Stale structural conflict.
  const conflict = await clientB.request(
    {
      type: 'batch',
      op_id: opId('b-stale'),
      base_seq: 1,
      batch: { version: 1, commands: [{ op: 'move_node', uid: 'home.visit', container: { kind: 'node', uid: 'home.main' }, index: 0 }] },
    },
    (m) => m.type === 'conflict',
  );
  assert.equal(conflict.kind, 'stale_structural');

  // Checkpoint 1.
  const ck1 = await clientA.request(
    { type: 'checkpoint', reason: 'save' },
    (m) => m.type === 'checkpoint' && m.status === 'written' && m.seq === 2,
  );
  const revId1 = ck1.revision_id;
  const revRow1 = d1Json(`SELECT ir_sha256 FROM site_revisions WHERE id = '${revId1}'`)[0];
  assert.ok(revRow1?.ir_sha256, 'checkpoint 1 revision row missing');

  // Force DO hibernation via idle window while sockets stay open.
  let hibernated = false;
  let headSeq = 2;
  for (const waitMs of [20_000, 25_000]) {
    await sleep(waitMs);
    assert.equal(clientA.closeInfo, null, 'clientA closed during hibernation');
    assert.equal(clientB.closeInfo, null, 'clientB closed during hibernation');
    const wakeAck = await clientA.request(
      { type: 'batch', op_id: opId('wake'), base_seq: headSeq, batch: { version: 1, commands: [{ op: 'set_text', uid: 'home.title-text', value: `Wake ${headSeq}` }] } },
      (m) => m.type === 'ack',
    );
    headSeq = wakeAck.seq;
    clientB.queue = clientB.queue.filter((m) => m.type !== 'state');
    const syncState = await clientB.request({ type: 'sync' }, (m) => m.type === 'state');
    assert.equal(syncState.head_seq, headSeq);
    const pong = await clientA.request({ type: 'ping' }, (m) => m.type === 'pong');
    if (pong.instance_id !== initialInstanceId) {
      hibernated = true;
      break;
    }
  }
  assert.ok(hibernated, 'SiteSession DO did not evict/hibernate within idle windows');

  // 3/7: Collaborator/token revocation within bounded 60 s window via 15 s broadcast recheck_peers
  // after a >15 s idle window (60 s idle sweep is covered by test:studio:sessions / test:studio:auth).
  console.log('3/7 testing collaborator/token revocation via 15 s broadcast recheck within 60 s bound...');
  const clientRevoke = await WsClient.connect('/api/sites/ws-a/site-a/session', creds.revocableTok.value);
  await sleep(25_000);
  assert.equal(clientRevoke.closeInfo, null, 'clientRevoke closed during hibernation');
  d1Exec(`UPDATE api_tokens SET revoked_at = '${isoAgo(0)}' WHERE id = '${creds.revocableTok.id}'`);
  const revT0 = Date.now();
  const postRevAck = await clientA.request(
    { type: 'batch', op_id: opId('post-rev'), base_seq: headSeq, batch: { version: 1, commands: [{ op: 'set_text', uid: 'home.title-text', value: 'Post Revoke' }] } },
    (m) => m.type === 'ack',
  );
  headSeq = postRevAck.seq;
  const revokedMsg = await clientRevoke.next((m) => m.type === 'revoked', 15_000);
  assert.equal(revokedMsg.reason, 'credential_revoked');
  const revClose = await clientRevoke.closedP;
  assert.equal(revClose.code, 4403);
  const revElapsed = Date.now() - revT0;
  assert.ok(revElapsed <= 60_000, `revocation exceeded 60 s bound (${revElapsed} ms)`);
  assert.equal(clientRevoke.queue.some((m) => m.type === 'entry' && m.seq === headSeq), false, 'revoked socket received broadcast entry');
  assert.equal((await request(STUDIO_PORT, 'GET', '/auth/session', { headers: tokHdr(creds.revocableTok) })).status, 401);

  // Produce two more checkpoints for dedup + failure/rollback tests.
  clientA.queue = clientA.queue.filter((m) => m.type !== 'checkpoint');
  const ck2 = await clientA.request(
    { type: 'checkpoint', reason: 'save' },
    (m) => m.type === 'checkpoint' && m.status === 'written' && m.seq === headSeq,
  );
  const revId2 = ck2.revision_id;
  assert.notEqual(revId2, revId1, 'checkpoint 2 must produce a new revision_id');
  const revRow2 = d1Json(`SELECT ir_sha256 FROM site_revisions WHERE id = '${revId2}'`)[0];

  const ack5 = await clientA.request(
    { type: 'batch', op_id: opId('r3'), base_seq: headSeq, batch: { version: 1, commands: [{ op: 'set_text', uid: 'home.title-text', value: 'Pre-Publish v3' }] } },
    (m) => m.type === 'ack',
  );
  headSeq = ack5.seq;
  clientA.queue = clientA.queue.filter((m) => m.type !== 'checkpoint');
  const ck3 = await clientA.request(
    { type: 'checkpoint', reason: 'save' },
    (m) => m.type === 'checkpoint' && m.status === 'written' && m.seq === headSeq,
  );
  const revId3 = ck3.revision_id;
  assert.notEqual(revId3, revId2, 'checkpoint 3 must produce a new revision_id');
  const revRow3 = d1Json(`SELECT ir_sha256 FROM site_revisions WHERE id = '${revId3}'`)[0];

  clientA.close();
  clientB.close();

  // 4/7: Isolated preview origin check (#67).
  console.log('4/7 testing isolated preview origin (#67)...');
  const pBundle = buildPreviewBundle({
    'index.html': '<!doctype html><html lang="en"><title>Draft</title><link rel="stylesheet" href="styles.css"><h1>Draft Preview</h1></html>',
    'styles.css': 'body { color: #241207; }',
  });
  const rPrevCreate = await request(
    STUDIO_PORT,
    'POST',
    `/api/sites/ws-a/site-a/previews?revision_id=${revId1}&revision_sha256=${revRow1.ir_sha256}`,
    { headers: { ...tokHdr(creds.ownerPubTok), 'Content-Type': 'application/vnd.sws.preview-bundle' }, body: pBundle },
  );
  assert.equal(rPrevCreate.status, 201, rPrevCreate.text);
  assert.ok(rPrevCreate.json.url.startsWith(`${PREVIEW_ORIGIN}/p/site-a/${revId1}/`));
  const previewPath = new URL(rPrevCreate.json.url).pathname;

  const rPrevGet = await request(STUDIO_PORT, 'GET', previewPath, {
    host: PREVIEW_HOST,
    headers: { Cookie: '__Host-sws_session=leaked', Authorization: 'Bearer leaked' },
  });
  assert.equal(rPrevGet.status, 200);
  assertHeaders(rPrevGet, PREVIEW_RESOLVED, 'preview GET');
  assert.equal(rPrevGet.headers.get('X-Robots-Tag'), 'noindex, nofollow');
  assert.equal(rPrevGet.headers.get('Cache-Control'), 'no-store');
  assert.equal(rPrevGet.headers.get('Set-Cookie'), null);

  const rPrevStudioRoute = await request(STUDIO_PORT, 'GET', '/api/health', { host: PREVIEW_HOST });
  assert.equal(rPrevStudioRoute.status, 404);
  assertHeaders(rPrevStudioRoute, PREVIEW_RESOLVED, 'preview /api/health 404');

  const rPrevRobots = await request(STUDIO_PORT, 'GET', '/robots.txt', { host: PREVIEW_HOST });
  assert.equal(rPrevRobots.status, 200);
  assert.match(rPrevRobots.text, /Disallow: \//);

  const rPrevDel = await request(STUDIO_PORT, 'DELETE', `/api/sites/ws-a/site-a/previews/${rPrevCreate.json.preview_id}`, {
    headers: tokHdr(creds.ownerPubTok),
  });
  assert.equal(rPrevDel.status, 200);
  const rPrevGone = await request(STUDIO_PORT, 'GET', previewPath, { host: PREVIEW_HOST });
  assert.equal(rPrevGone.status, 410);

  // 5/7: Clean publish + Direct Upload dedup + failed publish + stale retry refusal.
  console.log('5/7 testing Direct Upload publish, dedup, failed publish, and stale retry refusal...');
  const v1Html = '<!doctype html><html lang="en"><title>Shirlington Hearth</title><h1>Shirlington Hearth v1</h1></html>';
  const v1Css = 'body { background: #E9E2D2; color: #241207; }';
  const b1 = buildPublishBundle({
    revisionId: revId1,
    revisionSha: revRow1.ir_sha256,
    files: [['index.html', v1Html], ['styles.css', v1Css]],
  });
  assert.equal(
    (await request(STUDIO_PORT, 'PUT', `/api/sites/ws-a/site-a/publish/bundles/${b1.manifestSha}`, {
      headers: { ...tokHdr(creds.pubTok), 'Content-Type': 'application/octet-stream' },
      body: b1.bundle,
    })).status,
    201,
  );
  assert.equal(
    (await request(STUDIO_PORT, 'POST', '/api/sites/ws-a/site-a/publish', {
      headers: { ...tokHdr(creds.actTok), 'Content-Type': 'application/json' },
      body: JSON.stringify({ request_id: 'e2e-req-1', manifest: b1.manifest, activate: true }),
    })).status,
    202,
  );
  assert.equal((await request(STUDIO_PORT, 'GET', '/__scheduled')).status, 200);
  const j1 = jobIdOf('ws-a', 'site-a', 'e2e-req-1');
  const st1 = await request(STUDIO_PORT, 'GET', `/api/sites/ws-a/site-a/publish/${j1}`, { headers: tokHdr(creds.actTok) });
  assert.equal(st1.status, 200);
  assert.equal(st1.json.phase, 'ready', st1.text);
  assert.equal(st1.json.bytes_verified, true);
  const pv1 = st1.json.deployment.published_id;
  const v1Cf = st1.json.deployment.cf_version_id;
  assert.equal(cfFake.state.uploaded.length, 2);
  const v1Meta = cfFake.state.versions.get(v1Cf);
  for (const [k, v] of SITE_HEADERS) {
    assert.ok(v1Meta.assets.config._headers.includes(`${k}: ${v}`), `uploaded _headers missing ${k}`);
  }

  // Second publish with identical files -> 0 uploaded files (Direct Upload dedup) + explicit activate.
  const b2 = buildPublishBundle({
    revisionId: revId2,
    revisionSha: revRow2.ir_sha256,
    files: [['index.html', v1Html], ['styles.css', v1Css]],
  });
  assert.equal(
    (await request(STUDIO_PORT, 'PUT', `/api/sites/ws-a/site-a/publish/bundles/${b2.manifestSha}`, {
      headers: { ...tokHdr(creds.pubTok), 'Content-Type': 'application/octet-stream' },
      body: b2.bundle,
    })).status,
    201,
  );
  assert.equal(
    (await request(STUDIO_PORT, 'POST', '/api/sites/ws-a/site-a/publish', {
      headers: { ...tokHdr(creds.pubTok), 'Content-Type': 'application/json' },
      body: JSON.stringify({ request_id: 'e2e-req-2', manifest: b2.manifest }),
    })).status,
    202,
  );
  assert.equal((await request(STUDIO_PORT, 'GET', '/__scheduled')).status, 200);
  const j2 = jobIdOf('ws-a', 'site-a', 'e2e-req-2');
  const rAct2 = await request(STUDIO_PORT, 'POST', `/api/sites/ws-a/site-a/publish/${j2}/activate`, {
    headers: { ...tokHdr(creds.actTok), 'Content-Type': 'application/json' },
    body: '{}',
  });
  assert.equal(rAct2.status, 200, rAct2.text);
  assert.equal(rAct2.json.deployment.uploaded_files, 0);
  assert.equal(cfFake.state.uploaded.length, 2);
  const pv2 = rAct2.json.deployment.published_id;
  const v2Cf = rAct2.json.deployment.cf_version_id;
  assert.equal(cfFake.state.deployments[0].versions[0].version_id, v2Cf);

  // Failed publish leaves live version untouched.
  const b3 = buildPublishBundle({
    revisionId: revId3,
    revisionSha: revRow3.ir_sha256,
    files: [['index.html', '<h1>v3</h1>']],
  });
  assert.equal(
    (await request(STUDIO_PORT, 'PUT', `/api/sites/ws-a/site-a/publish/bundles/${b3.manifestSha}`, {
      headers: { ...tokHdr(creds.actTok), 'Content-Type': 'application/octet-stream' },
      body: b3.bundle,
    })).status,
    201,
  );
  assert.equal(
    (await request(STUDIO_PORT, 'POST', '/api/sites/ws-a/site-a/publish', {
      headers: { ...tokHdr(creds.actTok), 'Content-Type': 'application/json' },
      body: JSON.stringify({ request_id: 'e2e-req-3', manifest: b3.manifest }),
    })).status,
    202,
  );
  assert.equal((await request(STUDIO_PORT, 'GET', '/__scheduled')).status, 200);
  cfFake.pushFault('CreateVersion', { type: 'StatusBefore', status: 400 });
  const rFail3 = await request(STUDIO_PORT, 'POST', `/api/sites/ws-a/site-a/publish/${jobIdOf('ws-a', 'site-a', 'e2e-req-3')}/activate`, {
    headers: { ...tokHdr(creds.actTok), 'Content-Type': 'application/json' },
    body: '{}',
  });
  assert.equal(rFail3.status, 502);
  assert.equal(rFail3.json.activation, 'not_attempted');
  assert.equal(cfFake.state.deployments[0].versions[0].version_id, v2Cf);

  // Stale retry (older revision) refused from overtaking newer live release.
  assert.equal(
    (await request(STUDIO_PORT, 'POST', '/api/sites/ws-a/site-a/publish', {
      headers: { ...tokHdr(creds.actTok), 'Content-Type': 'application/json' },
      body: JSON.stringify({ request_id: 'e2e-req-stale', manifest: b1.manifest, activate: true }),
    })).status,
    202,
  );
  assert.equal((await request(STUDIO_PORT, 'GET', '/__scheduled')).status, 200);
  const stStale = await request(STUDIO_PORT, 'GET', `/api/sites/ws-a/site-a/publish/${jobIdOf('ws-a', 'site-a', 'e2e-req-stale')}`, {
    headers: tokHdr(creds.actTok),
  });
  assert.equal(stStale.json.phase, 'failed');
  assert.equal(stStale.json.error?.code, 'stale_revision');
  assert.equal(cfFake.state.deployments[0].versions[0].version_id, v2Cf);

  // 6/7: Audited compatible rollback + incompatible-schema rollback refusal.
  console.log('6/7 testing audited compatible rollback and 409 incompatible-schema refusal...');
  const rRbOk = await request(STUDIO_PORT, 'POST', `/api/sites/ws-a/site-a/deployments/${pv1}/rollback`, {
    headers: { ...cookieHdr(creds.ownerFresh), 'Content-Type': 'application/json' },
    body: '{}',
  });
  assert.equal(rRbOk.status, 200, rRbOk.text);
  assert.equal(rRbOk.json.rollback.cf_version_id, v1Cf);
  assert.equal(cfFake.state.deployments[0].versions[0].version_id, v1Cf);

  d1Exec(`UPDATE publish_targets SET site_schema_level = 5 WHERE id = 'target-a'`);
  const rRbIncompat = await request(STUDIO_PORT, 'POST', `/api/sites/ws-a/site-a/deployments/${pv2}/rollback`, {
    headers: { ...cookieHdr(creds.ownerFresh), 'Content-Type': 'application/json' },
    body: '{}',
  });
  assert.equal(rRbIncompat.status, 409);
  assert.equal(rRbIncompat.json.error, 'rollback_schema_incompatible');

  const auditRows = d1Json(`SELECT action, result FROM publish_audit WHERE workspace_id = 'ws-a'`);
  assert.ok(auditRows.length >= 3, 'expected publish_audit entries');
  assert.ok(!JSON.stringify(auditRows).includes(CF_TOKEN), 'CF token leaked in publish_audit');
  assert.ok(!serverLog.includes(CF_TOKEN), 'CF token leaked in serverLog');
  for (const [k, cred] of Object.entries(creds)) {
    assert.ok(!serverLog.includes(cred.value), `credential ${k} leaked in serverLog`);
  }

  // 7/7: Studio security-header parity + visitor serving independent of Studio availability.
  console.log('7/7 testing Studio security-header parity and visitor serving with Studio stopped...');
  const rStudioHealth = await request(STUDIO_PORT, 'GET', '/api/health');
  assert.equal(rStudioHealth.status, 200);
  assertHeaders(rStudioHealth, STUDIO_HEADERS, 'Studio /api/health');
  assert.equal(rStudioHealth.headers.get('Cache-Control'), 'no-store');

  visitorServer = http.createServer((req, res) => {
    const hdrs = { 'Content-Type': 'text/html; charset=utf-8' };
    for (const [k, v] of SITE_HEADERS) hdrs[k] = v;
    res.writeHead(req.url === '/' ? 200 : 404, hdrs);
    res.end(req.url === '/' ? v1Html : 'Not Found');
  });
  await new Promise((r) => visitorServer.listen(VISITOR_PORT, '127.0.0.1', r));

  // Stop Studio completely before verifying visitor serving.
  await stopStudio();
  assert.equal(await portOpen(STUDIO_PORT), false, 'Studio port should be closed');

  const rVisitor = await request(VISITOR_PORT, 'GET', '/', { host: `127.0.0.1:${VISITOR_PORT}` });
  assert.equal(rVisitor.status, 200);
  assert.equal(rVisitor.text, v1Html);
  assertHeaders(rVisitor, SITE_HEADERS, 'visitor static / with Studio stopped');

  console.log('e2e:studio:local OK (all Studio control-plane, DO hibernation, revocation, preview, publish, rollback, header, and visitor-independence checks passed)');
}

main()
  .catch((e) => {
    console.error(e);
    process.exitCode = 1;
  })
  .finally(stopAllSync);
