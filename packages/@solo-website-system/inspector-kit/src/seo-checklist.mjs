// Pure projection of Rust CompilerDiagnostic[] into a per-page SEO checklist (#123).
// Zero diagnostic rules are re-implemented here; all checks originate in sws-compiler.

const SEO_CHECKLIST_CODES = new Set([
  'seo_missing_title',
  'seo_title_length',
  'seo_missing_description',
  'seo_description_length',
  'seo_og_image_missing_alt',
  'seo_sitemap_empty',
  'seo_sitemap_unknown_route',
  'img_missing_alt',
  'broken_internal_link',
  'broken_fragment_link',
]);

const PAGE_INDEX_RE = /^pages\[(\d+)\](?:\.|$)/;

export function isSeoChecklistDiagnostic(diag) {
  if (!diag || typeof diag.code !== 'string') return false;
  return diag.code.startsWith('seo_') || SEO_CHECKLIST_CODES.has(diag.code);
}

export function resolveFixTarget(diag) {
  const code = diag?.code || '';
  const path = diag?.path || '';

  if (
    /^pages\[\d+\]\.title$/.test(path) ||
    code === 'seo_missing_title' ||
    code === 'seo_title_length'
  ) {
    return { tab: 'seo', fieldId: 'sws-seo-title', label: 'Page title' };
  }

  if (
    /^pages\[\d+\]\.description$/.test(path) ||
    code === 'seo_missing_description' ||
    code === 'seo_description_length'
  ) {
    return { tab: 'seo', fieldId: 'sws-seo-desc', label: 'Meta description' };
  }

  if (
    /^pages\[\d+\]\.open_graph\.image_alt$/.test(path) ||
    code === 'seo_og_image_missing_alt'
  ) {
    return { tab: 'seo', fieldId: 'sws-og-image-alt', label: 'OG image alt text' };
  }

  if (
    path === 'seo.sitemap_routes' ||
    path.startsWith('seo.sitemap_routes[') ||
    code === 'seo_sitemap_empty' ||
    code === 'seo_sitemap_unknown_route'
  ) {
    return { tab: 'seo', fieldId: 'sws-robots-disallow', label: 'Sitemap & robots' };
  }

  if (
    code === 'img_missing_alt' ||
    code === 'broken_internal_link' ||
    code === 'broken_fragment_link'
  ) {
    return { tab: 'node', fieldId: 'sws-node-text', label: 'Inspect node' };
  }

  if (PAGE_INDEX_RE.test(path)) {
    return { tab: 'seo', fieldId: 'sws-seo-title', label: 'Page SEO' };
  }

  return { tab: 'seo', fieldId: 'sws-robots-disallow', label: 'Site SEO' };
}

function toChecklistItem(diag) {
  return {
    code: diag.code,
    level: diag.level === 'error' ? 'error' : 'warning',
    path: diag.path || '',
    message: diag.message || '',
    fixTarget: resolveFixTarget(diag),
  };
}

export function buildSeoChecklist({ pages = [], diagnostics = [] } = {}) {
  const pageList = Array.isArray(pages) ? pages : [];
  const diagList = Array.isArray(diagnostics) ? diagnostics : [];

  const buckets = pageList.map((page, index) => ({
    index,
    pageId: page?.id || `page-${index}`,
    route: page?.route?.path || page?.route?.pattern || '/',
    title: page?.title || '',
    noindex: Boolean(page?.noindex),
    isNotFound: Boolean(page?.is_not_found),
    items: [],
  }));

  const siteItems = [];
  let errorCount = 0;
  let warningCount = 0;

  for (const diag of diagList) {
    if (!isSeoChecklistDiagnostic(diag)) continue;
    const item = toChecklistItem(diag);
    if (item.level === 'error') {
      errorCount += 1;
    } else {
      warningCount += 1;
    }

    const match = typeof diag.path === 'string' ? diag.path.match(PAGE_INDEX_RE) : null;
    if (match) {
      const idx = Number.parseInt(match[1], 10);
      if (Number.isInteger(idx) && idx >= 0 && idx < buckets.length) {
        buckets[idx].items.push(item);
        continue;
      }
    }
    siteItems.push(item);
  }

  const projectedPages = buckets.map((bucket) => {
    const hasError = bucket.items.some((it) => it.level === 'error');
    const hasWarning = bucket.items.some((it) => it.level === 'warning');
    return {
      pageId: bucket.pageId,
      route: bucket.route,
      title: bucket.title,
      noindex: bucket.noindex,
      isNotFound: bucket.isNotFound,
      status: hasError ? 'error' : hasWarning ? 'warning' : 'pass',
      items: bucket.items,
    };
  });

  return {
    totalIssues: errorCount + warningCount,
    errorCount,
    warningCount,
    siteItems,
    pages: projectedPages,
  };
}
