import test from 'node:test';
import assert from 'node:assert/strict';

import {
  buildSeoChecklist,
  isSeoChecklistDiagnostic,
  resolveFixTarget,
  SeoChecklistPanel,
  SeoPanel,
} from '../../packages/@solo-website-system/inspector-kit/src/index.mjs';

function collectVnodes(vnode, out = { buttons: [], text: [], statusNodes: [] }) {
  if (vnode === null || vnode === undefined || typeof vnode === 'boolean') return out;
  if (typeof vnode === 'string' || typeof vnode === 'number') {
    out.text.push(String(vnode));
    return out;
  }
  if (Array.isArray(vnode)) {
    for (const child of vnode) collectVnodes(child, out);
    return out;
  }
  if (typeof vnode === 'object') {
    if (typeof vnode.type === 'function') {
      collectVnodes(vnode.type(vnode.props || {}), out);
      return out;
    }
    if (vnode.type === 'button') {
      out.buttons.push(vnode.props || {});
    }
    if (vnode.props?.role === 'status') {
      out.statusNodes.push(vnode.props);
    }
    if (vnode.props && vnode.props.children !== undefined) {
      collectVnodes(vnode.props.children, out);
    }
  }
  return out;
}

test('buildSeoChecklist returns clean pass state when diagnostics are empty', () => {
  const pages = [
    { id: 'home', route: { path: '/' }, title: 'Home', noindex: false, is_not_found: false },
    { id: 'about', route: { path: '/about' }, title: 'About', noindex: false, is_not_found: false },
  ];
  const checklist = buildSeoChecklist({ pages, diagnostics: [] });
  assert.equal(checklist.totalIssues, 0);
  assert.equal(checklist.errorCount, 0);
  assert.equal(checklist.warningCount, 0);
  assert.deepEqual(checklist.siteItems, []);
  assert.equal(checklist.pages.length, 2);
  assert.equal(checklist.pages[0].status, 'pass');
  assert.equal(checklist.pages[1].status, 'pass');
});

test('buildSeoChecklist projects Rust CompilerDiagnostic[] into per-page and site buckets with fix targets', () => {
  const pages = [
    { id: 'home', route: { path: '/' }, title: '', noindex: false },
    { id: 'menu', route: { path: '/menu' }, title: 'Menu', noindex: false },
  ];
  const diagnostics = [
    {
      level: 'error',
      code: 'seo_missing_title',
      path: 'pages[0].title',
      message: "page 'home' must have a non-empty <title>",
    },
    {
      level: 'warning',
      code: 'seo_missing_description',
      path: 'pages[0].description',
      message: "page 'home' has no meta description",
    },
    {
      level: 'warning',
      code: 'seo_og_image_missing_alt',
      path: 'pages[1].open_graph.image_alt',
      message: "Open Graph image on page 'menu' should include descriptive og:image:alt text",
    },
    {
      level: 'error',
      code: 'img_missing_alt',
      path: 'pages[1].body[0].children[0]',
      message: 'visible <img> must include an alt attribute',
    },
    {
      level: 'warning',
      code: 'broken_internal_link',
      path: 'pages[1].body[0].children[1]',
      message: "internal link '/missing' does not match any page route or redirect",
    },
    {
      level: 'warning',
      code: 'seo_sitemap_unknown_route',
      path: 'seo.sitemap_routes',
      message: "sitemap route '/ghost' does not match any page route or redirect",
    },
    {
      level: 'error',
      code: 'contrast_ratio_too_low',
      path: 'tokens.contrast_pairs[0]',
      message: 'unrelated token diagnostic',
    },
  ];

  assert.equal(isSeoChecklistDiagnostic(diagnostics[0]), true);
  assert.equal(isSeoChecklistDiagnostic(diagnostics[6]), false);

  const checklist = buildSeoChecklist({ pages, diagnostics });
  assert.equal(checklist.totalIssues, 6);
  assert.equal(checklist.errorCount, 2);
  assert.equal(checklist.warningCount, 4);

  assert.equal(checklist.siteItems.length, 1);
  assert.equal(checklist.siteItems[0].code, 'seo_sitemap_unknown_route');
  assert.deepEqual(checklist.siteItems[0].fixTarget, {
    tab: 'seo',
    fieldId: 'sws-robots-disallow',
    label: 'Sitemap & robots',
  });

  assert.equal(checklist.pages[0].pageId, 'home');
  assert.equal(checklist.pages[0].status, 'error');
  assert.equal(checklist.pages[0].items.length, 2);
  assert.deepEqual(checklist.pages[0].items[0].fixTarget, {
    tab: 'seo',
    fieldId: 'sws-seo-title',
    label: 'Page title',
  });
  assert.deepEqual(checklist.pages[0].items[1].fixTarget, {
    tab: 'seo',
    fieldId: 'sws-seo-desc',
    label: 'Meta description',
  });

  assert.equal(checklist.pages[1].pageId, 'menu');
  assert.equal(checklist.pages[1].status, 'error');
  assert.equal(checklist.pages[1].items.length, 3);
  assert.deepEqual(checklist.pages[1].items[0].fixTarget, {
    tab: 'seo',
    fieldId: 'sws-og-image-alt',
    label: 'OG image alt text',
  });
  assert.deepEqual(checklist.pages[1].items[1].fixTarget, {
    tab: 'node',
    fieldId: 'sws-node-text',
    label: 'Inspect node',
  });
  assert.deepEqual(
    resolveFixTarget({ code: 'seo_sitemap_empty', path: 'seo.sitemap_routes' }),
    { tab: 'seo', fieldId: 'sws-robots-disallow', label: 'Sitemap & robots' },
  );
});

test('SeoChecklistPanel renders accessible status region and triggers page switch + focus fix', () => {
  const selectedPages = [];
  const focusedFixes = [];

  const tree = SeoChecklistPanel({
    pages: [
      { id: 'home', route: { path: '/' }, title: 'Home' },
      { id: 'about', route: { path: '/about' }, title: '' },
    ],
    activePageId: 'home',
    diagnostics: [
      {
        level: 'error',
        code: 'seo_missing_title',
        path: 'pages[1].title',
        message: "page 'about' must have a non-empty <title>",
      },
      {
        level: 'warning',
        code: 'seo_sitemap_empty',
        path: 'seo.sitemap_routes',
        message: 'seo.sitemap_routes is empty while indexable pages exist',
      },
    ],
    onSelectPage: (pid) => selectedPages.push(pid),
    onFocusFix: (target, meta) => focusedFixes.push({ target, meta }),
  });

  const collected = collectVnodes(tree);
  assert.equal(collected.statusNodes.length, 1);
  assert.equal(collected.statusNodes[0]['aria-live'], 'polite');
  assert.ok(collected.text.some((t) => t.includes('2 SEO issues (1 error, 1 warning) across 2 pages')));

  const titleFixBtn = collected.buttons.find((b) => b['data-fix-field'] === 'sws-seo-title');
  assert.ok(titleFixBtn);
  titleFixBtn.onClick();

  assert.deepEqual(selectedPages, ['about']);
  assert.equal(focusedFixes.length, 1);
  assert.deepEqual(focusedFixes[0].target, {
    tab: 'seo',
    fieldId: 'sws-seo-title',
    label: 'Page title',
  });
  assert.equal(focusedFixes[0].meta.pageId, 'about');
});

test('SeoChecklistPanel forwards onFocusFix with pageId and fieldId', () => {
  const focused = [];
  const tree = SeoChecklistPanel({
    page: { id: 'home', route: { path: '/' }, title: 'Home' },
    pages: [{ id: 'home', route: { path: '/' }, title: 'Home' }],
    seo: { robots_allow: ['/'], robots_disallow: [], sitemap_routes: ['/'], redirects: [] },
    diagnostics: [
      {
        level: 'warning',
        code: 'seo_missing_description',
        path: 'pages[0].description',
        message: "page 'home' has no meta description",
      },
    ],
    onFocusFix: (target) => focused.push(target),
  });

  const collected = collectVnodes(tree);
  const descFixBtn = collected.buttons.find((b) => b['data-fix-field'] === 'sws-seo-desc');
  assert.ok(descFixBtn);
  descFixBtn.onClick();
  assert.equal(focused.length, 1);
  assert.equal(focused[0].fieldId, 'sws-seo-desc');
});
