#!/usr/bin/env node
// Build and budget-check @solo-website-system/canvas-bridge (#72).
// Bundles src/bridge.mjs + idiomorph via esbuild and enforces:
//   - gzipped size < 10240 bytes (10 KB target)
//   - raw minified size < 16384 bytes
//   - idiomorph license in ['0BSD', 'BSD-2-Clause']
//   - Constructable Stylesheets (`CSSStyleSheet`) present, no `<style>` injection
//
// Usage:
//   node packages/@solo-website-system/canvas-bridge/build.mjs          # build dist/canvas-bridge.js
//   node packages/@solo-website-system/canvas-bridge/build.mjs --check  # verify committed dist matches + budgets

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '../../..');
const checkMode = process.argv.includes('--check');

const esbuild = await import(path.join(repoRoot, 'node_modules/esbuild/lib/main.js'));
const idiomorphPkg = JSON.parse(
  fs.readFileSync(path.join(repoRoot, 'node_modules/idiomorph/package.json'), 'utf8'),
);
assert.ok(
  ['0BSD', 'BSD-2-Clause'].includes(idiomorphPkg.license),
  `unexpected idiomorph license: ${idiomorphPkg.license}`,
);

const entryPoint = path.join(here, 'src/bridge.mjs');
const outFile = path.join(here, 'dist/canvas-bridge.js');

const result = await esbuild.build({
  entryPoints: [entryPoint],
  bundle: true,
  minify: true,
  format: 'iife',
  target: 'es2022',
  legalComments: 'none',
  write: false,
});

const builtBytes = Buffer.from(result.outputFiles[0].contents);
const rawBytes = builtBytes.length;
const gzipBytes = zlib.gzipSync(builtBytes, { level: 9 }).length;

const MAX_GZIP_BYTES = 10 * 1024;
const MAX_RAW_BYTES = 16 * 1024;

assert.ok(
  gzipBytes < MAX_GZIP_BYTES,
  `canvas-bridge.js gzipped size (${gzipBytes} B) exceeds 10 KB budget (${MAX_GZIP_BYTES} B)`,
);
assert.ok(
  rawBytes < MAX_RAW_BYTES,
  `canvas-bridge.js raw minified size (${rawBytes} B) exceeds ${MAX_RAW_BYTES} B guardrail`,
);

const builtText = builtBytes.toString('utf8');
assert.ok(builtText.includes('CSSStyleSheet'), 'bundle must use Constructable Stylesheets');
assert.ok(builtText.includes('adoptedStyleSheets'), 'bundle must attach adoptedStyleSheets');

if (checkMode) {
  assert.ok(fs.existsSync(outFile), `missing ${path.relative(repoRoot, outFile)}; run npm run build:canvas-bridge`);
  const onDisk = fs.readFileSync(outFile);
  assert.ok(
    onDisk.equals(builtBytes),
    `${path.relative(repoRoot, outFile)} is stale; run npm run build:canvas-bridge`,
  );
  console.log(
    `canvas-bridge check OK: ${rawBytes} B raw / ${gzipBytes} B gzip (< ${MAX_GZIP_BYTES} B), idiomorph@${idiomorphPkg.version} (${idiomorphPkg.license})`,
  );
} else {
  fs.mkdirSync(path.dirname(outFile), { recursive: true });
  fs.writeFileSync(outFile, builtBytes);
  console.log(
    `canvas-bridge built: ${rawBytes} B raw / ${gzipBytes} B gzip (< ${MAX_GZIP_BYTES} B), idiomorph@${idiomorphPkg.version} (${idiomorphPkg.license})`,
  );
}
