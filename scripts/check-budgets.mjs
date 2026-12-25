#!/usr/bin/env node
// Enforce Wasm size/startup budgets, frontend bundle budgets, and permissive licenses (#81).
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { execFileSync } from 'node:child_process';
import { performance } from 'node:perf_hooks';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { checkLicenses } from './check-licenses.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

export const BUDGETS = Object.freeze({
  BROWSER_WASM_GZIP_BYTES: 600 * 1024,
  WORKER_WASM_GZIP_BYTES: Math.floor(2.5 * 1024 * 1024),
  CANVAS_BRIDGE_GZIP_BYTES: 10 * 1024,
  BUILDER_JS_GZIP_BYTES: 60 * 1024,
  FONT_FACE_MAX_BYTES: 200 * 1024,
  FONT_TOTAL_MAX_BYTES: 1024 * 1024,
  WASM_COMPILE_MAX_MS: 500,
  SEARCH_INDEX_MAX_BYTES: 128 * 1024,
  SEARCH_JS_GZIP_BYTES: 4 * 1024,
});

function gzipSize(buf) {
  return zlib.gzipSync(buf, { level: 9 }).byteLength;
}

async function measureWasmCompile(name, wasmPath, maxGzipBytes) {
  assert.ok(fs.existsSync(wasmPath), `missing Wasm artifact: ${wasmPath}`);
  const bytes = fs.readFileSync(wasmPath);
  const gz = gzipSize(bytes);
  assert.ok(
    gz <= maxGzipBytes,
    `${name} gzipped size ${gz} B exceeds budget ${maxGzipBytes} B`,
  );
  const t0 = performance.now();
  await WebAssembly.compile(bytes);
  const elapsedMs = performance.now() - t0;
  assert.ok(
    elapsedMs < BUDGETS.WASM_COMPILE_MAX_MS,
    `${name} WebAssembly.compile took ${elapsedMs.toFixed(1)} ms (limit ${BUDGETS.WASM_COMPILE_MAX_MS} ms)`,
  );
  console.log(
    `budget OK [${name}]: ${bytes.byteLength} B raw / ${gz} B gzip (limit ${maxGzipBytes} B), compile ${elapsedMs.toFixed(1)} ms`,
  );
}

async function main() {
  // 1. Permissive licenses across workspace packages & bundled runtime deps.
  const lic = checkLicenses(repoRoot);
  if (!lic.ok) {
    throw new Error(`License check failed:\n${lic.problems.join('\n')}`);
  }
  console.log(`budget OK [licenses]: ${lic.checked.length} packages/deps verified`);

  // 2. Frontend bundle budgets (< 10 KiB canvas-bridge, < 60 KiB builder.js).
  const bridgePath = path.join(repoRoot, 'packages/@solo-website-system/canvas-bridge/dist/canvas-bridge.js');
  const bridgeBytes = fs.readFileSync(bridgePath);
  const bridgeGz = gzipSize(bridgeBytes);
  assert.ok(
    bridgeGz < BUDGETS.CANVAS_BRIDGE_GZIP_BYTES,
    `canvas-bridge.js gzipped ${bridgeGz} B >= ${BUDGETS.CANVAS_BRIDGE_GZIP_BYTES} B`,
  );
  console.log(`budget OK [canvas-bridge.js]: ${bridgeBytes.byteLength} B raw / ${bridgeGz} B gzip`);

  const builderPath = path.join(repoRoot, 'apps/builder/dist/builder.js');
  const builderBytes = fs.readFileSync(builderPath);
  const builderGz = gzipSize(builderBytes);
  assert.ok(
    builderGz < BUDGETS.BUILDER_JS_GZIP_BYTES,
    `builder.js gzipped ${builderGz} B >= ${BUDGETS.BUILDER_JS_GZIP_BYTES} B`,
  );
  console.log(`budget OK [builder.js]: ${builderBytes.byteLength} B raw / ${builderGz} B gzip`);

  const searchJsPath = path.join(repoRoot, 'crates/sws-compiler/src/search.js');
  const searchJsBytes = fs.readFileSync(searchJsPath);
  const searchJsGz = gzipSize(searchJsBytes);
  assert.ok(
    searchJsGz < BUDGETS.SEARCH_JS_GZIP_BYTES,
    `search.js gzipped ${searchJsGz} B >= ${BUDGETS.SEARCH_JS_GZIP_BYTES} B`,
  );
  console.log(`budget OK [search.js]: ${searchJsBytes.byteLength} B raw / ${searchJsGz} B gzip`);

  // 2b. Bundled self-hosted font WOFF2 budgets (per face <= 200 KiB, total <= 1 MiB).
  const fontManifest = JSON.parse(
    fs.readFileSync(path.join(repoRoot, 'core/fonts/manifest.json'), 'utf8'),
  );
  let totalFontBytes = 0;
  let faceCount = 0;
  for (const font of fontManifest.fonts || []) {
    for (const face of font.faces || []) {
      const size = fs.statSync(path.join(repoRoot, 'core/fonts', face.file)).size;
      assert.ok(
        size <= BUDGETS.FONT_FACE_MAX_BYTES,
        `bundled font ${face.file} is ${size} B (limit ${BUDGETS.FONT_FACE_MAX_BYTES} B)`,
      );
      totalFontBytes += size;
      faceCount += 1;
    }
  }
  assert.ok(
    totalFontBytes <= BUDGETS.FONT_TOTAL_MAX_BYTES,
    `total bundled fonts ${totalFontBytes} B exceeds ${BUDGETS.FONT_TOTAL_MAX_BYTES} B`,
  );
  console.log(`budget OK [fonts]: ${faceCount} WOFF2 faces, ${totalFontBytes} B total`);

  // 3. Build release browser Wasm (default + pack-hospitality) and check <= 600 KiB gzipped.
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-budgets-'));
  try {
    execFileSync('cargo', ['build', '--target', 'wasm32-unknown-unknown', '--release', '-p', 'sws-wasm'], {
      cwd: repoRoot,
      stdio: 'inherit',
    });
    const coreOut = path.join(tmpDir, 'core');
    execFileSync(
      'wasm-bindgen',
      [
        '--target',
        'web',
        '--remove-name-section',
        '--remove-producers-section',
        '--out-dir',
        coreOut,
        path.join(repoRoot, 'target/wasm32-unknown-unknown/release/sws_wasm.wasm'),
      ],
      { cwd: repoRoot, stdio: 'inherit' },
    );
    await measureWasmCompile('sws-wasm (default)', path.join(coreOut, 'sws_wasm_bg.wasm'), BUDGETS.BROWSER_WASM_GZIP_BYTES);

    execFileSync(
      'cargo',
      ['build', '--target', 'wasm32-unknown-unknown', '--release', '-p', 'sws-wasm', '--features', 'pack-hospitality'],
      { cwd: repoRoot, stdio: 'inherit' },
    );
    const packOut = path.join(tmpDir, 'pack');
    execFileSync(
      'wasm-bindgen',
      [
        '--target',
        'web',
        '--remove-name-section',
        '--remove-producers-section',
        '--out-dir',
        packOut,
        path.join(repoRoot, 'target/wasm32-unknown-unknown/release/sws_wasm.wasm'),
      ],
      { cwd: repoRoot, stdio: 'inherit' },
    );
    await measureWasmCompile('sws-wasm (pack-hospitality)', path.join(packOut, 'sws_wasm_bg.wasm'), BUDGETS.BROWSER_WASM_GZIP_BYTES);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }

  // 4. Worker Wasm release builds (<= 2.5 MiB gzipped + startup compile check).
  // Always (re)invoke the cached builder instead of gating on artifact existence (F-10):
  // build/ is gitignored, so a stale artifact could otherwise bypass the budget.
  // build-wasm.mjs is input-hash-stamp cached, so an unchanged tree is a cheap no-op.
  execFileSync(process.execPath, [path.join(repoRoot, 'scripts/build-wasm.mjs'), '--profile', 'release'], {
    cwd: repoRoot,
    stdio: 'inherit',
  });
  execFileSync(
    process.execPath,
    [path.join(repoRoot, 'scripts/build-wasm.mjs'), '--profile', 'release', '--crate', 'crates/sws-worker-studio'],
    { cwd: repoRoot, stdio: 'inherit' },
  );
  const siteWasm = path.join(repoRoot, 'crates/sws-worker-site/build/index_bg.wasm');
  const studioWasm = path.join(repoRoot, 'crates/sws-worker-studio/build/index_bg.wasm');
  await measureWasmCompile('sws-worker-site', siteWasm, BUDGETS.WORKER_WASM_GZIP_BYTES);
  await measureWasmCompile('sws-worker-studio', studioWasm, BUDGETS.WORKER_WASM_GZIP_BYTES);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  await main();
}
