// Playwright isolation, XSS boundary, Constructable Stylesheet, Idiomorph morphing,
// focus/scroll preservation, and geometry relay suite for @solo-website-system/canvas-bridge (#72).
import { test, expect } from '@playwright/test';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { parseRustConst } from '../core/tools/check-headers.mjs';
import { CANVAS_HTML } from '../packages/@solo-website-system/canvas-bridge/src/host.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '..');
const headersRs = fs.readFileSync(path.join(repoRoot, 'crates/sws-security/src/headers.rs'), 'utf8');
const CANVAS_HEADERS_RAW = parseRustConst(headersRs, 'CANVAS_HEADERS');
const BRIDGE_JS = fs.readFileSync(
  path.join(repoRoot, 'packages/@solo-website-system/canvas-bridge/dist/canvas-bridge.js'),
  'utf8',
);
const HOST_MJS = fs.readFileSync(
  path.join(repoRoot, 'packages/@solo-website-system/canvas-bridge/src/host.mjs'),
  'utf8',
);

function startServers() {
  let parentPort = 0;
  let canvasPort = 0;

  const canvasHeaders = (extra = {}) => {
    const parentOrigin = `http://127.0.0.1:${parentPort}`;
    const out = { 'Cache-Control': 'no-store', ...extra };
    for (const [k, v] of CANVAS_HEADERS_RAW) {
      out[k] =
        k === 'Content-Security-Policy'
          ? v.replace("frame-ancestors 'none'", `frame-ancestors ${parentOrigin}`)
          : v;
    }
    return out;
  };

  const canvasServer = http.createServer((req, res) => {
    const urlPath = (req.url || '/').split('?')[0];
    if (urlPath === '/canvas.html') {
      res.writeHead(200, canvasHeaders({ 'Content-Type': 'text/html; charset=utf-8' }));
      res.end(CANVAS_HTML);
      return;
    }
    if (urlPath === '/canvas-bridge.js') {
      res.writeHead(200, canvasHeaders({ 'Content-Type': 'application/javascript; charset=utf-8' }));
      res.end(BRIDGE_JS);
      return;
    }
    res.writeHead(404, canvasHeaders({ 'Content-Type': 'text/plain; charset=utf-8' }));
    res.end('not found');
  });

  const parentServer = http.createServer((req, res) => {
    const urlPath = (req.url || '/').split('?')[0];
    if (urlPath === '/') {
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Builder Parent Harness</title></head>
<body>
  <div id="parent-secret" data-secret="top-secret">Parent</div>
  <iframe id="canvas" style="width:800px;height:400px;border:0;"></iframe>
  <script type="module">
    import { CanvasHost } from '/host.mjs';
    window.__host = new CanvasHost();
    window.__selects = [];
    window.__geometries = [];
    window.__host.onSelect((e) => window.__selects.push(e));
    window.__host.onGeometry((e) => window.__geometries.push(e));
  </script>
</body>
</html>`);
      return;
    }
    if (urlPath === '/host.mjs') {
      res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
      res.end(HOST_MJS);
      return;
    }
    if (urlPath === '/api/parent-secret') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end('{"secret":true}');
      return;
    }
    if (urlPath === '/third-origin') {
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html><html><body>
        <iframe id="blocked" sandbox="allow-scripts" referrerpolicy="no-referrer" src="http://localhost:${canvasPort}/canvas.html"></iframe>
      </body></html>`);
      return;
    }
    res.writeHead(404);
    res.end('not found');
  });

  return Promise.all([
    new Promise((resolve) => parentServer.listen(0, '127.0.0.1', () => { parentPort = parentServer.address().port; resolve(); })),
    new Promise((resolve) => canvasServer.listen(0, '127.0.0.1', () => { canvasPort = canvasServer.address().port; resolve(); })),
  ]).then(() => ({
    parentOrigin: `http://127.0.0.1:${parentPort}`,
    thirdOrigin: `http://localhost:${parentPort}`,
    canvasOrigin: `http://localhost:${canvasPort}`,
    close: () => Promise.all([
      new Promise((r) => parentServer.close(r)),
      new Promise((r) => canvasServer.close(r)),
    ]),
  }));
}

const SAMPLE_BASE_CSS = `
:root {}
body { margin: 0; font-family: system-ui, sans-serif; color: var(--ink); background: var(--paper); }
section { min-height: 240px; padding: 16px; }
`;
const SAMPLE_TOKEN_CSS = ':root {\n  --ink: rgb(36, 18, 7);\n  --paper: rgb(233, 226, 210);\n}\n';
const SAMPLE_BODY_HTML = `
  <header data-sws-uid="hdr" data-sws-section="hdr"><h1>Demo Venue</h1></header>
  <main id="main" tabindex="-1" data-sws-uid="main">
    <section data-sws-uid="sec-1" data-sws-section="sec-1">
      <h2 data-sws-uid="sec-1-h">Section One</h2>
      <button id="focus-btn" data-sws-uid="btn-1" type="button">Focus Me</button>
      <input id="focus-input" data-sws-uid="inp-1" type="text" value="hello">
    </section>
    <section data-sws-uid="sec-2" data-sws-section="sec-2">
      <h2 data-sws-uid="sec-2-h">Section Two</h2>
      <a id="nav-link" data-sws-uid="link-2" href="https://evil.example/leave">Menu Link</a>
    </section>
  </main>
  <footer data-sws-uid="ftr" data-sws-section="ftr"><p>Footer</p></footer>
`;

test.describe('isolated canvas bridge (#72)', () => {
  let srv;

  test.beforeEach(async () => {
    srv = await startServers();
  });

  test.afterEach(async () => {
    if (srv) await srv.close();
  });

  test('enforces CANVAS_HEADERS, opaque sandbox origin, no-referrer, connect-src none, and frame-ancestors', async ({ page, context }) => {
    const canvasResponses = [];
    page.on('response', (res) => {
      if (res.url().startsWith(srv.canvasOrigin)) {
        canvasResponses.push(res);
      }
    });

    await context.addCookies([{ name: 'session', value: 'parent-cookie', url: srv.parentOrigin }]);
    await page.goto(`${srv.parentOrigin}/`);

    await page.evaluate(async (canvasOrigin) => {
      const iframe = document.getElementById('canvas');
      await window.__host.mount(iframe, canvasOrigin);
      await window.__host.mountPage({
        page_id: 'index',
        title: 'Demo',
        lang: 'en',
        body_html: `<div>Ready</div>`,
        base_css: `body { color: var(--ink); }`,
        token_css: `:root { --ink: rgb(10, 20, 30); }`,
        section_uids: [],
      });
    }, srv.canvasOrigin);

    const iframeEl = page.locator('iframe#canvas');
    await expect(iframeEl).toHaveAttribute('sandbox', 'allow-scripts');
    await expect(iframeEl).toHaveAttribute('referrerpolicy', 'no-referrer');

    // Verify exact CANVAS_HEADERS on /canvas.html and /canvas-bridge.js
    expect(canvasResponses.length).toBeGreaterThanOrEqual(2);
    for (const res of canvasResponses) {
      const hdrs = res.headers();
      for (const [k, v] of CANVAS_HEADERS_RAW) {
        const expected =
          k === 'Content-Security-Policy'
            ? v.replace("frame-ancestors 'none'", `frame-ancestors ${srv.parentOrigin}`)
            : v;
        expect(hdrs[k.toLowerCase()], `header ${k} on ${res.url()}`).toBe(expected);
      }
      expect(hdrs['cache-control']).toBe('no-store');
    }

    // Verify opaque origin ("null"), empty referrer, parent DOM/cookie isolation, and connect-src 'none'
    const frame = page.frameLocator('iframe#canvas');
    await expect(frame.locator('#sws-canvas-root')).toContainText('Ready');
    const frameHandle = await (await iframeEl.elementHandle()).contentFrame();
    const isolation = await frameHandle.evaluate(async (parentOrigin) => {
      let parentBlocked = false;
      try {
        void window.parent.document.getElementById('parent-secret');
      } catch {
        parentBlocked = true;
      }
      let fetchBlocked = false;
      try {
        await fetch(`${parentOrigin}/api/parent-secret`);
      } catch {
        fetchBlocked = true;
      }
      let cookieBlocked = false;
      try {
        void document.cookie;
      } catch {
        cookieBlocked = true;
      }
      return {
        origin: window.origin,
        referrer: document.referrer,
        cookieBlocked,
        parentBlocked,
        fetchBlocked,
      };
    }, srv.parentOrigin);
    expect(isolation.origin).toBe('null');
    expect(isolation.referrer).toBe('');
    expect(isolation.cookieBlocked).toBe(true);
    expect(isolation.parentBlocked).toBe(true);
    expect(isolation.fetchBlocked).toBe(true);

    // Third origin cannot frame the canvas (CSP frame-ancestors)
    const thirdPage = await context.newPage();
    await thirdPage.goto(`${srv.thirdOrigin}/third-origin`);
    await thirdPage.waitForTimeout(400);
    const blockedEl = await thirdPage.locator('#blocked').elementHandle();
    const blockedIframe = await blockedEl?.contentFrame();
    let framedByThird = false;
    try {
      framedByThird = blockedIframe ? (await blockedIframe.locator('#sws-canvas-root').count()) > 0 : false;
    } catch {
      framedByThird = false;
    }
    expect(framedByThird).toBe(false);
    await thirdPage.close();
  });

  test('validates MessageChannel nonce handshake and ignores forged messages', async ({ page }) => {
    await page.goto(`${srv.parentOrigin}/`);
    const result = await page.evaluate(async (canvasOrigin) => {
      const iframe = document.getElementById('canvas');
      // Forge a fake sws:canvas:ready with bad nonce before mounting
      window.postMessage({ type: 'sws:canvas:ready', nonce: '00000000000000000000000000000000' }, '*');
      await window.__host.mount(iframe, canvasOrigin);
      // Forge a second sws:canvas:init with wrong nonce and new channel; bridge listener should already be detached
      const fakeChan = new MessageChannel();
      iframe.contentWindow.postMessage(
        { type: 'sws:canvas:init', nonce: 'ffffffffffffffffffffffffffffffff' },
        '*',
        [fakeChan.port2],
      );
      const ack = await window.__host.mountPage({
        page_id: 'index',
        title: 'Handshake Test',
        lang: 'en',
        body_html: '<p data-sws-uid="p1">Clean</p>',
        base_css: '',
        token_css: '',
        section_uids: [],
      });
      return { connected: window.__host.isConnected, ack };
    }, srv.canvasOrigin);

    expect(result.connected).toBe(true);
    expect(result.ack.kind).toBe('mount');
  });

  test('blocks script execution, inline styles, and unsafe URLs across mount and delta', async ({ page }) => {
    const pageErrors = [];
    page.on('pageerror', (e) => pageErrors.push(e.message));

    await page.goto(`${srv.parentOrigin}/`);
    await page.evaluate(async ({ canvasOrigin, baseCss, tokenCss }) => {
      const iframe = document.getElementById('canvas');
      await window.__host.mount(iframe, canvasOrigin);
      await window.__host.mountPage({
        page_id: 'index',
        title: 'XSS Check',
        lang: 'en',
        body_html: `
          <section data-sws-uid="sec-xss" data-sws-section="sec-xss">
            <script>window.__xss = 1;</script>
            <img id="bad-img" src="x" onerror="window.__xss = 2" alt="bad">
            <svg id="bad-svg" onload="window.__xss = 3"><animate attributeName="x" /></svg>
            <a id="bad-link" href="javascript:window.__xss=4">Click</a>
            <iframe id="bad-iframe" srcdoc="<script>window.__xss=5</script>"></iframe>
            <style>body { display: none; }</style>
            <p id="bad-style" style="color: rgb(255, 0, 0);">Styled</p>
          </section>
        `,
        base_css: baseCss,
        token_css: tokenCss,
        section_uids: ['sec-xss'],
      });
    }, { canvasOrigin: srv.canvasOrigin, baseCss: SAMPLE_BASE_CSS, tokenCss: SAMPLE_TOKEN_CSS });

    const frame = await (await page.locator('iframe#canvas').elementHandle()).contentFrame();
    const audit = await frame.evaluate(() => ({
      xss: window.__xss ?? null,
      scripts: document.querySelectorAll('script').length, // only /canvas-bridge.js in <head>
      bodyScripts: document.body.querySelectorAll('script, style, iframe, animate').length,
      badImgOnerror: document.getElementById('bad-img')?.hasAttribute('onerror'),
      badSvgOnload: document.getElementById('bad-svg')?.hasAttribute('onload'),
      badLinkHref: document.getElementById('bad-link')?.getAttribute('href'),
      badStyleAttr: document.getElementById('bad-style')?.hasAttribute('style'),
      adoptedSheets: document.adoptedStyleSheets.length,
    }));

    expect(audit.xss).toBeNull();
    expect(audit.scripts).toBe(1); // Only the trusted /canvas-bridge.js in <head>
    expect(audit.bodyScripts).toBe(0);
    expect(audit.badImgOnerror).toBe(false);
    expect(audit.badSvgOnload).toBe(false);
    expect(audit.badLinkHref).toBeNull();
    expect(audit.badStyleAttr).toBe(false);
    expect(audit.adoptedSheets).toBe(2);
    expect(pageErrors).toEqual([]);
  });

  test('applies Constructable Stylesheets, preserves DOM identity, focus, scroll, and relays selection geometry', async ({ page }) => {
    await page.goto(`${srv.parentOrigin}/`);
    await page.evaluate(async ({ canvasOrigin, baseCss, tokenCss, bodyHtml }) => {
      const iframe = document.getElementById('canvas');
      await window.__host.mount(iframe, canvasOrigin);
      await window.__host.mountPage({
        page_id: 'index',
        title: 'Morph & Focus',
        lang: 'en',
        body_html: bodyHtml,
        base_css: baseCss,
        token_css: tokenCss,
        section_uids: ['hdr', 'sec-1', 'sec-2', 'ftr'],
      });
    }, {
      canvasOrigin: srv.canvasOrigin,
      baseCss: SAMPLE_BASE_CSS,
      tokenCss: SAMPLE_TOKEN_CSS,
      bodyHtml: SAMPLE_BODY_HTML,
    });

    const frame = await (await page.locator('iframe#canvas').elementHandle()).contentFrame();

    // 1. Constructable Stylesheet live update
    const initialColor = await frame.evaluate(() => getComputedStyle(document.body).color);
    expect(initialColor).toBe('rgb(36, 18, 7)');
    await page.evaluate(() => window.__host.applyTokenCss(':root {\n  --ink: rgb(11, 99, 44);\n  --paper: rgb(250, 248, 245);\n}\n'));
    const updatedColor = await frame.evaluate(() => getComputedStyle(document.body).color);
    expect(updatedColor).toBe('rgb(11, 99, 44)');

    // 2. Focus input in section 1, scroll down, morph section 2 AND section 1 heading -> section 1 element identity, focus, and scroll survive!
    await frame.evaluate(() => {
      window.__sec1Ref = document.querySelector('[data-sws-uid="sec-1"]');
      const inp = document.getElementById('focus-input');
      inp.focus();
      inp.setSelectionRange(1, 3);
      window.scrollTo(0, 180);
    });

    await page.evaluate(() =>
      window.__host.applyDelta({
        kind: 'sections',
        page_id: 'index',
        updated_sections: [
          {
            uid: 'sec-1',
            html: `<section data-sws-uid="sec-1" data-sws-section="sec-1">
              <h2 data-sws-uid="sec-1-h">Section One Updated</h2>
              <button id="focus-btn" data-sws-uid="btn-1" type="button">Focus Me</button>
              <input id="focus-input" data-sws-uid="inp-1" type="text" value="hello">
            </section>`,
          },
          {
            uid: 'sec-2',
            html: `<section data-sws-uid="sec-2" data-sws-section="sec-2">
              <h2 data-sws-uid="sec-2-h">Section Two Morphed</h2>
              <a id="nav-link" data-sws-uid="link-2" href="https://evil.example/leave">Menu Link</a>
            </section>`,
          },
        ],
        removed_section_uids: [],
        recompiled_section_count: 2,
      }),
    );

    const postMorph = await frame.evaluate(() => ({
      sameSec1Ref: document.querySelector('[data-sws-uid="sec-1"]') === window.__sec1Ref,
      sec1Heading: document.querySelector('[data-sws-uid="sec-1-h"]')?.textContent,
      sec2Heading: document.querySelector('[data-sws-uid="sec-2-h"]')?.textContent,
      activeId: document.activeElement?.id,
      selStart: document.activeElement?.selectionStart,
      selEnd: document.activeElement?.selectionEnd,
      scrollY: window.scrollY,
    }));
    expect(postMorph.sameSec1Ref).toBe(true);
    expect(postMorph.sec1Heading).toBe('Section One Updated');
    expect(postMorph.sec2Heading).toBe('Section Two Morphed');
    expect(postMorph.activeId).toBe('focus-input');
    expect(postMorph.selStart).toBe(1);
    expect(postMorph.selEnd).toBe(3);
    expect(Math.abs(postMorph.scrollY - 180)).toBeLessThanOrEqual(2);

    // 3. Click on <a href="..."> selects node without navigating and relays geometry
    const beforeUrl = await frame.evaluate(() => location.href);
    await frame.locator('#nav-link').click();
    await page.waitForFunction(() => window.__selects.length > 0);
    const afterUrl = await frame.evaluate(() => location.href);
    expect(afterUrl).toBe(beforeUrl);

    const selectEvt = await page.evaluate(() => window.__selects[window.__selects.length - 1]);
    expect(selectEvt.uid).toBe('link-2');
    expect(selectEvt.found).toBe(true);
    expect(selectEvt.rect.width).toBeGreaterThan(0);
    expect(selectEvt.rect.height).toBeGreaterThan(0);

    // Scroll inside canvas triggers rAF geometry relay with updated y
    await frame.evaluate(() => window.scrollTo(0, 40));
    await page.waitForFunction(() => window.__geometries.some((g) => g.scroll?.y === 40));
  });
});
