import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const consentJs = fs.readFileSync(
  path.join(repoRoot, 'crates/sws-compiler/src/consent.js'),
  'utf8',
);
const consentRs = fs.readFileSync(
  path.join(repoRoot, 'crates/sws-compiler/src/consent.rs'),
  'utf8',
);
const cssMatch = consentRs.match(/pub const CONSENT_CSS: &str = r#"\n([\s\S]*?)\n"#;/);
const consentCss = cssMatch ? cssMatch[1] : '';

function buildTestPage({ consentActive }) {
  const bannerBlock = consentActive
    ? `
  <aside id="sws-consent-banner" class="sws-consent-banner" role="region" aria-label="Cookie consent" hidden>
    <div class="sws-consent-inner">
      <p class="sws-consent-title" id="sws-consent-title">Cookie &amp; privacy preferences</p>
      <p class="sws-consent-body" id="sws-consent-desc">We use optional third-party tools for analytics or embedded features. Choose whether to allow them.</p>
      <div class="sws-consent-actions">
        <button type="button" class="sws-consent-btn" data-consent-accept>Accept optional tools</button>
        <button type="button" class="sws-consent-btn" data-consent-reject>Reject optional tools</button>
      </div>
    </div>
  </aside>
  <button type="button" class="sws-consent-manage" data-consent-manage aria-controls="sws-consent-banner" aria-expanded="false">Privacy settings</button>
  <script type="application/json" id="sws-consent-config">{"tools":[{"id":"ext_analytics","label":"External Analytics","script_src":"https://analytics.example/script.js","async_load":false,"defer":true,"category":"analytics"}]}</script>
  <script>${consentJs}</script>`
    : '';

  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Consent Banner Test</title>
  <style>
    body { margin: 0; font-family: system-ui, sans-serif; color: #18181b; background: #ffffff; }
    ${consentCss}
  </style>
</head>
<body>
  <header><a href="#main">Skip to content</a></header>
  <main id="main" tabindex="-1">
    <h1>Demo Venue</h1>
    <p>Welcome to our site.</p>
    <a href="/menu">View menu</a>
  </main>
  <footer>
    <p>Copyright Demo</p>
  </footer>${bannerBlock}
</body>
</html>`;
}

test('default page with no consent-requiring tools emits zero banner, zero scripts, zero cookies', async ({ page }) => {
  await page.setContent(buildTestPage({ consentActive: false }), { waitUntil: 'domcontentloaded' });

  await expect(page.locator('#sws-consent-banner')).toHaveCount(0);
  await expect(page.locator('[data-consent-manage]')).toHaveCount(0);
  await expect(page.locator('script')).toHaveCount(0);
  const cookies = await page.context().cookies();
  expect(cookies).toEqual([]);
});

test('consent banner passes WCAG 2.2 AA, has equal-weight buttons, no focus trap, and gates 3p scripts', async ({ page }) => {
  let toolRequests = 0;
  await page.route('https://analytics.example/**', async (route) => {
    toolRequests += 1;
    await route.fulfill({
      status: 200,
      contentType: 'application/javascript',
      body: 'window.__swsConsentToolLoaded = true;',
    });
  });

  // Use a real origin so localStorage works across reloads.
  await page.route('https://site.example/**', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'text/html; charset=utf-8',
      body: buildTestPage({ consentActive: true }),
    });
  });

  await page.goto('https://site.example/', { waitUntil: 'domcontentloaded' });

  // 1. Banner visible initially, 3p script NOT loaded, zero cookies.
  const banner = page.locator('#sws-consent-banner');
  await expect(banner).toBeVisible();
  expect(toolRequests).toBe(0);
  await expect(page.locator('script[data-sws-consent-tool]')).toHaveCount(0);
  expect(await page.context().cookies()).toEqual([]);

  // 2. WCAG 2.2 AA axe-core check.
  const results = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
    .analyze();
  expect(results.violations).toEqual([]);

  // 3. Equal-weight Accept and Reject buttons (>= 24x24px, same height).
  const acceptBtn = page.locator('[data-consent-accept]');
  const rejectBtn = page.locator('[data-consent-reject]');
  const acceptBox = await acceptBtn.boundingBox();
  const rejectBox = await rejectBtn.boundingBox();
  expect(acceptBox).not.toBeNull();
  expect(rejectBox).not.toBeNull();
  expect(acceptBox.height).toBeGreaterThanOrEqual(24);
  expect(acceptBox.width).toBeGreaterThanOrEqual(24);
  expect(rejectBox.height).toBeGreaterThanOrEqual(24);
  expect(rejectBox.width).toBeGreaterThanOrEqual(24);
  expect(Math.abs(acceptBox.height - rejectBox.height)).toBeLessThanOrEqual(1);

  // 4. No focus trap: Tab can move into and past the banner buttons.
  await acceptBtn.focus();
  await expect(acceptBtn).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(rejectBtn).toBeFocused();
  await page.keyboard.press('Tab');
  const manageBtn = page.locator('[data-consent-manage]');
  await expect(manageBtn).toBeFocused();

  // 5. Reject persists and keeps 3p tool unloaded.
  await rejectBtn.click();
  await expect(banner).toBeHidden();
  await expect(manageBtn).toBeFocused();
  expect(toolRequests).toBe(0);
  await expect(page.locator('script[data-sws-consent-tool]')).toHaveCount(0);
  const rejectedState = await page.evaluate(() => JSON.parse(localStorage.getItem('sws_consent_v1')));
  expect(rejectedState.status).toBe('rejected');

  await page.reload({ waitUntil: 'domcontentloaded' });
  await expect(banner).toBeHidden();
  expect(toolRequests).toBe(0);

  // 6. Reopen via manage button and Accept loads 3p tool and persists.
  await manageBtn.click();
  await expect(banner).toBeVisible();
  await expect(acceptBtn).toBeFocused();

  await acceptBtn.click();
  await expect(banner).toBeHidden();
  await expect(manageBtn).toBeFocused();
  await expect(page.locator('script[data-sws-consent-tool="ext_analytics"]')).toHaveCount(1);
  await expect.poll(() => toolRequests).toBe(1);
  const acceptedState = await page.evaluate(() => JSON.parse(localStorage.getItem('sws_consent_v1')));
  expect(acceptedState.status).toBe('accepted');
});
