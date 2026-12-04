#!/usr/bin/env node
// End-to-end WCAG 2.2 AA & Lighthouse accessibility verification across all 10
// built-in starter templates (#97).
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { execFile, execFileSync } from 'node:child_process';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';
import { chromium } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

const execFileAsync = promisify(execFile);
const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

function parseStaticHeaders(headersFile) {
  const out = {};
  let inGlobal = false;
  for (const line of fs.readFileSync(headersFile, 'utf8').split('\n')) {
    const t = line.trim();
    if (!t || t.startsWith('#')) continue;
    if (t === '/*') {
      inGlobal = true;
      continue;
    }
    if (!line.startsWith(' ') && !line.startsWith('\t')) {
      inGlobal = false;
      continue;
    }
    const idx = t.indexOf(':');
    if (inGlobal && idx > 0) out[t.slice(0, idx).trim()] = t.slice(idx + 1).trim();
  }
  return out;
}

function contentType(filePath) {
  if (filePath.endsWith('.html')) return 'text/html; charset=utf-8';
  if (filePath.endsWith('.css')) return 'text/css; charset=utf-8';
  if (filePath.endsWith('.js')) return 'application/javascript; charset=utf-8';
  if (filePath.endsWith('.woff2')) return 'font/woff2';
  if (filePath.endsWith('.xml')) return 'application/xml; charset=utf-8';
  if (filePath.endsWith('.txt')) return 'text/plain; charset=utf-8';
  return 'application/octet-stream';
}

const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-starters-e2e-'));
try {
  execFileSync('cargo', ['build', '-p', 'sws-cli', '--features', 'pack-hospitality', '--locked'], {
    cwd: repoRoot,
    stdio: 'inherit',
  });
  const soloBin = path.join(repoRoot, 'target/debug/solo');
  const starters = execFileSync(soloBin, ['init', '--list-templates'], { cwd: repoRoot, encoding: 'utf8' })
    .trim()
    .split('\n')
    .filter(Boolean)
    .map((line) => {
      const [id, category, mode, name] = line.split('\t');
      return { id, category, mode, name };
    });

  assert.ok(starters.length >= 8 && starters.length <= 12);

  const exportedDirs = new Map();
  for (const starter of starters) {
    const projDir = path.join(tmpDir, starter.id, 'proj');
    const expDir = path.join(tmpDir, starter.id, 'export');
    execFileSync(soloBin, ['init', projDir, '--template', starter.id], { cwd: repoRoot, stdio: 'pipe' });
    const irPath = path.join(projDir, 'site.ir.json');
    const exportArgs = ['export', irPath, expDir];
    if (starter.mode === 'static') {
      exportArgs.push('--verify');
    } else {
      exportArgs.push('--static', '--verify');
    }
    execFileSync(soloBin, exportArgs, { cwd: repoRoot, stdio: 'pipe' });
    const headers = parseStaticHeaders(path.join(expDir, 'public/_headers'));
    exportedDirs.set(starter.id, { publicDir: path.join(expDir, 'public'), headers });
  }

  const servers = [];
  const entries = [];
  for (const starter of starters) {
    const info = exportedDirs.get(starter.id);
    const srv = http.createServer((req, res) => {
      const reqUrl = new URL(req.url || '/', 'http://127.0.0.1');
      const rel = reqUrl.pathname.replace(/^\/+/, '') || 'index.html';
      const candidate = path.resolve(info.publicDir, rel);
      const resolved = fs.existsSync(candidate) && fs.statSync(candidate).isFile()
        ? candidate
        : path.resolve(info.publicDir, rel, 'index.html');
      if ((!resolved.startsWith(info.publicDir + path.sep) && resolved !== info.publicDir) || !fs.existsSync(resolved)) {
        res.writeHead(404, info.headers);
        res.end('Not found');
        return;
      }
      res.writeHead(200, { ...info.headers, 'Content-Type': contentType(resolved) });
      res.end(fs.readFileSync(resolved));
    });
    await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
    servers.push(srv);
    entries.push({ starter, url: `http://127.0.0.1:${srv.address().port}/` });
  }

  try {
    const browser = await chromium.launch({ headless: true });
    try {
      const context = await browser.newContext();
      const page = await context.newPage();
      await page.route('https://challenges.cloudflare.com/**', (r) => r.abort());
      for (const { starter, url } of entries) {
        await page.goto(url, { waitUntil: 'networkidle' });
        const axe = await new AxeBuilder({ page })
          .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
          .analyze();
        assert.equal(
          axe.violations.length,
          0,
          `WCAG 2.2 AA violations on starter ${starter.id}: ${JSON.stringify(axe.violations, null, 2)}`,
        );
      }
      console.log(`test-starters-e2e: axe WCAG 2.2 AA passed on all ${starters.length} starters`);
    } finally {
      await browser.close();
    }

    const lhUrls = entries.map((e) => e.url);
    const lhConfigPath = path.join(tmpDir, 'lighthouserc.json');
    const lhOutDir = path.join(tmpDir, 'lhci-out');
    fs.writeFileSync(
      lhConfigPath,
      JSON.stringify(
        {
          ci: {
            collect: {
              url: lhUrls,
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
              },
            },
            upload: { target: 'filesystem', outputDir: lhOutDir },
          },
        },
        null,
        2,
      ),
    );
    const lhciBin = path.join(repoRoot, 'node_modules/.bin/lhci');
    const lhRes = await execFileAsync(lhciBin, ['autorun', `--config=${lhConfigPath}`], {
      cwd: repoRoot,
      env: {
        ...process.env,
        CHROME_PATH: chromium.executablePath(),
        XDG_CONFIG_HOME: path.join(tmpDir, '.config'),
        XDG_CACHE_HOME: path.join(tmpDir, '.cache'),
      },
    });
    if (lhRes.stdout) process.stdout.write(lhRes.stdout);
    console.log(`test-starters-e2e: Lighthouse accessibility=1.0 passed on all ${starters.length} starters`);
  } finally {
    for (const srv of servers) srv.close();
  }
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
