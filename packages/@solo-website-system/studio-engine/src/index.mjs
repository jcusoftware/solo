// Typed ESM wrapper over the opaque Rust/Wasm editing session (#70, #71).
// Never mirrors canonical IR or duplicates Rust validation in JavaScript.

function nextFrame(cb) {
  if (typeof globalThis.requestAnimationFrame === 'function') {
    const id = globalThis.requestAnimationFrame(cb);
    return () => globalThis.cancelAnimationFrame(id);
  }
  const id = globalThis.setTimeout(cb, 0);
  return () => globalThis.clearTimeout(id);
}

function mergeOverrides(base, next) {
  if (!base) return structuredClone(next);
  const out = {
    colors: { ...(base.colors ?? {}), ...(next.colors ?? {}) },
    spacing: { ...(base.spacing ?? {}), ...(next.spacing ?? {}) },
    radii: { ...(base.radii ?? {}), ...(next.radii ?? {}) },
  };
  if (base.fonts || next.fonts) {
    out.fonts = { ...(base.fonts ?? {}), ...(next.fonts ?? {}) };
  }
  return out;
}

export class StudioEngine {
  #handle;
  #upgradeReport;
  #queuedCommands = [];
  #queueLabel = undefined;
  #queueCoalesceKey = undefined;
  #queueWaiters = [];
  #queueScheduled = false;
  #pendingScrub = null;
  #scrubWaiters = [];
  #scrubCooldown = false;
  #cancelScrubFrame = null;

  constructor(handle, upgradeReport = null) {
    this.#handle = handle;
    this.#upgradeReport = upgradeReport;
  }

  /**
   * Parse `irJson` once into Rust-owned Wasm memory.
   * When `options.autoUpgrade` is true, runs `upgrade_stable_ids` first if needed.
   */
  static open(wasm, irJson, options = {}) {
    if (!wasm || typeof wasm.WasmEditingSession !== 'function') {
      throw new TypeError('StudioEngine.open requires a sws-wasm module with WasmEditingSession');
    }
    if (typeof irJson !== 'string') {
      throw new TypeError('StudioEngine.open requires an IR JSON string');
    }
    if (options.autoUpgrade) {
      const upgraded = JSON.parse(wasm.upgrade_stable_ids(irJson));
      const handle = new wasm.WasmEditingSession(upgraded.document);
      return new StudioEngine(handle, upgraded.report ?? null);
    }
    const handle = new wasm.WasmEditingSession(irJson);
    return new StudioEngine(handle, null);
  }

  get upgradeReport() {
    return this.#upgradeReport;
  }

  get isClosed() {
    return this.#handle.is_closed();
  }

  getStateSummary() {
    return JSON.parse(this.#handle.get_state_summary());
  }

  getOutline(pageId = null) {
    return JSON.parse(this.#handle.get_outline(pageId ?? null));
  }

  select(uid) {
    return JSON.parse(this.#handle.get_selection(uid));
  }

  getSelection() {
    return JSON.parse(this.#handle.get_selection(null));
  }

  clearSelection() {
    return JSON.parse(this.#handle.clear_selection());
  }

  getTokens() {
    return JSON.parse(this.#handle.get_tokens());
  }

  getBundledFonts() {
    if (typeof this.#handle.get_bundled_fonts !== 'function') {
      return [];
    }
    return JSON.parse(this.#handle.get_bundled_fonts());
  }

  getMedia() {
    if (typeof this.#handle.get_media !== 'function') {
      return { media: {}, total_bytes: 0, max_asset_bytes: 1048576, max_site_bytes: 52428800 };
    }
    return JSON.parse(this.#handle.get_media());
  }

  getSeo() {
    if (typeof this.#handle.get_seo !== 'function') {
      return {
        seo: {
          title_template: null,
          default_description: null,
          robots_allow: [],
          robots_disallow: [],
          sitemap_routes: [],
          redirects: [],
        },
        pages: [],
      };
    }
    return JSON.parse(this.#handle.get_seo());
  }

  getForms() {
    if (typeof this.#handle.get_forms !== 'function') {
      return {
        forms: {},
        placements: [],
        max_fields: 32,
        max_body_bytes: 16384,
        max_field_chars: 8000,
      };
    }
    return JSON.parse(this.#handle.get_forms());
  }

  listStarters() {
    if (typeof this.#handle.get_starters !== 'function') {
      return [];
    }
    return JSON.parse(this.#handle.get_starters());
  }

  getStarterIr(id) {
    if (typeof this.#handle.get_starter_ir !== 'function') {
      throw new Error('unsupported_wasm: get_starter_ir is unavailable');
    }
    return this.#handle.get_starter_ir(id);
  }

  getDiagnostics() {
    return JSON.parse(this.#handle.get_diagnostics());
  }

  getPackDescriptors() {
    if (typeof this.#handle.get_pack_descriptors !== 'function') {
      return [];
    }
    return JSON.parse(this.#handle.get_pack_descriptors());
  }

  getData() {
    if (typeof this.#handle.get_data !== 'function') {
      return {};
    }
    return JSON.parse(this.#handle.get_data());
  }

  applyQuickFix(quickFix) {
    if (!quickFix || !quickFix.commands) {
      throw new Error('invalid_quick_fix: quickFix.commands is required');
    }
    return this.dispatchBatch(quickFix.commands);
  }

  renderPreviewPage(pageId = null) {
    return JSON.parse(this.#handle.render_preview_page(pageId ?? null));
  }

  dispatchBatch(batch) {
    return JSON.parse(this.#handle.dispatch_batch(JSON.stringify(batch)));
  }

  /**
   * Queue a single command to be coalesced with other commands in the current
   * microtask and dispatched atomically in one `CommandBatch`.
   */
  queueCommand(command, options = {}) {
    if (this.isClosed) {
      return Promise.reject(new Error('session_closed: editing session has been closed'));
    }
    this.#queuedCommands.push(command);
    if (options.label !== undefined) {
      this.#queueLabel = options.label;
    }
    if (options.coalesceKey !== undefined) {
      this.#queueCoalesceKey = options.coalesceKey;
    }
    return new Promise((resolve, reject) => {
      this.#queueWaiters.push({ resolve, reject });
      if (!this.#queueScheduled) {
        this.#queueScheduled = true;
        queueMicrotask(() => {
          this.#queueScheduled = false;
          this.#drainQueue();
        });
      }
    });
  }

  flushQueue() {
    return this.#drainQueue();
  }

  #drainQueue() {
    if (this.#queuedCommands.length === 0) {
      return null;
    }
    const commands = this.#queuedCommands.splice(0);
    const waiters = this.#queueWaiters.splice(0);
    const label = this.#queueLabel;
    const coalesceKey = this.#queueCoalesceKey;
    this.#queueLabel = undefined;
    this.#queueCoalesceKey = undefined;

    const batch = { version: 1, commands };
    if (label !== undefined) batch.label = label;
    if (coalesceKey !== undefined) batch.coalesce_key = coalesceKey;

    try {
      const result = this.dispatchBatch(batch);
      for (const w of waiters) w.resolve(result);
      return result;
    } catch (err) {
      const error = err instanceof Error ? err : new Error(String(err));
      for (const w of waiters) w.reject(error);
      if (waiters.length === 0) throw error;
      return null;
    }
  }

  /**
   * Frame-throttled ephemeral token preview (leading + trailing edge): the
   * first scrub in an idle frame runs immediately, and any burst within the
   * same animation frame coalesces into a single trailing `preview_tokens` Wasm
   * call (0 undo steps, 0 HTML recompilation).
   */
  scrubTokens(overrides, onResult) {
    if (this.isClosed) {
      return Promise.reject(new Error('session_closed: editing session has been closed'));
    }
    this.#pendingScrub = mergeOverrides(this.#pendingScrub, overrides);
    return new Promise((resolve, reject) => {
      this.#scrubWaiters.push({ resolve, reject, onResult });
      if (!this.#scrubCooldown) {
        this.#scrubCooldown = true;
        this.#flushScrubFrame();
        this.#cancelScrubFrame = nextFrame(() => {
          this.#cancelScrubFrame = null;
          this.#scrubCooldown = false;
          if (this.#pendingScrub) {
            this.#flushScrubFrame();
          }
        });
      }
    });
  }

  #flushScrubFrame() {
    if (!this.#pendingScrub) {
      return null;
    }
    const overrides = this.#pendingScrub;
    this.#pendingScrub = null;
    const waiters = this.#scrubWaiters.splice(0);
    try {
      const result = JSON.parse(this.#handle.preview_tokens(JSON.stringify(overrides)));
      for (const w of waiters) {
        if (typeof w.onResult === 'function') w.onResult(result);
        w.resolve(result);
      }
      return result;
    } catch (err) {
      const error = err instanceof Error ? err : new Error(String(err));
      for (const w of waiters) w.reject(error);
      return null;
    }
  }

  async commitTokenScrub(options = null) {
    if (this.#cancelScrubFrame) {
      this.#cancelScrubFrame();
      this.#cancelScrubFrame = null;
    }
    this.#scrubCooldown = false;
    if (this.#pendingScrub) {
      this.#flushScrubFrame();
    }
    const optsJson = options ? JSON.stringify(options) : null;
    return JSON.parse(this.#handle.commit_token_preview(optsJson));
  }

  cancelTokenScrub() {
    if (this.#cancelScrubFrame) {
      this.#cancelScrubFrame();
      this.#cancelScrubFrame = null;
    }
    this.#scrubCooldown = false;
    this.#pendingScrub = null;
    const waiters = this.#scrubWaiters.splice(0);
    const result = JSON.parse(this.#handle.cancel_token_preview());
    for (const w of waiters) w.resolve(result);
    return result;
  }

  undo() {
    this.#drainQueue();
    return JSON.parse(this.#handle.undo());
  }

  redo() {
    this.#drainQueue();
    return JSON.parse(this.#handle.redo());
  }

  exportIr() {
    return this.#handle.export_ir();
  }

  compileProduction() {
    return JSON.parse(this.#handle.compile_production());
  }

  close() {
    if (this.#cancelScrubFrame) {
      this.#cancelScrubFrame();
      this.#cancelScrubFrame = null;
    }
    this.#scrubCooldown = false;
    this.#pendingScrub = null;
    const closeErr = new Error('session_closed: editing session has been closed');
    for (const w of this.#queueWaiters.splice(0)) w.reject(closeErr);
    for (const w of this.#scrubWaiters.splice(0)) w.reject(closeErr);
    this.#queuedCommands.length = 0;
    this.#handle.close();
  }
}
