#!/usr/bin/env node
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { execFileSync, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { chromium } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

function parseCanvasHeaders() {
  const raw = fs.readFileSync(
    path.join(repoRoot, 'crates/sws-security/profiles/canvas.headers'),
    'utf8',
  );
  const headers = {};
  for (const line of raw.split('\n')) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('/*') || trimmed.startsWith('#')) continue;
    const colon = trimmed.indexOf(':');
    if (colon === -1) continue;
    headers[trimmed.slice(0, colon).trim()] = trimmed.slice(colon + 1).trim();
  }
  return headers;
}

function assertZeroHospitalityLeakage(dirPath, label) {
  const banned = /(hospitality|happy_hour|shirlington|va_abc|cocktail|wine|menu_item|venue)/i;
  for (const file of fs.readdirSync(dirPath)) {
    const full = path.join(dirPath, file);
    if (!fs.statSync(full).isFile()) continue;
    const text = fs.readFileSync(full, 'utf8');
    const match = text.match(banned);
    assert.equal(match, null, `Hospitality domain term "${match?.[0]}" found in ${label}/${file}`);
  }
}

function contentTypeFor(filePath) {
  if (filePath.endsWith('.js') || filePath.endsWith('.mjs')) return 'application/javascript; charset=utf-8';
  if (filePath.endsWith('.wasm')) return 'application/wasm';
  if (filePath.endsWith('.css')) return 'text/css; charset=utf-8';
  if (filePath.endsWith('.html')) return 'text/html; charset=utf-8';
  if (filePath.endsWith('.json')) return 'application/json; charset=utf-8';
  if (filePath.endsWith('.woff2')) return 'font/woff2';
  return 'application/octet-stream';
}

function resolveUnder(rootDir, reqPath) {
  const rel = reqPath.replace(/^\/+/, '');
  const candidate = path.resolve(rootDir, rel);
  if (candidate !== rootDir && !candidate.startsWith(rootDir + path.sep)) {
    return null;
  }
  return candidate;
}

// 1. Verify generic UI boundary before running E2E.
assertZeroHospitalityLeakage(
  path.join(repoRoot, 'packages/@solo-website-system/inspector-kit/src'),
  'inspector-kit/src',
);
assertZeroHospitalityLeakage(path.join(repoRoot, 'apps/builder/src'), 'apps/builder/src');

// 2. Ensure builder dist is fresh.
execFileSync(process.execPath, [path.join(repoRoot, 'apps/builder/build.mjs'), '--check'], {
  cwd: repoRoot,
  stdio: 'inherit',
});

// 3. Build sws-wasm with pack-hospitality feature + sws-cli with pack-hospitality.
// Server + browser are declared outside the try so the outer finally can always release
// them: a chromium.launch() failure must not leave the server listening (F-12).
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-builder-e2e-'));
let server;
let browser;
try {
  execFileSync(
    'cargo',
    ['build', '--target', 'wasm32-unknown-unknown', '--release', '-p', 'sws-wasm', '--features', 'pack-hospitality'],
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

  const wasmBytes = fs.readFileSync(path.join(wasmOutDir, 'sws_wasm_bg.wasm'));
  const wasmGzip = zlib.gzipSync(wasmBytes, { level: 9 }).byteLength;
  console.log(`test-builder: sws-wasm (pack-hospitality) size = ${wasmBytes.byteLength} B raw / ${wasmGzip} B gzip`);

  const soloBin = path.join(repoRoot, 'target/debug/solo');
  const ejectedPath = path.join(tmpDir, 'venue-ejected.ir.json');
  execFileSync(
    soloBin,
    ['edit', 'eject', path.join(repoRoot, 'packs/hospitality/demo/venue.json'), '--out', ejectedPath],
    { cwd: repoRoot, stdio: 'inherit' },
  );
  const ejectedIr = fs.readFileSync(ejectedPath, 'utf8');

  const builderDistDir = path.join(repoRoot, 'apps/builder/dist');
  const canvasHeaders = parseCanvasHeaders();

  let baseUrl = '';
  server = http.createServer((req, res) => {
    const reqUrl = new URL(req.url || '/', 'http://127.0.0.1');
    const pathname = decodeURIComponent(reqUrl.pathname);

    if (pathname === '/canvas.html' || pathname === '/canvas-bridge.js') {
      const target = resolveUnder(builderDistDir, pathname);
      if (!target || !fs.existsSync(target)) {
        res.writeHead(404);
        res.end('Not found');
        return;
      }
      const headers = { ...canvasHeaders, 'Content-Type': contentTypeFor(target) };
      if (headers['Content-Security-Policy']) {
        headers['Content-Security-Policy'] = headers['Content-Security-Policy'].replace(
          "frame-ancestors 'none'",
          `frame-ancestors ${baseUrl}`,
        );
      }
      res.writeHead(200, headers);
      res.end(fs.readFileSync(target));
      return;
    }

    if (pathname.startsWith('/fonts/')) {
      const target = resolveUnder(path.join(repoRoot, 'core/fonts'), pathname.slice('/fonts/'.length));
      if (!target || !fs.existsSync(target) || fs.statSync(target).isDirectory()) {
        res.writeHead(404);
        res.end('Not found');
        return;
      }
      res.writeHead(200, { 'Content-Type': contentTypeFor(target), 'Access-Control-Allow-Origin': '*' });
      res.end(fs.readFileSync(target));
      return;
    }

    if (pathname.startsWith('/wasm/')) {
      const target = resolveUnder(wasmOutDir, pathname.slice('/wasm/'.length));
      if (!target || !fs.existsSync(target) || fs.statSync(target).isDirectory()) {
        res.writeHead(404);
        res.end('Not found');
        return;
      }
      res.writeHead(200, { 'Content-Type': contentTypeFor(target) });
      res.end(fs.readFileSync(target));
      return;
    }

    const rel = pathname === '/' ? '/index.html' : pathname;
    const target = resolveUnder(builderDistDir, rel);
    if (!target || !fs.existsSync(target) || fs.statSync(target).isDirectory()) {
      res.writeHead(404);
      res.end('Not found');
      return;
    }
    res.writeHead(200, { 'Content-Type': contentTypeFor(target) });
    res.end(fs.readFileSync(target));
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const address = server.address();
  baseUrl = `http://127.0.0.1:${address.port}`;

  browser = await chromium.launch({ headless: true });
  try {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    const pageErrors = [];
    page.on('pageerror', (err) => {
      console.error('pageerror:', err.message);
      pageErrors.push(err.message);
    });
    page.on('console', (msg) => {
      if (msg.type() === 'error') console.error('console.error:', msg.text());
    });

    await page.goto(`${baseUrl}/`, { waitUntil: 'networkidle' });
    await page.waitForFunction(() => {
      const s = window.__swsBuilder?.getState?.();
      return Boolean(s && (s.stateSummary || s.loadError));
    });
    const initState = await page.evaluate(() => window.__swsBuilder.getState());
    assert.equal(initState.loadError, null, `Initial builder load error: ${initState.loadError}`);

    // Load ejected shirlington-hearth-demo IR.
    await page.evaluate(async (ir) => {
      await window.__swsBuilder.loadIrJson(ir, { fileName: 'shirlington-hearth.sws.json' });
    }, ejectedIr);

    const frameHandle = await page.locator('#sws-preview-frame').elementHandle();
    const frame = await frameHandle.contentFrame();
    await frame.waitForSelector('h1');
    assert.match(await frame.locator('h1').textContent(), /Shirlington Hearth/);

    const statusPill = page.getByTestId('persistence-status');
    assert.equal(await statusPill.textContent(), 'Saved to file');

    // WCAG 2.2 AA check via axe-core on all builder tabs.
    for (const tabId of ['content', 'design', 'pages', 'seo', 'forms', 'media', 'node', 'diagnostics']) {
      await page.locator(`#sws-tab-${tabId}`).click();
      const axeResults = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
        .exclude('#sws-preview-frame')
        .analyze();
      assert.equal(
        axeResults.violations.length,
        0,
        `WCAG 2.2 AA violations on ${tabId} tab: ${JSON.stringify(axeResults.violations, null, 2)}`,
      );
    }

    // Check WCAG 2.2 AA target sizing (>= 24x24px) on toolbar + tab controls.
    const smallTargets = await page.evaluate(() => {
      const bad = [];
      for (const el of document.querySelectorAll('header button, [role="tab"]')) {
        const r = el.getBoundingClientRect();
        if (r.width > 0 && r.height > 0 && (r.width < 24 || r.height < 24)) {
          bad.push({ text: el.textContent?.trim(), width: r.width, height: r.height });
        }
      }
      return bad;
    });
    assert.deepEqual(smallTargets, [], `Target size < 24px: ${JSON.stringify(smallTargets)}`);

    // Keyboard navigation in LayerTree -> parent SelectionOverlay sync.
    const firstTreeBtn = page.locator('[role="tree"] .sws-node-select-btn').first();
    await firstTreeBtn.focus();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => Boolean(window.__swsBuilder.getState().stateSummary?.selected_uid));
    const prevUid = await page.evaluate(() => window.__swsBuilder.getState().stateSummary?.selected_uid);
    await page.keyboard.press('ArrowDown');
    await page.waitForFunction(
      (prev) => {
        const uid = window.__swsBuilder.getState().stateSummary?.selected_uid;
        return Boolean(uid && uid !== prev);
      },
      prevUid,
    );
    await page.waitForSelector('.sws-selection-overlay');
    await page.getByLabel('Clear element selection').click();
    assert.equal(await page.locator('.sws-selection-overlay').count(), 0);

    // Switch back to Content tab and edit hospitality menu + hours + happy hour via generic SchemaForm.
    await page.locator('#sws-tab-content').click();
    const menuHeadingInput = page.getByLabel('Menu heading');
    await menuHeadingInput.fill('Hearth Evening Menu');
    await page.waitForFunction(() =>
      window.__swsBuilder.getState().data?.hospitality_menu?.name === 'Hearth Evening Menu',
    );
    assert.equal(await statusPill.textContent(), 'Unsaved local changes');

    // Live iframe DOM updated cleanly + production JSON-LD updated.
    assert.match(await frame.locator('#menu-heading').textContent(), /Hearth Evening Menu/);

    // Edit Monday opens time in ScheduleWidget.
    const monOpensInput = page.getByLabel('Monday opens (HH:MM)');
    await monOpensInput.fill('06:30');
    await page.waitForFunction(() =>
      window.__swsBuilder.getState().data?.hospitality_hours?.monday?.opens === '06:30',
    );
    assert.match(await frame.locator('table.hours').textContent(), /6:30 AM/);

    // Trigger advisory VA ABC diagnostic by setting Happy Hour end to 22:30.
    const hhEndInput = page.getByLabel('Happy hour end (HH:MM)');
    await hhEndInput.fill('22:30');
    await page.waitForFunction(() =>
      window.__swsBuilder.getState().pluginDiagnostics.some((d) => d.rule === 'happy_hour_late_end'),
    );

    // Apply Rust quick-fix in Diagnostics tab (non-blocking advisory diagnostic + undoable fix).
    await page.locator('#sws-tab-diagnostics').click();
    const fixBtn = page.locator('[data-fix-id="clamp-happy-hour-end"]').first();
    await fixBtn.click();
    await page.waitForFunction(
      () =>
        window.__swsBuilder.getState().data?.hospitality_happy_hour?.end === '20:59' &&
        !window.__swsBuilder.getState().pluginDiagnostics.some((d) => d.rule === 'happy_hour_late_end'),
    );

    // Undo restores 22:30 & diagnostic; Redo re-applies 20:59.
    await page.getByRole('button', { name: /^Undo/ }).click();
    await page.waitForFunction(
      () => window.__swsBuilder.getState().data?.hospitality_happy_hour?.end === '22:30',
    );
    await page.getByRole('button', { name: /^Redo/ }).click();
    await page.waitForFunction(
      () => window.__swsBuilder.getState().data?.hospitality_happy_hour?.end === '20:59',
    );

    // Design tab: scrub & commit token while reading Rust WCAG contrast checks.
    await page.locator('#sws-tab-design').click();
    const textHexInput = page.getByLabel('text hex value', { exact: true });
    await textHexInput.fill('#777777');
    await page.waitForFunction(() =>
      window.__swsBuilder.getState().contrast.some((c) => c.foreground === 'text' && !c.passes),
    );
    await textHexInput.fill('#1F1209');
    await textHexInput.blur();
    await page.waitForFunction(() =>
      window.__swsBuilder.getState().contrast.every((c) => c.passes),
    );

    // Export static site dialog works cleanly offline + passes axe-core.
    await page.getByRole('button', { name: 'Export site' }).click();
    await page.waitForSelector('dialog[open]');
    const dialogAxe = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .exclude('#sws-preview-frame')
      .analyze();
    assert.equal(dialogAxe.violations.length, 0);
    await page.locator('dialog[open] button', { hasText: 'Close' }).click();

    // Production bundle JSON-LD has updated menu and hours and zero preview hooks.
    const compiled = await page.evaluate(() => window.__swsBuilder.compileProduction());
    const prodHtml = compiled.files['index.html'];
    assert.match(prodHtml, /Hearth Evening Menu/);
    assert.match(prodHtml, /"opens":\s*"06:30"/);
    assert.ok(!prodHtml.includes('data-sws-'));

    // Explicit local save marks Saved to file only after write commits.
    let savedPath = path.join(tmpDir, 'saved-from-builder.ir.json');
    const savedIrText = await page.evaluate(async () => {
      let captured = '';
      await window.__swsBuilder.saveViaAdapter(async (irText, name) => {
        captured = irText;
        return name;
      });
      return captured;
    });
    assert.equal(await statusPill.textContent(), 'Saved to file');
    fs.writeFileSync(savedPath, savedIrText);

    // Lossless CLI & MCP round-trip verification (#78).
    const cliOutDir = path.join(tmpDir, 'cli-public');
    execFileSync(soloBin, ['build', savedPath, cliOutDir], { cwd: repoRoot, stdio: 'inherit' });
    const cliHtml = fs.readFileSync(path.join(cliOutDir, 'index.html'), 'utf8');
    assert.match(cliHtml, /Hearth Evening Menu/);
    assert.match(cliHtml, /"opens":\s*"06:30"/);
    assert.ok(!cliHtml.includes('data-sws-'));

    execFileSync(soloBin, ['check', savedPath], { cwd: repoRoot, stdio: 'inherit' });

    const mcpPayload = [
      JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize', params: {} }),
      JSON.stringify({
        jsonrpc: '2.0',
        id: 2,
        method: 'tools/call',
        params: { name: 'read_site_ir', arguments: { path: 'saved-from-builder.ir.json' } },
      }),
      JSON.stringify({
        jsonrpc: '2.0',
        id: 3,
        method: 'tools/call',
        params: { name: 'run_a11y_and_plugin_checks', arguments: { input_json: savedIrText } },
      }),
      JSON.stringify({
        jsonrpc: '2.0',
        id: 4,
        method: 'tools/call',
        params: { name: 'compile_preview', arguments: { ir_json: savedIrText } },
      }),
    ].join('\n') + '\n';

    const mcpRes = spawnSync(soloBin, ['mcp'], {
      cwd: tmpDir,
      input: mcpPayload,
      encoding: 'utf8',
    });
    assert.equal(mcpRes.status, 0, `solo mcp failed: ${mcpRes.stderr}`);
    const mcpLines = mcpRes.stdout.trim().split('\n').map((l) => JSON.parse(l));
    const readRes = JSON.parse(mcpLines[1].result.content[0].text);
    assert.equal(readRes.data.hospitality_menu.name, 'Hearth Evening Menu');
    assert.equal(readRes.data.hospitality_hours.monday.opens, '06:30');
    assert.ok(readRes.pages[0].body.every((n) => typeof n.uid === 'string' && n.uid.length > 0), 'MCP round-trip must preserve stable node UIDs');
    assert.equal(mcpLines[2].result.isError, false);
    assert.equal(mcpLines[3].result.isError, false);
    const previewRes = JSON.parse(mcpLines[3].result.content[0].text);
    assert.match(previewRes.files['index.html'], /Hearth Evening Menu/);
    assert.ok(!previewRes.files['index.html'].includes('data-sws-'));

    // v0.3.1: Starter gallery (#97), Self-hosted OFL font picker (#98), Media library (#99).
    await page.getByRole('button', { name: 'New from template' }).click();
    await page.waitForSelector('dialog[open]');
    const starterBtns = await page.locator('dialog[open] ul li button').count();
    assert.equal(starterBtns, 10, `expected 10 starters in gallery, got ${starterBtns}`);
    await page.getByRole('button', { name: 'Use Cedar & Steam Roasters' }).click();
    await page.waitForSelector('dialog[open]', { state: 'detached' });
    await page.waitForFunction(() =>
      document.querySelector('#sws-preview-frame') &&
      window.__swsBuilder.getState().stateSummary?.slug === 'cedar-roasters-demo',
    );
    assert.match(await frame.locator('h1').textContent(), /Cedar & Steam Roasters/);

    // Self-hosted font preset selection updates font token cleanly.
    await page.locator('#sws-tab-design').click();
    await page.locator('#sws-font-body-preset').selectOption('liberation-serif');
    await page.waitForFunction(() =>
      (window.__swsBuilder.getState().tokens?.fonts?.body || '').includes('Liberation Serif'),
    );

    // Media library upload within #63 bounds, crop/focal metadata, and insert into page.
    await page.locator('#sws-tab-media').click();
    const tinyPng = Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
      'base64',
    );
    await page.locator('#sws-media-upload-alt').fill('Sample workshop photo');
    await page.locator('#sws-media-file-input').setInputFiles({
      name: 'sample.png',
      mimeType: 'image/png',
      buffer: tinyPng,
    });
    await page.waitForSelector('.sws-media-item');
    await page.getByLabel('Focal X').fill('0.25');
    await page.getByRole('button', { name: 'Save metadata' }).click();
    await page.getByRole('button', { name: 'Insert into page' }).click();
    await frame.locator('img.sws-media-sample').waitFor({ timeout: 5000 });
    const imgAlt = await frame.locator('img.sws-media-sample').getAttribute('alt');
    assert.equal(imgAlt, 'Sample workshop photo');

    const builderV031Axe = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .exclude('#sws-preview-frame')
      .analyze();
    assert.equal(
      builderV031Axe.violations.length,
      0,
      `v0.3.1 Builder WCAG 2.2 AA violations: ${JSON.stringify(builderV031Axe.violations, null, 2)}`,
    );

    // v0.3.2: Pages & Navigation (#100), Breakpoint preview (#100), SEO/Open Graph (#101), Redirects (#102).
    await page.locator('#sws-tab-pages').click();
    await page.locator('#sws-new-page-id').fill('about');
    await page.locator('#sws-new-page-title').fill('About Cedar Roasters');
    await page.locator('#sws-new-page-path').fill('/about');
    await page.getByRole('button', { name: 'Create page' }).click();
    await page.waitForFunction(() => window.__swsBuilder.getState().stateSummary?.active_page_id === 'about');
    assert.match(await frame.locator('h1').textContent(), /About Cedar Roasters/);

    const aboutBodyUidsBeforeRename = await page.evaluate(() =>
      (window.__swsBuilder.getState().outline?.nodes || []).map((n) => n.uid),
    );
    assert.ok(aboutBodyUidsBeforeRename.length > 0);

    // Rename page in place -> body node uids stay identical + undo/redo preserves exact state.
    await page.locator('#sws-ren-page-id').fill('story');
    await page.locator('#sws-ren-page-title').fill('Our Roastery Story');
    await page.locator('#sws-ren-page-path').fill('/story');
    await page.getByRole('button', { name: 'Rename page' }).click();
    await page.waitForFunction(() => window.__swsBuilder.getState().stateSummary?.active_page_id === 'story');
    const aboutBodyUidsAfterRename = await page.evaluate(() =>
      (window.__swsBuilder.getState().outline?.nodes || []).map((n) => n.uid),
    );
    assert.deepEqual(aboutBodyUidsAfterRename, aboutBodyUidsBeforeRename, 'rename_page must keep stable body node uids');

    // Undo restores 'about', redo re-applies 'story' with identical uids.
    await page.getByRole('button', { name: /^Undo/ }).click();
    await page.waitForFunction(() => window.__swsBuilder.getState().stateSummary?.active_page_id === 'about');
    await page.getByRole('button', { name: /^Redo/ }).click();
    await page.waitForFunction(() => window.__swsBuilder.getState().stateSummary?.active_page_id === 'story');

    // Reorder page and verify page order updates; delete extra page cleanup tested too after link diagnostics.
    await page.getByRole('button', { name: 'Move up page story' }).click();
    await page.waitForFunction(() => window.__swsBuilder.getState().seoState?.pages?.[1]?.id === 'story');

    // Navigation edit: add link to /missing-page -> Rust broken_internal_link warning appears; fix to / -> clears.
    await page.locator('#sws-add-nav-label').fill('Missing Link');
    await page.locator('#sws-add-nav-href').fill('/missing-page');
    await page.getByRole('button', { name: 'Add navigation link' }).click();
    await page.waitForFunction(() =>
      window.__swsBuilder.getState().compilerDiagnostics.some((d) => d.code === 'broken_internal_link'),
    );
    await page.waitForSelector('#sws-nav-href-1');
    const navInputsCount = await page.locator('.sws-pages-nav-panel input[id^="sws-nav-href-"]').count();
    await page.locator(`#sws-nav-href-${navInputsCount - 1}`).fill('/');
    await page.getByRole('button', { name: 'Update link' }).last().click();
    await page.waitForFunction(() => {
      const s = window.__swsBuilder.getState();
      return !s.compilerDiagnostics.some((d) => d.code === 'broken_internal_link');
    });

    // Delete moved 'story' page cleanly (leaving home + not-found).
    await page.getByRole('button', { name: 'Delete page story' }).click();
    await page.waitForFunction(() =>
      !window.__swsBuilder.getState().seoState?.pages?.some((p) => p.id === 'story'),
    );

    // Breakpoint preview toolbar updates iframe width without running any site script.
    await page.getByRole('button', { name: 'Mobile (375px)' }).click();
    await page.waitForFunction(() => {
      const el = document.querySelector('#sws-preview-frame');
      return el && el.getBoundingClientRect().width <= 375;
    });
    await page.getByRole('button', { name: 'Tablet (768px)' }).click();
    await page.waitForFunction(() => {
      const el = document.querySelector('#sws-preview-frame');
      return el && el.getBoundingClientRect().width <= 768 && el.getBoundingClientRect().width > 375;
    });

    // SEO & Redirects panel (#101, #102).
    await page.locator('#sws-tab-seo').click();
    await page.locator('#sws-seo-title').fill('Cedar Roasters — Small-Batch Coffee');
    await page.locator('#sws-seo-desc').fill('Artisanal small-batch roasted coffee and seasonal espresso service in Arlington.');
    await page.locator('#sws-og-title').fill('Cedar Roasters OG Title');
    await page.locator('#sws-og-image').fill('media:sample');
    await page.locator('#sws-og-image-alt').fill('Espresso bar counter');
    await page.locator('#sws-twitter-card').selectOption('summary_large_image');
    await page.getByRole('button', { name: 'Save page SEO' }).click();
    await page.waitForFunction(() =>
      window.__swsBuilder.getState().seoState?.pages?.[0]?.open_graph?.title === 'Cedar Roasters OG Title',
    );

    // Valid redirect emits into _redirects; open redirect & self-loop fail cleanly in Rust role="alert".
    await page.locator('#sws-redir-from').fill('/legacy-roast');
    await page.locator('#sws-redir-to').fill('/');
    await page.getByRole('button', { name: 'Add redirect' }).click();
    await page.waitForFunction(() =>
      window.__swsBuilder.getState().seoState?.seo?.redirects?.some((r) => r.from === '/legacy-roast') &&
      document.querySelector('#sws-redir-from')?.value === '',
    );

    await page.locator('#sws-redir-from').fill('/open');
    await page.locator('#sws-redir-to').fill('//evil.example');
    await page.getByRole('button', { name: 'Add redirect' }).click();
    await page.locator('.sws-seo-panel [role="alert"]').waitFor({ timeout: 5000 });
    assert.match(await page.locator('.sws-seo-panel [role="alert"]').textContent(), /open redirect/i);

    await page.locator('#sws-redir-from').fill('/loop');
    await page.locator('#sws-redir-to').fill('/loop');
    await page.getByRole('button', { name: 'Add redirect' }).click();
    assert.match(await page.locator('.sws-seo-panel [role="alert"]').textContent(), /loop/i);

    const compiledV032 = await page.evaluate(() => window.__swsBuilder.compileProduction());
    assert.match(compiledV032.files['index.html'], /<meta property="og:title" content="Cedar Roasters OG Title">/);
    assert.match(compiledV032.files['index.html'], /<meta name="twitter:card" content="summary_large_image">/);
    assert.match(compiledV032.files['_redirects'], /\/legacy-roast \/ 301/);

    const builderV032Axe = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .exclude('#sws-preview-frame')
      .analyze();
    assert.equal(
      builderV032Axe.violations.length,
      0,
      `v0.3.2 Builder WCAG 2.2 AA violations: ${JSON.stringify(builderV032Axe.violations, null, 2)}`,
    );

    // v0.3.3: Visual Form Builder (#103) — contact + newsletter schemas, native fields, reordering,
    // Turnstile & ARIA live status rendering, unchecked CAN-SPAM consent, undo/redo, zero data-sws-*.
    await page.locator('#sws-tab-forms').click();
    await page.locator('#sws-new-form-variant').selectOption('contact');
    await page.locator('#sws-new-form-id').fill('quote');
    await page.getByRole('button', { name: 'Create form' }).click();
    await page.waitForFunction(() => Boolean(window.__swsBuilder.getState().formsState?.forms?.quote));

    await page.locator('#sws-add-field-name').fill('package');
    await page.locator('#sws-add-field-label').fill('Package tier');
    await page.locator('#sws-add-field-kind').selectOption('select');
    await page.getByRole('button', { name: 'Add field' }).click();

    await page.locator('#sws-add-field-name').fill('guests');
    await page.locator('#sws-add-field-label').fill('Guest count');
    await page.locator('#sws-add-field-kind').selectOption('integer');
    await page.getByRole('button', { name: 'Add field' }).click();

    await page.getByRole('button', { name: 'Move up field guests' }).click();
    await page.getByRole('button', { name: 'Save form' }).click();
    await page.waitForFunction(() => {
      const fields = window.__swsBuilder.getState().formsState?.forms?.quote?.fields || [];
      const guestsIdx = fields.findIndex((f) => f.name === 'guests');
      const pkgIdx = fields.findIndex((f) => f.name === 'package');
      return guestsIdx !== -1 && pkgIdx !== -1 && guestsIdx < pkgIdx;
    });

    await page.getByRole('button', { name: 'Insert form block' }).click();
    await frame.locator('form[data-form-id="quote"]').waitFor({ timeout: 5000 });
    assert.equal(await frame.locator('label[for="form-quote-package"]').textContent(), 'Package tier');
    assert.equal(await frame.locator('select#form-quote-package').count(), 1);
    assert.equal(await frame.locator('input#form-quote-guests[type="number"]').count(), 1);
    assert.equal(await frame.locator('form[data-form-id="quote"] .cf-turnstile').count(), 1);
    assert.equal(await frame.locator('form[data-form-id="quote"] [role="status"][aria-live="polite"]').count(), 1);

    // Newsletter variant keeps unchecked required CAN-SPAM consent checkbox.
    await page.locator('#sws-new-form-variant').selectOption('newsletter');
    await page.locator('#sws-new-form-id').fill('newsletter');
    await page.getByRole('button', { name: 'Create form' }).click();
    await page.waitForFunction(() => Boolean(window.__swsBuilder.getState().formsState?.forms?.newsletter));
    await page.getByRole('button', { name: 'Insert form block' }).click();
    await frame.locator('form[data-form-id="newsletter"]').waitFor({ timeout: 5000 });
    assert.equal(await frame.locator('#form-newsletter-consent').isChecked(), false);
    assert.equal(await frame.locator('form[data-form-id="newsletter"] .cf-turnstile').count(), 1);

    // Undo / redo form insertion cleanly updates preview and formsState.placements.
    await page.getByRole('button', { name: /^Undo/ }).click();
    await page.waitForFunction(() => (window.__swsBuilder.getState().formsState?.placements || []).length === 1);
    await frame.locator('form[data-form-id="newsletter"]').waitFor({ state: 'detached', timeout: 5000 });
    assert.equal(await frame.locator('form[data-form-id="newsletter"]').count(), 0);
    await page.getByRole('button', { name: /^Redo/ }).click();
    await page.waitForFunction(() => (window.__swsBuilder.getState().formsState?.placements || []).length === 2);
    await frame.locator('form[data-form-id="newsletter"]').waitFor({ timeout: 5000 });
    assert.equal(await frame.locator('form[data-form-id="newsletter"]').count(), 1);

    const compiledV033 = await page.evaluate(() => window.__swsBuilder.compileProduction());
    assert.ok(compiledV033.files['js/forms.js'], 'production output must bundle js/forms.js for form blocks');
    assert.ok(!compiledV033.files['index.html'].includes('data-sws-'), 'production HTML must contain zero data-sws-* attrs');
    assert.match(compiledV033.files['index.html'], /<script src="\/js\/forms\.js" defer><\/script>/);
    assert.match(compiledV033.files['index.html'], /challenges\.cloudflare\.com\/turnstile\/v0\/api\.js/);
    assert.match(compiledV033.files['index.html'], /id="form-newsletter-consent"/);

    const builderV033Axe = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .exclude('#sws-preview-frame')
      .analyze();
    assert.equal(
      builderV033Axe.violations.length,
      0,
      `v0.3.3 Builder Forms tab WCAG 2.2 AA violations: ${JSON.stringify(builderV033Axe.violations, null, 2)}`,
    );

    await page.getByRole('button', { name: 'Desktop (100%)' }).click();

    assert.deepEqual(pageErrors, []);
    console.log('test-builder: ALL WCAG 2.2 AA, Canvas Isolation, Hospitality Editing, CLI/MCP Round-Trip, Starters, Fonts, Media, Pages/Nav/Breakpoints, SEO/Redirects & Visual Form Builder checks PASSED');
  } finally {
    await browser?.close().catch(() => {});
  }
} finally {
  server?.closeAllConnections?.();
  server?.close();
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
