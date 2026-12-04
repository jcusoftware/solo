#!/usr/bin/env node
// CI verification of generated sitemap.xml, robots.txt, _redirects, Open Graph +
// JSON-LD tags, and Worker `/api/*` routing precedence (#101, #102).
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');
const publicDir = path.join(repoRoot, 'core/public');

function stripJsoncComments(raw) {
  let out = '';
  let inString = false;
  let escaped = false;
  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (inString) {
      out += ch;
      if (escaped) {
        escaped = false;
      } else if (ch === '\\') {
        escaped = true;
      } else if (ch === '"') {
        inString = false;
      }
      continue;
    }
    if (ch === '"') {
      inString = true;
      out += ch;
      continue;
    }
    if (ch === '/' && raw[i + 1] === '/') {
      while (i < raw.length && raw[i] !== '\n') i += 1;
      out += '\n';
      continue;
    }
    out += ch;
  }
  return out;
}

const sitemapPath = path.join(publicDir, 'sitemap.xml');
assert.ok(fs.existsSync(sitemapPath), 'core/public/sitemap.xml must exist');
const sitemap = fs.readFileSync(sitemapPath, 'utf8');
assert.ok(sitemap.includes('<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">'));
assert.ok(!sitemap.includes('/404'), 'sitemap.xml must never list 404');
for (const expected of ['/', '/takeout', '/events', '/book-a-call']) {
  assert.ok(
    sitemap.includes(`<loc>https://shirlington-hearth.example${expected}</loc>`),
    `sitemap.xml missing published route ${expected}`,
  );
}

const robotsPath = path.join(publicDir, 'robots.txt');
assert.ok(fs.existsSync(robotsPath), 'core/public/robots.txt must exist');
const robots = fs.readFileSync(robotsPath, 'utf8');
assert.ok(robots.includes('Disallow: /api/\n'), 'robots.txt must disallow /api/');
assert.ok(
  robots.includes('Sitemap: https://shirlington-hearth.example/sitemap.xml'),
  'robots.txt must advertise sitemap.xml',
);

const redirectsPath = path.join(publicDir, '_redirects');
assert.ok(fs.existsSync(redirectsPath), 'core/public/_redirects must exist for demo');
const redirects = fs.readFileSync(redirectsPath, 'utf8');
const ruleLines = redirects
  .split('\n')
  .map((l) => l.trim())
  .filter((l) => l && !l.startsWith('#'));
assert.ok(ruleLines.includes('/menu /#menu 301'), `expected /menu /#menu 301 in _redirects:\n${redirects}`);
for (const line of ruleLines) {
  const parts = line.split(/\s+/);
  assert.equal(parts.length, 3, `invalid redirect rule syntax: ${line}`);
  const [from, to, code] = parts;
  assert.ok(from.startsWith('/') && !from.startsWith('/api/'), `unsafe redirect source: ${from}`);
  assert.ok(to.startsWith('/') && !to.startsWith('//'), `open redirect disallowed: ${to}`);
  assert.ok(['301', '302', '303', '307', '308'].includes(code), `invalid redirect status: ${code}`);
}

const indexPath = path.join(publicDir, 'index.html');
const indexHtml = fs.readFileSync(indexPath, 'utf8');
for (const tag of [
  '<meta property="og:title"',
  '<meta property="og:description"',
  '<meta property="og:type" content="website">',
  '<meta property="og:url"',
  '<meta property="og:site_name"',
  '<meta name="twitter:card"',
]) {
  assert.ok(indexHtml.includes(tag), `core/public/index.html missing ${tag}`);
}

const jsonLdMatch = indexHtml.match(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/);
assert.ok(jsonLdMatch, 'core/public/index.html missing application/ld+json block');
const parsedJsonLd = JSON.parse(jsonLdMatch[1]);
assert.equal(parsedJsonLd['@context'], 'https://schema.org');

const wranglerRaw = fs.readFileSync(path.join(repoRoot, 'wrangler.jsonc'), 'utf8');
const wrangler = JSON.parse(stripJsoncComments(wranglerRaw));
assert.ok(
  Array.isArray(wrangler?.assets?.run_worker_first) &&
    wrangler.assets.run_worker_first.includes('/api/*'),
  'wrangler.jsonc must preserve run_worker_first: ["/api/*"]',
);

console.log(`check-demo-seo: OK (${ruleLines.length} redirect rule(s), sitemap, robots, OG, JSON-LD, run_worker_first verified)`);
