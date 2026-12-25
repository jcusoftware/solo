import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { ALLOWED_LICENSES, checkLicenses } from '../../scripts/check-licenses.mjs';
import { BUDGETS } from '../../scripts/check-budgets.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');

test('repository workspace packages and runtime deps satisfy permissive license allowlist', () => {
  const res = checkLicenses(repoRoot);
  assert.equal(res.ok, true, `License failures: ${res.problems.join('; ')}`);
  assert.ok(res.checked.length >= 15);
  assert.ok(res.checked.some((entry) => entry === 'font:liberation-sans (OFL-1.1)'));
  assert.ok(ALLOWED_LICENSES.has('MIT OR Apache-2.0'));
  assert.ok(ALLOWED_LICENSES.has('OFL-1.1'));
  assert.ok(ALLOWED_LICENSES.has('0BSD'));
  assert.equal(ALLOWED_LICENSES.has('GPL-3.0'), false);
});

test('budget gate constants match v0.3.0 launch limits', () => {
  assert.equal(BUDGETS.BROWSER_WASM_GZIP_BYTES, 600 * 1024);
  assert.equal(BUDGETS.WORKER_WASM_GZIP_BYTES, Math.floor(2.5 * 1024 * 1024));
  assert.equal(BUDGETS.CANVAS_BRIDGE_GZIP_BYTES, 10 * 1024);
  assert.equal(BUDGETS.BUILDER_JS_GZIP_BYTES, 60 * 1024);
  assert.equal(BUDGETS.FONT_FACE_MAX_BYTES, 200 * 1024);
  assert.equal(BUDGETS.FONT_TOTAL_MAX_BYTES, 1024 * 1024);
  assert.equal(BUDGETS.SEARCH_INDEX_MAX_BYTES, 128 * 1024);
  assert.equal(BUDGETS.SEARCH_JS_GZIP_BYTES, 4 * 1024);
});

test('checkLicenses rejects missing LICENSE files or non-permissive licenses', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-lic-test-'));
  try {
    const pkgDir = path.join(tmp, 'packages/@solo-website-system/demo');
    fs.mkdirSync(pkgDir, { recursive: true });
    fs.mkdirSync(path.join(tmp, 'apps/builder'), { recursive: true });
    fs.writeFileSync(
      path.join(pkgDir, 'package.json'),
      JSON.stringify({ name: '@solo-website-system/demo', version: '0.3.0', license: 'GPL-3.0' }),
    );
    const res = checkLicenses(tmp);
    assert.equal(res.ok, false);
    assert.ok(res.problems.some((p) => p.includes('MIT OR Apache-2.0')));
    assert.ok(res.problems.some((p) => p.includes('LICENSE-MIT')));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
