#!/usr/bin/env node
// Comprehensive Static Site Import E2E & Standalone Export Verification (#83-#88):
// 1. CLI folder vs ZIP deterministic equivalence, edit, source removal, solo build, solo export --verify,
//    live HTTP asset byte-identity + security header parity + axe WCAG 2.2 AA check.
// 2. Playwright Builder Import Review: inert sandbox="" reference containment (zero script execution,
//    zero form submission, zero navigation out, zero external requests), side-by-side Editable Solo draft,
//    route switching, collision blocking, WCAG 2.2 AA axe scan, and portable save/reopen after source removal.
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { chromium } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

function crc32(bytes) {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i += 1) {
    c ^= bytes[i];
    for (let k = 0; k < 8; k += 1) {
      c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    }
  }
  return (c ^ 0xffffffff) >>> 0;
}

function makePngBytes(width = 4, height = 4, rgb = [20, 90, 140]) {
  function chunk(tag, data) {
    const tagBuf = Buffer.from(tag, 'ascii');
    const lenBuf = Buffer.alloc(4);
    lenBuf.writeUInt32BE(data.length, 0);
    const crcVal = crc32(Buffer.concat([tagBuf, data]));
    const crcBuf = Buffer.alloc(4);
    crcBuf.writeUInt32BE(crcVal, 0);
    return Buffer.concat([lenBuf, tagBuf, data, crcBuf]);
  }
  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  const rowLen = 1 + width * 3;
  const raw = Buffer.alloc(rowLen * height);
  for (let y = 0; y < height; y += 1) {
    const row = y * rowLen;
    raw[row] = 0;
    for (let x = 0; x < width; x += 1) {
      raw[row + 1 + x * 3] = rgb[0];
      raw[row + 1 + x * 3 + 1] = rgb[1];
      raw[row + 1 + x * 3 + 2] = rgb[2];
    }
  }
  const idat = zlib.deflateSync(raw);
  return Buffer.concat([sig, chunk('IHDR', ihdr), chunk('IDAT', idat), chunk('IEND', Buffer.alloc(0))]);
}

function makeGif1x1Bytes() {
  return Buffer.from([
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00,
    0x10, 0x40, 0x80, 0xff, 0xff, 0xff, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3b,
  ]);
}

function buildStoredZip(entries) {
  const chunks = [];
  const central = [];
  let offset = 0;
  for (const [name, data] of entries) {
    const nameBytes = Buffer.from(name, 'utf8');
    const crc = crc32(data);
    const local = Buffer.alloc(30 + nameBytes.length);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBytes.length, 26);
    nameBytes.copy(local, 30);
    chunks.push(local, data);

    const cd = Buffer.alloc(46 + nameBytes.length);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(0x031e, 4);
    cd.writeUInt16LE(20, 6);
    cd.writeUInt32LE(crc, 16);
    cd.writeUInt32LE(data.length, 20);
    cd.writeUInt32LE(data.length, 24);
    cd.writeUInt16LE(nameBytes.length, 28);
    cd.writeUInt32LE(offset, 42);
    nameBytes.copy(cd, 46);
    central.push(cd);
    offset += local.length + data.length;
  }
  const cdBuf = Buffer.concat(central);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cdBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  return Buffer.concat([...chunks, cdBuf, eocd]);
}

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function parseHeadersProfile(filePath) {
  const raw = fs.readFileSync(filePath, 'utf8');
  const headers = {};
  for (const line of raw.split('\n')) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('/*') || trimmed.startsWith('#')) continue;
    const idx = trimmed.indexOf(':');
    if (idx > 0) {
      headers[trimmed.slice(0, idx).trim()] = trimmed.slice(idx + 1).trim();
    }
  }
  return headers;
}

function contentTypeFor(filePath) {
  if (filePath.endsWith('.js') || filePath.endsWith('.mjs')) return 'application/javascript; charset=utf-8';
  if (filePath.endsWith('.wasm')) return 'application/wasm';
  if (filePath.endsWith('.css')) return 'text/css; charset=utf-8';
  if (filePath.endsWith('.html')) return 'text/html; charset=utf-8';
  if (filePath.endsWith('.json')) return 'application/json; charset=utf-8';
  if (filePath.endsWith('.png')) return 'image/png';
  if (filePath.endsWith('.gif')) return 'image/gif';
  if (filePath.endsWith('.webp')) return 'image/webp';
  if (filePath.endsWith('.jpg') || filePath.endsWith('.jpeg')) return 'image/jpeg';
  return 'application/octet-stream';
}

function resolveUnder(rootDir, reqPath) {
  const rel = reqPath.replace(/^\/+/, '');
  const candidate = path.resolve(rootDir, rel);
  if (candidate !== rootDir && !candidate.startsWith(rootDir + path.sep)) return null;
  return candidate;
}

function findFirstH1TextUid(ir) {
  const stack = [...(ir.pages[0]?.body || [])];
  while (stack.length > 0) {
    const n = stack.shift();
    if (n?.tag === 'h1' && Array.isArray(n.children)) {
      const txt = n.children.find((c) => c.type === 'text');
      if (txt?.uid) return txt.uid;
    }
    if (Array.isArray(n?.children)) stack.unshift(...n.children);
  }
  return null;
}

function findImageNodesMissingAlt(ir) {
  const found = [];
  for (const page of ir.pages || []) {
    const stack = [...(page.body || [])];
    while (stack.length > 0) {
      const n = stack.shift();
      if (n?.tag === 'img') {
        const alt = n.attrs?.alt;
        if (!alt || !alt.trim()) found.push(n);
      }
      if (Array.isArray(n?.children)) stack.unshift(...n.children);
    }
  }
  return found;
}

// 1. Ensure fresh Builder dist and release Wasm + CLI.
execFileSync(process.execPath, [path.join(repoRoot, 'apps/builder/build.mjs'), '--check'], {
  cwd: repoRoot,
  stdio: 'inherit',
});

const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-import-e2e-'));
let exportServer;
let builderServer;
let browser;

try {
  execFileSync(
    'cargo',
    ['build', '--target', 'wasm32-unknown-unknown', '--release', '-p', 'sws-wasm', '--features', 'pack-hospitality', '--locked'],
    { cwd: repoRoot, stdio: 'inherit' },
  );
  execFileSync(
    'cargo',
    ['build', '-p', 'sws-cli', '--features', 'pack-hospitality', '--locked'],
    { cwd: repoRoot, stdio: 'inherit' },
  );
  const wasmOutDir = path.join(tmpDir, 'wasm');
  fs.mkdirSync(wasmOutDir, { recursive: true });
  execFileSync(
    'wasm-bindgen',
    [
      '--target',
      'web',
      '--remove-name-section',
      '--remove-producers-section',
      '--out-dir',
      wasmOutDir,
      path.join(repoRoot, 'target/wasm32-unknown-unknown/release/sws_wasm.wasm'),
    ],
    { cwd: repoRoot, stdio: 'inherit' },
  );
  const soloBin = path.join(repoRoot, 'target/debug/solo');

  // 2. Construct fictional static site folder & matching ZIP.
  const pngBytes = makePngBytes(12, 8, [32, 110, 82]);
  const gifBytes = makeGif1x1Bytes();
  const svgBytes = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" r="6"/></svg>', 'utf8');
  const cssBytes = Buffer.from('body { background: #FAF3E0; color: #1F2937; font-family: serif; }\n.evil-marker { content: "x"; }\n', 'utf8');
  const indexHtmlBytes = Buffer.from(
    `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Meadow Bakery</title><meta name="description" content="Fictional neighborhood sourdough bakery."><link rel="stylesheet" href="css/theme.css"><script src="https://evil.example/tracker.js"></script><script>window.__pwned = true; document.body.dataset.pwned = "yes";</script></head><body><header><nav aria-label="Primary"><a href="index.html">Home</a> <a id="ext-link" href="https://evil.example/out">External</a> <a href="about.html#hours">Hours</a></nav></header><main><h1>Meadow Bakery</h1><p>Stone-ground loaves baked each morning on Oak Ridge Way.</p><img src="images/loaf.png" alt="Crusty sourdough boule"><img src="images/steam.gif"><img src="images/badge.svg" alt="Omitted SVG"><form id="evil-form" action="https://evil.example/submit" method="post"><label for="q">Note</label><input id="q" name="q" type="text"><button id="evil-submit" type="submit">Send</button></form></main></body></html>`,
    'utf8',
  );
  const aboutHtmlBytes = Buffer.from(
    `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>About Meadow Bakery</title><link rel="stylesheet" href="css/theme.css"></head><body><header><nav aria-label="Primary"><a href="index.html">Home</a></nav></header><main><h1>About Meadow Bakery</h1><section id="hours"><h2>Bakery Hours</h2><p>Open Wednesday through Sunday from 07:00 to 15:00.</p></section></main></body></html>`,
    'utf8',
  );

  const srcDir = path.join(tmpDir, 'meadow-bakery');
  fs.mkdirSync(path.join(srcDir, 'css'), { recursive: true });
  fs.mkdirSync(path.join(srcDir, 'images'), { recursive: true });
  fs.writeFileSync(path.join(srcDir, 'index.html'), indexHtmlBytes);
  fs.writeFileSync(path.join(srcDir, 'about.html'), aboutHtmlBytes);
  fs.writeFileSync(path.join(srcDir, 'css/theme.css'), cssBytes);
  fs.writeFileSync(path.join(srcDir, 'images/loaf.png'), pngBytes);
  fs.writeFileSync(path.join(srcDir, 'images/steam.gif'), gifBytes);
  fs.writeFileSync(path.join(srcDir, 'images/badge.svg'), svgBytes);

  const zipPath = path.join(tmpDir, 'meadow-bakery.zip');
  const zipBuf = buildStoredZip([
    ['index.html', indexHtmlBytes],
    ['about.html', aboutHtmlBytes],
    ['css/theme.css', cssBytes],
    ['images/loaf.png', pngBytes],
    ['images/steam.gif', gifBytes],
    ['images/badge.svg', svgBytes],
  ]);
  fs.writeFileSync(zipPath, zipBuf);

  // 3. CLI folder vs ZIP import determinism + SVG omission + missing-alt repair + source deletion + export (#83-#86).
  const projFolder = path.join(tmpDir, 'proj-folder');
  const projZip = path.join(tmpDir, 'proj-zip');
  execFileSync(soloBin, ['import', srcDir, projFolder], { cwd: repoRoot, stdio: 'inherit' });
  execFileSync(soloBin, ['import', zipPath, projZip], { cwd: repoRoot, stdio: 'inherit' });

  const irFolderText = fs.readFileSync(path.join(projFolder, 'site.ir.json'), 'utf8');
  const irZipText = fs.readFileSync(path.join(projZip, 'site.ir.json'), 'utf8');
  assert.equal(irFolderText, irZipText, 'folder and ZIP import must produce identical site.ir.json');
  assert.equal(
    fs.readFileSync(path.join(projFolder, 'assets-manifest.json'), 'utf8'),
    fs.readFileSync(path.join(projZip, 'assets-manifest.json'), 'utf8'),
    'folder and ZIP import must produce identical assets-manifest.json',
  );

  const report = JSON.parse(fs.readFileSync(path.join(projFolder, 'import-report.json'), 'utf8'));
  assert.equal(report.ok, true);
  assert.ok(
    report.diagnostics.some((d) => d.path.includes('badge.svg') && d.severity !== 'error'),
    'SVG must be omitted with diagnostic',
  );

  const manifest = JSON.parse(fs.readFileSync(path.join(projFolder, 'assets-manifest.json'), 'utf8'));
  const pngEntry = manifest.entries.find((e) => e.content_type === 'image/png');
  const gifEntry = manifest.entries.find((e) => e.content_type === 'image/gif');
  assert.ok(pngEntry && gifEntry, 'PNG and GIF entries present in manifest');
  assert.equal(pngEntry.sha256, sha256(pngBytes));
  assert.equal(gifEntry.sha256, sha256(gifBytes));

  // Edit heading and add alt to the GIF <img> before deleting sources.
  const folderIr = JSON.parse(irFolderText);
  const h1TextUid = findFirstH1TextUid(folderIr);
  assert.ok(h1TextUid, 'imported h1 text node uid');
  const missingAltImgs = findImageNodesMissingAlt(folderIr);
  assert.ok(missingAltImgs.length >= 1, 'steam.gif initially missing alt');

  const commands = [
    { op: 'set_text', uid: h1TextUid, value: 'Meadow Bakery — Fresh Daily' },
    ...missingAltImgs.map((img) => ({
      op: 'set_attr',
      uid: img.uid,
      attr: 'alt',
      value: 'Fresh loaf steam icon',
    })),
  ];
  const batchPath = path.join(tmpDir, 'edit-batch.json');
  fs.writeFileSync(batchPath, JSON.stringify({ version: 1, commands }, null, 2));
  execFileSync(
    soloBin,
    ['edit', 'apply', path.join(projFolder, 'site.ir.json'), batchPath, '--out', path.join(projFolder, 'site.ir.json')],
    { cwd: repoRoot, stdio: 'inherit' },
  );

  // Delete original source folder and ZIP completely before build & export.
  fs.rmSync(srcDir, { recursive: true, force: true });
  fs.rmSync(zipPath, { force: true });
  assert.ok(!fs.existsSync(srcDir) && !fs.existsSync(zipPath));

  const builtDir = path.join(tmpDir, 'built');
  const exportDir = path.join(tmpDir, 'exported');
  execFileSync(soloBin, ['build', path.join(projFolder, 'site.ir.json'), builtDir], { cwd: repoRoot, stdio: 'inherit' });
  execFileSync(
    soloBin,
    ['export', path.join(projFolder, 'site.ir.json'), exportDir, '--static', '--verify'],
    { cwd: repoRoot, stdio: 'inherit' },
  );

  const exportPublicDir = fs.existsSync(path.join(exportDir, 'public/index.html'))
    ? path.join(exportDir, 'public')
    : exportDir;
  const exportHeaders = parseHeadersProfile(path.join(exportPublicDir, '_headers'));
  exportServer = http.createServer((req, res) => {
    const reqPath = new URL(req.url, 'http://127.0.0.1').pathname;
    let filePath = resolveUnder(exportPublicDir, reqPath === '/' ? '/index.html' : reqPath);
    if (filePath && fs.existsSync(filePath) && fs.statSync(filePath).isDirectory()) {
      filePath = path.join(filePath, 'index.html');
    } else if (filePath && !fs.existsSync(filePath)) {
      const idx = path.join(filePath, 'index.html');
      if (fs.existsSync(idx)) filePath = idx;
    }
    if (!filePath || !fs.existsSync(filePath) || !fs.statSync(filePath).isFile()) {
      res.writeHead(404);
      res.end('Not found');
      return;
    }
    res.writeHead(200, { ...exportHeaders, 'Content-Type': contentTypeFor(filePath) });
    fs.createReadStream(filePath).pipe(res);
  });
  await new Promise((resolve) => exportServer.listen(0, '127.0.0.1', resolve));
  const exportBase = `http://127.0.0.1:${exportServer.address().port}`;

  const homeRes = await fetch(`${exportBase}/`);
  assert.equal(homeRes.status, 200);
  const homeHtml = await homeRes.text();
  assert.ok(homeHtml.includes('Meadow Bakery — Fresh Daily'), 'edited heading present in export');
  assert.ok(homeHtml.includes('href="/about#hours"'), 'normalized route + anchor link preserved');
  assert.ok(homeHtml.includes('href="https://evil.example/out"'), 'external anchor link preserved');
  assert.ok(!homeHtml.includes('window.__pwned') && !homeHtml.includes('tracker.js') && !homeHtml.includes('<script') && !homeHtml.includes('<form'), 'zero source script/form leakage');

  const aboutRes = await fetch(`${exportBase}/about/`);
  assert.equal(aboutRes.status, 200);
  const aboutHtml = await aboutRes.text();
  assert.ok(aboutHtml.includes('Bakery Hours'));

  const pngOut = Buffer.from(await (await fetch(`${exportBase}${pngEntry.src}`)).arrayBuffer());
  assert.equal(sha256(pngOut), sha256(pngBytes), 'exported PNG matches original bytes');
  const gifOut = Buffer.from(await (await fetch(`${exportBase}${gifEntry.src}`)).arrayBuffer());
  assert.equal(sha256(gifOut), sha256(gifBytes), 'exported GIF matches original bytes');

  const cssOut = await (await fetch(`${exportBase}/styles.css`)).text();
  assert.ok(!cssOut.includes('#FAF3E0') && !cssOut.includes('.evil-marker'), 'zero source CSS copied to export');

  // 4. Serve Builder and run Playwright inert reference + side-by-side + collision + reopen tests (#87, #88).
  const builderDist = path.join(repoRoot, 'apps/builder/dist');
  const canvasHeaders = parseHeadersProfile(path.join(repoRoot, 'crates/sws-security/profiles/canvas.headers'));
  builderServer = http.createServer((req, res) => {
    const reqPath = new URL(req.url, 'http://127.0.0.1').pathname;
    if (reqPath.startsWith('/wasm/')) {
      const wp = resolveUnder(wasmOutDir, reqPath.slice('/wasm/'.length));
      if (!wp || !fs.existsSync(wp)) {
        res.writeHead(404);
        res.end('Not found');
        return;
      }
      res.writeHead(200, { 'Content-Type': contentTypeFor(wp), 'Cache-Control': 'no-store' });
      fs.createReadStream(wp).pipe(res);
      return;
    }
    const target = resolveUnder(builderDist, reqPath === '/' ? '/index.html' : reqPath);
    if (!target || !fs.existsSync(target) || !fs.statSync(target).isFile()) {
      res.writeHead(404);
      res.end('Not found');
      return;
    }
    const headers = reqPath === '/canvas.html'
      ? { ...canvasHeaders, 'Content-Security-Policy': canvasHeaders['Content-Security-Policy'].replace("frame-ancestors 'none'", `frame-ancestors http://127.0.0.1:${builderServer.address().port}`), 'Content-Type': contentTypeFor(target), 'Cache-Control': 'no-store' }
      : { 'Content-Type': contentTypeFor(target), 'Cache-Control': 'no-store' };
    res.writeHead(200, headers);
    fs.createReadStream(target).pipe(res);
  });
  await new Promise((resolve) => builderServer.listen(0, '127.0.0.1', resolve));
  const builderBase = `http://127.0.0.1:${builderServer.address().port}`;

  browser = await chromium.launch({ headless: true });
  const context = await browser.newContext();
  const page = await context.newPage();
  page.setDefaultTimeout(10000);

  const externalRequests = [];
  page.on('request', (req) => {
    const u = req.url();
    if (!u.startsWith('http://127.0.0.1:') && !u.startsWith('data:') && !u.startsWith('about:') && !u.startsWith('blob:')) {
      externalRequests.push(u);
    }
  });

  // Any request for a raw /assets/ path on the Builder origin means a snapshot or applied
  // delta leaked a non-inlined asset URL (rewriteDeltaForCanvas regression, #88).
  const assetUrlRequests = [];
  page.on('request', (req) => {
    const u = req.url();
    if (u.startsWith(builderBase) && /\/assets\//.test(new URL(u).pathname)) {
      assetUrlRequests.push(u);
    }
  });

  // Unhandled page errors (e.g. an import promise rejecting without a catch, F-02) must
  // never occur during the session. Collectors survive navigation/reload.
  const pageErrors = [];
  page.on('pageerror', (err) => pageErrors.push(String(err)));

  // 4a. Verify exported static pages pass axe WCAG 2.2 AA.
  console.log('test-static-import-e2e: 4a exported axe check');
  await page.goto(`${exportBase}/`, { waitUntil: 'networkidle' });
  const exportAxe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']).analyze();
  assert.equal(exportAxe.violations.length, 0, `exported site axe violations: ${JSON.stringify(exportAxe.violations)}`);

  // 4b. Verify Builder Import Review + Inert Reference containment.
  console.log('test-static-import-e2e: 4b opening builder');
  await page.goto(builderBase, { waitUntil: 'networkidle' });
  await page.waitForFunction(() => Boolean(window.__swsBuilder?.importStaticFiles));

  const folderPayload = {
    sourceName: 'meadow-bakery',
    files: [
      { path: 'index.html', bytes_base64: indexHtmlBytes.toString('base64') },
      { path: 'about.html', bytes_base64: aboutHtmlBytes.toString('base64') },
      { path: 'css/theme.css', bytes_base64: cssBytes.toString('base64') },
      { path: 'images/loaf.png', bytes_base64: pngBytes.toString('base64') },
      { path: 'images/steam.gif', bytes_base64: gifBytes.toString('base64') },
      { path: 'images/badge.svg', bytes_base64: svgBytes.toString('base64') },
    ],
  };

  await page.evaluate((payload) => window.__swsBuilder.importStaticFiles(payload), folderPayload);
  await page.waitForSelector('[data-testid="import-review-panel"]');

  const refAttrs = await page.evaluate(() => {
    const el = document.getElementById('sws-import-reference-frame');
    const draft = document.getElementById('sws-import-draft-frame');
    return {
      sandbox: el?.getAttribute('sandbox'),
      referrerpolicy: el?.getAttribute('referrerpolicy'),
      srcdoc: el?.getAttribute('srcdoc') || '',
      draftSandbox: draft?.getAttribute('sandbox'),
      draftSrcdoc: draft?.getAttribute('srcdoc') || '',
    };
  });
  assert.equal(refAttrs.sandbox, '', 'reference iframe must enforce empty sandbox=""');
  assert.equal(refAttrs.referrerpolicy, 'no-referrer');
  assert.ok(!refAttrs.srcdoc.includes('window.__pwned') && !refAttrs.srcdoc.includes('<script'), 'scripts stripped from reference srcdoc');
  assert.ok(refAttrs.srcdoc.includes("default-src 'none'; script-src 'none'"), 'hardened CSP embedded in reference srcdoc');
  assert.ok(refAttrs.srcdoc.includes('data:image/png;base64,'), 'portable raster inlined as data URI in reference');
  assert.ok(refAttrs.srcdoc.includes('Meadow Bakery'), 'reference renders source content');
  assert.equal(refAttrs.draftSandbox, '', 'draft preview iframe enforces empty sandbox=""');
  assert.ok(refAttrs.draftSrcdoc.includes('Meadow Bakery'), 'draft preview renders Solo IR heading');
  assert.equal(await page.evaluate(() => window.__pwned ?? null), null, 'script must not affect parent window');

  // Native click on the real external anchor inside the inert reference frame must not
  // navigate the top window or fire external requests (F-11: real anchor click, no blind
  // fixed-pixel mouse offsets).
  const urlBefore = page.url();
  const refAnchor = page.frameLocator('#sws-import-reference-frame').locator('a#ext-link');
  assert.ok(await refAnchor.isVisible(), 'reference frame exposes the external anchor');
  let containmentClickMode;
  try {
    await refAnchor.click({ timeout: 5000 });
    containmentClickMode = 'native Playwright click inside the sandbox="" srcdoc frame';
  } catch (err) {
    // sandbox="" gives the frame an opaque origin; if Playwright refuses the pointer click,
    // fall back to dispatching el.click() on the frame's own document (via CDP) after proving
    // the anchor is the topmost element at its center point.
    containmentClickMode = `evaluate-dispatch fallback after: ${String(err.message).split('\n')[0]}`;
    await refAnchor.evaluate((el) => {
      const rect = el.getBoundingClientRect();
      const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
      if (hit !== el && !el.contains(hit)) {
        throw new Error(`elementFromPoint hit ${hit?.tagName ?? 'null'} instead of a#ext-link`);
      }
      el.click();
    });
  }
  console.log(`test-static-import-e2e: containment click mode: ${containmentClickMode}`);
  assert.equal(page.url(), urlBefore, 'clicking inside reference iframe cannot navigate top window');
  assert.deepEqual(externalRequests, [], 'zero external requests allowed from reference preview');

  // Switch route button and verify both reference & draft previews update to /about.
  await page.getByRole('button', { name: /about\.html -> \/about/i }).click();
  await page.waitForFunction(() =>
    document.getElementById('sws-import-draft-frame')?.getAttribute('srcdoc')?.includes('Bakery Hours') &&
    document.getElementById('sws-import-reference-frame')?.getAttribute('srcdoc')?.includes('Bakery Hours'),
  );

  // Axe WCAG 2.2 AA audit on Import Review dialog (exclude inert sandbox="" iframes that block scripts).
  console.log('test-static-import-e2e: 4b modal axe check');
  const modalAxe = await new AxeBuilder({ page })
    .include('[data-testid="import-review-panel"]')
    .exclude('iframe')
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
    .analyze();
  assert.equal(modalAxe.violations.length, 0, `Import Review axe violations: ${JSON.stringify(modalAxe.violations)}`);

  // 4c. Route collision blocking check.
  console.log('test-static-import-e2e: 4c route collision check');
  await page.evaluate((payload) => window.__swsBuilder.importStaticFiles(payload), {
    sourceName: 'collision-site',
    files: [
      { path: 'index.html', bytes_base64: Buffer.from('<!doctype html><html lang="en"><head><title>H</title></head><body><main><h1>Home</h1></main></body></html>').toString('base64') },
      { path: 'about.html', bytes_base64: aboutHtmlBytes.toString('base64') },
      { path: 'about/index.html', bytes_base64: aboutHtmlBytes.toString('base64') },
    ],
  });
  await page.waitForSelector('[data-testid="import-blocking-errors"]');
  assert.equal(await page.locator('[data-testid="import-open-builder-btn"]').isDisabled(), true);
  assert.equal(await page.locator('[data-testid="import-save-project-btn"]').isDisabled(), true);

  // 4c-bis. Real file-picker wiring (F-22): setInputFiles on the actual #sws-import-zip-input
  // must drive handleZipSelect -> importStaticZip end-to-end (import completes, review panel
  // updates to the new source). Hermetic: tiny fixture ZIP inside tmpDir, removed in finally.
  console.log('test-static-import-e2e: 4c-bis file picker wiring check');
  const pickerZipPath = path.join(tmpDir, 'picker-probe.zip');
  fs.writeFileSync(
    pickerZipPath,
    buildStoredZip([
      [
        'index.html',
        Buffer.from(
          '<!doctype html><html lang="en"><head><title>Picker Probe</title></head><body><main><h1>Picker Probe Site</h1></main></body></html>',
          'utf8',
        ),
      ],
    ]),
  );
  try {
    const dialogOpen = await page.evaluate(() => Boolean(document.querySelector('dialog.sws-dialog-wide')?.open));
    if (!dialogOpen) {
      await page.locator('[data-testid="open-import-modal-btn"]').click();
    }
    await page.waitForSelector('[data-testid="import-review-panel"]');
    await page.locator('#sws-import-zip-input').setInputFiles(pickerZipPath);
    await page.waitForFunction(() =>
      document.getElementById('sws-import-draft-frame')?.getAttribute('srcdoc')?.includes('Picker Probe Site'),
    );
    assert.match(
      (await page.locator('.sws-import-summary').textContent()) || '',
      /Ready: 1 route\(s\)/,
      'file-picker ZIP import completes into a ready review state',
    );
    assert.equal(
      await page.locator('[data-testid="import-open-builder-btn"]').isDisabled(),
      false,
      'file-picker import must be acceptable',
    );
    await page.locator('[data-testid="import-close-btn"]').click();
    await page.waitForFunction(() => !document.querySelector('dialog.sws-dialog-wide')?.open);
  } finally {
    fs.rmSync(pickerZipPath, { force: true });
  }

  // 4c-ter. F-02: an oversized archive is rejected BEFORE any bytes are read — the
  // file.size pre-check against IMPORT_LIMITS.max_archive_bytes must surface a clean,
  // accessible error (role="alert") and clear any stale accept-able review draft.
  console.log('test-static-import-e2e: 4c-ter oversized archive pre-read rejection');
  const dialogOpen4ter = await page.evaluate(() =>
    Boolean(document.querySelector('dialog.sws-dialog-wide')?.open),
  );
  if (!dialogOpen4ter) {
    await page.locator('[data-testid="open-import-modal-btn"]').click();
  }
  await page.waitForSelector('[data-testid="import-review-panel"]');
  const oversizedZipPath = path.join(tmpDir, 'oversized-probe.zip');
  // 21 MiB > the 20 MiB archive limit; content is irrelevant — the pre-check only
  // inspects file.size, so nothing here is ever parsed or read into the heap.
  fs.writeFileSync(oversizedZipPath, Buffer.alloc(21 * 1024 * 1024));
  try {
    await page.locator('#sws-import-zip-input').setInputFiles(oversizedZipPath);
    const errorSection = page.locator('[data-testid="import-error"]');
    await errorSection.waitFor({ timeout: 5000 });
    const errorText = (await errorSection.textContent()) || '';
    assert.match(errorText, /archive limit/i, 'oversized archive is rejected with a clean accessible error');
    assert.equal(
      await page.evaluate(() => window.__swsBuilder.getState().importReview),
      null,
      'a rejected selection must clear any stale accept-able review draft',
    );
  } finally {
    fs.rmSync(oversizedZipPath, { force: true });
  }

  // 4c-quater. BUILDER-1: a dismissal while an import is in flight must not be fought
  // over — the dismiss-epoch guard means a completing import never re-opens a dialog the
  // user dismissed, while still landing its review result. The close is dispatched in the
  // SAME evaluate that fires the import so it deterministically lands while importBusy is
  // true (busy is set synchronously at call time; the synchronous wasm work runs only on
  // the next microtask, after the close has bumped the epoch).
  console.log('test-static-import-e2e: 4c-quater cancel-mid-flight dismiss');
  const bigZipPages = [];
  for (let i = 0; i < 6; i += 1) {
    const filler = 'x'.repeat(700 * 1024);
    bigZipPages.push([
      `page-${i}.html`,
      Buffer.from(
        `<!doctype html><html lang="en"><head><title>Big ${i}</title></head><body><main><h1>Big Page ${i}</h1><p>${filler}</p></main></body></html>`,
        'utf8',
      ),
    ]);
  }
  const bigZipBuf = buildStoredZip(bigZipPages);
  assert.ok(bigZipBuf.length > 1024 * 1024, 'cancel-mid-flight fixture must exceed 1 MiB');
  await page.evaluate(async (b64) => {
    const bin = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    window.__bigImport = window.__swsBuilder
      .importStaticZip('big-probe.zip', bin)
      .catch((err) => ({ threw: String(err) }));
    window.__swsBuilder.closeImportModal();
  }, bigZipBuf.toString('base64'));
  const bigRes = await page.evaluate(() => window.__bigImport);
  assert.equal(bigRes.threw, undefined, 'mid-flight import must complete without throwing');
  assert.equal(bigRes.ok, true, 'mid-flight import result is ok');
  assert.equal(
    await page.evaluate(() => Boolean(document.querySelector('dialog.sws-dialog-wide')?.open)),
    false,
    'a dismiss while importBusy must not be overridden by the completing import',
  );
  assert.ok(
    await page.evaluate(() => window.__swsBuilder.getState().importReview !== null),
    'the completing import still lands its review result (only the modal re-open is gated)',
  );
  await page.waitForFunction(
    () => document.getElementById('sws-import-zip-input')?.disabled === false,
    undefined,
    { timeout: 10000 },
  );

  // 4d. Re-import ZIP archive, accept into Builder, save portable project, reload, reopen cleanly.
  console.log('test-static-import-e2e: 4d zip import and reopen check');
  const zipRes = await page.evaluate(
    async (b64) => {
      const bin = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      return window.__swsBuilder.importStaticZip('meadow-bakery.zip', bin);
    },
    zipBuf.toString('base64'),
  );
  assert.equal(zipRes.ok, true);
  assert.equal(await page.locator('[data-testid="import-open-builder-btn"]').isDisabled(), false);
  await page.locator('[data-testid="import-open-builder-btn"]').click();
  await page.waitForFunction(() =>
    window.__swsBuilder.getState().importedAssetCount === 2 &&
    !document.querySelector('dialog.sws-dialog-wide')?.open &&
    window.__swsBuilder.getState().stateSummary?.name?.includes('Meadow'),
  );
  const initialDiags = await page.evaluate(() => window.__swsBuilder.getState().compilerDiagnostics);
  assert.ok(
    initialDiags.some((d) => d.code === 'img_missing_alt'),
    'missing alt in imported site must surface img_missing_alt in Builder diagnostics without inventing alt',
  );

  // 4d-i. Delta-rewrite coverage (#88, F-04): with a NON-EMPTY imported-asset map, one node
  // edit must route through rewriteDeltaForCanvas — the edited text renders in the canvas,
  // no raw /assets/ URL leaks into the applied delta (images stay data: URIs), and the
  // compiler diagnostic set stays exactly as it was before the edit.
  console.log('test-static-import-e2e: 4d-i delta rewrite after post-accept edit');
  const editTarget = await page.evaluate(() => {
    const outline = window.__swsBuilder.getState().outline;
    let index = 0;
    const walk = (nodes) => {
      for (const n of nodes || []) {
        index += 1;
        if (n.tag === 'h1') {
          const textChild = (n.children || []).find((c) => c.kind === 'text');
          if (textChild) {
            index += 1; // the text child is the next pre-order treeitem after its h1 parent
            return { treeIndex: index, uid: textChild.uid };
          }
        }
        const nested = walk(n.children);
        if (nested) return nested;
      }
      return null;
    };
    return walk(outline?.nodes || []);
  });
  assert.ok(editTarget && editTarget.uid && editTarget.treeIndex > 0, 'imported site exposes an h1 text node');

  // Select the h1 text node in the layer tree (mirrors test-builder-e2e edit flows), then
  // commit the edit through the Node inspector textarea (onChange -> setSelectedText ->
  // dispatchBatch set_text -> applyPostMutation -> rewriteDeltaForCanvas).
  await page.locator('[role="tree"] > li').nth(editTarget.treeIndex - 1).locator('button.sws-node-select-btn').click();
  await page.waitForFunction((uid) => window.__swsBuilder.getState().stateSummary?.selected_uid === uid, editTarget.uid);
  await page.locator('#sws-tab-node').click();
  const nodeTextInput = page.locator('#sws-node-text');
  await nodeTextInput.waitFor();
  assert.equal(await nodeTextInput.inputValue(), 'Meadow Bakery', 'node inspector shows the imported h1 text');
  const editedHeading = 'Meadow Bakery — Delta Rewrite Probe';
  await nodeTextInput.fill(editedHeading);
  await nodeTextInput.blur(); // plain Preact onChange = native change event, which fires on blur

  // The canvas must render the edited text through the delta path.
  const canvasPreview = page.frameLocator('#sws-preview-frame');
  await canvasPreview.locator('h1', { hasText: editedHeading }).first().waitFor({ timeout: 10000 });
  assert.equal(
    (await canvasPreview.locator('h1').first().textContent())?.trim(),
    editedHeading,
    'canvas renders the edited heading through the delta-rewrite path',
  );

  // rewriteDeltaForCanvas must have inlined every /assets/ reference: the canvas img stays a
  // data: URI and no raw /assets/ URL survives anywhere in the applied canvas DOM.
  const canvasImgSrcAfterEdit = await canvasPreview.locator('img[alt="Crusty sourdough boule"]').getAttribute('src');
  assert.ok(
    canvasImgSrcAfterEdit?.startsWith('data:image/png;base64,'),
    `canvas img stays a data: URI after delta rewrite (got ${String(canvasImgSrcAfterEdit).slice(0, 60)})`,
  );
  const rawAssetLeaks = await canvasPreview
    .locator('img, source, a')
    .evaluateAll((els) =>
      els
        .map((el) => el.getAttribute('src') || el.getAttribute('href') || '')
        .filter((v) => /(^|\/)assets\//.test(v)),
    );
  assert.deepEqual(rawAssetLeaks, [], 'no raw /assets/ URL may reach the applied canvas delta');

  // Diagnostics stay clean: the edit must not change the compiler diagnostic set (the
  // pre-existing img_missing_alt error is deliberate for this fixture, not introduced here).
  const postEditDiags = await page.evaluate(() => window.__swsBuilder.getState().compilerDiagnostics);
  const diagKey = (d) => `${d.level}:${d.code}:${d.path}`;
  assert.deepEqual(
    postEditDiags.map(diagKey).sort(),
    initialDiags.map(diagKey).sort(),
    'the delta-rewrite edit must not change the compiler diagnostic set',
  );

  // Import ZIP with user-supplied alt fixed, accept into Builder, save portable project, reload, reopen cleanly.
  const cleanHtmlBytes = Buffer.from(
    indexHtmlBytes.toString('utf8').replace('<img src="images/steam.gif">', '<img src="images/steam.gif" alt="Steam badge">'),
    'utf8',
  );
  const cleanZipBuf = buildStoredZip([
    ['index.html', cleanHtmlBytes],
    ['about.html', aboutHtmlBytes],
    ['images/loaf.png', pngBytes],
    ['images/steam.gif', gifBytes],
  ]);
  const cleanRes = await page.evaluate(
    async (b64) => {
      const bin = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      return window.__swsBuilder.importStaticZip('meadow-clean.zip', bin);
    },
    cleanZipBuf.toString('base64'),
  );
  assert.equal(cleanRes.ok, true);
  await page.locator('[data-testid="import-open-builder-btn"]').click();
  await page.waitForFunction(() =>
    window.__swsBuilder.getState().importedAssetCount === 2 &&
    !document.querySelector('dialog.sws-dialog-wide')?.open,
  );

  // Verify CanvasHost renders copied raster data URI cleanly in isolated preview canvas.
  const previewFrame = page.frameLocator('#sws-preview-frame');
  await previewFrame.locator('img[alt="Crusty sourdough boule"]').waitFor();
  const canvasImgSrc = await previewFrame.locator('img[alt="Crusty sourdough boule"]').getAttribute('src');
  assert.ok(canvasImgSrc && canvasImgSrc.startsWith('data:image/png;base64,'), `canvas preview resolves copied raster asset (got ${String(canvasImgSrc).slice(0, 80)})`);

  let savedProjectJson = null;
  await page.evaluate(async () => {
    window.__capturedSave = null;
    await window.__swsBuilder.saveLocalProject((jsonText, name) => {
      window.__capturedSave = { jsonText, name };
      return name;
    });
  });
  savedProjectJson = await page.evaluate(() => window.__capturedSave?.jsonText);
  assert.ok(savedProjectJson && savedProjectJson.includes('sws-local-project-v1'));

  // Reload Builder completely cleanly and reopen saved local project.
  await page.reload({ waitUntil: 'networkidle' });
  await page.waitForFunction(() => Boolean(window.__swsBuilder?.openLocalProject));
  await page.evaluate((text) => window.__swsBuilder.openLocalProject(text, { fileName: 'meadow.sws-project.json' }), savedProjectJson);
  await page.waitForFunction(() => window.__swsBuilder.getState().importedAssetCount === 2);
  await previewFrame.locator('img[alt="Crusty sourdough boule"]').waitFor();
  const prodCheck = await page.evaluate(() => window.__swsBuilder.compileProduction());
  assert.ok(prodCheck.files['index.html'].includes('Meadow Bakery'));
  assert.deepEqual(externalRequests, [], 'zero external network requests during entire Builder session');
  assert.deepEqual(
    assetUrlRequests,
    [],
    'no raw /assets/ URL ever requested from the Builder origin (delta rewrite must inline data URIs)',
  );
  assert.deepEqual(
    pageErrors,
    [],
    'zero unhandled page errors during the entire Builder session (import failures must surface cleanly)',
  );

  console.log('test-static-import-e2e: ALL CLI, ZIP/folder parity, export, inert sandbox, axe WCAG 2.2 AA, and save/reopen checks PASSED');
} finally {
  await browser?.close().catch(() => {});
  exportServer?.closeAllConnections?.();
  exportServer?.close();
  builderServer?.closeAllConnections?.();
  builderServer?.close();
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
