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
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
