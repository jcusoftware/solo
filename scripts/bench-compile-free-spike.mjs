#!/usr/bin/env node
// Repeatable local benchmark for #59 (Workers Free CPU spike for Rust site compilation).
//
// Compiles:
//   1. `packs/hospitality/demo/venue.json` (`shirlington-hearth-demo`)
//   2. A generated 100%-fictional 20-page SiteDocument IR fixture
//      (`hearthstone-bench-20p`, `.example` domain, `555-01xx` phone)
//
// Measures compilation wall time and output artifact sizes separately from
// artifact delivery preparation (manifest hashing & Direct Upload prep), and
// prints a structured report + instructions for repeating the time-boxed 1-hour
// Workers Free spike on a real Cloudflare account.
//
// Usage: node scripts/bench-compile-free-spike.mjs [--iterations 5] [--json]

import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const DEMO_FIXTURE = join(ROOT, 'packs/hospitality/demo/venue.json');
const SESSION_TEMPLATE = join(ROOT, 'crates/sws-worker-studio/tests/fixtures/session-site.json');

const args = process.argv.slice(2);
const jsonOnly = args.includes('--json');
const iterIdx = args.indexOf('--iterations');
const ITERATIONS = iterIdx >= 0 ? Math.max(1, Number(args[iterIdx + 1]) || 5) : 5;

function buildTwentyPageFixture() {
  const base = JSON.parse(readFileSync(SESSION_TEMPLATE, 'utf8'));
  const pages = [];
  const sitemapRoutes = [];

  for (let i = 1; i <= 20; i++) {
    const path = i === 1 ? '/' : `/page-${i}`;
    const pid = i === 1 ? 'home' : `page-${i}`;
    sitemapRoutes.push(path);
    pages.push({
      id: pid,
      route: { kind: 'static', path },
      title: `Hearthstone Lane Cafe — Page ${i} (Fictional)`,
      description: `Fictional benchmark page ${i} for Hearthstone Lane Cafe.`,
      canonical: null,
      noindex: false,
      is_not_found: false,
      json_ld: [],
      scripts: [],
      body: [
        {
          type: 'element',
          uid: `${pid}.skip`,
          id: null,
          tag: 'a',
          attrs: { href: '#main' },
          classes: ['skip-link'],
          style_refs: [],
          children: [{ type: 'text', uid: `${pid}.skip-text`, value: 'Skip to main content' }],
        },
        {
          type: 'element',
          uid: `${pid}.header`,
          id: null,
          tag: 'header',
          attrs: {},
          classes: [],
          style_refs: [],
          children: [
            {
              type: 'element',
              uid: `${pid}.nav`,
              id: null,
              tag: 'nav',
              attrs: { 'aria-label': 'Primary' },
              classes: [],
              style_refs: [],
              children: [
                {
                  type: 'element',
                  uid: `${pid}.nav-home`,
                  id: null,
                  tag: 'a',
                  attrs: { href: '/' },
                  classes: [],
                  style_refs: [],
                  children: [{ type: 'text', uid: `${pid}.nav-home-text`, value: 'Hearthstone Lane Cafe' }],
                },
              ],
            },
          ],
        },
        {
          type: 'element',
          uid: `${pid}.main`,
          id: 'main',
          tag: 'main',
          attrs: { id: 'main', tabindex: '-1' },
          classes: [],
          style_refs: [],
          children: [
            {
              type: 'element',
              uid: `${pid}.hero`,
              id: null,
              tag: 'section',
              attrs: {},
              classes: [],
              style_refs: [],
              children: [
                {
                  type: 'element',
                  uid: `${pid}.title`,
                  id: null,
                  tag: 'h1',
                  attrs: {},
                  classes: [],
                  style_refs: [],
                  children: [
                    {
                      type: 'text',
                      uid: `${pid}.title-text`,
                      value: `Hearthstone Lane Cafe — Section ${i}`,
                    },
                  ],
                },
                {
                  type: 'element',
                  uid: `${pid}.lede`,
                  id: null,
                  tag: 'p',
                  attrs: {},
                  classes: [],
                  style_refs: [],
                  children: [
                    {
                      type: 'text',
                      uid: `${pid}.lede-text`,
                      value: `2800 Hearthstone Lane, Arlington, VA 22206. Phone: +1-703-555-0142. Web: https://hearthstone-bench.example/page-${i}`,
                    },
                  ],
                },
              ],
            },
            {
              type: 'element',
              uid: `${pid}.menu`,
              id: null,
              tag: 'section',
              attrs: {},
              classes: [],
              style_refs: [],
              children: [
                {
                  type: 'element',
                  uid: `${pid}.menu-h`,
                  id: null,
                  tag: 'h2',
                  attrs: {},
                  classes: [],
                  style_refs: [],
                  children: [{ type: 'text', uid: `${pid}.menu-h-text`, value: `Seasonal Offerings ${i}` }],
                },
                {
                  type: 'element',
                  uid: `${pid}.menu-p`,
                  id: null,
                  tag: 'p',
                  attrs: {},
                  classes: [],
                  style_refs: [],
                  children: [
                    {
                      type: 'text',
                      uid: `${pid}.menu-p-text`,
                      value: 'Roasted root soup, sourdough toast, espresso, and Virginia orchard cider.',
                    },
                  ],
                },
              ],
            },
          ],
        },
        {
          type: 'element',
          uid: `${pid}.footer`,
          id: null,
          tag: 'footer',
          attrs: {},
          classes: [],
          style_refs: [],
          children: [
            {
              type: 'element',
              uid: `${pid}.footer-p`,
              id: null,
              tag: 'p',
              attrs: {},
              classes: [],
              style_refs: [],
              children: [
                {
                  type: 'text',
                  uid: `${pid}.footer-text`,
                  value: 'Fictional benchmark site — 2800 Hearthstone Lane, Arlington, VA 22206.',
                },
              ],
            },
          ],
        },
      ],
    });
  }

  return {
    ...base,
    slug: 'hearthstone-bench-20p',
    name: 'Hearthstone Lane Cafe Benchmark (Fictional)',
    base_url: 'https://hearthstone-bench.example',
    pages,
    seo: {
      ...base.seo,
      sitemap_routes: sitemapRoutes,
    },
  };
}

function walkFiles(dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) walkFiles(full, out);
    else if (entry.isFile()) out.push(full);
  }
  return out;
}

function stats(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const sum = sorted.reduce((acc, v) => acc + v, 0);
  const mid = Math.floor(sorted.length / 2);
  const median = sorted.length % 2 === 0 ? (sorted[mid - 1] + sorted[mid]) / 2 : sorted[mid];
  const p95 = sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * 0.95) - 1)];
  return {
    min_ms: Number(sorted[0].toFixed(2)),
    median_ms: Number(median.toFixed(2)),
    p95_ms: Number(p95.toFixed(2)),
    max_ms: Number(sorted[sorted.length - 1].toFixed(2)),
    mean_ms: Number((sum / sorted.length).toFixed(2)),
  };
}

function measureCompile(soloBin, inputPath, outDir, iterations) {
  // Warmup
  rmSync(outDir, { recursive: true, force: true });
  const warm = spawnSync(soloBin, ['build', inputPath, outDir], { cwd: ROOT, encoding: 'utf8' });
  assert.equal(warm.status, 0, `solo build warmup failed:\n${warm.stdout}\n${warm.stderr}`);

  const compileTimes = [];
  const deliveryTimes = [];
  let artifactSummary = null;

  for (let i = 0; i < iterations; i++) {
    rmSync(outDir, { recursive: true, force: true });
    const t0 = process.hrtime.bigint();
    const res = spawnSync(soloBin, ['build', inputPath, outDir], { cwd: ROOT, encoding: 'utf8' });
    const t1 = process.hrtime.bigint();
    assert.equal(res.status, 0, `solo build failed on iter ${i}:\n${res.stdout}\n${res.stderr}`);
    compileTimes.push(Number(t1 - t0) / 1e6);

    // Measure artifact delivery preparation separately (walk, read, SHA-256 manifest + Direct Upload hashes).
    const d0 = process.hrtime.bigint();
    const files = walkFiles(outDir);
    let totalBytes = 0;
    let htmlBytes = 0;
    let cssBytes = 0;
    let otherBytes = 0;
    const manifestEntries = [];
    for (const f of files) {
      const rel = relative(outDir, f).replaceAll('\\', '/');
      const buf = readFileSync(f);
      const size = statSync(f).size;
      totalBytes += size;
      const ext = extname(rel).toLowerCase();
      if (ext === '.html') htmlBytes += size;
      else if (ext === '.css') cssBytes += size;
      else otherBytes += size;
      const sha = createHash('sha256').update(buf).digest('hex');
      const cfExt = ext.startsWith('.') ? ext.slice(1) : ext;
      const cfHash = createHash('sha256').update(`${buf.toString('base64')}${cfExt}`).digest('hex').slice(0, 32);
      manifestEntries.push({ path: rel, size, sha256: sha, cf_hash: cfHash });
    }
    const d1 = process.hrtime.bigint();
    deliveryTimes.push(Number(d1 - d0) / 1e6);
    artifactSummary = {
      file_count: files.length,
      total_bytes: totalBytes,
      html_bytes: htmlBytes,
      css_bytes: cssBytes,
      other_bytes: otherBytes,
    };
  }

  return {
    iterations,
    compile_wall: stats(compileTimes),
    delivery_prep_wall: stats(deliveryTimes),
    artifacts: artifactSummary,
  };
}

function main() {
  if (!jsonOnly) {
    console.log('Building release `solo` CLI binary (excluded from compile timing)...');
  }
  const build = spawnSync('cargo', ['build', '--release', '-q', '-p', 'sws-cli', '--features', 'pack-hospitality'], {
    cwd: ROOT,
    encoding: 'utf8',
  });
  assert.equal(build.status, 0, `cargo build --release failed:\n${build.stdout}\n${build.stderr}`);
  const soloBin = join(ROOT, 'target', 'release', process.platform === 'win32' ? 'solo.exe' : 'solo');
  assert.ok(existsSync(soloBin), `expected binary at ${soloBin}`);

  const workDir = mkdtempSync(join(tmpdir(), 'sws-bench-59-'));
  try {
    const twentyPagePath = join(workDir, 'bench-20p.json');
    writeFileSync(twentyPagePath, JSON.stringify(buildTwentyPageFixture(), null, 2));

    const demoResult = measureCompile(soloBin, DEMO_FIXTURE, join(workDir, 'out-demo'), ITERATIONS);
    const twentyPageResult = measureCompile(soloBin, twentyPagePath, join(workDir, 'out-20p'), ITERATIONS);

    const report = {
      issue: '#59',
      generated_at: new Date().toISOString(),
      platform: { node: process.version, os: process.platform, arch: process.arch },
      workers_free_reference: {
        cpu_ms_limit_per_invocation: 10,
        note: 'Workers Free allows 10 ms CPU time per HTTP/Queue/Cron invocation; Queue wall time is not CPU time.',
        decision_rule:
          'Enable server-side compilation by default only if the 20-page workload shows repeatable CPU headroom under the Free-plan limit; otherwise default to CLI compile-and-upload (#68).',
      },
      workloads: {
        'shirlington-hearth-demo': demoResult,
        'fictional-20-page-site': twentyPageResult,
      },
    };

    if (jsonOnly) {
      console.log(JSON.stringify(report, null, 2));
      return;
    }

    console.log('\n=== #59 Local Compilation & Delivery Benchmark ===\n');
    console.log('| Workload | Files | Total Bytes | Compile Median (ms) | Compile p95 (ms) | Delivery Prep Median (ms) |');
    console.log('| --- | ---: | ---: | ---: | ---: | ---: |');
    for (const [name, r] of Object.entries(report.workloads)) {
      console.log(
        `| ${name} | ${r.artifacts.file_count} | ${r.artifacts.total_bytes} | ${r.compile_wall.median_ms} | ${r.compile_wall.p95_ms} | ${r.delivery_prep_wall.median_ms} |`,
      );
    }
    console.log('\nJSON Report:');
    console.log(JSON.stringify(report, null, 2));
    console.log('\n=== 1-Hour Workers Free Spike Runbook (#59) ===');
    console.log('1. Use an approved fresh Workers Free account (no payment method).');
    console.log('2. Deploy the benchmark Worker with a Queue/Cron trigger and compile both fixtures via Wasm.');
    console.log('3. Record actual Cloudflare CPU time (10 ms Free limit), wall time, isolate memory/startup, and retry counts.');
    console.log('4. Measure compilation separately from Direct Upload artifact delivery.');
    console.log('5. Apply decision rule: enable server compile by default ONLY with repeatable Free CPU headroom; otherwise keep CLI compile-and-upload (#68) as default.');
  } finally {
    rmSync(workDir, { recursive: true, force: true });
  }
}

main();
