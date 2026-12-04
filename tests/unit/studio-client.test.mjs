import test from 'node:test';
import assert from 'node:assert/strict';

import {
  PERSISTENCE_LABELS,
  createPersistenceStateMachine,
  StudioSessionTransport,
  StudioApiClient,
  LocalFileAdapter,
} from '../../packages/@solo-website-system/studio-client/src/index.mjs';

class FakeWebSocket {
  static instances = [];
  constructor(url) {
    this.url = url;
    this.readyState = 0;
    this.sent = [];
    this.listeners = new Map();
    FakeWebSocket.instances.push(this);
  }
  addEventListener(type, fn) {
    if (!this.listeners.has(type)) this.listeners.set(type, new Set());
    this.listeners.get(type).add(fn);
  }
  dispatch(type, payload = {}) {
    for (const fn of this.listeners.get(type) || []) {
      fn(payload);
    }
  }
  open() {
    this.readyState = 1;
    this.dispatch('open', {});
  }
  send(data) {
    this.sent.push(JSON.parse(data));
  }
  receive(frame) {
    this.dispatch('message', { data: JSON.stringify(frame) });
  }
  close(code = 1000, reason = '') {
    this.readyState = 3;
    this.dispatch('close', { code, reason });
  }
}

test('persistence state strictly distinguishes Saved to file, Synced to Studio, and queued edits', async () => {
  const sm = createPersistenceStateMachine('local');
  const adapter = new LocalFileAdapter({ stateMachine: sm });

  adapter.openText('{"schema_version":1}', { fileName: 'demo.sws.json' });
  assert.equal(sm.snapshot().label, PERSISTENCE_LABELS['local-clean']);
  assert.equal(sm.snapshot().isSavedToFile, true);
  assert.equal(sm.snapshot().isSyncedToStudio, false);

  sm.markDirty();
  assert.equal(sm.snapshot().status, 'local-dirty');
  assert.equal(sm.snapshot().isSavedToFile, false);
  assert.equal(sm.snapshot().isSyncedToStudio, false);

  // Cancelled or rejected save MUST keep Unsaved local changes.
  await assert.rejects(
    adapter.save('{"schema_version":1}', {
      savePicker: async () => {
        const err = new Error('User cancelled');
        err.name = 'AbortError';
        throw err;
      },
    }),
    /User cancelled/,
  );
  assert.equal(sm.snapshot().status, 'local-dirty');
  assert.equal(sm.snapshot().isSavedToFile, false);

  // Successful File System Access write marks Saved to file.
  let writtenText = '';
  const fakeHandle = {
    name: 'saved.sws.json',
    async createWritable() {
      return {
        async write(text) {
          writtenText = text;
        },
        async close() {},
      };
    },
  };
  const saved = await adapter.save('{"schema_version":1,"edited":true}', { handle: fakeHandle });
  assert.equal(saved.snapshot.label, 'Saved to file');
  assert.equal(saved.snapshot.isSavedToFile, true);
  assert.equal(saved.snapshot.isSyncedToStudio, false);
  assert.match(writtenText, /edited/);
});

test('StudioSessionTransport queues offline edits, preserves op_id across reconnect without duplicates, and handles conflict', async () => {
  FakeWebSocket.instances = [];
  const sm = createPersistenceStateMachine('studio');
  let conflictSeen = null;
  const transport = new StudioSessionTransport({
    baseUrl: 'https://studio.example',
    workspace: 'ws-a',
    site: 'hearth',
    WebSocketImpl: FakeWebSocket,
    stateMachine: sm,
    reconnectDelaysMs: [15],
    onConflict(msg) {
      conflictSeen = msg;
    },
  });

  // Queue an edit while offline: queued is neither Saved to file nor Synced to Studio.
  const ackPromise = transport.enqueueBatch({ version: 1, commands: [{ op: 'set_site_meta', field: 'name', value: 'A' }] });
  assert.equal(transport.queuedOps.length, 1);
  const originalOpId = transport.queuedOps[0].opId;
  assert.equal(sm.snapshot().status, 'studio-offline');
  assert.equal(sm.snapshot().isSavedToFile, false);
  assert.equal(sm.snapshot().isSyncedToStudio, false);

  // Connect and receive welcome -> transport sends queued batch with originalOpId.
  transport.connect();
  const ws1 = FakeWebSocket.instances[0];
  ws1.open();
  ws1.receive({ type: 'welcome', seq: 4 });
  assert.equal(sm.snapshot().status, 'studio-queued');
  assert.equal(sm.snapshot().isSyncedToStudio, false);
  const firstBatchFrame = ws1.sent.find((f) => f.type === 'batch');
  assert.equal(firstBatchFrame.op_id, originalOpId);

  // Drop connection BEFORE ack arrives, wait for reconnect -> same op_id replayed!
  ws1.close(1006, 'drop');
  assert.equal(sm.snapshot().status, 'studio-offline');
  await new Promise((r) => setTimeout(r, 35));
  assert.equal(FakeWebSocket.instances.length, 2);
  const ws2 = FakeWebSocket.instances[1];
  ws2.open();
  ws2.receive({ type: 'welcome', seq: 4 });
  const retryBatchFrame = ws2.sent.find((f) => f.type === 'batch');
  assert.equal(retryBatchFrame.op_id, originalOpId, 'reconnect must reuse exact op_id to prevent duplicate writes');

  // Now server acks -> transitions cleanly to Synced to Studio.
  ws2.receive({ type: 'ack', op_id: originalOpId, seq: 5 });
  const acked = await ackPromise;
  assert.equal(acked.seq, 5);
  assert.equal(sm.snapshot().label, 'Synced to Studio');
  assert.equal(sm.snapshot().isSyncedToStudio, true);
  assert.equal(sm.snapshot().serverSeq, 5);

  // Enqueue second edit and trigger conflict -> pauses queue until resolved.
  const secondPromise = transport.enqueueBatch({ version: 1, commands: [{ op: 'set_site_meta', field: 'name', value: 'B' }] }, 5);
  const secondOp = ws2.sent.filter((f) => f.type === 'batch')[1].op_id;
  ws2.receive({ type: 'conflict', op_id: secondOp, seq: 6, message: 'Concurrent edit' });
  assert.ok(conflictSeen);
  assert.equal(sm.snapshot().status, 'studio-conflict');
  assert.equal(sm.snapshot().isSyncedToStudio, false);

  // Resolve via rebase against new seq 6 -> resends same secondOp with base_seq 6.
  transport.resolveConflict({ action: 'rebase', newBaseSeq: 6 });
  const rebasedFrame = ws2.sent.filter((f) => f.type === 'batch')[2];
  assert.equal(rebasedFrame.op_id, secondOp);
  assert.equal(rebasedFrame.base_seq, 6);
  ws2.receive({ type: 'ack', op_id: secondOp, seq: 7 });
  await secondPromise;
  assert.equal(sm.snapshot().isSyncedToStudio, true);
  transport.close();
});

test('StudioApiClient streams R2 assets and polls publish job status', async () => {
  const calls = [];
  const client = new StudioApiClient({
    baseUrl: 'https://studio.example',
    async fetchImpl(url, init) {
      calls.push({ url, method: init.method || 'GET', body: init.body });
      if (url.endsWith('/assets/abc123') && init.method === 'PUT') {
        return new Response(JSON.stringify({ ok: true, sha256: 'abc123' }), { status: 201 });
      }
      if (url.endsWith('/assets/abc123') && init.method === 'GET') {
        const stream = new ReadableStream({
          start(c) {
            c.enqueue(new Uint8Array([1, 2, 3]));
            c.close();
          },
        });
        return new Response(stream, { status: 200 });
      }
      if (url.endsWith('/publish/job-9')) {
        return new Response(JSON.stringify({ job_id: 'job-9', status: 'ready' }), { status: 200 });
      }
      return new Response('{}', { status: 200 });
    },
  });

  const streamBody = new ReadableStream({
    start(c) {
      c.enqueue(new Uint8Array([9, 8]));
      c.close();
    },
  });
  const uploaded = await client.uploadAsset('ws-a', 'hearth', 'abc123', streamBody, { contentType: 'image/webp' });
  assert.equal(uploaded.sha256, 'abc123');
  assert.ok(calls[0].body instanceof ReadableStream);

  const fetched = await client.streamAsset('ws-a', 'hearth', 'abc123');
  assert.ok(fetched.stream instanceof ReadableStream);
  await fetched.stream.cancel();

  const pub = await client.getPublishStatus('ws-a', 'hearth', 'job-9');
  assert.equal(pub.status, 'ready');

  const artClient = new StudioApiClient({
    baseUrl: 'https://studio.example',
    async fetchImpl(url) {
      assert.ok(url.endsWith('/publish/job-9/artifact'));
      return new Response(new Uint8Array([83, 87, 83, 66, 78, 68, 76, 49]), {
        status: 200,
        headers: {
          'Content-Type': 'application/octet-stream',
          'X-SWS-Revision-Id': 'rev-42',
          'X-SWS-Manifest-Sha256': 'abcd1234',
        },
      });
    },
  });
  const dl = await artClient.downloadPublishArtifact('ws-a', 'hearth', 'job-9');
  assert.equal(dl.revisionId, 'rev-42');
  assert.equal(dl.manifestSha256, 'abcd1234');
  assert.equal(dl.bytes.length, 8);
});
