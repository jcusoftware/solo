#!/usr/bin/env node
// Standalone exported site verification (#82):
// Export packs/hospitality/demo/venue.json with --verify --hooks --ci github
// (zero Studio dependency), compile exported Worker to release wasm32, verify live
// security header parity, WCAG 2.2 AA (axe), and Lighthouse accessibility = 1.0.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { execFile, execFileSync, spawn } from 'node:child_process';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';
import { chromium } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

const execFileAsync = promisify(execFile);
const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

async function getFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      srv.close(() => resolve(addr.port));
    });
  });
}

async function waitForHealth(url, timeoutMs = 120_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`${url}/api/health`, { signal: AbortSignal.timeout(2_000) });
      if (res.ok) return;
    } catch {
      // keep waiting until wrangler dev is ready
    }
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`Timed out waiting for ${url}/api/health`);
}

const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-export-verify-'));
try {
  execFileSync('cargo', ['build', '-p', 'sws-cli', '--features', 'pack-hospitality', '--locked'], {
    cwd: repoRoot,
    stdio: 'inherit',
  });
  const soloBin = path.join(repoRoot, 'target/debug/solo');
  const exportDir = path.join(tmpDir, 'exported');
  execFileSync(
    soloBin,
    [
      'export',
      path.join(repoRoot, 'packs/hospitality/demo/venue.json'),
      exportDir,
      '--verify',
      '--hooks',
      '--ci',
      'github',
    ],
    { cwd: repoRoot, stdio: 'inherit' },
  );

  assert.ok(fs.existsSync(path.join(exportDir, 'site.ir.json')));
  assert.ok(fs.existsSync(path.join(exportDir, 'solo-export.lock.json')));
  assert.ok(fs.existsSync(path.join(exportDir, '.githooks/pre-commit')));
  assert.ok(fs.existsSync(path.join(exportDir, '.github/workflows/deploy.yml')));

  // Build exported Worker crate to release wasm32 without Studio dependency.
  try {
    execFileSync(
      'cargo',
      ['build', '--target', 'wasm32-unknown-unknown', '--release', '--offline', '--manifest-path', path.join(exportDir, 'Cargo.toml')],
      { cwd: exportDir, stdio: 'inherit' },
    );
  } catch {
    execFileSync(
      'cargo',
      ['build', '--target', 'wasm32-unknown-unknown', '--release', '--manifest-path', path.join(exportDir, 'Cargo.toml')],
      { cwd: exportDir, stdio: 'inherit' },
    );
  }
  const exportedWasm = path.join(exportDir, 'target/wasm32-unknown-unknown/release/shirlington_hearth_demo.wasm');
  assert.ok(fs.existsSync(exportedWasm), 'exported Worker release wasm missing');
  const exportedGz = zlib.gzipSync(fs.readFileSync(exportedWasm), { level: 9 }).byteLength;
  assert.ok(exportedGz <= 2.5 * 1024 * 1024, `exported Worker gzipped ${exportedGz} B exceeds 2.5 MiB`);
  console.log(`test-export-verify: exported Worker release wasm = ${exportedGz} B gzip`);

  const wranglerBin = path.join(repoRoot, 'node_modules/.bin/wrangler');
  const wranglerEnv = {
    ...process.env,
    PATH: `${path.join(os.homedir(), '.cargo/bin')}:${process.env.PATH || ''}`,
    XDG_CONFIG_HOME: path.join(tmpDir, '.config'),
    WRANGLER_SEND_METRICS: 'false',
    CI: 'true',
  };
  execFileSync(wranglerBin, ['d1', 'migrations', 'apply', 'DB', '--local'], {
    cwd: exportDir,
    env: wranglerEnv,
    stdio: 'inherit',
  });

  const port = await getFreePort();
  const baseUrl = `http://127.0.0.1:${port}`;
  let wranglerLogs = '';
  const server = spawn(
    wranglerBin,
    ['dev', '-c', 'wrangler.jsonc', '--ip', '127.0.0.1', '--port', String(port)],
    { cwd: exportDir, env: wranglerEnv, stdio: ['ignore', 'pipe', 'pipe'] },
  );
  server.stdout.on('data', (d) => {
    wranglerLogs += d.toString();
  });
  server.stderr.on('data', (d) => {
    wranglerLogs += d.toString();
  });

  try {
    await Promise.race([
      waitForHealth(baseUrl),
      new Promise((_, reject) =>
        server.once('exit', (code) => reject(new Error(`wrangler dev exited (${code}):\n${wranglerLogs}`))),
      ),
    ]);
    // 1. Live security header parity against SECURITY_HEADERS (async so server stays responsive).
    await execFileAsync(process.execPath, [path.join(repoRoot, 'core/tools/check-headers.mjs'), '--url', `${baseUrl}/`], {
      cwd: repoRoot,
    });
    console.log('test-export-verify: live security header parity PASSED');

    // 1b. Live sitemap, robots, _redirects, and /api/* run_worker_first checks (#102).
    const sitemapRes = await fetch(`${baseUrl}/sitemap.xml`);
    assert.equal(sitemapRes.status, 200, 'exported /sitemap.xml must return 200');
    const sitemapText = await sitemapRes.text();
    assert.ok(sitemapText.includes('<urlset') && !sitemapText.includes('/404'));
    const robotsRes = await fetch(`${baseUrl}/robots.txt`);
    assert.equal(robotsRes.status, 200, 'exported /robots.txt must return 200');
    const redirRes = await fetch(`${baseUrl}/menu`, { redirect: 'manual' });
    assert.equal(redirRes.status, 301, 'exported /menu redirect must return 301');
    assert.equal(redirRes.headers.get('location'), '/#menu');
    const apiHealth = await fetch(`${baseUrl}/api/health`);
    assert.equal(apiHealth.status, 200, '/api/health must still hit Worker');
    console.log('test-export-verify: live sitemap, robots, _redirects, and /api/health PASSED');

    // 2. WCAG 2.2 AA axe-core checks on exported HTML routes.
    const browser = await chromium.launch({ headless: true });
    try {
      const context = await browser.newContext();
      const page = await context.newPage();
      await page.route('https://challenges.cloudflare.com/**', (r) => r.abort());
      for (const route of ['/', '/takeout']) {
        await page.goto(`${baseUrl}${route}`, { waitUntil: 'networkidle' });
        const axe = await new AxeBuilder({ page })
          .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
          .analyze();
        assert.equal(
          axe.violations.length,
          0,
          `WCAG 2.2 AA violations on exported ${route}: ${JSON.stringify(axe.violations, null, 2)}`,
        );
      }
    } finally {
      await browser.close();
    }

    // 3. Lighthouse accessibility = 1.0 check via bundled @lhci/cli.
    const lhciConfigPath = path.join(tmpDir, 'lighthouserc.json');
    const lhciOutDir = path.join(tmpDir, 'lhci-out');
    fs.writeFileSync(
      lhciConfigPath,
      JSON.stringify(
        {
          ci: {
            collect: {
              url: [`${baseUrl}/`, `${baseUrl}/takeout`],
              numberOfRuns: 1,
              chromePath: chromium.executablePath(),
              settings: {
                preset: 'desktop',
                chromeFlags: '--no-sandbox --headless=new --disable-dev-shm-usage',
                blockedUrlPatterns: ['*challenges.cloudflare.com*'],
              },
            },
            assert: {
              assertions: {
                'categories:accessibility': ['error', { minScore: 1 }],
                'categories:best-practices': ['error', { minScore: 0.95 }],
                'categories:seo': ['error', { minScore: 0.95 }],
              },
            },
            upload: {
              target: 'filesystem',
              outputDir: lhciOutDir,
            },
          },
        },
        null,
        2,
      ),
    );
    const lhciBin = path.join(repoRoot, 'node_modules/.bin/lhci');
    const lhRes = await execFileAsync(lhciBin, ['autorun', `--config=${lhciConfigPath}`], {
      cwd: repoRoot,
      env: {
        ...process.env,
        CHROME_PATH: chromium.executablePath(),
        XDG_CONFIG_HOME: path.join(tmpDir, '.config'),
        XDG_CACHE_HOME: path.join(tmpDir, '.cache'),
      },
    });
    if (lhRes.stdout) process.stdout.write(lhRes.stdout);
    if (lhRes.stderr) process.stderr.write(lhRes.stderr);
    console.log('test-export-verify: ALL live headers, WCAG 2.2 AA, wasm32 Worker, and Lighthouse accessibility=1.0 checks PASSED');
  } finally {
    server.kill('SIGTERM');
    await new Promise((r) => {
      const t = setTimeout(() => {
        server.kill('SIGKILL');
        r();
      }, 3_000);
      server.once('exit', () => {
        clearTimeout(t);
        r();
      });
    });
  }

  // 4. Custom FormSchema + Newsletter exported Worker verification (#103):
  // Prove fail-closed 400 turnstile_required with JS disabled, 16 KB cap (413),
  // Rust mirrored schema validation, CAN-SPAM unchecked consent, and axe-core 0 violations.
  const formsSiteDir = path.join(tmpDir, 'custom-forms-init');
  execFileSync(soloBin, ['init', formsSiteDir, '--template', 'cedar-roasters'], {
    cwd: repoRoot,
    stdio: 'inherit',
  });
  const irPath = path.join(formsSiteDir, 'site.ir.json');
  const ir = JSON.parse(fs.readFileSync(irPath, 'utf8'));
  ir.forms = {
    quote: {
      id: 'quote',
      action: '/api/forms/quote',
      method: 'POST',
      turnstile_action: 'quote',
      fields: [
        { name: 'name', label: 'Your name', kind: 'text', required: true, max_chars: 120, autocomplete: 'name' },
        { name: 'email', label: 'Email', kind: 'email', required: true, max_chars: 254, autocomplete: 'email' },
        {
          name: 'package',
          label: 'Package tier',
          kind: 'select',
          required: true,
          options: [
            { value: 'basic', label: 'Basic' },
            { value: 'pro', label: 'Pro' },
          ],
        },
        { name: 'guests', label: 'Guest count', kind: 'integer', required: true, min: 1, max: 50 },
        { name: 'source_route', label: '', kind: 'route', required: false },
      ],
    },
    newsletter: {
      id: 'newsletter',
      action: '/api/newsletter',
      method: 'POST',
      turnstile_action: 'newsletter',
      fields: [
        { name: 'email', label: 'Email', kind: 'email', required: true, max_chars: 254, autocomplete: 'email' },
        {
          name: 'consent',
          label: 'I agree to receive email updates and can unsubscribe at any time.',
          kind: 'checkbox',
          required: true,
        },
        { name: 'source_route', label: '', kind: 'route', required: false },
      ],
    },
  };
  const homeMain = ir.pages[0].body.find((n) => n.type === 'element' && n.tag === 'main');
  assert.ok(homeMain, 'cedar-roasters home page has <main>');
  homeMain.children.push(
    {
      type: 'element',
      tag: 'section',
      id: 'quote-section',
      classes: ['card'],
      attrs: { 'aria-labelledby': 'quote-heading' },
      children: [
        { type: 'element', tag: 'h2', id: 'quote-heading', children: [{ type: 'text', value: 'Request Quote' }] },
        { type: 'element', tag: 'form', id: 'quote-form', attrs: { 'data-form-id': 'quote' }, children: [] },
      ],
    },
    {
      type: 'element',
      tag: 'section',
      id: 'newsletter-section',
      classes: ['card'],
      attrs: { 'aria-labelledby': 'newsletter-heading' },
      children: [
        { type: 'element', tag: 'h2', id: 'newsletter-heading', children: [{ type: 'text', value: 'Newsletter' }] },
        { type: 'element', tag: 'form', id: 'newsletter-form', attrs: { 'data-form-id': 'newsletter' }, children: [] },
      ],
    },
  );
  fs.writeFileSync(irPath, JSON.stringify(ir, null, 2));

  const formsExportDir = path.join(tmpDir, 'custom-forms-exported');
  execFileSync(soloBin, ['export', irPath, formsExportDir, '--verify'], {
    cwd: repoRoot,
    stdio: 'inherit',
  });
  const wrangler2 = fs.readFileSync(path.join(formsExportDir, 'wrangler.jsonc'), 'utf8');
  assert.ok(wrangler2.includes('FORM_SCHEMAS_JSON'), 'exported wrangler.jsonc must carry FORM_SCHEMAS_JSON');
  fs.copyFileSync(path.join(formsExportDir, '.dev.vars.example'), path.join(formsExportDir, '.dev.vars'));

  try {
    execFileSync(
      'cargo',
      ['build', '--target', 'wasm32-unknown-unknown', '--release', '--offline', '--manifest-path', path.join(formsExportDir, 'Cargo.toml')],
      { cwd: formsExportDir, stdio: 'inherit' },
    );
  } catch {
    execFileSync(
      'cargo',
      ['build', '--target', 'wasm32-unknown-unknown', '--release', '--manifest-path', path.join(formsExportDir, 'Cargo.toml')],
      { cwd: formsExportDir, stdio: 'inherit' },
    );
  }

  execFileSync(wranglerBin, ['d1', 'migrations', 'apply', 'DB', '--local'], {
    cwd: formsExportDir,
    env: wranglerEnv,
    stdio: 'inherit',
  });

  const port2 = await getFreePort();
  const baseUrl2 = `http://127.0.0.1:${port2}`;
  let logs2 = '';
  const server2 = spawn(
    wranglerBin,
    ['dev', '-c', 'wrangler.jsonc', '--ip', '127.0.0.1', '--port', String(port2)],
    { cwd: formsExportDir, env: wranglerEnv, stdio: ['ignore', 'pipe', 'pipe'] },
  );
  server2.stdout.on('data', (d) => {
    logs2 += d.toString();
  });
  server2.stderr.on('data', (d) => {
    logs2 += d.toString();
  });

  try {
    await Promise.race([
      waitForHealth(baseUrl2),
      new Promise((_, reject) =>
        server2.once('exit', (code) => reject(new Error(`wrangler dev #2 exited (${code}):\n${logs2}`))),
      ),
    ]);

    // 4a. JS-disabled POST without Turnstile fails closed with 400 turnstile_required.
    for (const [endpoint, body] of [
      ['/api/forms/quote', new URLSearchParams({ name: 'Sam', email: 'sam@example.test', package: 'basic', guests: '5' })],
      ['/api/newsletter', new URLSearchParams({ email: 'sam@example.test', consent: 'yes' })],
    ]) {
      const noTokenRes = await fetch(`${baseUrl2}${endpoint}`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
        body: body.toString(),
      });
      assert.equal(noTokenRes.status, 400, `${endpoint} without Turnstile must fail with 400`);
      const noTokenJson = await noTokenRes.json();
      assert.equal(noTokenJson.error, 'turnstile_required');
    }

    // 4b. Body exceeding 16 KB returns 413 payload_too_large.
    const tooLargeRes = await fetch(`${baseUrl2}/api/forms/quote`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ padding: 'x'.repeat(17_000) }),
    });
    assert.equal(tooLargeRes.status, 413, 'body > 16 KB must fail with 413 payload_too_large');
    const tooLargeJson = await tooLargeRes.json();
    assert.equal(tooLargeJson.error, 'payload_too_large');

    // 4c. Mirrored schema validation rejects invalid enum / integer bounds and accepts valid payload.
    const invalidQuoteRes = await fetch(`${baseUrl2}/api/forms/quote`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        name: 'Sam',
        email: 'sam@example.test',
        package: 'enterprise',
        guests: '99',
        source_route: '/',
        'cf-turnstile-response': 'dummy-test-token',
      }),
    });
    assert.equal(invalidQuoteRes.status, 400);
    const invalidQuoteJson = await invalidQuoteRes.json();
    assert.equal(invalidQuoteJson.error, 'validation_failed');
    assert.equal(invalidQuoteJson.fields.package, 'invalid');
    assert.equal(invalidQuoteJson.fields.guests, 'invalid');

    const validQuoteRes = await fetch(`${baseUrl2}/api/forms/quote`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        name: 'Sam',
        email: 'sam@example.test',
        package: 'pro',
        guests: '12',
        source_route: '/',
        'cf-turnstile-response': 'dummy-test-token',
      }),
    });
    assert.equal(validQuoteRes.status, 201, 'valid custom quote payload must succeed with 201');

    // 4d. Newsletter requires unchecked consent checkbox confirmation.
    const noConsentRes = await fetch(`${baseUrl2}/api/newsletter`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        email: 'sam@example.test',
        source_route: '/',
        'cf-turnstile-response': 'dummy-test-token',
      }),
    });
    assert.equal(noConsentRes.status, 400);
    const noConsentJson = await noConsentRes.json();
    assert.equal(noConsentJson.error, 'validation_failed');
    assert.equal(noConsentJson.fields.consent, 'required');

    const okNewsletterRes = await fetch(`${baseUrl2}/api/newsletter`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        email: 'sam@example.test',
        consent: 'yes',
        source_route: '/',
        'cf-turnstile-response': 'dummy-test-token',
      }),
    });
    assert.equal(okNewsletterRes.status, 201, 'newsletter with consent=yes must succeed with 201');

    // 4e. Browser check: WCAG 2.2 AA (0 violations), unchecked consent, aria-describedby & live status on error.
    const browser2 = await chromium.launch({ headless: true });
    try {
      const ctx2 = await browser2.newContext();
      const page2 = await ctx2.newPage();
      await page2.route('https://challenges.cloudflare.com/**', (r) =>
        r.fulfill({
          status: 200,
          contentType: 'application/javascript',
          body: 'window.turnstile={render:function(){return "w1";},reset:function(){}};',
        }),
      );
      await page2.goto(`${baseUrl2}/`, { waitUntil: 'networkidle' });
      const axe2 = await new AxeBuilder({ page: page2 })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
        .analyze();
      assert.equal(axe2.violations.length, 0, `Custom forms axe violations: ${JSON.stringify(axe2.violations, null, 2)}`);
      assert.equal(await page2.locator('#form-newsletter-consent').isChecked(), false);
      assert.equal(await page2.locator('label[for="form-quote-package"]').textContent(), 'Package tier');

      await page2.evaluate(() => {
        const f = document.querySelector('#quote-form');
        f.noValidate = true;
        document.querySelector('#form-quote-name').value = 'Sam';
        document.querySelector('#form-quote-email').value = 'sam@example.test';
        document.querySelector('#form-quote-guests').value = '12';
        f.requestSubmit();
      });
      await page2.waitForFunction(() => {
        const form = document.querySelector('#quote-form');
        const st = document.querySelector('#form-quote-status');
        const text = st?.textContent?.trim() ?? '';
        return Boolean(form && !form.hasAttribute('aria-busy') && text.length > 0 && text !== 'Sending…');
      });
      const statusText = (await page2.locator('#form-quote-status').textContent())?.trim() ?? '';
      assert.equal(
        await page2.locator('#form-quote-package').getAttribute('aria-invalid'),
        'true',
        `expected aria-invalid="true" after validation error (status: ${statusText})`,
      );
      const describedBy = await page2.locator('#form-quote-package').getAttribute('aria-describedby');
      assert.ok(describedBy && describedBy.includes('form-quote-package-error'), `expected aria-describedby error link, got: ${describedBy}`);
      assert.ok((await page2.locator('#form-quote-package-error').textContent()).trim().length > 0);
    } finally {
      await browser2.close();
    }
    console.log('test-export-verify: live Turnstile fail-closed, 16KB cap, schema validation, CAN-SPAM consent, and forms.js ARIA checks PASSED');
  } finally {
    server2.kill('SIGTERM');
    await new Promise((r) => {
      const t = setTimeout(() => {
        server2.kill('SIGKILL');
        r();
      }, 3_000);
      server2.once('exit', () => {
        clearTimeout(t);
        r();
      });
    });
  }
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
