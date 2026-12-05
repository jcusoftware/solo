// Store-level unit tests for the builder import lifecycle (v0.4.1 builder-ui
// cluster): F-02 bounds/error routing, BUILDER-1 cancel-mid-flight,
// BUILDER-2 rollback, BUILDER-4 concurrency gating, BUILDER-5 skip notes.
// Uses a fake sws-wasm module loaded via a data: URL so no Wasm toolchain is
// needed; the pure rewrite helpers are covered in builder-asset-rewrite.test.mjs.
import test from 'node:test';
import assert from 'node:assert/strict';

import { createBuilderStore } from '../../apps/builder/src/app.mjs';
import { IMPORT_LIMITS } from '../../packages/@solo-website-system/studio-engine/src/index.mjs';

const fakeWasmSource = String.raw`
  const state = () => globalThis.__swsTestWasm;
  export default async () => {
    state().loaded = true;
  };
  export class WasmEditingSession {
    constructor(irJson) {
      state().sessions.push(irJson);
      this.ir = irJson;
      this.closed = false;
    }
    is_closed() { return this.closed; }
    close() { this.closed = true; }
    get_state_summary() {
      return JSON.stringify({
        revision: 1, slug: 'fake-site', name: 'Fake Site', locale: 'en-US',
        base_url: 'https://fake.example', active_page_id: 'index', selected_uid: null,
        history: { can_undo: false, can_redo: false, undo_depth: 0, redo_depth: 0 },
        page_count: 1, has_ephemeral_tokens: false,
      });
    }
    get_outline() { return JSON.stringify({ pages: [], active_page_id: 'index', nodes: [] }); }
    get_selection() { return JSON.stringify({ selected_uid: null, node: null }); }
    clear_selection() { return JSON.stringify({ selected_uid: null, node: null }); }
    get_tokens() { return JSON.stringify({ tokens: { colors: {}, fonts: {} }, contrast: [], diagnostics: [], has_ephemeral_tokens: false }); }
    get_diagnostics() { return JSON.stringify({ valid: true, ir_errors: [], diagnostics: [], contrast: [] }); }
    get_pack_descriptors() { return '[]'; }
    get_data() { return '{}'; }
    render_preview_page() { return JSON.stringify({ page_id: 'index', title: 'Fake', lang: 'en', body_html: '', base_css: '', token_css: '', section_uids: [] }); }
    dispatch_batch() { return JSON.stringify({ revision: 2, transaction: {}, history: {}, preview_delta: { kind: 'none', page_id: 'index', recompiled_section_count: 0 }, diagnostics: [], contrast: [] }); }
    undo() { return JSON.stringify({ changed: false, revision: 1, transaction: null, history: {}, preview_delta: null, diagnostics: [], contrast: [] }); }
    redo() { return JSON.stringify({ changed: false, revision: 1, transaction: null, history: {}, preview_delta: null, diagnostics: [], contrast: [] }); }
    preview_tokens() { return JSON.stringify({ token_css: '', diagnostics: [], contrast: [], undo_depth: 0, revision: 1 }); }
    cancel_token_preview() { return JSON.stringify({ token_css: '', diagnostics: [], contrast: [], undo_depth: 0, revision: 1 }); }
    commit_token_preview() { return JSON.stringify({ changed: false, revision: 1, transaction: null, history: {}, preview_delta: null, diagnostics: [], contrast: [] }); }
    export_ir() { return this.ir; }
    compile_production() { return JSON.stringify({ files: {}, diagnostics: [], index_html_bytes: 0, styles_css_bytes: 0 }); }
  }
  export function upgrade_stable_ids(irJson) {
    const s = state();
    if (s.upgradeThrows != null) throw s.upgradeThrows;
    return JSON.stringify({ document: irJson, report: null });
  }
  export function import_static_files(payloadJson) {
    const s = state();
    s.importCalls.push(JSON.parse(payloadJson));
    if (s.importThrows != null) throw s.importThrows;
    return JSON.stringify(s.importResults.length ? s.importResults.shift() : s.importResult);
  }
  export function import_static_zip(sourceName, bytes) {
    const s = state();
    s.zipCalls.push({ sourceName, byteLength: bytes.byteLength });
    if (s.zipThrows != null) throw s.zipThrows;
    return JSON.stringify(s.importResults.length ? s.importResults.shift() : s.importResult);
  }
`;
const FAKE_WASM_URL = `data:text/javascript,${encodeURIComponent(fakeWasmSource)}`;

const BLOCKED_RESULT = Object.freeze({
  ok: false,
  blocking_errors: 1,
  warning_count: 0,
  info_count: 0,
  source_kind: 'folder',
  source_name: 'fixture',
  ir_json: null,
  routes: [],
  url_rewrites: [],
  asset_manifest: { format: 'sws-asset-manifest-v1', total_bytes: 0, entries: [] },
  assets: [],
  diagnostics: [{ severity: 'error', code: 'no_html_pages', path: 'fixture', message: 'no html' }],
  reference_previews: [],
});

// One conforming PNG + one hostile SVG (BUILDER-5 must skip the SVG).
function okResult(overrides = {}) {
  return {
    ok: true,
    blocking_errors: 0,
    warning_count: 0,
    info_count: 0,
    source_kind: 'folder',
    source_name: 'fixture',
    ir_json: JSON.stringify({ schema_version: 1, slug: 'imported', name: 'Imported Site' }),
    routes: [
      {
        source_path: 'index.html',
        page_id: 'index',
        route: '/',
        is_not_found: false,
        url_changed: false,
        title: 'Imported',
        blocking_errors: 0,
        warnings: 0,
      },
    ],
    url_rewrites: [],
    asset_manifest: {
      format: 'sws-asset-manifest-v1',
      total_bytes: 4,
      entries: [
        {
          id: 'a1',
          src: '/assets/loaf.png',
          file: 'assets/loaf.png',
          content_type: 'image/png',
          sha256: 'x',
          bytes: 4,
          width: 1,
          height: 1,
          source_paths: ['images/loaf.png'],
        },
      ],
    },
    assets: [
      {
        id: 'a1',
        src: '/assets/loaf.png',
        file: 'assets/loaf.png',
        content_type: 'image/png',
        sha256: 'x',
        bytes: 4,
        width: 1,
        height: 1,
        source_paths: ['images/loaf.png'],
        bytes_base64: 'iVBORw0KGgo=',
      },
      {
        id: 'a2',
        src: '/assets/badge.svg',
        file: 'assets/badge.svg',
        content_type: 'image/svg+xml',
        sha256: 'y',
        bytes: 8,
        width: 1,
        height: 1,
        source_paths: ['images/badge.svg'],
        bytes_base64: 'PHN2Zz4=',
      },
    ],
    diagnostics: [],
    reference_previews: [],
    ...overrides,
  };
}

function resetWasmState(overrides = {}) {
  globalThis.__swsTestWasm = {
    loaded: false,
    sessions: [],
    importCalls: [],
    zipCalls: [],
    importResult: BLOCKED_RESULT,
    importResults: [],
    importThrows: null,
    zipThrows: null,
    upgradeThrows: null,
    ...overrides,
  };
  return globalThis.__swsTestWasm;
}

function createStore() {
  return createBuilderStore({ wasmUrl: FAKE_WASM_URL, canvasOrigin: 'http://127.0.0.1:8787' });
}

// ---------------------------------------------------------------------------
// IMPORT_LIMITS contract (F-02.a)
// ---------------------------------------------------------------------------

test('IMPORT_LIMITS mirrors the Rust ImportLimits defaults byte-for-byte', () => {
  // Source of truth: crates/sws-import/src/input.rs impl Default for ImportLimits.
  assert.deepEqual(
    { ...IMPORT_LIMITS },
    {
      max_archive_bytes: 20 * 1024 * 1024,
      max_file_count: 500,
      max_path_depth: 12,
      max_path_bytes: 256,
      max_file_bytes: 2 * 1024 * 1024,
      max_html_bytes: 1024 * 1024,
      max_css_bytes: 256 * 1024,
      max_total_expanded_bytes: 50 * 1024 * 1024,
      max_compression_ratio: 100,
      max_pages: 20,
    },
  );
  assert.ok(Object.isFrozen(IMPORT_LIMITS));
});

// ---------------------------------------------------------------------------
// F-02.b — error routing + stale draft clearing
// ---------------------------------------------------------------------------

test('F-02: a thrown wasm import clears the stale draft, routes the message, and rejects', async () => {
  resetWasmState({ importThrows: new Error('wasm exploded') });
  const store = createStore();
  try {
    // A previous import left an accept-able draft + error behind.
    store.importReview.value = { ok: true, ir_json: '{"slug":"stale"}', routes: [], diagnostics: [] };
    store.importError.value = 'stale error';
    await assert.rejects(
      () => store.importStaticFiles({ sourceName: 's', files: [] }),
      /wasm exploded/,
    );
    assert.equal(store.importReview.value, null, 'stale draft must not survive a failed import');
    assert.deepEqual(store.importDraftPreviews.value, {});
    assert.equal(store.importError.value, 'wasm exploded');
    assert.equal(store.importBusy.value, false);
    assert.equal(store.importModalOpen.value, true, 'failed import surfaces the error panel');
    assert.ok(store.announcement.value.startsWith('Import failed:'));
  } finally {
    store.destroy();
  }
});

test('F-02: non-Error throws (JsValue-shaped) are normalized to a clean message', async () => {
  resetWasmState({ zipThrows: 'JsValue: raw failure' });
  const store = createStore();
  try {
    await assert.rejects(() => store.importStaticZip('a.zip', new Uint8Array([1, 2, 3])), /JsValue: raw failure/);
    assert.equal(store.importError.value, 'JsValue: raw failure');
    assert.equal(store.importReview.value, null);
    assert.equal(store.importBusy.value, false);
  } finally {
    store.destroy();
  }
});

test('F-02: successful import opens the modal, announces routes, and notes skipped assets', async () => {
  resetWasmState({ importResult: okResult() });
  const store = createStore();
  try {
    const result = await store.importStaticFiles({ sourceName: 's', files: [] });
    assert.equal(result.ok, true);
    assert.equal(store.importReview.value.ok, true);
    assert.equal(store.importModalOpen.value, true);
    assert.equal(store.importError.value, null);
    assert.ok(store.announcement.value.includes('Imported preview ready (1 route(s))'));
    // BUILDER-5: the hostile SVG asset is skipped and surfaced via announcement.
    assert.ok(store.announcement.value.includes('1 non-conforming asset(s) skipped'));
  } finally {
    store.destroy();
  }
});

// ---------------------------------------------------------------------------
// BUILDER-1 — cancel mid-flight
// ---------------------------------------------------------------------------

test('BUILDER-1: dismissing the dialog mid-flight prevents the modal from re-opening', async () => {
  resetWasmState({ importResult: okResult() });
  const store = createStore();
  try {
    const pending = store.importStaticFiles({ sourceName: 's', files: [] });
    // Synchronous phase: the import is in flight (busy) and the dialog is open.
    assert.equal(store.importBusy.value, true);
    store.importModalOpen.value = true; // dialog visible (open before file selection)
    store.importModalOpen.value = false; // user dismisses mid-flight (any path)
    const result = await pending;
    assert.equal(result.ok, true);
    assert.equal(store.importModalOpen.value, false, 'a dismissed dialog must never re-open');
    assert.equal(store.importReview.value.ok, true, 'the completed review is still committed');
    assert.equal(store.importError.value, null);
    assert.equal(store.importBusy.value, false);
  } finally {
    store.destroy();
  }
});

test('BUILDER-1: a dismissal while idle does not suppress the next import', async () => {
  resetWasmState({ importResult: okResult() });
  const store = createStore();
  try {
    store.importModalOpen.value = true;
    store.importModalOpen.value = false; // idle dismissal: no in-flight import to guard
    await store.importStaticFiles({ sourceName: 's', files: [] });
    assert.equal(store.importModalOpen.value, true);
  } finally {
    store.destroy();
  }
});

// ---------------------------------------------------------------------------
// BUILDER-4 — concurrency gating
// ---------------------------------------------------------------------------

test('BUILDER-4: overlapping imports — only the latest owns review/busy/announcement state', async () => {
  const stale = { ...BLOCKED_RESULT, source_name: 'stale-import' };
  resetWasmState({ importResults: [stale, okResult()] });
  const store = createStore();
  try {
    const [r1, r2] = await Promise.all([
      store.importStaticFiles({ sourceName: 'first', files: [] }),
      store.importStaticZip('second.zip', new Uint8Array([1, 2, 3])),
    ]);
    assert.equal(r1.source_name, 'stale-import');
    assert.equal(r2.ok, true);
    assert.equal(store.importReview.value.ok, true, 'latest import owns the review');
    assert.ok(store.announcement.value.includes('ZIP'), 'latest import announces');
    assert.equal(store.importBusy.value, false, 'busy cleared exactly once by the latest import');
    assert.equal(globalThis.__swsTestWasm.importCalls.length, 1);
    assert.equal(globalThis.__swsTestWasm.zipCalls.length, 1);
  } finally {
    store.destroy();
  }
});

test('BUILDER-4: acceptImportDraft re-entry is a no-op while an accept is in flight', async () => {
  resetWasmState({ importResult: okResult() });
  const store = createStore();
  try {
    await store.importStaticFiles({ sourceName: 's', files: [] });
    // The import above already opened one session for draft previews; count
    // from there so the assertion isolates accept-time engine opens.
    const sessionsBefore = globalThis.__swsTestWasm.sessions.length;
    const first = store.acceptImportDraft({ dirty: true });
    const second = store.acceptImportDraft({ dirty: true });
    assert.equal(await second, null, 're-entrant accept returns early');
    const summary = await first;
    assert.ok(summary, 'first accept resolves with the state summary');
    assert.equal(
      globalThis.__swsTestWasm.sessions.length,
      sessionsBefore + 1,
      're-entrant accept must not open a second engine',
    );
    assert.equal(store.importModalOpen.value, false);
    assert.equal(store.importedAssets.value.size, 1, 'BUILDER-5: hostile SVG excluded from the asset map');
    assert.ok(store.announcement.value.includes('Opened imported draft Imported'));
    assert.ok(store.announcement.value.includes('skipped'));
    assert.equal(store.importBusy.value, false);
  } finally {
    store.destroy();
  }
});

test('acceptImportDraft still rejects blocked drafts (contract preserved)', async () => {
  resetWasmState({ importResult: BLOCKED_RESULT });
  const store = createStore();
  try {
    await store.importStaticFiles({ sourceName: 's', files: [] });
    await assert.rejects(() => store.acceptImportDraft(), /import_blocked/);
    assert.equal(store.importBusy.value, false);
  } finally {
    store.destroy();
  }
});

// ---------------------------------------------------------------------------
// BUILDER-2 — rollback on failed commit
// ---------------------------------------------------------------------------

test('BUILDER-2: acceptImportDraft rolls asset state back when ir_json fails to parse', async () => {
  resetWasmState();
  const store = createStore();
  try {
    const prevMap = new Map([
      ['/assets/old.png', { src: '/assets/old.png', content_type: 'image/png', bytes_base64: 'iVBORw0KGgo=' }],
    ]);
    const prevManifest = { format: 'old-manifest' };
    store.importedAssets.value = prevMap;
    store.importedAssetManifest.value = prevManifest;
    store.importReview.value = {
      ok: true,
      ir_json: '{not-json',
      assets: okResult().assets,
      asset_manifest: { format: 'sws-asset-manifest-v1', total_bytes: 0, entries: [] },
      diagnostics: [],
      routes: [],
    };
    await assert.rejects(() => store.acceptImportDraft(), SyntaxError);
    assert.equal(store.importedAssets.value, prevMap, 'asset map restored by reference');
    assert.equal(store.importedAssetManifest.value, prevManifest, 'manifest restored by reference');
    assert.equal(store.importBusy.value, false);
  } finally {
    store.destroy();
  }
});

test('BUILDER-2: openLocalProject rolls asset state back when the bundled IR fails to load', async () => {
  resetWasmState({ upgradeThrows: new Error('load exploded') });
  const store = createStore();
  try {
    const prevMap = new Map([
      ['/assets/old.png', { src: '/assets/old.png', content_type: 'image/png', bytes_base64: 'iVBORw0KGgo=' }],
    ]);
    const prevManifest = { format: 'old-manifest' };
    store.importedAssets.value = prevMap;
    store.importedAssetManifest.value = prevManifest;
    const bundle = JSON.stringify({
      format: 'sws-local-project-v1',
      ir: { schema_version: 1, slug: 'bundled' },
      asset_manifest: { format: 'sws-asset-manifest-v1', total_bytes: 0, entries: [] },
      assets: [],
    });
    await assert.rejects(
      () => store.openLocalProject(bundle, { fileName: 'bundle.sws-project.json' }),
      /load exploded/,
    );
    assert.equal(store.importedAssets.value, prevMap);
    assert.equal(store.importedAssetManifest.value, prevManifest);
  } finally {
    store.destroy();
  }
});