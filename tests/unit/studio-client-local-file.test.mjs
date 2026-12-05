// F-03: studio-client local-file trust boundary (parseLocalProject validation +
// saveProjectDirectory directory-mode atomicity/safety).
import test from 'node:test';
import assert from 'node:assert/strict';

import {
  LOCAL_PROJECT_FORMAT,
  serializeLocalProject,
  parseLocalProject,
  saveProjectDirectory,
} from '../../packages/@solo-website-system/studio-client/src/index.mjs';

const IR_JSON = '{"schema_version":1,"pages":[]}';
const PNG_BYTES = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

async function sha256Hex(bytes) {
  const digest = await globalThis.crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
}

function toBase64(bytes) {
  return Buffer.from(bytes).toString('base64');
}

async function makeAsset(overrides = {}) {
  const bytes = overrides.bytes ?? PNG_BYTES;
  const name = overrides.name ?? 'logo.png';
  return {
    id: 'logo',
    src: overrides.src ?? `/assets/${name}`,
    file: overrides.file ?? `assets/${name}`,
    content_type: overrides.content_type ?? 'image/png',
    sha256: overrides.sha256 ?? (await sha256Hex(bytes)),
    bytes: overrides.byteLength ?? bytes.length,
    width: 8,
    height: 10,
    source_paths: [],
    bytes_base64: overrides.bytes_base64 ?? toBase64(bytes),
  };
}

function makeManifest(assets) {
  return {
    format: 'sws-asset-manifest-v1',
    total_bytes: assets.reduce((sum, a) => sum + (a.bytes || 0), 0),
    entries: assets.map((a) => ({
      id: a.id,
      src: a.src,
      file: a.file,
      content_type: a.content_type,
      sha256: a.sha256,
      bytes: a.bytes,
      width: a.width,
      height: a.height,
      source_paths: a.source_paths,
    })),
  };
}

// Minimal in-memory FileSystemDirectoryHandle mock (no real FSA needed).
function makeFakeDirectory({ failWriteOn = null } = {}) {
  const fileRecords = new Map();
  const subDirs = new Map();

  function makeDirHandle(name) {
    return {
      name,
      async getFileHandle(fileName) {
        if (!fileRecords.has(fileName)) {
          fileRecords.set(fileName, { chunks: [], closed: 0, aborted: 0 });
        }
        const record = fileRecords.get(fileName);
        return {
          name: fileName,
          async createWritable() {
            return {
              async write(data) {
                if (failWriteOn && failWriteOn(fileName)) {
                  throw new Error(`simulated write failure: ${fileName}`);
                }
                record.chunks.push(data);
              },
              async close() {
                record.closed += 1;
              },
              async abort() {
                record.aborted += 1;
              },
            };
          },
        };
      },
      async getDirectoryHandle(subName) {
        if (!subDirs.has(subName)) subDirs.set(subName, makeDirHandle(subName));
        return subDirs.get(subName);
      },
    };
  }

  const root = makeDirHandle('chosen-dir');
  return { root, fileRecords };
}

function fileBuffer(record) {
  return Buffer.concat(record.chunks.map((c) => Buffer.from(c)));
}

test('serializeLocalProject → parseLocalProject round-trip preserves ir and assets', async () => {
  const ir = JSON.parse(IR_JSON);
  const asset = await makeAsset();
  const manifest = makeManifest([asset]);
  const text = serializeLocalProject({ irJson: IR_JSON, assetManifest: manifest, assets: [asset] });
  const parsed = await parseLocalProject(text);
  assert.equal(parsed.format, LOCAL_PROJECT_FORMAT);
  assert.deepEqual(JSON.parse(parsed.irJson), ir);
  assert.equal(parsed.assets.length, 1);
  assert.deepEqual(parsed.assets[0], asset);
  assert.deepEqual(parsed.assetManifest, manifest);
});

test('parseLocalProject rejects tampered asset bytes with asset_hash_mismatch', async () => {
  const asset = await makeAsset({ bytes: Uint8Array.from([1, 2, 3]) });
  assert.equal(asset.bytes_base64, 'AQID');
  // Same base64 charset and length, but decodes to different bytes.
  const tampered = { ...asset, bytes_base64: 'AQIE' };
  const text = serializeLocalProject({ irJson: IR_JSON, assets: [tampered] });
  await assert.rejects(() => parseLocalProject(text), /asset_hash_mismatch/);
});

test('parseLocalProject rejects asset missing sha256 with invalid_project', async () => {
  const asset = await makeAsset();
  const broken = { ...asset };
  delete broken.sha256;
  const text = serializeLocalProject({ irJson: IR_JSON, assets: [broken] });
  await assert.rejects(() => parseLocalProject(text), /invalid_project/);
});

test('parseLocalProject rejects empty input with invalid_file', async () => {
  await assert.rejects(() => parseLocalProject(''), /invalid_file/);
  await assert.rejects(() => parseLocalProject('   \n '), /invalid_file/);
});

test('parseLocalProject throws on garbage text', async () => {
  await assert.rejects(() => parseLocalProject('this is {not json'), SyntaxError);
});

test('parseLocalProject returns plain IR JSON as sws-ir format', async () => {
  const parsed = await parseLocalProject(IR_JSON);
  assert.equal(parsed.format, 'sws-ir');
  assert.deepEqual(parsed.assets, []);
  assert.equal(parsed.assetManifest, null);
  assert.equal(parsed.irJson, IR_JSON);
});

test('parseLocalProject rejects hostile or missing content_type', async () => {
  for (const contentType of ['text/html', 'image/png" onload="x', 'image/svg+xml', '']) {
    const asset = await makeAsset({ content_type: contentType });
    const text = serializeLocalProject({ irJson: IR_JSON, assets: [asset] });
    await assert.rejects(
      () => parseLocalProject(text),
      /invalid_project/,
      `content_type '${contentType}' must be rejected`,
    );
  }
  const missing = await makeAsset();
  delete missing.content_type;
  const text = serializeLocalProject({ irJson: IR_JSON, assets: [missing] });
  await assert.rejects(() => parseLocalProject(text), /invalid_project/);
});

test('parseLocalProject rejects non-base64 bytes_base64', async () => {
  for (const bad of ['not base64!', 'A###A', 'QQ=x', 'QQ=']) {
    const asset = await makeAsset({ bytes_base64: bad });
    const text = serializeLocalProject({ irJson: IR_JSON, assets: [asset] });
    await assert.rejects(
      () => parseLocalProject(text),
      /invalid_project/,
      `bytes_base64 '${bad}' must be rejected`,
    );
  }
});

test('parseLocalProject rejects manifest entry sha256/bytes differing from assets[]', async () => {
  const asset = await makeAsset();
  const manifest = makeManifest([asset]);
  manifest.entries[0].sha256 = 'f'.repeat(64);
  let text = serializeLocalProject({ irJson: IR_JSON, assetManifest: manifest, assets: [asset] });
  await assert.rejects(() => parseLocalProject(text), /invalid_project/);

  const manifest2 = makeManifest([asset]);
  manifest2.entries[0].bytes = asset.bytes + 1;
  text = serializeLocalProject({ irJson: IR_JSON, assetManifest: manifest2, assets: [asset] });
  await assert.rejects(() => parseLocalProject(text), /invalid_project/);
});

test('parseLocalProject rejects manifest entry without a matching asset', async () => {
  const asset = await makeAsset();
  const manifest = makeManifest([asset]);
  manifest.entries.push({ ...manifest.entries[0], src: '/assets/ghost.png', file: 'assets/ghost.png' });
  const text = serializeLocalProject({ irJson: IR_JSON, assetManifest: manifest, assets: [asset] });
  await assert.rejects(() => parseLocalProject(text), /invalid_project/);
});

test('saveProjectDirectory writes IR, manifest and assets via directory handles', async () => {
  const asset = await makeAsset();
  const manifest = makeManifest([asset]);
  const { root, fileRecords } = makeFakeDirectory();
  const result = await saveProjectDirectory({
    irJson: IR_JSON,
    assetManifest: manifest,
    assets: [asset],
    directoryPicker: async () => root,
  });
  assert.equal(result.ok, true);
  assert.equal(result.mode, 'directory');
  assert.equal(result.fileName, 'site.ir.json');

  assert.ok(fileRecords.has('site.ir.json'));
  assert.equal(
    fileBuffer(fileRecords.get('site.ir.json')).toString('utf8'),
    JSON.stringify(JSON.parse(IR_JSON), null, 2),
  );
  assert.deepEqual(JSON.parse(fileBuffer(fileRecords.get('assets-manifest.json')).toString('utf8')), manifest);
  assert.ok(fileRecords.has('logo.png'));
  assert.equal(fileRecords.get('logo.png').closed, 1);
  assert.equal(fileRecords.get('logo.png').aborted, 0);
  assert.deepEqual(Buffer.from(PNG_BYTES), fileBuffer(fileRecords.get('logo.png')));
});

test('saveProjectDirectory aborts the open stream when an asset write fails mid-sequence', async () => {
  const first = await makeAsset({ name: 'first.png' });
  const second = await makeAsset({ name: 'second.png' });
  const { root, fileRecords } = makeFakeDirectory({
    failWriteOn: (name) => name === 'second.png',
  });
  await assert.rejects(
    () =>
      saveProjectDirectory({
        irJson: IR_JSON,
        assetManifest: makeManifest([first, second]),
        assets: [first, second],
        directoryPicker: async () => root,
      }),
    /simulated write failure: second\.png/,
  );
  // The failing stream must be aborted, never left half-open.
  assert.equal(fileRecords.get('second.png').aborted, 1);
  assert.equal(fileRecords.get('second.png').closed, 0);
  // Earlier writes that completed stay closed; completed streams are not aborted.
  assert.equal(fileRecords.get('first.png').closed, 1);
  assert.equal(fileRecords.get('first.png').aborted, 0);
  assert.equal(fileRecords.get('site.ir.json').closed, 1);
});

test('saveProjectDirectory rejects unsafe asset names with a diagnostic instead of skipping', async () => {
  const good = await makeAsset({ name: 'good.png' });
  const backslash = await makeAsset({ name: 'x.png', file: 'assets\\x.png', src: '/assets/x.png' });
  const control = await makeAsset({ name: 'bell.png', file: 'assets\u0007bell.png', src: '/assets/bell.png' });

  let pickerCalled = false;
  const directoryPicker = async () => {
    pickerCalled = true;
    return makeFakeDirectory().root;
  };
  await assert.rejects(
    () =>
      saveProjectDirectory({
        irJson: IR_JSON,
        assets: [good, backslash, control],
        directoryPicker,
      }),
    (err) => {
      assert.match(err.message, /invalid_project/);
      assert.match(err.message, /unsafe asset name/);
      assert.ok(err.message.includes(JSON.stringify('assets\\x.png')));
      // Control char sits right after 'assets' (no '/'), so the assets/ prefix
      // is not stripped and the full name is reported.
      assert.ok(err.message.includes(JSON.stringify('assets\u0007bell.png')));
      return true;
    },
  );
  assert.equal(pickerCalled, false, 'unsafe names must fail before any filesystem side effects');
});

test('saveProjectDirectory rejects assets without a usable name', async () => {
  const nameless = await makeAsset({ name: 'x.png' });
  delete nameless.file;
  delete nameless.src;
  await assert.rejects(
    () =>
      saveProjectDirectory({
        irJson: IR_JSON,
        assets: [nameless],
        directoryPicker: async () => makeFakeDirectory().root,
      }),
    /invalid_project/,
  );
});

test('saveProjectDirectory re-hashes decoded bytes and rejects tampered assets', async () => {
  const asset = await makeAsset({ bytes: Uint8Array.from([1, 2, 3]) });
  const tampered = { ...asset, bytes_base64: 'AQIE' };
  const { root, fileRecords } = makeFakeDirectory();
  await assert.rejects(
    () =>
      saveProjectDirectory({
        irJson: IR_JSON,
        assets: [tampered],
        directoryPicker: async () => root,
      }),
    /asset_hash_mismatch/,
  );
  assert.ok(!fileRecords.has('logo.png'), 'tampered asset must not be written');
});

test('saveProjectDirectory rejects asset entries missing bytes_base64 or sha256', async () => {
  const asset = await makeAsset();
  const broken = { ...asset };
  delete broken.sha256;
  await assert.rejects(
    () =>
      saveProjectDirectory({
        irJson: IR_JSON,
        assets: [broken],
        directoryPicker: async () => makeFakeDirectory().root,
      }),
    /invalid_project/,
  );
});