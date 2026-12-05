#!/usr/bin/env node
// Release-Wasm Chromium benchmark for sustained token scrubbing (#71, #72).
//
// Proves p95 < 16 ms from real <input type="color"> `input` event through
// StudioEngine + release sws-wasm + MessageChannel + CanvasHost + Constructable
// Stylesheet (`tokenSheet.replaceSync`) + visible computed CSS inside the
// sandboxed canvas iframe on the upgraded `shirlington-hearth-demo` fixture.

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';
import { chromium } from '@playwright/test';

import { parseRustConst } from '../core/tools/check-headers.mjs';
import { CANVAS_HTML } from '../packages/@solo-website-system/canvas-bridge/src/host.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '..');
const targetDir = process.env.CARGO_TARGET_DIR || path.join(repoRoot, 'target');

function buildReleaseAssets() {
  execFileSync('cargo', ['build', '-p', 'sws-cli', '--features', 'pack-hospitality', '--locked'], {
    cwd: repoRoot,
    stdio: 'inherit',
  });
  const soloBin = path.join(targetDir, 'debug/solo');

  execFileSync(
    'cargo',
    ['build', '--release', '-p', 'sws-wasm', '--target', 'wasm32-unknown-unknown', '--locked'],
    { cwd: repoRoot, stdio: 'inherit' },
  );
  const wasmFile = path.join(targetDir, 'wasm32-unknown-unknown/release/sws_wasm.wasm');
  const pkgDir = path.join(targetDir, 'canvas-bench-wasm');
  fs.rmSync(pkgDir, { recursive: true, force: true });
  execFileSync(
    'wasm-bindgen',
    ['--out-dir', pkgDir, '--target', 'web', '--remove-name-section', '--remove-producers-section', wasmFile],
    {
      cwd: repoRoot,
      stdio: 'inherit',
    },
  );
  const wasmBytes = fs.readFileSync(path.join(pkgDir, 'sws_wasm_bg.wasm'));
  const wasmGzipBytes = zlib.gzipSync(wasmBytes, { level: 9 }).length;
  return { soloBin, pkgDir, wasmRawBytes: wasmBytes.length, wasmGzipBytes };
}

function percentile(sorted, p) {
  const idx = Math.min(sorted.length - 1, Math.ceil((p / 100) * sorted.length) - 1);
  return sorted[Math.max(0, idx)];
}

const { soloBin, pkgDir, wasmRawBytes, wasmGzipBytes } = buildReleaseAssets();
// Servers are declared outside the try so the outer finally can always release them:
// a chromium.launch() failure must not leave the servers listening (F-12).
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'solo-bench-scrub-'));
let parentServer = null;
let canvasServer = null;

try {
  const venuePath = path.join(repoRoot, 'packs/hospitality/demo/venue.json');
  const legacyPath = path.join(work, 'legacy.json');
  const upgradedPath = path.join(work, 'upgraded.json');
  execFileSync(soloBin, ['edit', 'eject', venuePath, '--out', legacyPath], {
    cwd: repoRoot,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  execFileSync(soloBin, ['edit', 'upgrade', legacyPath, '--out', upgradedPath], {
    cwd: repoRoot,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const upgradedIr = fs.readFileSync(upgradedPath, 'utf8');

  const headersRs = fs.readFileSync(path.join(repoRoot, 'crates/sws-security/src/headers.rs'), 'utf8');
  const CANVAS_HEADERS_RAW = parseRustConst(headersRs, 'CANVAS_HEADERS');
  const BRIDGE_JS = fs.readFileSync(
    path.join(repoRoot, 'packages/@solo-website-system/canvas-bridge/dist/canvas-bridge.js'),
    'utf8',
  );
  const HOST_MJS = fs.readFileSync(
    path.join(repoRoot, 'packages/@solo-website-system/canvas-bridge/src/host.mjs'),
    'utf8',
  );
  const ENGINE_MJS = fs.readFileSync(
    path.join(repoRoot, 'packages/@solo-website-system/studio-engine/src/index.mjs'),
    'utf8',
  );

  let parentPort = 0;
  let canvasPort = 0;

  const canvasHeaders = (extra = {}) => {
    const out = { 'Cache-Control': 'no-store', ...extra };
    for (const [k, v] of CANVAS_HEADERS_RAW) {
      out[k] =
        k === 'Content-Security-Policy'
          ? v.replace("frame-ancestors 'none'", `frame-ancestors http://127.0.0.1:${parentPort}`)
          : v;
    }
    return out;
  };

  canvasServer = http.createServer((req, res) => {
    const urlPath = (req.url || '/').split('?')[0];
    if (urlPath === '/canvas.html') {
      res.writeHead(200, canvasHeaders({ 'Content-Type': 'text/html; charset=utf-8' }));
      res.end(CANVAS_HTML);
      return;
    }
    if (urlPath === '/canvas-bridge.js') {
      res.writeHead(200, canvasHeaders({ 'Content-Type': 'application/javascript; charset=utf-8' }));
      res.end(BRIDGE_JS);
      return;
    }
    res.writeHead(404, canvasHeaders());
    res.end('not found');
  });

  parentServer = http.createServer((req, res) => {
    const urlPath = (req.url || '/').split('?')[0];
    if (urlPath === '/') {
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>SWS Token Scrub Benchmark</title></head>
<body>
  <label for="bg-picker">Background</label>
  <input id="bg-picker" type="color" value="#e9e2d2">
  <iframe id="canvas" style="width:1280px;height:720px;border:0;"></iframe>
  <script type="module">
    import initWasm, * as wasm from '/wasm/sws_wasm.js';
    import { StudioEngine } from '/studio-engine.mjs';
    import { CanvasHost } from '/canvas-host.mjs';

    await initWasm({ module_or_path: '/wasm/sws_wasm_bg.wasm' });
    const irText = await (await fetch('/demo-ir.json')).text();
    const engine = StudioEngine.open(wasm, irText);
    const host = new CanvasHost();
    await host.mount(document.getElementById('canvas'), 'http://127.0.0.1:${canvasPort}');
    const snap = engine.renderPreviewPage('index');
    await host.mountPage(snap);

    window.__bench = { engine, host, picker: document.getElementById('bg-picker'), initialIr: engine.exportIr() };
  </script>
</body>
</html>`);
      return;
    }
    if (urlPath === '/studio-engine.mjs') {
      res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
      res.end(ENGINE_MJS);
      return;
    }
    if (urlPath === '/canvas-host.mjs') {
      res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
      res.end(HOST_MJS);
      return;
    }
    if (urlPath === '/demo-ir.json') {
      res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' });
      res.end(upgradedIr);
      return;
    }
    if (urlPath.startsWith('/wasm/')) {
      const rel = urlPath.slice('/wasm/'.length);
      const resolved = path.resolve(pkgDir, rel);
      if (!resolved.startsWith(pkgDir + path.sep) || !fs.existsSync(resolved) || fs.statSync(resolved).isDirectory()) {
        res.writeHead(404);
        res.end('not found');
        return;
      }
      const ctype = resolved.endsWith('.wasm')
        ? 'application/wasm'
        : 'application/javascript; charset=utf-8';
      res.writeHead(200, { 'Content-Type': ctype });
      res.end(fs.readFileSync(resolved));
      return;
    }
    res.writeHead(404);
    res.end('not found');
  });

  await Promise.all([
    new Promise((r) => parentServer.listen(0, '127.0.0.1', () => { parentPort = parentServer.address().port; r(); })),
    new Promise((r) => canvasServer.listen(0, '127.0.0.1', () => { canvasPort = canvasServer.address().port; r(); })),
  ]);

  const browser = await chromium.launch();
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', (e) => errors.push(e.message));
    page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
    await page.goto(`http://127.0.0.1:${parentPort}/`);
    await page.waitForFunction(() => Boolean(window.__bench));
    assert.deepEqual(errors, [], `unexpected browser errors: ${errors.join('; ')}`);

    const canvasFrame = await (await page.locator('iframe#canvas').elementHandle()).contentFrame();
    await canvasFrame.waitForFunction(() => Boolean(document.querySelector('[data-sws-section]')));

    const totalFrames = 140; // 20 warm-up + 120 measured
    const latencies = [];

    // Attach listener inside page that triggers on real `input` event -> Wasm -> MessagePort -> CSS ack
    await page.evaluate(() => {
      const { engine, host, picker } = window.__bench;
      window.__runStep = (hex) =>
        new Promise((resolve, reject) => {
          requestAnimationFrame(() => {
            const onInput = async () => {
              picker.removeEventListener('input', onInput);
              try {
                const t0 = performance.now();
                const preview = await engine.scrubTokens({ colors: { bg: hex } });
                await host.applyTokenCss(preview.token_css);
                const elapsed = performance.now() - t0;
                resolve({ elapsed, undoDepth: preview.undo_depth, revision: preview.revision });
              } catch (err) {
                reject(err);
              }
            };
            picker.addEventListener('input', onInput);
            picker.value = hex;
            picker.dispatchEvent(new Event('input', { bubbles: true }));
          });
        });
    });

    for (let i = 0; i < totalFrames; i += 1) {
      const r = (220 + (i % 30)).toString(16).padStart(2, '0');
      const g = (210 + ((i * 3) % 30)).toString(16).padStart(2, '0');
      const b = (195 + ((i * 5) % 30)).toString(16).padStart(2, '0');
      const hex = `#${r}${g}${b}`;
      const step = await page.evaluate((h) => window.__runStep(h), hex);
      assert.equal(step.undoDepth, 0, 'scrub must allocate 0 undo steps');
      assert.equal(step.revision, 0, 'scrub must not bump revision');
      if (i >= 20) {
        latencies.push(step.elapsed);
      }
      if (i === totalFrames - 1) {
        const expectedRgb = `rgb(${parseInt(r, 16)}, ${parseInt(g, 16)}, ${parseInt(b, 16)})`;
        const actualBg = await canvasFrame.evaluate(() => getComputedStyle(document.body).backgroundColor);
        assert.equal(actualBg, expectedRgb, `expected visible canvas body background ${expectedRgb}, got ${actualBg}`);
      }
    }

    // Commit scrub -> exactly 1 undo step, TokensOnly delta, then undo -> exact initial IR.
    const postCommit = await page.evaluate(async () => {
      const { engine, host, initialIr } = window.__bench;
      const committed = await engine.commitTokenScrub({ label: 'Scrub bg' });
      await host.applyDelta(committed.preview_delta);
      const afterCommitUndoDepth = committed.history.undo_depth;
      const undone = engine.undo();
      const restoredIr = engine.exportIr();
      const wasmProd = engine.compileProduction();
      return {
        committedKind: committed.preview_delta.kind,
        recompiled: committed.preview_delta.recompiled_section_count,
        afterCommitUndoDepth,
        undoneChanged: undone.changed,
        restoredMatchesInitial: restoredIr === initialIr,
        prodFiles: wasmProd.files,
      };
    });

    assert.equal(postCommit.committedKind, 'tokens_only');
    assert.equal(postCommit.recompiled, 0);
    assert.equal(postCommit.afterCommitUndoDepth, 1, 'committed gesture allocates exactly 1 undo step');
    assert.equal(postCommit.undoneChanged, true);
    assert.equal(postCommit.restoredMatchesInitial, true, 'undo restores exact initial IR');

    // Verify native solo build matches Wasm production output byte-for-byte
    const nativeOut = path.join(work, 'native-out');
    execFileSync(soloBin, ['build', upgradedPath, nativeOut], {
      cwd: repoRoot,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    for (const [rel, content] of Object.entries(postCommit.prodFiles)) {
      const disk = fs.readFileSync(path.join(nativeOut, rel));
      assert.ok(disk.equals(Buffer.from(content, 'utf8')), `native vs Wasm output mismatch for ${rel}`);
      if (rel.endsWith('.html')) {
        assert.ok(!content.includes('data-sws-'), `preview attribute leaked into ${rel}`);
      }
    }

    const sorted = [...latencies].sort((a, b) => a - b);
    const p50 = percentile(sorted, 50);
    const p95 = percentile(sorted, 95);
    const p99 = percentile(sorted, 99);
    const max = sorted[sorted.length - 1];

    const cpuModel = os.cpus()[0]?.model ?? 'unknown';
    const browserVersion = browser.version();
    console.log(
      `bench-token-scrub: device="${cpuModel}" (${os.cpus().length} cores, Node ${process.version}, Chromium ${browserVersion})`,
    );
    console.log(
      `bench-token-scrub: sws-wasm release=${wasmRawBytes} B raw / ${wasmGzipBytes} B gzip`,
    );
    console.log(
      `bench-token-scrub: 120 frames p50=${p50.toFixed(2)} ms, p95=${p95.toFixed(2)} ms, p99=${p99.toFixed(2)} ms, max=${max.toFixed(2)} ms (target p95 < 16.00 ms)`,
    );
    assert.ok(p95 < 16.0, `p95 latency ${p95.toFixed(2)} ms exceeds 16.00 ms budget`);
  } finally {
    await browser?.close().catch(() => {});
  }
} finally {
  parentServer?.closeAllConnections?.();
  parentServer?.close();
  canvasServer?.closeAllConnections?.();
  canvasServer?.close();
  fs.rmSync(work, { recursive: true, force: true });
}
