import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const baseUrlLive = process.env.BASE_URL || 'http://127.0.0.1:8787';

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.xml': 'application/xml; charset=utf-8',
  '.txt': 'text/plain; charset=utf-8',
};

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

test.describe('v0.5.0 Multilingual, Comments & Extended JSON-LD (#111, #113, #115)', () => {
  let workDir;
  let outDir;
  let server;
  let staticUrl;

  test.beforeAll(async () => {
    workDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-v050-a11y-'));
    const irPath = path.join(workDir, 'site.ir.json');
    outDir = path.join(workDir, 'public');

    const el = (tag, attrs, classes, children) => ({
      type: 'element',
      tag,
      attrs: attrs || {},
      classes: classes || [],
      style_refs: [],
      children: children || [],
    });
    const txt = (value) => ({ type: 'text', value });

    const makeBody = (heading, copy) => [
      el('a', { href: '#main' }, ['skip-link'], [txt('Skip to main content')]),
      el('header', {}, [], [el('p', {}, [], [txt('Hearthstone Demo')])]),
      el('main', { id: 'main', tabindex: '-1' }, [], [
        el('h1', {}, [], [txt(heading)]),
        el('p', {}, [], [txt(copy)]),
      ]),
      el('footer', {}, [], [el('p', {}, [], [txt('Hearthstone Demo')])]),
    ];

    const siteIr = {
      schema_version: 1,
      slug: 'hearthstone-v050-demo',
      name: 'Hearthstone Journal',
      locale: 'en',
      base_url: 'https://hearthstone.example',
      locales: [
        { code: 'en', label: 'English', is_default: true },
        { code: 'es', label: 'Español', path_prefix: '/es', is_default: false },
      ],
      tokens: {
        colors: { bg: '#E9E2D2', text: '#241207', accent: '#701B27' },
        fonts: { body: 'system-ui, sans-serif' },
        contrast_pairs: [{ foreground: 'text', background: 'bg', min_ratio: 4.5, usage: 'body' }],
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
          declarations: { color: 'var(--accent)' },
        },
        {
          id: 'skip-link',
          selector: '.skip-link',
          declarations: {
            position: 'absolute',
            left: '-9999px',
            background: 'var(--text)',
            color: 'var(--bg)',
            padding: '0.5rem 0.75rem',
          },
        },
        {
          id: 'skip-link-focus',
          selector: '.skip-link:focus',
          declarations: { position: 'static', display: 'inline-block' },
        },
      ],
      faqs: {
        home: [
          {
            question: 'Do you bake fresh sourdough daily?',
            answer: 'Yes, loaves come out of the hearth every morning at 7:00 AM.',
          },
        ],
      },
      collections: [
        {
          id: 'blog',
          name: 'Journal',
          kind: 'blog',
          description: 'Bakery notes',
          fields: [
            { name: 'published_at', label: 'Published', kind: 'date', required: false },
            { name: 'author', label: 'Author', kind: 'text', required: false },
          ],
          routing: { list_path: '/blog', detail_pattern: '/blog/{slug}', page_size: 10 },
          blog: {
            comments_enabled: true,
            authors: { 'alex-mercer': { name: 'Alex Mercer', bio: 'Head baker' } },
          },
          items: [
            {
              slug: 'autumn-roast',
              title: 'Autumn Roast',
              summary: 'Seasonal coffee notes.',
              draft: false,
              fields: { published_at: '2026-10-15T09:00:00Z', author: 'alex-mercer' },
            },
          ],
        },
        {
          id: 'events',
          name: 'Events',
          kind: 'events',
          description: 'Upcoming events',
          fields: [
            { name: 'start_date', label: 'Start date', kind: 'date', required: false },
            { name: 'location', label: 'Location', kind: 'text', required: false },
          ],
          routing: { list_path: '/events', detail_pattern: '/events/{slug}', page_size: 10 },
          items: [
            {
              slug: 'cupping-night',
              title: 'Friday Cupping',
              summary: 'Guided coffee tasting.',
              draft: false,
              fields: { start_date: '2026-11-01T18:00:00Z', location: '100 Hearthstone Lane' },
            },
          ],
        },
      ],
      pages: [
        {
          id: 'home',
          route: { kind: 'static', path: '/' },
          title: 'Hearthstone Home',
          description: 'Multilingual bakery home page.',
          body: makeBody('Hearthstone Journal', 'Fresh sourdough and seasonal coffee.'),
          translations: {
            es: {
              path: '/es',
              title: 'Inicio de Hearthstone',
              description: 'Panadería artesanal.',
              body: makeBody('Diario de Hearthstone', 'Pan de masa madre recién horneado.'),
            },
          },
        },
      ],
    };

    fs.writeFileSync(irPath, JSON.stringify(siteIr, null, 2));
    execFileSync('cargo', ['run', '-q', '-p', 'sws-cli', '--', 'build', irPath, outDir], {
      cwd: repoRoot,
      stdio: 'inherit',
    });

    const srv = await startStaticServer(outDir);
    server = srv.server;
    staticUrl = srv.baseUrl;
  });

  test.afterAll(async () => {
    if (server) await new Promise((r) => server.close(r));
    if (workDir) fs.rmSync(workDir, { recursive: true, force: true });
  });

  test('#111 multilingual pages set lang, hreflang, sitemap alternates, and zero-JS switcher passes a11y', async ({
    browser,
    page,
  }) => {
    // 1. Verify zero-JS locale switcher navigation in a JS-disabled context
    const noJsContext = await browser.newContext({ javaScriptEnabled: false });
    const noJsPage = await noJsContext.newPage();

    await noJsPage.goto(`${staticUrl}/`, { waitUntil: 'domcontentloaded' });
    await expect(noJsPage.locator('html')).toHaveAttribute('lang', 'en');
    await expect(noJsPage.locator('head link[rel="alternate"][hreflang="es"]')).toHaveAttribute(
      'href',
      'https://hearthstone.example/es',
    );
    await expect(noJsPage.locator('head link[rel="alternate"][hreflang="x-default"]')).toHaveAttribute(
      'href',
      'https://hearthstone.example/',
    );

    await noJsPage.locator('nav.sws-locale-switcher a[hreflang="es"]').click();
    await noJsPage.waitForLoadState('domcontentloaded');
    await expect(noJsPage.locator('html')).toHaveAttribute('lang', 'es');
    await expect(noJsPage.locator('h1')).toHaveText('Diario de Hearthstone');
    await expect(noJsPage.locator('nav.sws-locale-switcher a[hreflang="es"]')).toHaveAttribute(
      'aria-current',
      'page',
    );
    await noJsContext.close();

    // 2. Run axe WCAG 2.2 AA on both locales (requires JS enabled for axe-core evaluation)
    await page.goto(`${staticUrl}/`, { waitUntil: 'domcontentloaded' });
    const axeEn = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
    expect(axeEn.violations).toEqual([]);

    await page.goto(`${staticUrl}/es/`, { waitUntil: 'domcontentloaded' });
    const axeEs = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
    expect(axeEs.violations).toEqual([]);

    const sitemap = fs.readFileSync(path.join(outDir, 'sitemap.xml'), 'utf8');
    expect(sitemap).toContain('xmlns:xhtml="http://www.w3.org/1999/xhtml"');
    expect(sitemap).toContain('<xhtml:link rel="alternate" hreflang="es" href="https://hearthstone.example/es"/>');
  });

  test('#115 emits valid Article, Event, and FAQPage JSON-LD and preserves demo Menu JSON-LD', async ({
    page,
  }) => {
    await page.goto(`${staticUrl}/`, { waitUntil: 'domcontentloaded' });
    const faqJson = await page.locator('script[type="application/ld+json"]').first().textContent();
    const faq = JSON.parse(faqJson);
    expect(faq['@type']).toBe('FAQPage');
    expect(faq.mainEntity[0]['@type']).toBe('Question');
    expect(faq.mainEntity[0].acceptedAnswer['@type']).toBe('Answer');

    await page.goto(`${staticUrl}/blog/autumn-roast/`, { waitUntil: 'domcontentloaded' });
    const articleJson = await page.locator('script[type="application/ld+json"]').first().textContent();
    const article = JSON.parse(articleJson);
    expect(article['@type']).toBe('Article');
    expect(article.headline).toBe('Autumn Roast');
    expect(article.publisher['@type']).toBe('Organization');

    await page.goto(`${staticUrl}/events/cupping-night/`, { waitUntil: 'domcontentloaded' });
    const eventJson = await page.locator('script[type="application/ld+json"]').first().textContent();
    const ev = JSON.parse(eventJson);
    expect(ev['@type']).toBe('Event');
    expect(ev.name).toBe('Friday Cupping');
    expect(ev.organizer['@type']).toBe('Organization');

    // Verify existing Menu/MenuSection/MenuItem JSON-LD on live demo site
    await page.goto(`${baseUrlLive}/`, { waitUntil: 'domcontentloaded' });
    const demoBlocks = await page.locator('script[type="application/ld+json"]').allTextContents();
    const hasMenu = demoBlocks.some((raw) => {
      const parsed = JSON.parse(raw);
      return JSON.stringify(parsed).includes('"MenuSection"') && JSON.stringify(parsed).includes('"MenuItem"');
    });
    expect(hasMenu).toBe(true);
  });

  test('#113 comment form passes WCAG 2.2 AA and /api/comments fails closed without Turnstile', async ({
    page,
    request,
  }) => {
    await page.goto(`${staticUrl}/blog/autumn-roast/`, { waitUntil: 'domcontentloaded' });
    await expect(page.locator('form[data-sws-comment-form]')).toBeVisible();
    await expect(page.locator('label[for="comment-author"]')).toBeVisible();
    await expect(page.locator('label[for="comment-body"]')).toBeVisible();
    await expect(page.locator('form[data-sws-comment-form] [role="status"][aria-live="polite"]')).toBeAttached();
    await expect(page.locator('form[data-sws-comment-form] noscript')).toBeAttached();

    const axeComment = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
    expect(axeComment.violations).toEqual([]);

    // Live site worker /api/comments fails closed with 400 turnstile_required
    const postRes = await request.post(`${baseUrlLive}/api/comments`, {
      form: {
        post_slug: 'autumn-roast',
        author_name: 'Jordan',
        body: 'Looking forward to the seasonal menu.',
        source_route: '/blog/autumn-roast',
      },
    });
    expect(postRes.status()).toBe(400);
    const postJson = await postRes.json();
    expect(postJson.error).toBe('turnstile_required');

    const getRes = await request.get(`${baseUrlLive}/api/comments?post=autumn-roast`);
    expect(getRes.status()).toBe(200);
    const getJson = await getRes.json();
    expect(getJson.ok).toBe(true);
    expect(Array.isArray(getJson.comments)).toBe(true);
  });
});
