// Local file adapter for zero-Studio-account IR open, save, and static export (#75, #87).
// Browser draft recovery is deliberately deferred; `Saved to file` is emitted
// only after an explicit file write commits cleanly.

export const LOCAL_PROJECT_FORMAT = 'sws-local-project-v1';

function decodeBase64(b64) {
  if (typeof Buffer !== 'undefined') {
    return new Uint8Array(Buffer.from(b64, 'base64'));
  }
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) {
    out[i] = bin.charCodeAt(i);
  }
  return out;
}

async function sha256Hex(bytes) {
  if (!globalThis.crypto?.subtle) {
    throw new Error('webcrypto_unavailable: crypto.subtle is required for SHA-256 verification');
  }
  const digest = await globalThis.crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
}

// Canonical media content_type allowlist (mirrors crates/sws-ir/src/validate.rs).
const ALLOWED_ASSET_CONTENT_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/webp',
  'image/gif',
  'image/avif',
]);

// Standard base64 alphabet with at most two trailing '=' padding characters.
const BASE64_RE = /^[A-Za-z0-9+/]*={0,2}$/;

// Asset names destined for the assets/ subdirectory must stay flat, relative,
// and free of traversal, backslashes, and NUL/control characters.
function isSafeAssetRelName(name) {
  return Boolean(name)
    && !name.includes('/')
    && !name.includes('\\')
    && !name.includes('..')
    && !/[\x00-\x1F\x7F]/.test(name);
}

// Mirror LocalFileAdapter.save: abort the stream on failure so a mid-sequence
// error never leaves a half-open writable behind.
async function writeAndClose(writable, data) {
  try {
    await writable.write(data);
    await writable.close();
  } catch (err) {
    if (typeof writable.abort === 'function') {
      await writable.abort().catch(() => {});
    }
    throw err;
  }
}

export function serializeLocalProject({ irJson, assetManifest = null, assets = [] }) {
  const ir = typeof irJson === 'string' ? JSON.parse(irJson) : irJson;
  return JSON.stringify(
    {
      format: LOCAL_PROJECT_FORMAT,
      ir,
      asset_manifest: assetManifest ?? { format: 'sws-asset-manifest-v1', total_bytes: 0, entries: [] },
      assets: Array.isArray(assets) ? assets : [],
    },
    null,
    2,
  );
}

export async function parseLocalProject(text) {
  if (typeof text !== 'string' || !text.trim()) {
    throw new Error('invalid_file: project contents must be non-empty JSON text');
  }
  const parsed = JSON.parse(text);
  if (parsed && parsed.format === LOCAL_PROJECT_FORMAT) {
    if (!parsed.ir || typeof parsed.ir !== 'object') {
      throw new Error('invalid_project: missing canonical ir object');
    }
    const assets = Array.isArray(parsed.assets) ? parsed.assets : [];
    for (const asset of assets) {
      if (!asset || typeof asset.bytes_base64 !== 'string' || typeof asset.sha256 !== 'string') {
        throw new Error('invalid_project: asset entry missing bytes_base64 or sha256');
      }
      if (!ALLOWED_ASSET_CONTENT_TYPES.has(asset.content_type)) {
        throw new Error(
          `invalid_project: asset '${asset.file || asset.src || asset.id || 'asset'}' has unsupported content_type '${asset.content_type}'`,
        );
      }
      if (!BASE64_RE.test(asset.bytes_base64) || asset.bytes_base64.length % 4 !== 0) {
        throw new Error(
          `invalid_project: asset '${asset.file || asset.src || asset.id || 'asset'}' has non-base64 bytes_base64`,
        );
      }
      const bytes = decodeBase64(asset.bytes_base64);
      const actualHex = await sha256Hex(bytes);
      if (actualHex !== asset.sha256.toLowerCase()) {
        throw new Error(
          `asset_hash_mismatch: '${asset.file || asset.src || asset.id || 'asset'}' expected ${asset.sha256}, got ${actualHex}`,
        );
      }
    }
    // Cross-check manifest entries (keyed by src) against the asset payloads so a
    // tampered bundle cannot swap bytes under a stale manifest. Fail closed, like
    // the Rust writer in crates/sws-import/src/fs_io.rs.
    const manifest = parsed.asset_manifest || { format: 'sws-asset-manifest-v1', total_bytes: 0, entries: [] };
    const manifestEntries = Array.isArray(manifest.entries) ? manifest.entries : [];
    if (manifestEntries.length > 0) {
      const assetBySrc = new Map();
      for (const asset of assets) {
        if (typeof asset.src === 'string' && asset.src) {
          assetBySrc.set(asset.src, asset);
        }
      }
      for (const entry of manifestEntries) {
        const label = entry && typeof entry.src === 'string' ? entry.src : 'asset';
        const asset = entry && typeof entry.src === 'string' ? assetBySrc.get(entry.src) : undefined;
        if (!asset) {
          throw new Error(`invalid_project: manifest entry '${label}' has no matching asset in assets[]`);
        }
        const entrySha = typeof entry.sha256 === 'string' ? entry.sha256.toLowerCase() : '';
        if (entrySha !== asset.sha256.toLowerCase() || entry.bytes !== asset.bytes) {
          throw new Error(
            `invalid_project: manifest entry '${label}' sha256/bytes do not match assets[] ` +
              `(manifest ${entry.sha256}/${entry.bytes}, asset ${asset.sha256}/${asset.bytes})`,
          );
        }
      }
    }
    return {
      format: LOCAL_PROJECT_FORMAT,
      irJson: JSON.stringify(parsed.ir),
      assetManifest: manifest,
      assets,
    };
  }
  return {
    format: 'sws-ir',
    irJson: text,
    assetManifest: null,
    assets: [],
  };
}

export async function saveProjectDirectory({
  irJson,
  assetManifest = null,
  assets = [],
  suggestedName = 'site.sws-project.json',
  directoryPicker = null,
  fallbackSave = null,
} = {}) {
  const irPretty = typeof irJson === 'string'
    ? JSON.stringify(JSON.parse(irJson), null, 2)
    : JSON.stringify(irJson, null, 2);
  if (typeof directoryPicker === 'function') {
    const assetList = Array.isArray(assets) ? assets : [];
    // Validate every asset name up front (fail closed with a diagnostic instead
    // of silently skipping) and before any filesystem side effects.
    const plannedAssets = assetList.map((asset) => ({
      asset,
      relName: String((asset && (asset.file || asset.src)) || '').replace(/^\/?assets\//, ''),
    }));
    const unsafeNames = plannedAssets
      .filter((p) => !isSafeAssetRelName(p.relName))
      .map((p) => (p.relName ? JSON.stringify(p.relName) : '(empty name)'));
    if (unsafeNames.length > 0) {
      throw new Error(
        `invalid_project: refusing to write asset(s) with unsafe asset name(s): ${unsafeNames.join(', ')}`,
      );
    }
    const dirHandle = await directoryPicker();
    const irFile = await dirHandle.getFileHandle('site.ir.json', { create: true });
    const irStream = await irFile.createWritable();
    await writeAndClose(irStream, irPretty);

    const manifestJson = JSON.stringify(
      assetManifest ?? { format: 'sws-asset-manifest-v1', total_bytes: 0, entries: [] },
      null,
      2,
    );
    const manifestFile = await dirHandle.getFileHandle('assets-manifest.json', { create: true });
    const manifestStream = await manifestFile.createWritable();
    await writeAndClose(manifestStream, manifestJson);

    if (plannedAssets.length > 0) {
      const assetsDir = await dirHandle.getDirectoryHandle('assets', { create: true });
      for (const { asset, relName } of plannedAssets) {
        if (!asset || typeof asset.bytes_base64 !== 'string' || typeof asset.sha256 !== 'string') {
          throw new Error('invalid_project: asset entry missing bytes_base64 or sha256');
        }
        // Re-hash decoded bytes against the declared sha256 before writing
        // (mirrors the read-back verification in crates/sws-import/src/fs_io.rs).
        const bytes = decodeBase64(asset.bytes_base64);
        const actualHex = await sha256Hex(bytes);
        if (actualHex !== asset.sha256.toLowerCase()) {
          throw new Error(
            `asset_hash_mismatch: '${asset.file || asset.src || asset.id || 'asset'}' expected ${asset.sha256}, got ${actualHex}`,
          );
        }
        const assetHandle = await assetsDir.getFileHandle(relName, { create: true });
        const assetStream = await assetHandle.createWritable();
        await writeAndClose(assetStream, bytes);
      }
    }
    return { ok: true, mode: 'directory', fileName: 'site.ir.json' };
  }
  if (typeof fallbackSave === 'function') {
    const bundleJson = serializeLocalProject({ irJson, assetManifest, assets });
    const outName = await fallbackSave(bundleJson, suggestedName);
    return {
      ok: true,
      mode: 'bundle',
      fileName: typeof outName === 'string' && outName ? outName : suggestedName,
    };
  }
  throw new Error('save_unavailable: no directoryPicker or fallbackSave adapter provided');
}

export class LocalFileAdapter {
  #state;
  #currentHandle = null;
  #currentName = null;

  constructor({ stateMachine }) {
    if (!stateMachine) {
      throw new TypeError('stateMachine is required');
    }
    this.#state = stateMachine;
  }

  get fileName() {
    return this.#currentName;
  }

  get hasFileHandle() {
    return this.#currentHandle !== null;
  }

  /**
   * Open an IR document directly from text (or `<input type="file">`), resetting
   * state to `Saved to file` because the file was just loaded from disk.
   */
  openText(irJson, { fileName = 'site.sws.json', handle = null, dirty = false } = {}) {
    if (typeof irJson !== 'string' || !irJson.trim()) {
      throw new Error('invalid_file: IR file contents must be non-empty JSON text');
    }
    this.#currentHandle = handle;
    this.#currentName = fileName;
    this.#state.markLocalOpened({ fileName, dirty });
    return { irJson, fileName };
  }

  async openFileObject(file) {
    if (!file || typeof file.text !== 'function') {
      throw new TypeError('file must implement .text()');
    }
    const text = await file.text();
    return this.openText(text, { fileName: file.name || 'site.sws.json', handle: null });
  }

  async openWithPicker({ windowObj = globalThis.window } = {}) {
    if (!windowObj || typeof windowObj.showOpenFilePicker !== 'function') {
      throw new Error('file_picker_unsupported: browser File System Access API unavailable');
    }
    const [handle] = await windowObj.showOpenFilePicker({
      multiple: false,
      types: [
        {
          description: 'Solo Website System IR JSON',
          accept: { 'application/json': ['.json', '.sws.json'] },
        },
      ],
    });
    const file = await handle.getFile();
    const text = await file.text();
    return this.openText(text, {
      fileName: file.name || handle.name || 'site.sws.json',
      handle,
    });
  }

  /**
   * Explicitly persist IR JSON to disk.
   * Transitions state to `Saved to file` ONLY when the write commits cleanly.
   * User cancellation (`AbortError`) or write failure leaves state unchanged.
   */
  async save(irJson, {
    handle = this.#currentHandle,
    suggestedName = this.#currentName || 'site.sws.json',
    savePicker = globalThis.window?.showSaveFilePicker?.bind(globalThis.window),
    fallbackSave = null,
    saveAs = false,
  } = {}) {
    let targetHandle = saveAs ? null : handle;

    if (!targetHandle && typeof savePicker === 'function') {
      targetHandle = await savePicker({
        suggestedName,
        types: [
          {
            description: 'Solo Website System IR JSON',
            accept: { 'application/json': ['.json', '.sws.json'] },
          },
        ],
      });
    }

    if (targetHandle && typeof targetHandle.createWritable === 'function') {
      const writable = await targetHandle.createWritable();
      try {
        await writable.write(irJson);
        await writable.close();
      } catch (err) {
        if (typeof writable.abort === 'function') {
          await writable.abort().catch(() => {});
        }
        throw err;
      }
      this.#currentHandle = targetHandle;
      this.#currentName = targetHandle.name || suggestedName;
      this.#state.markFileSaved({ fileName: this.#currentName });
      return {
        ok: true,
        fileName: this.#currentName,
        snapshot: this.#state.snapshot(),
      };
    }

    if (typeof fallbackSave === 'function') {
      const outName = await fallbackSave(irJson, suggestedName);
      this.#currentName = typeof outName === 'string' && outName ? outName : suggestedName;
      this.#state.markFileSaved({ fileName: this.#currentName });
      return {
        ok: true,
        fileName: this.#currentName,
        snapshot: this.#state.snapshot(),
      };
    }

    throw new Error('save_unavailable: no writable file handle or save adapter provided');
  }
}
