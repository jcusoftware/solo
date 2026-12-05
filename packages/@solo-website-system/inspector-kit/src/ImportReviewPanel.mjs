// Standalone Static Site Import Review & Inert Reference Preview (#87).
// Strictly domain-agnostic; renders untrusted reference HTML inside `sandbox=""`.
import { h } from 'preact';
import { useState } from 'preact/hooks';

export function ImportReviewPanel({
  importResult,
  draftPreviews = {},
  busy = false,
  importError = null,
  onSelectFolder,
  onSelectZip,
  onOpenInBuilder,
  onSaveProject,
  onClose,
}) {
  const routes = importResult?.routes ?? [];
  const diagnostics = importResult?.diagnostics ?? [];
  const blockingErrors = diagnostics.filter((d) => d.severity === 'error');
  const warningsAndNotes = diagnostics.filter((d) => d.severity !== 'error');
  const refs = importResult?.reference_previews ?? [];
  const rewrites = importResult?.url_rewrites ?? [];
  const assets = importResult?.asset_manifest?.entries ?? [];

  const [selectedRoute, setSelectedRoute] = useState(null);
  const activeRoute =
    (selectedRoute && routes.some((r) => r.route === selectedRoute) ? selectedRoute : null) ??
    routes[0]?.route ??
    refs[0]?.route ??
    '/';

  const activeRouteEntry = routes.find((r) => r.route === activeRoute) ?? null;
  const activeRef = refs.find((r) => r.route === activeRoute) ?? refs[0] ?? null;
  const activeDraftHtml = draftPreviews[activeRoute] || '';
  const canAccept = Boolean(importResult?.ok && importResult?.ir_json && blockingErrors.length === 0 && !busy);

  const routeDiagCounts = (route) => {
    let errors = 0;
    let warnings = 0;
    for (const d of diagnostics) {
      // TSEN-6: route-tagged diagnostics match directly; route-less diagnostics
      // (emitted by crates/sws-import/src/routes.rs for source-level or
      // blocked-page issues, where `route` is None) are attributed via the
      // active route entry's source path.
      const matches =
        d.route === route ||
        (d.route == null && activeRouteEntry && d.path === activeRouteEntry.source_path);
      if (matches) {
        if (d.severity === 'error') errors += 1;
        else warnings += 1;
      }
    }
    return { errors, warnings };
  };

  return h(
    'div',
    { class: 'sws-import-panel', 'data-testid': 'import-review-panel' },
    h(
      'div',
      { class: 'sws-import-header' },
      h('h2', { id: 'sws-import-title', class: 'sws-dialog-title' }, 'Import static site (standalone)'),
      h(
        'p',
        { class: 'sws-help' },
        'Inspect the inert Original reference beside your Editable Solo draft. Zero scripts execute, zero forms submit, and zero network requests leave your browser.',
      ),
    ),
    importError
      ? h(
          'section',
          { class: 'sws-import-diags', role: 'alert', 'data-testid': 'import-error' },
          h('h3', { class: 'sws-import-pane-title' }, 'Import error'),
          h('p', { class: 'sws-diag-item sws-sev-error' }, importError),
        )
      : null,
    h(
      'div',
      { class: 'sws-import-pickers' },
      h(
        'div',
        { class: 'sws-import-picker' },
        h('label', { for: 'sws-import-folder-input', class: 'sws-label' }, 'Choose site folder'),
        h('input', {
          id: 'sws-import-folder-input',
          'data-testid': 'import-folder-input',
          type: 'file',
          class: 'sws-input',
          webkitdirectory: '',
          directory: '',
          multiple: true,
          disabled: busy,
          onChange: (e) => {
            const list = e.currentTarget.files;
            if (list && list.length > 0 && typeof onSelectFolder === 'function') {
              onSelectFolder(list);
            }
          },
        }),
      ),
      h(
        'div',
        { class: 'sws-import-picker' },
        h('label', { for: 'sws-import-zip-input', class: 'sws-label' }, 'Choose ZIP archive'),
        h('input', {
          id: 'sws-import-zip-input',
          'data-testid': 'import-zip-input',
          type: 'file',
          class: 'sws-input',
          accept: '.zip,application/zip',
          disabled: busy,
          onChange: (e) => {
            const file = e.currentTarget.files?.[0];
            if (file && typeof onSelectZip === 'function') {
              onSelectZip(file);
            }
          },
        }),
      ),
    ),
    importResult
      ? h(
          'div',
          { class: 'sws-import-body' },
          h(
            'div',
            { class: 'sws-import-summary' },
            h(
              'span',
              { class: canAccept ? 'sws-diag-banner sws-diag-ok' : 'sws-diag-banner sws-diag-warn' },
              canAccept
                ? `Ready: ${routes.length} route(s), ${assets.length} copied image(s), ${warningsAndNotes.length} advisory note(s).`
                : `Import blocked: ${blockingErrors.length} blocking error(s) across ${importResult.source_name}.`,
            ),
          ),
          routes.length > 0
            ? h(
                'div',
                { class: 'sws-import-routes', role: 'navigation', 'aria-label': 'Imported routes' },
                routes.map((r) => {
                  const counts = routeDiagCounts(r.route);
                  const active = r.route === activeRoute;
                  return h(
                    'button',
                    {
                      key: `${r.source_path}:${r.route}`,
                      type: 'button',
                      class: active ? 'sws-btn sws-btn-primary sws-import-route-btn' : 'sws-btn sws-import-route-btn',
                      'aria-pressed': active ? 'true' : 'false',
                      onClick: () => setSelectedRoute(r.route),
                    },
                    `${r.source_path} -> ${r.route}${r.url_changed ? ' (normalized)' : ''}${counts.errors ? ` [${counts.errors} err]` : ''}${counts.warnings ? ` [${counts.warnings} warn]` : ''}`,
                  );
                }),
              )
            : null,
          h(
            'div',
            { class: 'sws-import-compare' },
            h(
              'section',
              { class: 'sws-import-pane', 'aria-label': 'Original reference preview' },
              h('h3', { class: 'sws-import-pane-title' }, 'Original reference (inert sandbox)'),
              h('iframe', {
                id: 'sws-import-reference-frame',
                'data-testid': 'import-reference-frame',
                class: 'sws-import-frame',
                title: 'Original static site reference preview',
                sandbox: '',
                referrerpolicy: 'no-referrer',
                srcdoc: activeRef?.srcdoc_html || '<p>No reference preview available for this selection.</p>',
              }),
              h(
                'p',
                { class: 'sws-help' },
                activeRef
                  ? `Session-only bounded CSS (${activeRef.css_bytes_used} B${activeRef.css_truncated ? ', truncated' : ''}); external scripts, forms, links, and unsupported assets remain disabled.`
                  : 'Session-only bounded CSS; external scripts, forms, links, and unsupported assets remain disabled.',
              ),
              activeRef?.omitted_items?.length
                ? h(
                    'ul',
                    { class: 'sws-diag-list' },
                    activeRef.omitted_items.map((n, idx) =>
                      h('li', { key: `omit-${idx}`, class: 'sws-diag-item sws-sev-advisory' }, `Omitted from reference: ${n}`),
                    ),
                  )
                : null,
            ),
            h(
              'section',
              { class: 'sws-import-pane', 'aria-label': 'Editable Solo draft preview' },
              h('h3', { class: 'sws-import-pane-title' }, 'Editable Solo draft'),
              h('iframe', {
                id: 'sws-import-draft-frame',
                'data-testid': 'import-draft-frame',
                class: 'sws-import-frame',
                title: 'Editable Solo draft preview',
                sandbox: '',
                referrerpolicy: 'no-referrer',
                srcdoc: activeDraftHtml || '<p>Resolve blocking errors to compile an editable Solo draft.</p>',
              }),
              h(
                'p',
                { class: 'sws-help' },
                'Native Solo IR draft compiled offline via Rust Wasm using clean Solo theme tokens.',
              ),
            ),
          ),
          blockingErrors.length > 0
            ? h(
                'section',
                { class: 'sws-import-diags', role: 'alert' },
                h('h3', { class: 'sws-import-pane-title' }, `Blocking errors (${blockingErrors.length})`),
                h(
                  'ul',
                  { class: 'sws-diag-list', 'data-testid': 'import-blocking-errors' },
                  blockingErrors.map((d, i) =>
                    h(
                      'li',
                      { key: `err-${i}`, class: 'sws-diag-item sws-sev-error' },
                      h('strong', null, d.code),
                      d.path ? h('span', { class: 'sws-diag-path' }, d.path) : null,
                      h('div', null, d.message),
                    ),
                  ),
                ),
              )
            : null,
          warningsAndNotes.length > 0
            ? h(
                'section',
                { class: 'sws-import-diags' },
                h(
                  'h3',
                  { class: 'sws-import-pane-title' },
                  `Publish-readiness warnings & notes (${warningsAndNotes.length})`,
                ),
                h(
                  'ul',
                  { class: 'sws-diag-list', 'data-testid': 'import-warnings' },
                  warningsAndNotes.map((d, i) =>
                    h(
                      'li',
                      {
                        key: `warn-${i}`,
                        class: d.severity === 'warning' ? 'sws-diag-item sws-sev-warning' : 'sws-diag-item sws-sev-advisory',
                      },
                      h('strong', null, d.code),
                      d.path ? h('span', { class: 'sws-diag-path' }, d.path) : null,
                      h('div', null, d.message),
                    ),
                  ),
                ),
              )
            : null,
          rewrites.length > 0 || assets.length > 0
            ? h(
                'details',
                { class: 'sws-import-details' },
                h('summary', null, `Link rewrites (${rewrites.length}) & Copied assets (${assets.length})`),
                h(
                  'ul',
                  { class: 'sws-diag-list' },
                  rewrites.map((rw, i) =>
                    h(
                      'li',
                      { key: `rw-${i}`, class: 'sws-diag-item sws-sev-advisory' },
                      `${rw.source_page}: ${rw.original_href} -> ${rw.rewritten_href} (route ${rw.target_route})`,
                    ),
                  ),
                  assets.map((a) =>
                    h(
                      'li',
                      { key: a.id, class: 'sws-diag-item sws-sev-advisory' },
                      `${a.src} <- ${(a.source_paths || []).join(', ')} (${a.content_type}, ${a.bytes} B)`,
                    ),
                  ),
                ),
              )
            : null,
        )
      : h('p', { class: 'sws-empty-note' }, 'Select a built static website folder or ZIP archive to begin offline import.'),
    h(
      'div',
      { class: 'sws-btn-group sws-dialog-actions' },
      h(
        'button',
        {
          type: 'button',
          class: 'sws-btn sws-btn-primary',
          'data-testid': 'import-open-builder-btn',
          disabled: !canAccept,
          onClick: () => typeof onOpenInBuilder === 'function' && onOpenInBuilder(),
        },
        'Open in Builder',
      ),
      h(
        'button',
        {
          type: 'button',
          class: 'sws-btn',
          'data-testid': 'import-save-project-btn',
          disabled: !canAccept,
          onClick: () => typeof onSaveProject === 'function' && onSaveProject(),
        },
        'Save new project',
      ),
      h(
        'button',
        {
          type: 'button',
          class: 'sws-btn',
          'data-testid': 'import-close-btn',
          // BUILDER-1: dismissal is blocked while an import is in flight so a
          // completing import can never fight the user over the dialog.
          disabled: busy,
          onClick: () => typeof onClose === 'function' && onClose(),
        },
        'Close',
      ),
    ),
  );
}
