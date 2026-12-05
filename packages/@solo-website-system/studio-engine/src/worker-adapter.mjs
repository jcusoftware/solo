// Optional MessagePort / Web Worker adapter for @solo-website-system/studio-engine (#70).
// Keeps the WasmEditingSession isolate off the UI thread while preserving the
// exact StudioEngine API contract.

import { StudioEngine } from './index.mjs';

const SYNC_OR_ASYNC_METHODS = new Set([
  'getStateSummary',
  'getOutline',
  'select',
  'getSelection',
  'clearSelection',
  'getTokens',
  'getBundledFonts',
  'getMedia',
  'getSeo',
  'getForms',
  'listStarters',
  'getStarterIr',
  'getDiagnostics',
  'getPackDescriptors',
  'getData',
  'applyQuickFix',
  'renderPreviewPage',
  'dispatchBatch',
  'queueCommand',
  'flushQueue',
  'scrubTokens',
  'commitTokenScrub',
  'cancelTokenScrub',
  'undo',
  'redo',
  'exportIr',
  'compileProduction',
]);

/**
 * Attach a Wasm-backed StudioEngine host to `port` (a `MessagePort` or Web Worker scope).
 * Returns a teardown function that detaches listeners and closes any active session.
 */
export function attachSessionHost(port, wasm) {
  let engine = null;

  const reply = (payload) => {
    port.postMessage(payload);
  };

  const onMessage = async (event) => {
    const msg = event?.data;
    if (!msg || typeof msg !== 'object' || typeof msg.id !== 'number' || typeof msg.method !== 'string') {
      return;
    }
    const { id, method, args = [] } = msg;
    try {
      if (method === 'open') {
        if (engine && !engine.isClosed) {
          engine.close();
        }
        engine = StudioEngine.open(wasm, args[0], args[1] ?? {});
        reply({
          id,
          ok: true,
          result: {
            upgradeReport: engine.upgradeReport,
            summary: engine.getStateSummary(),
          },
        });
        return;
      }
      if (!engine) {
        throw new Error('session_not_open: call open() before invoking session methods');
      }
      if (method === 'close') {
        engine.close();
        engine = null;
        reply({ id, ok: true, result: null });
        return;
      }
      if (!SYNC_OR_ASYNC_METHODS.has(method)) {
        throw new Error(`unsupported_method: unknown StudioEngine method '${method}'`);
      }
      const result = await engine[method](...args);
      reply({ id, ok: true, result });
    } catch (err) {
      reply({
        id,
        ok: false,
        error: err instanceof Error ? err.message : String(err),
      });
    }
  };

  if (typeof port.start === 'function') {
    port.start();
  }
  port.addEventListener('message', onMessage);

  return () => {
    port.removeEventListener('message', onMessage);
    if (engine && !engine.isClosed) {
      engine.close();
    }
    engine = null;
  };
}

/**
 * Create a typed async client proxy speaking to `attachSessionHost` over `port`.
 */
export function createPortEngine(port) {
  let nextId = 1;
  let closed = false;
  const inflight = new Map();

  const onMessage = (event) => {
    const msg = event?.data;
    if (!msg || typeof msg !== 'object' || typeof msg.id !== 'number') {
      return;
    }
    const pending = inflight.get(msg.id);
    if (!pending) return;
    inflight.delete(msg.id);
    if (msg.ok) {
      pending.resolve(msg.result);
    } else {
      pending.reject(new Error(msg.error || 'worker_error'));
    }
  };

  if (typeof port.start === 'function') {
    port.start();
  }
  port.addEventListener('message', onMessage);

  const call = (method, ...args) => {
    if (closed) {
      return Promise.reject(new Error('port_closed: StudioEngine MessagePort client is closed'));
    }
    const id = nextId++;
    return new Promise((resolve, reject) => {
      inflight.set(id, { resolve, reject });
      try {
        port.postMessage({ id, method, args });
      } catch (err) {
        inflight.delete(id);
        reject(err instanceof Error ? err : new Error(String(err)));
      }
    });
  };

  const client = {
    open: (irJson, options = {}) => call('open', irJson, options),
    close: async () => {
      try {
        await call('close');
      } finally {
        closed = true;
        port.removeEventListener('message', onMessage);
        for (const p of inflight.values()) {
          p.reject(new Error('port_closed: StudioEngine MessagePort client closed'));
        }
        inflight.clear();
        if (typeof port.close === 'function') {
          port.close();
        }
      }
    },
  };

  for (const method of SYNC_OR_ASYNC_METHODS) {
    client[method] = (...args) => call(method, ...args);
  }

  return client;
}
