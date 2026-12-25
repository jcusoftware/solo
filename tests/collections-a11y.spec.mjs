import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.xml': 'application/xml; charset=utf-8',
  '.txt': 'text/plain; charset=utf-8',
};

function startStaticServer(rootDir) {
  return new Promise((resolve) => {
    const server = http.createServer((req, res) => {
      const urlPath = (req.url || '/').split('?')[0];
      let rel = urlPath.replace(/^\/+/, '');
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

test.describe('Collections list, pagination & detail WCAG 2.2 AA', () => {
  let workDir;
  let server;
  let baseUrl;

  test.beforeAll(async () => {
    workDir = fs.mkdtempSync(path.join(os.tmpdir(), 'sws-collections-a11y-'));
    const irPath = path.join(workDir, 'site.ir.json');
    const outDir = path.join(workDir, 'public');

    const siteIr = {
      schema_version: 1,
      slug: 'collection-a11y-demo',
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
      pages: [
        {
          id: 'home',
          route: { kind: 'static', path: '/' },
          title: 'Home',
          description: 'Fictional demo home page.',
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
                      attrs: { href: '/journal' },
                      children: [{ type: 'text', value: 'Journal' }],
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
          id: 'journal',
          name: 'Journal',
          description: 'Fictional seasonal notes and stories.',
          fields: [
            { name: 'author', label: 'Author', kind: 'text', required: true },
            { name: 'published_on', label: 'Published', kind: 'date', required: false },
          ],
          routing: {
            list_path: '/journal',
            detail_pattern: '/journal/{slug}',
            page_size: 2,
          },
          items: [
            {
              slug: 'entry-one',
              title: 'Entry One',
              summary: 'First seasonal note.',
              draft: false,
              fields: { author: 'Alex Mercer', published_on: '2026-01-01' },
            },
            {
              slug: 'entry-two',
              title: 'Entry Two',
              summary: 'Second seasonal note.',
              draft: false,
              fields: { author: 'Sam Rivera', published_on: '2026-01-02' },
            },
            {
              slug: 'entry-three',
              title: 'Entry Three',
              summary: 'Third seasonal note.',
              draft: false,
              fields: { author: 'Jordan Lee', published_on: '2026-01-03' },
            },
            {
              slug: 'entry-four',
              title: 'Entry Four',
              summary: 'Fourth seasonal note.',
              draft: false,
              fields: { author: 'Taylor Kim', published_on: '2026-01-04' },
            },
            {
              slug: 'entry-five',
              title: 'Entry Five',
              summary: 'Fifth seasonal note.',
              draft: false,
              fields: { author: 'Morgan Patel', published_on: '2026-01-05' },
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

  test('list page 1, paginated page 2, and detail page navigate with zero JS', async ({ browser }) => {
    const context = await browser.newContext({ javaScriptEnabled: false });
    const page = await context.newPage();

    await page.goto(`${baseUrl}/journal`);
    await expect(page.locator('h1')).toHaveCount(1);
    await expect(page.locator('h1')).toHaveText('Journal');
    await expect(page.locator('header')).toHaveCount(1);
    await expect(page.locator('main#main')).toHaveCount(1);
    await expect(page.locator('footer')).toHaveCount(1);
    await expect(page.locator('a.skip-link')).toHaveAttribute('href', '#main');

    await page.click('nav[aria-label="Pagination"] a[href="/journal/page/2"]');
    await expect(page).toHaveURL(`${baseUrl}/journal/page/2`);
    await expect(page.locator('h1')).toHaveText('Journal — Page 2');
    await expect(page.locator('nav[aria-label="Pagination"] a[aria-current="page"]')).toHaveText('2');

    await page.click('a[href="/journal/entry-three"]');
    await expect(page).toHaveURL(`${baseUrl}/journal/entry-three`);
    await expect(page.locator('h1')).toHaveText('Entry Three');
    await expect(page.locator('main')).toContainText('Jordan Lee');

    await context.close();
  });

  test('list page 1, paginated page 2, and detail page pass WCAG 2.2 AA', async ({ page }) => {
    for (const route of ['/journal', '/journal/page/2', '/journal/entry-three']) {
      await page.goto(`${baseUrl}${route}`);
      const axe = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
        .analyze();
      expect(axe.violations, `axe violations on ${route}`).toEqual([]);
    }
  });
});
