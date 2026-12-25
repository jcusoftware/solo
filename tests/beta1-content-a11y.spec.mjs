import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseHeadersFile, parseRustConst, compare } from '../core/tools/check-headers.mjs';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.xml': 'application/xml; charset=utf-8',
  '.png': 'image/png',
  '.txt': 'text/plain; charset=utf-8',
};

// 1x1 transparent PNG (valid magic bytes + IHDR/IDAT/IEND) for local gallery fixture.
const TINY_PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
  'base64',
);

function startStaticServer(rootDir) {
  return new Promise((resolve) => {
    const server = http.createServer((req, res) => {
      const urlPath = (req.url || '/').split('?')[0];
      const rel = urlPath.replace(/^\/+/, '');
      let candidate = path.join(rootDir, rel);
      if (fs.existsSync(candidate) && fs.statSync(candidate).isDirectory()) {
        candidate = path.join(candidate, 'index.html');
      } else if (!fs.existsSync(candidate)) {
        candidate = path.join(rootDir, rel, 'index.html');
      }
      if (!candidate.startsWith(rootDir) || !fs.existsSync(candidate)) {
        res.writeHead(404, { 'Content-Type': 'text/plain' });
        res.end('Not found');
        return;
      }
      const ext = path.extname(candidate);
      res.writeHead(200, { 'Content-Type': MIME[ext] || 'application/octet-stream' });
      fs.createReadStream(candidate).pipe(res);
    });
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({ server, baseUrl: `http://127.0.0.1:${addr.port}` });
    });
  });
}

test.describe('v0.5.0-beta.1 Blog, Search, Events, Gallery & Embeds WCAG 2.2 AA & no-JS', () => {
  let workDir;
  let outDir;
  let server;
  let baseUrl;

  test.beforeAll(async () => {
    workDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-beta1-a11y-'));
    const irPath = path.join(workDir, 'site.ir.json');
    outDir = path.join(workDir, 'public');

    const siteIr = {
      schema_version: 1,
      slug: 'hearthstone-beta1-demo',
      name: 'Hearthstone Journal Demo',
      locale: 'en-US',
      base_url: 'https://hearthstone.example',
      tokens: {
        colors: {
          bg: '#E9E2D2',
          text: '#241207',
          accent: '#701B27',
        },
        fonts: { body: 'system-ui, sans-serif' },
        contrast_pairs: [
          { foreground: 'text', background: 'bg', min_ratio: 4.5, usage: 'body' },
        ],
      },
      styles: [
        {
          id: 'body',
          selector: 'body',
          declarations: {
            'background-color': 'var(--bg)',
            color: 'var(--text)',
            'font-family': 'var(--font-body)',
            margin: '0 auto',
            'max-width': '54rem',
            padding: '1.5rem',
          },
        },
        {
          id: 'links',
          selector: 'a',
          declarations: {
            color: 'var(--accent)',
          },
        },
      ],
      events: {
        enabled: true,
        source: 'd1_or_cms',
        timezone: 'America/New_York',
        path: '/calendar',
        heading: 'Community Calendar',
        description: 'Fictional neighborhood gatherings.',
      },
      search: {
        enabled: true,
        index_path: 'search-index.json',
        search_path: '/search',
      },
      pages: [
        {
          id: 'home',
          route: { kind: 'static', path: '/' },
          title: 'Home — Hearthstone',
          description: 'Fictional neighborhood bakery and coffee house.',
          body: [
            {
              type: 'element',
              tag: 'a',
              attrs: { href: '#main' },
              classes: ['skip-link'],
              children: [{ type: 'text', value: 'Skip to main content' }],
            },
            {
              type: 'element',
              tag: 'header',
              children: [
                {
                  type: 'element',
                  tag: 'nav',
                  attrs: { 'aria-label': 'Primary' },
                  children: [
                    {
                      type: 'element',
                      tag: 'a',
                      attrs: { href: '/blog' },
                      children: [{ type: 'text', value: 'Blog' }],
                    },
                    {
                      type: 'element',
                      tag: 'a',
                      attrs: { href: '/gallery' },
                      children: [{ type: 'text', value: 'Gallery' }],
                    },
                    {
                      type: 'element',
                      tag: 'a',
                      attrs: { href: '/events' },
                      children: [{ type: 'text', value: 'Events' }],
                    },
                    {
                      type: 'element',
                      tag: 'a',
                      attrs: { href: '/search' },
                      children: [{ type: 'text', value: 'Search' }],
                    },
                  ],
                },
              ],
            },
            {
              type: 'element',
              tag: 'main',
              attrs: { id: 'main', tabindex: '-1' },
              children: [
                {
                  type: 'element',
                  tag: 'h1',
                  children: [{ type: 'text', value: 'Hearthstone Journal Demo' }],
                },
                {
                  type: 'element',
                  tag: 'p',
                  children: [
                    {
                      type: 'text',
                      value: 'Fictional sourdough loaves, seasonal coffee, and community events.',
                    },
                  ],
                },
                {
                  type: 'element',
                  tag: 'div',
                  attrs: {
                    'data-sws-embed': 'youtube',
                    'data-embed-id': 'dQw4w9WgXcQ',
                    'data-embed-title': 'Morning Bakehouse Tour',
                  },
                },
              ],
            },
            {
              type: 'element',
              tag: 'footer',
              children: [
                {
                  type: 'element',
                  tag: 'p',
                  children: [{ type: 'text', value: 'Fictional demo site' }],
                },
              ],
            },
          ],
        },
      ],
      collections: [
        {
          id: 'blog',
          name: 'Journal',
          kind: 'blog',
          description: 'Seasonal notes and stories.',
          fields: [
            { name: 'author', label: 'Author', kind: 'text', required: true },
            { name: 'published_at', label: 'Published', kind: 'date', required: false },
            { name: 'tags', label: 'Tags', kind: 'string_list', required: false },
            { name: 'categories', label: 'Categories', kind: 'string_list', required: false },
            { name: 'body', label: 'Body', kind: 'rich_text', required: false },
          ],
          routing: {
            list_path: '/blog',
            detail_pattern: '/blog/{slug}',
            page_size: 10,
          },
          blog: {
            authors: {
              'alex-mercer': {
                name: 'Alex Mercer',
                bio: 'Head baker and roaster at Hearthstone.',
              },
            },
          },
          items: [
            {
              slug: 'autumn-roast',
              title: 'Autumn Roast & Rye',
              summary: 'Notes on our seasonal single-origin roast.',
              draft: false,
              fields: {
                author: 'Alex Mercer',
                published_at: '2026-10-15T09:00:00Z',
                categories: ['Coffee'],
                tags: ['Roasting', 'Autumn'],
                body: 'First paragraph about roasting.\n\nSecond paragraph about sourdough.',
              },
            },
          ],
        },
        {
          id: 'gallery',
          name: 'Photo Gallery',
          kind: 'gallery',
          description: 'Inside the fictional bakehouse.',
          fields: [
            { name: 'image', label: 'Image', kind: 'url', required: true },
            { name: 'alt', label: 'Alt', kind: 'text', required: true },
          ],
          routing: {
            list_path: '/gallery',
            detail_pattern: '/gallery/{slug}',
            page_size: 10,
          },
          items: [
            {
              slug: 'espresso-bar',
              title: 'Espresso Bar',
              summary: 'Morning pour-over counter.',
              draft: false,
              fields: {
                image: '/assets/espresso.png',
                alt: 'Pour-over coffee bar',
              },
            },
            {
              slug: 'hearth-oven',
              title: 'Hearth Oven',
              summary: 'Wood-fired sourdough loaves.',
              draft: false,
              fields: {
                image: '/assets/oven.png',
                alt: 'Wood-fired hearth oven',
              },
            },
          ],
        },
        {
          id: 'events',
          name: 'Events',
          kind: 'events',
          description: 'Static scheduled tastings.',
          fields: [
            { name: 'start_date', label: 'Start', kind: 'date', required: true },
            { name: 'location', label: 'Location', kind: 'text', required: false },
          ],
          routing: {
            list_path: '/events',
            detail_pattern: '/events/{slug}',
            page_size: 10,
          },
          items: [
            {
              slug: 'cupping-night',
              title: 'Friday Coffee Cupping',
              summary: 'Taste three seasonal roasts.',
              draft: false,
              fields: {
                start_date: '2026-11-06T18:00:00Z',
                location: 'Main Counter',
              },
            },
          ],
        },
      ],
    };

    fs.writeFileSync(irPath, JSON.stringify(siteIr, null, 2));
    execFileSync('cargo', ['run', '-q', '--locked', '-p', 'sws-cli', '--', 'build', irPath, outDir], {
      cwd: repoRoot,
      stdio: 'inherit',
    });

    // Materialize tiny local PNGs for the gallery fixture.
    fs.mkdirSync(path.join(outDir, 'assets'), { recursive: true });
    fs.writeFileSync(path.join(outDir, 'assets/espresso.png'), TINY_PNG);
    fs.writeFileSync(path.join(outDir, 'assets/oven.png'), TINY_PNG);

    const started = await startStaticServer(outDir);
    server = started.server;
    baseUrl = started.baseUrl;
  });

  test.afterAll(async () => {
    if (server) {
      await new Promise((resolve) => server.close(resolve));
    }
    if (workDir) {
      fs.rmSync(workDir, { recursive: true, force: true });
    }
  });

  test('emits valid _headers parity, RSS/Atom feeds, Article & Event JSON-LD, and core events assets', async () => {
    const builtHeaders = parseHeadersFile(fs.readFileSync(path.join(outDir, '_headers'), 'utf8'));
    const rustHeaders = parseRustConst(
      fs.readFileSync(path.join(repoRoot, 'crates/sws-security/src/headers.rs'), 'utf8'),
    );
    expect(compare(rustHeaders, builtHeaders, 'beta1 _headers')).toEqual([]);

    const rss = fs.readFileSync(path.join(outDir, 'blog/rss.xml'), 'utf8');
    expect(rss).toContain('<rss version="2.0"');
    expect(rss).toContain('Autumn Roast &amp; Rye');

    const atom = fs.readFileSync(path.join(outDir, 'blog/atom.xml'), 'utf8');
    expect(atom).toContain('<feed xmlns="http://www.w3.org/2005/Atom">');
    expect(atom).toContain('<author><name>Alex Mercer</name></author>');

    const postHtml = fs.readFileSync(path.join(outDir, 'blog/autumn-roast/index.html'), 'utf8');
    expect(postHtml).toContain('"@type":"Article"');

    const eventHtml = fs.readFileSync(path.join(outDir, 'events/cupping-night/index.html'), 'utf8');
    expect(eventHtml).toContain('"@type":"Event"');

    expect(fs.existsSync(path.join(outDir, 'events-config.json'))).toBe(true);
    expect(fs.existsSync(path.join(outDir, 'js/events-client.js'))).toBe(true);
    expect(fs.existsSync(path.join(outDir, 'calendar/index.html'))).toBe(true);
  });

  test('blog, gallery, and search pages navigate with zero JS', async ({ browser }) => {
    const context = await browser.newContext({ javaScriptEnabled: false });
    const page = await context.newPage();

    // Blog -> post -> tag -> category -> author
    await page.goto(`${baseUrl}/blog`);
    await expect(page.locator('h1')).toHaveText('Journal');
    await page.click('a[href="/blog/autumn-roast"]');
    await expect(page.locator('h1')).toHaveText('Autumn Roast & Rye');
    await page.click('a[href="/blog/tag/roasting"]');
    await expect(page.locator('h1')).toHaveText('Tag: Roasting');
    await page.goto(`${baseUrl}/blog/category/coffee`);
    await expect(page.locator('h1')).toHaveText('Category: Coffee');
    await page.goto(`${baseUrl}/blog/author/alex-mercer`);
    await expect(page.locator('h1')).toHaveText('Author: Alex Mercer');
    await expect(page.locator('main')).toContainText('Head baker and roaster');

    // Gallery no-JS fallback navigates to detail page with prev/next links
    await page.goto(`${baseUrl}/gallery`);
    await page.click('a[href="/gallery/espresso-bar"]');
    await expect(page).toHaveURL(`${baseUrl}/gallery/espresso-bar`);
    await expect(page.locator('h1')).toHaveText('Espresso Bar');
    await expect(page.locator('a[href="/gallery/hearth-oven"]')).toBeVisible();

    // Search no-JS fallback shows noscript notice and site directory
    await page.goto(`${baseUrl}/search`);
    await expect(page.locator('h1')).toHaveText('Search');
    await expect(page.locator('noscript p')).toContainText('site directory');
    await expect(page.locator('.sws-search-directory a[href="/blog/autumn-roast"]')).toBeVisible();

    await context.close();
  });

  test('click-to-load embed loads zero third-party resources until activated', async ({ page }) => {
    const thirdPartyRequests = [];
    await page.route('https://www.youtube-nocookie.com/**', (route) => {
      thirdPartyRequests.push(route.request().url());
      return route.fulfill({ status: 200, contentType: 'text/html', body: '<!doctype html><title>Embed</title>' });
    });

    await page.goto(`${baseUrl}/`);
    expect(thirdPartyRequests).toEqual([]);
    await expect(page.locator('iframe')).toHaveCount(0);

    await page.click('.sws-embed-trigger');
    await expect(page.locator('iframe.sws-embed-player')).toHaveAttribute(
      'src',
      'https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?autoplay=1',
    );
    expect(thirdPartyRequests.length).toBeGreaterThanOrEqual(1);
  });

  test('gallery lightbox manages focus, Escape/Arrow keys, and passes WCAG 2.2 AA', async ({ page }) => {
    await page.goto(`${baseUrl}/gallery`);
    const firstTrigger = page.locator('.sws-gallery-link').first();
    await firstTrigger.click();

    const dialog = page.locator('dialog.sws-lightbox');
    await expect(dialog).toBeVisible();
    await expect(dialog.locator('button[aria-label="Close image viewer"]')).toBeFocused();
    await expect(dialog.locator('.sws-lightbox-counter')).toHaveText('Image 1 of 2');

    await page.keyboard.press('ArrowRight');
    await expect(dialog.locator('.sws-lightbox-counter')).toHaveText('Image 2 of 2');

    const axeOpen = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(axeOpen.violations).toEqual([]);

    await page.keyboard.press('Escape');
    await expect(dialog).not.toBeVisible();
    await expect(firstTrigger).toBeFocused();
  });

  test('search UI updates live region and all beta.1 pages pass WCAG 2.2 AA', async ({ page }) => {
    await page.goto(`${baseUrl}/search`);
    await page.fill('#sws-search-input', 'sourdough');
    await page.click('#sws-search-form button[type="submit"]');

    await expect(page.locator('#sws-search-status')).toContainText('result');
    await expect(page.locator('#sws-search-results a[href="/"]')).toBeVisible();

    for (const route of [
      '/',
      '/blog',
      '/blog/autumn-roast',
      '/blog/tag/roasting',
      '/blog/category/coffee',
      '/blog/author/alex-mercer',
      '/gallery',
      '/gallery/espresso-bar',
      '/events',
      '/events/cupping-night',
      '/search',
    ]) {
      await page.goto(`${baseUrl}${route}`);
      const axe = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
        .analyze();
      expect(axe.violations, `axe violations on ${route}`).toEqual([]);
    }
  });
});
