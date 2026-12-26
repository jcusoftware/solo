import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function dumpConversionsHtml(args = []) {
  return execFileSync(
    'cargo',
    ['run', '-q', '--locked', '-p', 'sws-worker-studio', '--example', 'dump_conversions_html', ...args],
    { cwd: repoRoot, encoding: 'utf8' },
  );
}

for (const [label, args] of [
  ['populated state', []],
  ['empty state', ['--', '--empty']],
]) {
  test(`Studio Conversions HTML (${label}) passes WCAG 2.2 AA & structural checks`, async ({ page }) => {
    const html = dumpConversionsHtml(args);
    await page.setContent(html, { waitUntil: 'domcontentloaded' });

    const results = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
      .analyze();
    expect(results.violations).toEqual([]);

    await expect(page.locator('h1')).toHaveCount(1);
    await expect(page.locator('a[href="#main"]')).toHaveCount(1);
    await expect(page.locator('header')).toHaveCount(1);
    await expect(page.locator('main#main')).toHaveCount(1);
    await expect(page.locator('footer')).toHaveCount(1);
    await expect(page.locator('nav[aria-label="Conversion range"]')).toHaveCount(1);
    await expect(page.locator('table th[scope="col"]')).toHaveCount(7);

    if (label === 'populated state') {
      await expect(page.locator('svg[role="img"][aria-labelledby="conversions-chart-title"]')).toHaveCount(1);
    }
  });
}
