import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import esbuild from '../node_modules/esbuild/lib/main.js';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const inspectorCss = fs.readFileSync(
  path.join(repoRoot, 'packages/@solo-website-system/inspector-kit/src/inspector.css'),
  'utf8',
);

async function buildHarnessBundle() {
  const entry = `
    import { h, render } from 'preact';
    import { SeoPanel } from './packages/@solo-website-system/inspector-kit/src/index.mjs';

    const pages = [
      { id: 'home', route: { path: '/' }, title: '', description: '' },
      { id: 'about', route: { path: '/about' }, title: 'About Us', description: 'Learn about our studio and craft.' },
    ];
    const diagnostics = [
      { level: 'error', code: 'seo_missing_title', path: 'pages[0].title', message: "page 'home' must have a non-empty <title>" },
      { level: 'warning', code: 'seo_missing_description', path: 'pages[0].description', message: "page 'home' has no meta description" },
      { level: 'warning', code: 'seo_og_image_missing_alt', path: 'pages[0].open_graph.image_alt', message: "Open Graph image on page 'home' should include descriptive og:image:alt text" },
      { level: 'warning', code: 'seo_sitemap_empty', path: 'seo.sitemap_routes', message: 'seo.sitemap_routes is empty while indexable pages exist' },
    ];

    render(
      h('main', { id: 'main', tabindex: '-1' },
        h('h1', null, 'Studio SEO Inspector'),
        h(SeoPanel, {
          page: pages[0],
          pages,
          seo: { robots_allow: ['/'], robots_disallow: [], sitemap_routes: [], redirects: [] },
          diagnostics,
          onFocusFix: (target) => {
            const el = target?.fieldId ? document.getElementById(target.fieldId) : null;
            if (el) el.focus();
          },
        }),
      ),
      document.getElementById('app'),
    );
  `;

  const result = await esbuild.build({
    stdin: {
      contents: entry,
      resolveDir: repoRoot,
      loader: 'js',
    },
    bundle: true,
    format: 'iife',
    platform: 'browser',
    target: ['es2022'],
    write: false,
    nodePaths: [path.join(repoRoot, 'node_modules')],
  });

  return result.outputFiles[0].text;
}

test('SeoPanel + SeoChecklistPanel passes WCAG 2.2 AA and focuses target fields on fix click', async ({ page }) => {
  const bundleJs = await buildHarnessBundle();
  const html = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>SEO Checklist A11y Test</title>
  <style>${inspectorCss}</style>
</head>
<body>
  <div id="app"></div>
  <script>${bundleJs}</script>
</body>
</html>`;

  await page.setContent(html, { waitUntil: 'domcontentloaded' });

  const results = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
    .analyze();
  expect(results.violations).toEqual([]);

  await expect(page.locator('h1')).toHaveCount(1);
  await expect(page.locator('#sws-seo-checklist-heading')).toHaveText('SEO checklist');
  await expect(page.locator('[role="status"][aria-live="polite"]')).toContainText('4 SEO issues');

  // Verify each fix button focuses the exact target input in SeoPanel.
  await page.locator('button[data-fix-field="sws-seo-title"]').click();
  await expect(page.locator('#sws-seo-title')).toBeFocused();

  await page.locator('button[data-fix-field="sws-seo-desc"]').click();
  await expect(page.locator('#sws-seo-desc')).toBeFocused();

  await page.locator('button[data-fix-field="sws-og-image-alt"]').click();
  await expect(page.locator('#sws-og-image-alt')).toBeFocused();

  await page.locator('button[data-fix-field="sws-robots-disallow"]').click();
  await expect(page.locator('#sws-robots-disallow')).toBeFocused();
});
