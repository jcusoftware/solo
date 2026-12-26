// Accessible per-page SEO checklist surfaced from Rust compiler diagnostics (#123).
import { h } from 'preact';
import { buildSeoChecklist } from './seo-checklist.mjs';

function statusLabel(status) {
  if (status === 'error') return 'Error';
  if (status === 'warning') return 'Warning';
  return 'Pass';
}

function statusClass(status) {
  if (status === 'error') return 'sws-seo-badge sws-seo-badge-error';
  if (status === 'warning') return 'sws-seo-badge sws-seo-badge-warning';
  return 'sws-seo-badge sws-seo-badge-pass';
}

function triggerFocusFix({ item, pageId, activePageId, onSelectPage, onFocusFix }) {
  if (pageId && pageId !== activePageId && typeof onSelectPage === 'function') {
    onSelectPage(pageId);
  }
  if (typeof onFocusFix === 'function') {
    onFocusFix(item.fixTarget, { pageId: pageId || null, diagnostic: item });
    return;
  }
  if (typeof document !== 'undefined' && item.fixTarget?.fieldId) {
    const target = document.getElementById(item.fixTarget.fieldId);
    if (target && typeof target.focus === 'function') {
      target.focus();
    }
  }
}

function renderChecklistItem(item, index, { pageId, activePageId, onSelectPage, onFocusFix }) {
  const sevClass =
    item.level === 'error' ? 'sws-diag-item sws-sev-error' : 'sws-diag-item sws-sev-warning';
  const fixLabel = item.fixTarget?.label || 'Fix issue';

  return h(
    'li',
    { key: `${item.code}-${item.path}-${index}`, class: `${sevClass} sws-seo-check-item` },
    h(
      'div',
      { class: 'sws-seo-check-meta' },
      h('strong', null, `${item.level.toUpperCase()}: ${item.code}`),
      item.path ? h('span', { class: 'sws-diag-path' }, item.path) : null,
    ),
    h('p', { class: 'sws-seo-check-msg' }, item.message),
    item.fixTarget
      ? h(
          'button',
          {
            type: 'button',
            class: 'sws-btn sws-btn-fix',
            'data-fix-field': item.fixTarget.fieldId,
            'data-fix-tab': item.fixTarget.tab,
            'aria-label': `Go to ${fixLabel} to fix ${item.code}`,
            onClick: () =>
              triggerFocusFix({ item, pageId, activePageId, onSelectPage, onFocusFix }),
          },
          `Fix: ${fixLabel}`,
        )
      : null,
  );
}

export function SeoChecklistPanel({
  pages = [],
  activePageId = '',
  diagnostics = [],
  onSelectPage = null,
  onFocusFix = null,
}) {
  const checklist = buildSeoChecklist({ pages, diagnostics });
  const pageCount = checklist.pages.length;

  const summaryText =
    checklist.totalIssues === 0
      ? `All SEO checks passing across ${pageCount} page${pageCount === 1 ? '' : 's'}`
      : `${checklist.totalIssues} SEO issue${checklist.totalIssues === 1 ? '' : 's'} (${checklist.errorCount} error${checklist.errorCount === 1 ? '' : 's'}, ${checklist.warningCount} warning${checklist.warningCount === 1 ? '' : 's'}) across ${pageCount} page${pageCount === 1 ? '' : 's'}`;

  return h(
    'section',
    { class: 'sws-card sws-seo-checklist', 'aria-labelledby': 'sws-seo-checklist-heading' },
    h('h2', { id: 'sws-seo-checklist-heading', class: 'sws-pack-heading' }, 'SEO checklist'),
    h(
      'div',
      {
        class:
          checklist.totalIssues === 0
            ? 'sws-diag-summary sws-diag-ok'
            : 'sws-diag-summary sws-diag-warn',
        role: 'status',
        'aria-live': 'polite',
      },
      summaryText,
    ),
    checklist.siteItems.length > 0
      ? h(
          'div',
          { class: 'sws-seo-checklist-group' },
          h('h3', { class: 'sws-label' }, 'Site-wide SEO'),
          h(
            'ul',
            { class: 'sws-diag-list', 'aria-label': 'Site-wide SEO issues' },
            checklist.siteItems.map((item, idx) =>
              renderChecklistItem(item, idx, {
                pageId: null,
                activePageId,
                onSelectPage,
                onFocusFix,
              }),
            ),
          ),
        )
      : null,
    checklist.pages.length === 0
      ? h('p', { class: 'sws-empty-note' }, 'No pages in document.')
      : h(
          'ul',
          { class: 'sws-seo-checklist-pages', 'aria-label': 'Per-page SEO checklist' },
          checklist.pages.map((pg) =>
            h(
              'li',
              {
                key: pg.pageId,
                class: 'sws-seo-checklist-page',
                'data-page-id': pg.pageId,
              },
              h(
                'div',
                { class: 'sws-seo-checklist-page-head' },
                h(
                  'h3',
                  { class: 'sws-seo-checklist-page-title' },
                  `${pg.pageId} (${pg.route})`,
                ),
                h('span', { class: statusClass(pg.status) }, statusLabel(pg.status)),
              ),
              pg.items.length === 0
                ? h('p', { class: 'sws-empty-note' }, 'All page SEO checks pass.')
                : h(
                    'ul',
                    {
                      class: 'sws-diag-list',
                      'aria-label': `SEO issues for ${pg.pageId}`,
                    },
                    pg.items.map((item, idx) =>
                      renderChecklistItem(item, idx, {
                        pageId: pg.pageId,
                        activePageId,
                        onSelectPage,
                        onFocusFix,
                      }),
                    ),
                  ),
            ),
          ),
        ),
  );
}
