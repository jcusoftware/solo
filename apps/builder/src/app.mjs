// Preact + Signals visual builder shell over StudioEngine, CanvasHost,
// studio-client LocalFileAdapter, and schema-driven inspector-kit (#77).
// Strictly zero vertical/pack-specific logic lives in this shell.
import { h } from 'preact';
import { signal, effect } from '@preact/signals';
import { useEffect, useRef } from 'preact/hooks';
import {
  IMPORT_LIMITS,
  StudioEngine,
} from '../../../packages/@solo-website-system/studio-engine/src/index.mjs';
import { CanvasHost } from '../../../packages/@solo-website-system/canvas-bridge/src/host.mjs';
import {
  LocalFileAdapter,
  createPersistenceStateMachine,
  parseLocalProject,
  saveProjectDirectory,
  serializeLocalProject,
} from '../../../packages/@solo-website-system/studio-client/src/index.mjs';
import {
  DiagnosticsPanel,
  FormBuilderPanel,
  ImportReviewPanel,
  LayerTree,
  MediaLibraryPanel,
  PagesNavPanel,
  SchemaForm,
  SeoPanel,
  TokenEditor,
} from '../../../packages/@solo-website-system/inspector-kit/src/index.mjs';
import { SelectionOverlay } from './selection-overlay.mjs';
import {
  buildAssetMap,
  rewriteDeltaForCanvas,
  rewriteHtmlWithAssetMap,
  rewriteSnapshotForCanvas,
} from './asset-rewrite.mjs';

const DEFAULT_SAMPLE_IR = JSON.stringify({
  schema_version: 1,
  slug: 'starter-site',
  name: 'Starter Site',
  locale: 'en-US',
  base_url: 'https://starter-site.example',
  tokens: {
    colors: {
      bg: '#FAF8F5',
      text: '#1F2937',
      surface: '#FFFFFF',
      accent: '#0F4C81',
      'on-accent': '#FFFFFF',
    },
    fonts: {
      body: 'system-ui, sans-serif',
      heading: 'Georgia, serif',
    },
    contrast_pairs: [
      { foreground: 'text', background: 'bg', min_ratio: 4.5, usage: 'Body text' },
      { foreground: 'on-accent', background: 'accent', min_ratio: 4.5, usage: 'Primary buttons' },
    ],
  },
  styles: [
    {
      id: 'base-body',
      selector: 'body',
      declarations: {
        margin: '0',
        padding: '2rem',
        'font-family': 'var(--font-body)',
        background: 'var(--bg)',
        color: 'var(--text)',
      },
    },
  ],
  pages: [
    {
      id: 'index',
      route: { kind: 'static', path: '/' },
      title: 'Starter Site',
      body: [
        {
          type: 'element',
          tag: 'main',
          attrs: { id: 'main', tabindex: '-1' },
          children: [
            {
              type: 'element',
              tag: 'section',
              classes: ['hero'],
              children: [
                {
                  type: 'element',
                  tag: 'h1',
                  children: [{ type: 'text', value: 'Welcome to Starter Site' }],
                },
                {
                  type: 'element',
                  tag: 'p',
                  children: [{ type: 'text', value: 'Open any local SWS IR file or edit tokens and sections.' }],
                },
              ],
            },
          ],
        },
      ],
    },
  ],
  seo: { sitemap_routes: ['/'] },
});

function statusBadgeClass(snapshot) {
  if (!snapshot) return 'sws-status-pill';
  if (snapshot.status === 'local-clean' || snapshot.status === 'studio-synced') {
    return 'sws-status-pill sws-status-clean';
  }
  if (snapshot.status === 'local-dirty' || snapshot.status === 'studio-queued') {
    return 'sws-status-pill sws-status-dirty';
  }
  if (snapshot.status === 'error' || snapshot.status === 'studio-conflict') {
    return 'sws-status-pill sws-status-error';
  }
  return 'sws-status-pill';
}

export function createBuilderStore({
  wasmUrl = '/wasm/sws_wasm.js',
  canvasOrigin = typeof window !== 'undefined' ? window.location.origin : 'http://127.0.0.1:8787',
} = {}) {
  const persistenceMachine = createPersistenceStateMachine('local');
  const fileAdapter = new LocalFileAdapter({ stateMachine: persistenceMachine });

  const stateSummary = signal(null);
  const outline = signal(null);
  const selection = signal(null);
  const selectionGeometry = signal(null);
  const tokens = signal({ colors: {}, fonts: {} });
  const contrast = signal([]);
  const compilerDiagnostics = signal([]);
  const pluginDiagnostics = signal([]);
  const irErrors = signal([]);
  const validDoc = signal(true);
  const packDescriptors = signal([]);
  const bundledFonts = signal([]);
  const starters = signal([]);
  const mediaState = signal({ media: {}, total_bytes: 0, max_asset_bytes: 1048576, max_site_bytes: 52428800 });
  const seoState = signal({
    seo: {
      title_template: null,
      default_description: null,
      robots_allow: [],
      robots_disallow: [],
      sitemap_routes: [],
      redirects: [],
    },
    pages: [],
  });
  const formsState = signal({
    forms: {},
    placements: [],
    max_fields: 32,
    max_body_bytes: 16384,
    max_field_chars: 8000,
  });
  const viewportPreset = signal('desktop');
  const data = signal({});
  const persistence = signal(persistenceMachine.snapshot());
  const activeTab = signal('content');
  const announcement = signal('Builder ready.');
  const exportPreview = signal(null);
  const loading = signal(true);
  const loadError = signal(null);
  const importedAssets = signal(new Map());
  const importedAssetManifest = signal(null);
  const importReview = signal(null);
  const importDraftPreviews = signal({});
  const importModalOpen = signal(false);
  const importBusy = signal(false);
  const importError = signal(null);

  // BUILDER-1/BUILDER-4 import lifecycle guards. `importGeneration` lets only
  // the latest in-flight import own review/busy state; `importDismissEpoch`
  // bumps whenever the import dialog is dismissed while an import is busy (via
  // any path: Close button, Escape, or the e2e `closeImportModal` hook writing
  // the signal directly) so a completing import never re-opens a dialog the
  // user dismissed mid-flight.
  let importGeneration = 0;
  let importDismissEpoch = 0;
  let lastImportModalOpen = importModalOpen.value;
  const importDismissWatcher = effect(() => {
    const open = importModalOpen.value;
    if (lastImportModalOpen && !open && importBusy.value) {
      importDismissEpoch += 1;
    }
    lastImportModalOpen = open;
  });

  persistenceMachine.subscribe((snap) => {
    persistence.value = snap;
  });

  function buildDraftPreviewsFromImport(wasm, result, onSkip) {
    if (!result?.ok || !result?.ir_json) return {};
    const map = buildAssetMap(result.assets, { onSkip });
    const esc = (s) =>
      String(s || '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
    const tmp = StudioEngine.open(wasm, result.ir_json, { autoUpgrade: true });
    try {
      const tmpOutline = tmp.getOutline();
      const out = {};
      for (const page of tmpOutline.pages || []) {
        const routePath = page.route?.path || '/';
        const snap = tmp.renderPreviewPage(page.id);
        const body = rewriteHtmlWithAssetMap(snap.body_html || '', map);
        out[routePath] = `<!doctype html><html lang="${esc(snap.lang || 'en')}"><head><meta charset="utf-8"><title>${esc(snap.title || routePath)}</title><style>${snap.base_css || ''}\n${snap.token_css || ''}</style></head><body>${body}</body></html>`;
      }
      return out;
    } finally {
      tmp.close();
    }
  }

  let wasmModule = null;
  let engine = null;
  let canvasHost = null;
  let iframeEl = null;
  let activeMeasureUid = null;

  function measureUidForSelection(sel) {
    const node = sel?.node;
    if (!node) return null;
    if (node.kind === 'text' && node.parent_uid) return node.parent_uid;
    return node.uid || sel.selected_uid || null;
  }

  async function ensureWasm() {
    if (wasmModule) return wasmModule;
    const mod = await import(wasmUrl);
    if (typeof mod.default === 'function') {
      await mod.default();
    }
    wasmModule = mod;
    return mod;
  }

  function syncProjectionsFromEngine() {
    if (!engine) return;
    stateSummary.value = engine.getStateSummary();
    outline.value = engine.getOutline();
    selection.value = engine.getSelection();
    const tProj = engine.getTokens();
    tokens.value = tProj.tokens;
    contrast.value = tProj.contrast || [];
    const dProj = engine.getDiagnostics();
    compilerDiagnostics.value = dProj.diagnostics || [];
    pluginDiagnostics.value = dProj.plugin_diagnostics || [];
    irErrors.value = dProj.ir_errors || [];
    validDoc.value = Boolean(dProj.valid);
    packDescriptors.value = engine.getPackDescriptors();
    bundledFonts.value = typeof engine.getBundledFonts === 'function' ? engine.getBundledFonts() : [];
    starters.value = typeof engine.listStarters === 'function' ? engine.listStarters() : [];
    mediaState.value = typeof engine.getMedia === 'function' ? engine.getMedia() : mediaState.value;
    seoState.value = typeof engine.getSeo === 'function' ? engine.getSeo() : seoState.value;
    formsState.value = typeof engine.getForms === 'function' ? engine.getForms() : formsState.value;
    data.value = engine.getData();
  }

  async function syncCanvasSnapshot() {
    if (!engine || !iframeEl || !canvasHost) return;
    if (!canvasHost.isConnected) {
      await canvasHost.mount(iframeEl, canvasOrigin);
    }
    const snap = engine.renderPreviewPage(stateSummary.value?.active_page_id || null);
    await canvasHost.mountPage(rewriteSnapshotForCanvas(snap, importedAssets.value));
  }

  async function applyPostMutation(res, message = 'Updated document') {
    if (!engine) return res;
    persistenceMachine.markDirty();
    syncProjectionsFromEngine();
    if (res?.diagnostics) compilerDiagnostics.value = res.diagnostics;
    if (res?.plugin_diagnostics) pluginDiagnostics.value = res.plugin_diagnostics;
    if (res?.contrast) contrast.value = res.contrast;

    if (canvasHost?.isConnected && res?.preview_delta) {
      await canvasHost.applyDelta(rewriteDeltaForCanvas(res.preview_delta, importedAssets.value));
      const mUid = measureUidForSelection(selection.value);
      activeMeasureUid = mUid;
      if (mUid) {
        const g = await canvasHost.requestGeometry(mUid);
        selectionGeometry.value = g;
      } else {
        selectionGeometry.value = null;
      }
    }
    announcement.value = message;
    return res;
  }

  async function loadIrJson(
    irJson,
    { fileName = 'site.sws.json', dirty = false, preserveImportedAssets = false } = {},
  ) {
    if (!preserveImportedAssets) {
      importedAssets.value = new Map();
      importedAssetManifest.value = null;
    }
    loading.value = true;
    loadError.value = null;
    try {
      const wasm = await ensureWasm();
      if (engine && !engine.isClosed) {
        engine.close();
      }
      engine = StudioEngine.open(wasm, irJson, { autoUpgrade: true });
      fileAdapter.openText(engine.exportIr(), { fileName, dirty });
      selectionGeometry.value = null;
      syncProjectionsFromEngine();
      if (packDescriptors.value.length === 0 && activeTab.value === 'content') {
        activeTab.value = 'design';
      } else if (packDescriptors.value.length > 0 && activeTab.value !== 'content') {
        activeTab.value = 'content';
      }
      await syncCanvasSnapshot();
      loading.value = false;
      announcement.value = `Loaded ${fileName}`;
      return stateSummary.value;
    } catch (err) {
      loading.value = false;
      loadError.value = err instanceof Error ? err.message : String(err);
      persistenceMachine.markError(loadError.value);
      throw err;
    }
  }

  async function init(iframe) {
    iframeEl = iframe;
    if (!canvasHost) {
      canvasHost = new CanvasHost();
      canvasHost.onSelect(async (msg) => {
        if (!engine || !msg?.uid) return;
        try {
          const sel = engine.select(msg.uid);
          selection.value = sel;
          stateSummary.value = engine.getStateSummary();
          const mUid = measureUidForSelection(sel);
          activeMeasureUid = mUid;
          if (mUid) {
            const g = await canvasHost.requestGeometry(mUid);
            selectionGeometry.value = g;
          }
        } catch {
          // Ignore stale clicks during rapid swaps.
        }
      });
      canvasHost.onGeometry((msg) => {
        if (msg?.uid && (msg.uid === activeMeasureUid || msg.uid === stateSummary.value?.selected_uid)) {
          selectionGeometry.value = msg;
        }
      });
    }
    if (!engine) {
      await loadIrJson(DEFAULT_SAMPLE_IR, { fileName: 'starter-site.sws.json', dirty: false });
    } else {
      await syncCanvasSnapshot();
    }
  }

  async function createFromStarter(starterId) {
    if (!engine) return null;
    const starterIr = engine.getStarterIr(starterId);
    return loadIrJson(starterIr, { fileName: `${starterId}.sws.json`, dirty: false });
  }

  async function selectPage(pageId) {
    if (!engine) return;
    const snap = engine.renderPreviewPage(pageId);
    stateSummary.value = engine.getStateSummary();
    outline.value = engine.getOutline(pageId);
    selectionGeometry.value = null;
    if (canvasHost?.isConnected) {
      await canvasHost.mountPage(rewriteSnapshotForCanvas(snap, importedAssets.value));
    }
    announcement.value = `Switched to page ${pageId}`;
  }

  async function selectNode(uid) {
    if (!engine) return;
    const sel = engine.select(uid);
    selection.value = sel;
    stateSummary.value = engine.getStateSummary();
    const mUid = measureUidForSelection(sel);
    activeMeasureUid = mUid;
    if (canvasHost?.isConnected && mUid) {
      await canvasHost.setSelection(mUid);
      selectionGeometry.value = await canvasHost.requestGeometry(mUid);
    }
  }

  async function clearSelection() {
    if (!engine) return;
    activeMeasureUid = null;
    selection.value = engine.clearSelection();
    stateSummary.value = engine.getStateSummary();
    selectionGeometry.value = null;
    if (canvasHost?.isConnected) {
      await canvasHost.setSelection(null);
    }
  }

  async function setDataValue(key, value) {
    if (!engine) return;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Update ${key}`,
      commands: [{ op: 'set_data_value', key, value }],
    });
    return applyPostMutation(res, `Updated ${key}`);
  }

  async function applyQuickFix(fix) {
    if (!engine || !fix) return;
    const res = engine.applyQuickFix(fix);
    return applyPostMutation(res, `Applied fix: ${fix.title}`);
  }

  async function scrubTokens(overrides) {
    if (!engine) return null;
    const res = await engine.scrubTokens(overrides, (r) => {
      contrast.value = r.contrast || [];
      compilerDiagnostics.value = r.diagnostics || [];
      tokens.value = engine.getTokens().tokens;
      stateSummary.value = engine.getStateSummary();
      if (canvasHost?.isConnected && r.token_css) {
        canvasHost.applyTokenCss(r.token_css).catch(() => {});
      }
    });
    return res;
  }

  async function commitTokens() {
    if (!engine) return null;
    const res = await engine.commitTokenScrub({ label: 'Update design tokens' });
    if (res?.changed) {
      return applyPostMutation(res, 'Committed design tokens');
    }
    syncProjectionsFromEngine();
    return res;
  }

  async function cancelTokens() {
    if (!engine) return null;
    const res = engine.cancelTokenScrub();
    syncProjectionsFromEngine();
    if (canvasHost?.isConnected && res.token_css) {
      await canvasHost.applyTokenCss(res.token_css);
    }
    return res;
  }

  function nextFreeUid(prefix) {
    const used = new Set();
    const walk = (nodes) => {
      for (const n of nodes || []) {
        if (n.uid) used.add(n.uid);
        walk(n.children);
      }
    };
    walk(outline.value?.nodes);
    let idx = 1;
    while (used.has(`${prefix}-${idx}`)) idx += 1;
    return `${prefix}-${idx}`;
  }

  function findMainContainer() {
    const pageId = stateSummary.value?.active_page_id || 'index';
    const stack = [...(outline.value?.nodes || [])];
    while (stack.length > 0) {
      const n = stack.shift();
      if (n.tag === 'main' && n.uid) {
        return { kind: 'node', uid: n.uid };
      }
      if (n.children) stack.unshift(...n.children);
    }
    return { kind: 'page_body', page_id: pageId };
  }

  async function upsertMediaAsset(asset) {
    if (!engine || !asset) return;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Save media ${asset.id}`,
      commands: [{ op: 'upsert_media_asset', asset }],
    });
    return applyPostMutation(res, `Saved media asset ${asset.id}`);
  }

  async function removeMediaAsset(id) {
    if (!engine || !id) return;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Remove media ${id}`,
      commands: [{ op: 'remove_media_asset', id }],
    });
    return applyPostMutation(res, `Removed media asset ${id}`);
  }

  async function insertMediaIntoPage(asset) {
    if (!engine || !asset) return;
    const uid = nextFreeUid(`img-${asset.id.slice(0, 20).replace(/[^a-z0-9._-]/g, '-')}`);
    const container = findMainContainer();
    const res = engine.dispatchBatch({
      version: 1,
      label: `Insert image ${asset.id}`,
      commands: [
        {
          op: 'insert_node',
          container,
          node: {
            uid,
            type: 'element',
            tag: 'img',
            attrs: { src: `media:${asset.id}` },
          },
        },
      ],
    });
    return applyPostMutation(res, `Inserted image ${asset.id}`);
  }

  async function setFontToken(slot, stack) {
    if (!engine) return;
    const clean = stack.trim();
    const cmd =
      clean || slot === 'body'
        ? { op: 'set_font_token', slot, stack: clean || 'system-ui, sans-serif' }
        : { op: 'clear_font_token', slot };
    const res = engine.dispatchBatch({
      version: 1,
      label: `Update ${slot} font`,
      commands: [cmd],
    });
    return applyPostMutation(res, `Updated ${slot} font stack`);
  }

  async function setViewportPreset(preset) {
    viewportPreset.value = preset;
    announcement.value = `Preview viewport set to ${preset}`;
    if (canvasHost?.isConnected && activeMeasureUid) {
      setTimeout(() => {
        canvasHost
          .requestGeometry(activeMeasureUid)
          .then((g) => {
            selectionGeometry.value = g;
          })
          .catch(() => {});
      }, 30);
    }
  }

  function makePageSkeleton(id, title, path) {
    const safePrefix = id.toLowerCase().replace(/[^a-z0-9._-]/g, '-').replace(/^[^a-z0-9]+/, '') || 'page';
    const uid = (suffix) => `${safePrefix}.${suffix}`.slice(0, 64);
    const siteName = stateSummary.value?.name || 'Site';
    return {
      id,
      route: { kind: 'static', path },
      title,
      description: `${title} — ${siteName}.`,
      canonical: null,
      noindex: false,
      is_not_found: false,
      body: [
        {
          uid: uid('skip'),
          type: 'element',
          tag: 'a',
          classes: ['skip-link'],
          attrs: { href: '#main' },
          children: [{ uid: uid('skip-t'), type: 'text', value: 'Skip to main content' }],
        },
        {
          uid: uid('hdr'),
          type: 'element',
          tag: 'header',
          children: [
            {
              uid: uid('brand'),
              type: 'element',
              tag: 'p',
              children: [{ uid: uid('brand-t'), type: 'text', value: siteName }],
            },
            {
              uid: uid('nav'),
              type: 'element',
              tag: 'nav',
              attrs: { 'aria-label': 'Primary' },
              children: [
                {
                  uid: uid('nav-home'),
                  type: 'element',
                  tag: 'a',
                  attrs: { href: '/' },
                  children: [{ uid: uid('nav-home-t'), type: 'text', value: 'Home' }],
                },
              ],
            },
          ],
        },
        {
          uid: uid('main'),
          type: 'element',
          tag: 'main',
          attrs: { id: 'main', tabindex: '-1' },
          children: [
            {
              uid: uid('sec'),
              type: 'element',
              tag: 'section',
              children: [
                {
                  uid: uid('h1'),
                  type: 'element',
                  tag: 'h1',
                  children: [{ uid: uid('h1-t'), type: 'text', value: title }],
                },
                {
                  uid: uid('p'),
                  type: 'element',
                  tag: 'p',
                  children: [{ uid: uid('p-t'), type: 'text', value: `Content for ${title}.` }],
                },
              ],
            },
          ],
        },
        {
          uid: uid('ftr'),
          type: 'element',
          tag: 'footer',
          children: [{ uid: uid('ftr-t'), type: 'text', value: siteName }],
        },
      ],
    };
  }

  async function createPage({ id, title, path }) {
    if (!engine) return null;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Create page ${id}`,
      commands: [{ op: 'insert_page', page: makePageSkeleton(id, title, path) }],
    });
    await applyPostMutation(res, `Created page ${id}`);
    return selectPage(id);
  }

  async function renamePage({ id, new_id, title, path }) {
    if (!engine) return null;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Rename page ${id}`,
      commands: [
        {
          op: 'rename_page',
          id,
          new_id,
          title,
          route: { kind: 'static', path },
        },
      ],
    });
    return applyPostMutation(res, `Renamed page to ${new_id}`);
  }

  async function movePage(id, index) {
    if (!engine) return null;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Reorder page ${id}`,
      commands: [{ op: 'move_page', id, index }],
    });
    return applyPostMutation(res, `Moved page ${id} to position ${index + 1}`);
  }

  async function removePage(id) {
    if (!engine) return null;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Delete page ${id}`,
      commands: [{ op: 'remove_page', id }],
    });
    return applyPostMutation(res, `Removed page ${id}`);
  }

  async function addNavLink({ headerUid, navUid, label, href }) {
    if (!engine) return null;
    const linkUid = nextFreeUid('navlink');
    const textUid = `${linkUid}-t`;
    const linkNode = {
      uid: linkUid,
      type: 'element',
      tag: 'a',
      attrs: { href },
      children: [{ uid: textUid, type: 'text', value: label }],
    };
    let cmd;
    if (navUid) {
      cmd = {
        op: 'insert_node',
        container: { kind: 'node', uid: navUid, slot: 'children' },
        node: linkNode,
      };
    } else if (headerUid) {
      cmd = {
        op: 'insert_node',
        container: { kind: 'node', uid: headerUid, slot: 'children' },
        node: {
          uid: nextFreeUid('primary-nav'),
          type: 'element',
          tag: 'nav',
          attrs: { 'aria-label': 'Primary' },
          children: [linkNode],
        },
      };
    } else {
      const pageId = stateSummary.value?.active_page_id || 'index';
      cmd = {
        op: 'insert_node',
        container: { kind: 'page_body', page_id: pageId },
        index: 0,
        node: {
          uid: nextFreeUid('primary-nav'),
          type: 'element',
          tag: 'nav',
          attrs: { 'aria-label': 'Primary' },
          children: [linkNode],
        },
      };
    }
    const res = engine.dispatchBatch({
      version: 1,
      label: `Add nav link ${label}`,
      commands: [cmd],
    });
    return applyPostMutation(res, `Added navigation link ${label}`);
  }

  async function updateNavLink({ link, label, href }) {
    if (!engine || !link) return null;
    const commands = [
      { op: 'set_attr', uid: link.uid, attr: 'href', value: href },
    ];
    if (link.text_uid) {
      commands.push({ op: 'set_text', uid: link.text_uid, value: label });
    } else {
      commands.push({
        op: 'insert_node',
        container: { kind: 'node', uid: link.uid, slot: 'children' },
        node: { uid: nextFreeUid('navtxt'), type: 'text', value: label },
      });
    }
    const res = engine.dispatchBatch({
      version: 1,
      label: `Update nav link ${label}`,
      commands,
    });
    return applyPostMutation(res, `Updated navigation link ${label}`);
  }

  async function removeNavLink(uid) {
    if (!engine || !uid) return null;
    const res = engine.dispatchBatch({
      version: 1,
      label: 'Remove nav link',
      commands: [{ op: 'remove_node', uid }],
    });
    return applyPostMutation(res, 'Removed navigation link');
  }

  async function setPageSeo({ id, title, description, canonical, noindex, open_graph }) {
    if (!engine) return null;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Update SEO for ${id}`,
      commands: [
        {
          op: 'set_page_seo',
          id,
          title,
          description,
          canonical,
          noindex,
          open_graph,
        },
      ],
    });
    return applyPostMutation(res, `Saved SEO metadata for ${id}`);
  }

  async function setSiteSeo(seo) {
    if (!engine) return null;
    const res = engine.dispatchBatch({
      version: 1,
      label: 'Update site SEO and redirects',
      commands: [{ op: 'set_site_seo', seo }],
    });
    return applyPostMutation(res, 'Saved site SEO settings');
  }

  function makeUniqueDomId(baseId) {
    const usedIds = new Set();
    const walk = (nodes) => {
      for (const n of nodes || []) {
        if (n.id) usedIds.add(n.id);
        walk(n.children);
      }
    };
    walk(outline.value?.nodes);
    if (!usedIds.has(baseId)) return baseId;
    let idx = 2;
    while (usedIds.has(`${baseId}-${idx}`)) idx += 1;
    return `${baseId}-${idx}`;
  }

  async function upsertFormSchema(form) {
    if (!engine || !form) return null;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Save form ${form.id}`,
      commands: [{ op: 'upsert_form_schema', form }],
    });
    return applyPostMutation(res, `Saved form ${form.id}`);
  }

  async function removeFormSchema(id) {
    if (!engine || !id) return null;
    const res = engine.dispatchBatch({
      version: 1,
      label: `Delete form ${id}`,
      commands: [{ op: 'remove_form_schema', id }],
    });
    return applyPostMutation(res, `Removed form ${id}`);
  }

  async function insertFormBlock(formId) {
    if (!engine || !formId) return null;
    const clean = formId.replace(/[^a-z0-9_-]/g, '-');
    const secDomId = makeUniqueDomId(`form-${clean}`);
    const headingDomId = `${secDomId}-heading`;
    const formDomId = makeUniqueDomId(`${clean}-form`);
    const secUid = nextFreeUid(`sec-form-${clean}`.slice(0, 28));
    const headingUid = `${secUid}-h`.slice(0, 64);
    const headingTextUid = `${secUid}-ht`.slice(0, 64);
    const formUid = `${secUid}-f`.slice(0, 64);
    const title = formId === 'newsletter'
      ? 'Newsletter'
      : formId.replace(/[-_]+/g, ' ').replace(/\b\w/g, (c) => c.toUpperCase());
    const container = findMainContainer();
    const res = engine.dispatchBatch({
      version: 1,
      label: `Insert form ${formId}`,
      commands: [
        {
          op: 'insert_node',
          container,
          node: {
            uid: secUid,
            type: 'element',
            tag: 'section',
            id: secDomId,
            classes: ['card'],
            attrs: { 'aria-labelledby': headingDomId },
            children: [
              {
                uid: headingUid,
                type: 'element',
                tag: 'h2',
                id: headingDomId,
                children: [{ uid: headingTextUid, type: 'text', value: title }],
              },
              {
                uid: formUid,
                type: 'element',
                tag: 'form',
                id: formDomId,
                attrs: { 'data-form-id': formId },
                children: [],
              },
            ],
          },
        },
      ],
    });
    return applyPostMutation(res, `Inserted form block ${formId}`);
  }

  async function moveNodeByOffset(uid, targetIndex) {
    if (!engine) return;
    const sel = engine.select(uid);
    const node = sel?.node;
    if (!node || !node.container) return;
    const res = engine.dispatchBatch({
      version: 1,
      label: 'Reorder element',
      commands: [{ op: 'move_node', uid, target: node.container, index: targetIndex }],
    });
    return applyPostMutation(res, `Moved ${node.tag || 'element'} to position ${targetIndex + 1}`);
  }

  async function setSelectedText(text) {
    const node = selection.value?.node;
    if (!engine || !node) return;
    const res = engine.dispatchBatch({
      version: 1,
      label: 'Edit text',
      commands: [{ op: 'set_text', uid: node.uid, value: text }],
    });
    return applyPostMutation(res, 'Updated node text');
  }

  async function setSelectedClasses(classesCsv) {
    const node = selection.value?.node;
    if (!engine || !node) return;
    const classes = classesCsv
      .split(/\s+/)
      .map((s) => s.trim())
      .filter(Boolean);
    const res = engine.dispatchBatch({
      version: 1,
      label: 'Update classes',
      commands: [{ op: 'set_classes', uid: node.uid, classes }],
    });
    return applyPostMutation(res, 'Updated element classes');
  }

  async function undo() {
    if (!engine) return null;
    const res = engine.undo();
    if (res?.changed) {
      return applyPostMutation(res, 'Undid last edit');
    }
    return res;
  }

  async function redo() {
    if (!engine) return null;
    const res = engine.redo();
    if (res?.changed) {
      return applyPostMutation(res, 'Redid edit');
    }
    return res;
  }

  async function saveLocal(opts = {}) {
    if (!engine) return null;
    const irText = engine.exportIr();
    const res = await fileAdapter.save(irText, opts);
    announcement.value = `Saved ${res.fileName}`;
    return res;
  }

  function describeImportError(err) {
    // wasm failures surface as thrown non-Error JsValues (F-02); normalize to a
    // clean single-line message for the accessible importError region.
    return err instanceof Error ? err.message : String(err);
  }

  // BUILDER-5 diagnostic suffix: non-conforming imported assets are skipped
  // (fail closed) and surfaced through the existing aria-live announcement.
  function skippedNote(skippedAssets) {
    return skippedAssets.length
      ? `; ${skippedAssets.length} non-conforming asset(s) skipped`
      : '';
  }

  async function importStaticFiles({ sourceName = 'static-site', files = [] } = {}) {
    const generation = ++importGeneration;
    const dismissalEpoch = importDismissEpoch;
    importBusy.value = true;
    // F-02: clear the prior review draft + error at the START of every import
    // so a throw can never leave a stale accept-able draft behind.
    importReview.value = null;
    importDraftPreviews.value = {};
    importError.value = null;
    try {
      const wasm = await ensureWasm();
      const result = StudioEngine.importStaticFiles(wasm, { sourceName, files });
      if (generation !== importGeneration) return result; // superseded by a newer import
      importReview.value = result;
      const skippedAssets = [];
      importDraftPreviews.value = buildDraftPreviewsFromImport(wasm, result, (asset) =>
        skippedAssets.push(asset),
      );
      if (importDismissEpoch === dismissalEpoch) {
        importModalOpen.value = true;
      }
      announcement.value = result.ok
        ? `Imported preview ready (${result.routes.length} route(s))${skippedNote(skippedAssets)}`
        : 'Import blocked by errors';
      return result;
    } catch (err) {
      if (generation === importGeneration) {
        importError.value = describeImportError(err);
        if (importDismissEpoch === dismissalEpoch) {
          importModalOpen.value = true;
        }
        announcement.value = `Import failed: ${importError.value}`;
      }
      throw err;
    } finally {
      // BUILDER-4: only the latest in-flight import clears the busy flag.
      if (generation === importGeneration) {
        importBusy.value = false;
      }
    }
  }

  async function importStaticZip(sourceName, zipBytes) {
    const generation = ++importGeneration;
    const dismissalEpoch = importDismissEpoch;
    importBusy.value = true;
    importReview.value = null;
    importDraftPreviews.value = {};
    importError.value = null;
    try {
      const wasm = await ensureWasm();
      const result = StudioEngine.importStaticZip(wasm, sourceName, zipBytes);
      if (generation !== importGeneration) return result;
      importReview.value = result;
      const skippedAssets = [];
      importDraftPreviews.value = buildDraftPreviewsFromImport(wasm, result, (asset) =>
        skippedAssets.push(asset),
      );
      if (importDismissEpoch === dismissalEpoch) {
        importModalOpen.value = true;
      }
      announcement.value = result.ok
        ? `Imported ZIP preview ready (${result.routes.length} route(s))${skippedNote(skippedAssets)}`
        : 'Import blocked by errors';
      return result;
    } catch (err) {
      if (generation === importGeneration) {
        importError.value = describeImportError(err);
        if (importDismissEpoch === dismissalEpoch) {
          importModalOpen.value = true;
        }
        announcement.value = `Import failed: ${importError.value}`;
      }
      throw err;
    } finally {
      if (generation === importGeneration) {
        importBusy.value = false;
      }
    }
  }

  async function acceptImportDraft({ dirty = true } = {}) {
    const result = importReview.value;
    if (!result?.ok || !result?.ir_json) {
      throw new Error('import_blocked: cannot open blocked import draft in Builder');
    }
    const blocking = (result.diagnostics || []).filter((d) => d.severity === 'error');
    if (blocking.length > 0) {
      throw new Error(`import_blocked: ${blocking.length} blocking error(s) remain`);
    }
    // BUILDER-4: re-entry guard — a second accept while one is in flight is a
    // no-op instead of racing two engine opens.
    if (importBusy.value) return null;
    importBusy.value = true;
    // BUILDER-2: snapshot prior asset state so a failed parse/load rolls back
    // instead of leaving imported assets pointing at a draft that never opened.
    const prevAssets = importedAssets.value;
    const prevManifest = importedAssetManifest.value;
    try {
      const skippedAssets = [];
      importedAssets.value = buildAssetMap(result.assets, { onSkip: (asset) => skippedAssets.push(asset) });
      importedAssetManifest.value = result.asset_manifest || null;
      const parsedIr = JSON.parse(result.ir_json);
      const fileName = `${parsedIr.slug || 'imported-site'}.sws-project.json`;
      const summary = await loadIrJson(result.ir_json, {
        fileName,
        dirty,
        preserveImportedAssets: true,
      });
      if (importReview.value === result) {
        importModalOpen.value = false;
      }
      announcement.value = `Opened imported draft ${parsedIr.name || parsedIr.slug || 'site'}${skippedNote(skippedAssets)}`;
      return summary;
    } catch (err) {
      importedAssets.value = prevAssets;
      importedAssetManifest.value = prevManifest;
      throw err;
    } finally {
      importBusy.value = false;
    }
  }

  async function openLocalProject(text, { fileName = 'site.sws-project.json' } = {}) {
    const parsed = await parseLocalProject(text);
    if (parsed.format === 'sws-local-project-v1') {
      // BUILDER-2: roll back asset state if the bundled IR fails to load.
      const prevAssets = importedAssets.value;
      const prevManifest = importedAssetManifest.value;
      try {
        importedAssets.value = buildAssetMap(parsed.assets);
        importedAssetManifest.value = parsed.assetManifest;
        return await loadIrJson(parsed.irJson, {
          fileName,
          dirty: false,
          preserveImportedAssets: true,
        });
      } catch (err) {
        importedAssets.value = prevAssets;
        importedAssetManifest.value = prevManifest;
        throw err;
      }
    }
    return loadIrJson(parsed.irJson, { fileName, dirty: false, preserveImportedAssets: false });
  }

  async function saveLocalProject(opts = {}) {
    if (!engine) return null;
    const irText = engine.exportIr();
    const assets = Array.from(importedAssets.value.values());
    if (assets.length > 0 || importedAssetManifest.value) {
      const slug = stateSummary.value?.slug || 'imported-site';
      const suggestedName = opts.suggestedName || `${slug}.sws-project.json`;
      if (typeof opts.fallbackSave === 'function' || typeof opts.directoryPicker === 'function') {
        const res = await saveProjectDirectory({
          irJson: irText,
          assetManifest: importedAssetManifest.value,
          assets,
          suggestedName,
          directoryPicker: opts.directoryPicker ?? null,
          fallbackSave: opts.fallbackSave ?? null,
        });
        persistenceMachine.markFileSaved({ fileName: res.fileName });
        announcement.value = `Saved ${res.fileName}`;
        return { ...res, snapshot: persistenceMachine.snapshot() };
      }
      const bundle = serializeLocalProject({
        irJson: irText,
        assetManifest: importedAssetManifest.value,
        assets,
      });
      const res = await fileAdapter.save(bundle, { ...opts, suggestedName });
      announcement.value = `Saved ${res.fileName}`;
      return res;
    }
    return saveLocal(opts);
  }

  function compileStaticSite() {
    if (!engine) return null;
    const out = engine.compileProduction();
    exportPreview.value = out;
    return out;
  }

  return {
    stateSummary,
    outline,
    selection,
    selectionGeometry,
    tokens,
    contrast,
    compilerDiagnostics,
    pluginDiagnostics,
    irErrors,
    validDoc,
    packDescriptors,
    bundledFonts,
    starters,
    mediaState,
    seoState,
    formsState,
    viewportPreset,
    data,
    persistence,
    activeTab,
    announcement,
    exportPreview,
    loading,
    loadError,
    importedAssets,
    importedAssetManifest,
    importReview,
    importDraftPreviews,
    importModalOpen,
    importBusy,
    importError,
    init,
    loadIrJson,
    importStaticFiles,
    importStaticZip,
    acceptImportDraft,
    openLocalProject,
    saveLocalProject,
    createFromStarter,
    selectPage,
    selectNode,
    clearSelection,
    setDataValue,
    applyQuickFix,
    scrubTokens,
    commitTokens,
    cancelTokens,
    setFontToken,
    upsertMediaAsset,
    removeMediaAsset,
    insertMediaIntoPage,
    setViewportPreset,
    createPage,
    renamePage,
    movePage,
    removePage,
    addNavLink,
    updateNavLink,
    removeNavLink,
    setPageSeo,
    setSiteSeo,
    upsertFormSchema,
    removeFormSchema,
    insertFormBlock,
    moveNodeByOffset,
    setSelectedText,
    setSelectedClasses,
    undo,
    redo,
    saveLocal,
    compileStaticSite,
    exportIr: () => (engine ? engine.exportIr() : ''),
    destroy: () => {
      importDismissWatcher();
      canvasHost?.destroy();
      engine?.close();
    },
  };
}

export function BuilderApp({ store }) {
  const iframeRef = useRef(null);
  const fileInputRef = useRef(null);
  const exportDialogRef = useRef(null);
  const starterDialogRef = useRef(null);
  const importDialogRef = useRef(null);

  useEffect(() => {
    if (iframeRef.current) {
      store.init(iframeRef.current).catch(() => {});
    }
    return () => store.destroy();
  }, [store]);

  useEffect(() => {
    const dlg = importDialogRef.current;
    if (!dlg) return;
    if (store.importModalOpen.value && !dlg.open) {
      dlg.showModal?.();
    } else if (!store.importModalOpen.value && dlg.open) {
      dlg.close?.();
    }
  }, [store.importModalOpen.value]);

  const snap = store.persistence.value;
  const summary = store.stateSummary.value;
  const selNode = store.selection.value?.node || null;
  const diagTotal =
    store.irErrors.value.length +
    store.compilerDiagnostics.value.length +
    store.pluginDiagnostics.value.length;

  function triggerDownload(filename, content, mimeType) {
    const blob = new Blob([content], { type: mimeType });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 500);
  }

  async function handleSaveClick() {
    try {
      await store.saveLocalProject({
        fallbackSave(text, suggestedName) {
          triggerDownload(suggestedName, text, 'application/json');
          return suggestedName;
        },
      });
    } catch {
      // User cancellation preserves Unsaved state cleanly.
    }
  }

  // F-02: a rejected selection surfaces a clean, accessible error WITHOUT
  // reading any bytes, and clears any stale accept-able draft first.
  function rejectImportSelection(message) {
    store.importReview.value = null;
    store.importDraftPreviews.value = {};
    store.importError.value = message;
    store.announcement.value = message;
  }

  async function handleFolderSelect(fileList) {
    if (store.importBusy.value) return; // panel inputs are disabled while busy; defensive
    const list = Array.from(fileList);
    // F-02: pre-read bounds check mirroring the Rust ImportLimits defaults
    // (crates/sws-import/src/input.rs). Reject before arrayBuffer() so
    // oversized input never becomes resident bytes.
    if (list.length > IMPORT_LIMITS.max_file_count) {
      rejectImportSelection(
        `Import rejected: ${list.length} files exceed the limit of ${IMPORT_LIMITS.max_file_count}.`,
      );
      return;
    }
    let totalBytes = 0;
    for (const f of list) {
      const rel = f.webkitRelativePath || f.name;
      if (f.size > IMPORT_LIMITS.max_file_bytes) {
        rejectImportSelection(
          `Import rejected: '${rel}' is ${f.size} bytes, exceeding the limit of ${IMPORT_LIMITS.max_file_bytes} bytes per file.`,
        );
        return;
      }
      totalBytes += f.size;
    }
    if (totalBytes > IMPORT_LIMITS.max_total_expanded_bytes) {
      rejectImportSelection(
        `Import rejected: ${totalBytes} total bytes exceed the limit of ${IMPORT_LIMITS.max_total_expanded_bytes}.`,
      );
      return;
    }
    const files = [];
    let sourceName = 'static-site';
    for (const f of list) {
      const rel = f.webkitRelativePath || f.name;
      if (!files.length && rel.includes('/')) {
        sourceName = rel.split('/')[0] || sourceName;
      }
      const bytes = new Uint8Array(await f.arrayBuffer());
      files.push({ path: rel, bytes });
    }
    try {
      await store.importStaticFiles({ sourceName, files });
    } catch (err) {
      // importStaticFiles already routed the message into store.importError;
      // this catch only covers handler-local failures (e.g. arrayBuffer).
      if (!store.importError.value) {
        store.importError.value = err instanceof Error ? err.message : String(err);
      }
    }
  }

  async function handleZipSelect(file) {
    if (store.importBusy.value) return;
    // F-02: pre-read archive bounds check (ImportLimits.max_archive_bytes).
    if (file.size > IMPORT_LIMITS.max_archive_bytes) {
      rejectImportSelection(
        `Import rejected: '${file.name}' is ${file.size} bytes, exceeding the archive limit of ${IMPORT_LIMITS.max_archive_bytes} bytes.`,
      );
      return;
    }
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      await store.importStaticZip(file.name, bytes);
    } catch (err) {
      if (!store.importError.value) {
        store.importError.value = err instanceof Error ? err.message : String(err);
      }
    }
  }

  function handleExportClick() {
    store.compileStaticSite();
    if (exportDialogRef.current && typeof exportDialogRef.current.showModal === 'function') {
      exportDialogRef.current.showModal();
    }
  }

  return h(
    'div',
    { class: 'sws-builder-shell' },
    h('a', { class: 'sws-skip-link', href: '#builder-main' }, 'Skip to canvas'),
    h(
      'header',
      { class: 'sws-topbar' },
      h(
        'div',
        { class: 'sws-brand-group' },
        h('h1', { class: 'sws-app-title' }, 'Solo Website Builder'),
        h('span', { class: statusBadgeClass(snap), 'data-testid': 'persistence-status' }, snap.label),
      ),
      h(
        'div',
        { class: 'sws-toolbar-actions', role: 'toolbar', 'aria-label': 'Document actions' },
        h('input', {
          ref: fileInputRef,
          type: 'file',
          accept: '.json,.sws.json,.sws-project.json',
          class: 'sws-sr-only',
          id: 'sws-open-file-input',
          'aria-label': 'Choose local IR or project JSON file',
          onChange: async (e) => {
            const file = e.currentTarget.files?.[0];
            if (file) {
              const text = await file.text();
              await store.openLocalProject(text, { fileName: file.name });
            }
          },
        }),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn',
            onClick: () => starterDialogRef.current?.showModal?.(),
          },
          'New from template',
        ),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn',
            'data-testid': 'open-import-modal-btn',
            onClick: () => {
              store.importModalOpen.value = true;
            },
          },
          'Import static site',
        ),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn',
            onClick: () => fileInputRef.current?.click(),
          },
          'Open file',
        ),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn sws-btn-primary',
            onClick: handleSaveClick,
          },
          'Save to file',
        ),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn',
            onClick: handleExportClick,
          },
          'Export site',
        ),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn',
            disabled: !summary?.history?.can_undo,
            onClick: () => store.undo(),
          },
          `Undo (${summary?.history?.undo_depth ?? 0})`,
        ),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn',
            disabled: !summary?.history?.can_redo,
            onClick: () => store.redo(),
          },
          `Redo (${summary?.history?.redo_depth ?? 0})`,
        ),
      ),
    ),
    h(
      'p',
      { class: 'sws-canvas-notice', role: 'note' },
      'Isolated preview canvas: third-party widgets and user scripts are not executed in the editor preview.',
    ),
    h(
      'div',
      { class: 'sws-workspace-grid' },
      h(
        'aside',
        { class: 'sws-rail sws-rail-left', 'aria-label': 'Document structure' },
        h(LayerTree, {
          outline: store.outline.value,
          selectedUid: summary?.selected_uid || null,
          onSelectPage: (pid) => store.selectPage(pid),
          onSelectNode: (uid) => store.selectNode(uid),
          onMoveNode: (mv) => store.moveNodeByOffset(mv.uid, mv.toIndex),
        }),
      ),
      h(
        'main',
        { id: 'builder-main', class: 'sws-canvas-main', tabindex: '-1' },
        store.loadError.value
          ? h('p', { class: 'sws-inline-diag sws-sev-error', role: 'alert' }, store.loadError.value)
          : null,
        h(
          'div',
          { class: 'sws-viewport-bar', role: 'toolbar', 'aria-label': 'Preview viewport width' },
          [
            { id: 'desktop', label: 'Desktop (100%)' },
            { id: 'laptop', label: 'Laptop (1024px)' },
            { id: 'tablet', label: 'Tablet (768px)' },
            { id: 'mobile', label: 'Mobile (375px)' },
          ].map((preset) =>
            h(
              'button',
              {
                key: preset.id,
                type: 'button',
                class:
                  store.viewportPreset.value === preset.id ? 'sws-btn sws-btn-primary' : 'sws-btn',
                'aria-pressed': store.viewportPreset.value === preset.id ? 'true' : 'false',
                onClick: () => store.setViewportPreset(preset.id),
              },
              preset.label,
            ),
          ),
        ),
        h(
          'div',
          { class: `sws-canvas-stage sws-vp-${store.viewportPreset.value}` },
          h('iframe', {
            ref: iframeRef,
            id: 'sws-preview-frame',
            class: 'sws-preview-frame',
            title: 'Isolated site preview canvas',
          }),
          h(SelectionOverlay, {
            geometry: store.selectionGeometry.value,
            selection: store.selection.value,
            onMoveUp: (node) => store.moveNodeByOffset(node.uid, Math.max(0, node.index - 1)),
            onMoveDown: (node) =>
              store.moveNodeByOffset(node.uid, Math.min(node.sibling_count - 1, node.index + 1)),
            onClear: () => store.clearSelection(),
          }),
        ),
      ),
      h(
        'aside',
        { class: 'sws-rail sws-rail-right', 'aria-label': 'Inspector and diagnostics' },
        h(
          'div',
          { class: 'sws-tablist', role: 'tablist', 'aria-label': 'Inspector panels' },
          [
            { id: 'content', label: 'Content' },
            { id: 'design', label: 'Design' },
            { id: 'pages', label: 'Pages' },
            { id: 'seo', label: 'SEO' },
            { id: 'forms', label: 'Forms' },
            { id: 'media', label: 'Media' },
            { id: 'node', label: 'Node' },
            { id: 'diagnostics', label: `Checks (${diagTotal})` },
          ].map((tab) =>
            h(
              'button',
              {
                key: tab.id,
                id: `sws-tab-${tab.id}`,
                type: 'button',
                role: 'tab',
                'aria-selected': store.activeTab.value === tab.id ? 'true' : 'false',
                'aria-controls': `sws-panel-${tab.id}`,
                class:
                  store.activeTab.value === tab.id ? 'sws-tab sws-tab-active' : 'sws-tab',
                onClick: () => {
                  store.activeTab.value = tab.id;
                },
              },
              tab.label,
            ),
          ),
        ),
        h(
          'div',
          {
            id: `sws-panel-${store.activeTab.value}`,
            role: 'tabpanel',
            'aria-labelledby': `sws-tab-${store.activeTab.value}`,
            class: 'sws-tabpanel',
          },
          store.activeTab.value === 'content'
            ? h(SchemaForm, {
                descriptors: store.packDescriptors.value,
                data: store.data.value,
                diagnostics: store.pluginDiagnostics.value,
                onSetData: (k, v) => store.setDataValue(k, v),
                onApplyQuickFix: (fix) => store.applyQuickFix(fix),
              })
            : store.activeTab.value === 'design'
              ? h(TokenEditor, {
                  tokens: store.tokens.value,
                  contrast: store.contrast.value,
                  diagnostics: store.compilerDiagnostics.value,
                  bundledFonts: store.bundledFonts.value,
                  hasEphemeral: Boolean(summary?.has_ephemeral_tokens),
                  onScrubTokens: (ovr) => store.scrubTokens(ovr),
                  onCommitTokens: () => store.commitTokens(),
                  onCancelTokens: () => store.cancelTokens(),
                  onSetFontToken: (slot, stack) => store.setFontToken(slot, stack),
                })
                : store.activeTab.value === 'pages'
                  ? h(PagesNavPanel, {
                      pages: store.seoState.value?.pages || [],
                      activePageId: summary?.active_page_id || '',
                      diagnostics: store.compilerDiagnostics.value,
                      onSelectPage: (pid) => store.selectPage(pid),
                      onCreatePage: (payload) => store.createPage(payload),
                      onRenamePage: (payload) => store.renamePage(payload),
                      onMovePage: (id, idx) => store.movePage(id, idx),
                      onRemovePage: (id) => store.removePage(id),
                      onAddNavLink: (payload) => store.addNavLink(payload),
                      onUpdateNavLink: (payload) => store.updateNavLink(payload),
                      onRemoveNavLink: (uid) => store.removeNavLink(uid),
                    })
                  : store.activeTab.value === 'seo'
                    ? h(SeoPanel, {
                        page:
                          (store.seoState.value?.pages || []).find(
                            (p) => p.id === (summary?.active_page_id || ''),
                          ) ||
                          store.seoState.value?.pages?.[0] ||
                          null,
                        pages: store.seoState.value?.pages || [],
                        seo: store.seoState.value?.seo || null,
                        media: store.mediaState.value?.media || {},
                        diagnostics: store.compilerDiagnostics.value,
                        onSetPageSeo: (payload) => store.setPageSeo(payload),
                        onSetSiteSeo: (seo) => store.setSiteSeo(seo),
                        onSelectPage: (pid) => store.selectPage(pid),
                        onFocusFix: (target) => {
                          if (target?.tab) {
                            store.activeTab.value = target.tab;
                          }
                          if (target?.fieldId && typeof document !== 'undefined') {
                            requestAnimationFrame(() => {
                              const el = document.getElementById(target.fieldId);
                              if (el && typeof el.focus === 'function') {
                                el.focus();
                              }
                            });
                          }
                        },
                      })
                    : store.activeTab.value === 'forms'
                      ? h(FormBuilderPanel, {
                          forms: store.formsState.value?.forms || {},
                          placements: store.formsState.value?.placements || [],
                          maxFields: store.formsState.value?.max_fields || 32,
                          maxBodyBytes: store.formsState.value?.max_body_bytes || 16384,
                          diagnostics: store.compilerDiagnostics.value,
                          onUpsertForm: (form) => store.upsertFormSchema(form),
                          onRemoveForm: (id) => store.removeFormSchema(id),
                          onInsertFormBlock: (formId) => store.insertFormBlock(formId),
                        })
                    : store.activeTab.value === 'media'
                ? h(MediaLibraryPanel, {
                    media: store.mediaState.value?.media || {},
                    totalBytes: store.mediaState.value?.total_bytes || 0,
                    maxAssetBytes: store.mediaState.value?.max_asset_bytes || 1048576,
                    maxSiteBytes: store.mediaState.value?.max_site_bytes || 52428800,
                    onUpsertAsset: (asset) => store.upsertMediaAsset(asset),
                    onRemoveAsset: (id) => store.removeMediaAsset(id),
                    onInsertAsset: (asset) => store.insertMediaIntoPage(asset),
                  })
                : store.activeTab.value === 'node'
                ? selNode
                  ? h(
                      'div',
                      { class: 'sws-node-inspector' },
                      h('p', { class: 'sws-pack-heading' }, `Selected: <${selNode.tag || selNode.kind}> (${selNode.uid})`),
                      selNode.kind === 'text' || selNode.text !== undefined
                        ? h(
                            'div',
                            { class: 'sws-field' },
                            h('label', { for: 'sws-node-text', class: 'sws-label' }, 'Text content'),
                            h('textarea', {
                              id: 'sws-node-text',
                              class: 'sws-textarea',
                              rows: 3,
                              value: selNode.text || '',
                              onChange: (e) => store.setSelectedText(e.currentTarget.value),
                            }),
                          )
                        : null,
                      selNode.kind === 'element'
                        ? h(
                            'div',
                            { class: 'sws-field' },
                            h('label', { for: 'sws-node-classes', class: 'sws-label' }, 'CSS classes'),
                            h('input', {
                              id: 'sws-node-classes',
                              type: 'text',
                              class: 'sws-input',
                              value: (selNode.classes || []).join(' '),
                              onChange: (e) => store.setSelectedClasses(e.currentTarget.value),
                            }),
                          )
                        : null,
                    )
                  : h('p', { class: 'sws-empty-note' }, 'Select an element in the Document layers tree or preview canvas to inspect it.')
                : h(DiagnosticsPanel, {
                    valid: store.validDoc.value,
                    irErrors: store.irErrors.value,
                    compilerDiagnostics: store.compilerDiagnostics.value,
                    pluginDiagnostics: store.pluginDiagnostics.value,
                    onApplyQuickFix: (fix) => store.applyQuickFix(fix),
                  }),
        ),
      ),
    ),
    h('div', { class: 'sws-sr-only', 'aria-live': 'polite', role: 'status' }, store.announcement.value),
    h(
      'dialog',
      { ref: exportDialogRef, class: 'sws-dialog', 'aria-labelledby': 'sws-export-title' },
      h('h2', { id: 'sws-export-title', class: 'sws-dialog-title' }, 'Compiled static bundle (offline)'),
      store.exportPreview.value
        ? h(
            'div',
            null,
            h(
              'p',
              { class: 'sws-help' },
              `Compiled offline via Rust Wasm: ${Object.keys(store.exportPreview.value.files).length} files, index.html ${store.exportPreview.value.index_html_bytes} B + styles.css ${store.exportPreview.value.styles_css_bytes} B.`,
            ),
            h(
              'ul',
              { class: 'sws-diag-list' },
              Object.keys(store.exportPreview.value.files)
                .sort()
                .map((filePath) =>
                  h(
                    'li',
                    { key: filePath, class: 'sws-diag-item' },
                    `${filePath} (${store.exportPreview.value.files[filePath].length} chars)`,
                  ),
                ),
            ),
            h(
              'div',
              { class: 'sws-btn-group sws-dialog-actions' },
              h(
                'button',
                {
                  type: 'button',
                  class: 'sws-btn sws-btn-primary',
                  onClick: () =>
                    triggerDownload(
                      `${summary?.slug || 'site'}-bundle.json`,
                      JSON.stringify(store.exportPreview.value, null, 2),
                      'application/json',
                    ),
                },
                'Download bundle JSON',
              ),
              h(
                'button',
                {
                  type: 'button',
                  class: 'sws-btn',
                  onClick: () => exportDialogRef.current?.close(),
                },
                'Close',
              ),
            ),
          )
        : null,
    ),
    h(
      'dialog',
      { ref: starterDialogRef, class: 'sws-dialog', 'aria-labelledby': 'sws-starter-title' },
      h('h2', { id: 'sws-starter-title', class: 'sws-dialog-title' }, 'Starter template gallery'),
      h(
        'p',
        { class: 'sws-help' },
        'Choose a fictional starter site built with accessible WCAG 2.2 AA landmarks and offline self-hosted tokens.',
      ),
      h(
        'ul',
        { class: 'sws-diag-list' },
        store.starters.value.map((tpl) =>
          h(
            'li',
            { key: tpl.id, class: 'sws-card sws-diag-item' },
            h('strong', null, tpl.name),
            h('span', { class: 'sws-help' }, ` (${tpl.category}) — ${tpl.description} `),
            h(
              'button',
              {
                type: 'button',
                class: 'sws-btn sws-btn-primary',
                onClick: async () => {
                  await store.createFromStarter(tpl.id);
                  starterDialogRef.current?.close?.();
                },
              },
              `Use ${tpl.name}`,
            ),
          ),
        ),
      ),
      h(
        'div',
        { class: 'sws-btn-group sws-dialog-actions' },
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn',
            onClick: () => starterDialogRef.current?.close?.(),
          },
          'Close',
        ),
      ),
    ),
    h(
      'dialog',
      {
        ref: importDialogRef,
        class: 'sws-dialog sws-dialog-wide',
        'aria-labelledby': 'sws-import-title',
        // BUILDER-1: dismissal is blocked while an import is in flight (the
        // panel's Close button is disabled too). Programmatic dismissal paths
        // are covered by the store's dismiss-token watcher, so an in-flight
        // import never re-opens a dialog the user dismissed.
        onCancel: (event) => {
          if (store.importBusy.value) {
            event?.preventDefault?.();
            return;
          }
          store.importModalOpen.value = false;
        },
      },
      h(ImportReviewPanel, {
        importResult: store.importReview.value,
        draftPreviews: store.importDraftPreviews.value,
        busy: store.importBusy.value,
        importError: store.importError.value,
        onSelectFolder: handleFolderSelect,
        onSelectZip: handleZipSelect,
        onOpenInBuilder: () => store.acceptImportDraft({ dirty: true }),
        onSaveProject: async () => {
          await store.acceptImportDraft({ dirty: false });
          await handleSaveClick();
        },
        onClose: () => {
          store.importModalOpen.value = false;
        },
      }),
    ),
  );
}
