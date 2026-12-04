// Live Rust diagnostics drawer (IR errors, WCAG 2.2 AA compiler rules, and
// vertical pack diagnostics with one-click Rust quick fixes) (#76).
import { h } from 'preact';

export function DiagnosticsPanel({
  valid = true,
  irErrors = [],
  compilerDiagnostics = [],
  pluginDiagnostics = [],
  onApplyQuickFix = null,
}) {
  const totalCount =
    irErrors.length + compilerDiagnostics.length + pluginDiagnostics.length;

  return h(
    'div',
    { class: 'sws-diagnostics-panel' },
    h(
      'div',
      { class: valid ? 'sws-diag-summary sws-diag-ok' : 'sws-diag-summary sws-diag-warn' },
      valid
        ? `Rust validation passing (${totalCount} diagnostic${totalCount === 1 ? '' : 's'})`
        : `${totalCount} validation issue${totalCount === 1 ? '' : 's'} detected by Rust engine`,
    ),
    totalCount === 0
      ? h('p', { class: 'sws-empty-note' }, 'All accessibility, IR, and pack checks pass.')
      : null,
    irErrors.length > 0
      ? h(
          'ul',
          { class: 'sws-diag-list' },
          irErrors.map((err, i) =>
            h(
              'li',
              { key: `ir-${i}`, class: 'sws-diag-item sws-sev-error' },
              h('strong', null, 'IR Error'),
              h('span', { class: 'sws-diag-path' }, err.path),
              h('p', null, err.message),
            ),
          ),
        )
      : null,
    compilerDiagnostics.length > 0
      ? h(
          'ul',
          { class: 'sws-diag-list' },
          compilerDiagnostics.map((d, i) =>
            h(
              'li',
              { key: `cmp-${d.code}-${i}`, class: `sws-diag-item sws-sev-${d.level || 'info'}` },
              h('strong', null, `${(d.level || 'info').toUpperCase()}: ${d.code}`),
              h('span', { class: 'sws-diag-path' }, d.path),
              h('p', null, d.message),
            ),
          ),
        )
      : null,
    pluginDiagnostics.length > 0
      ? h(
          'ul',
          { class: 'sws-diag-list' },
          pluginDiagnostics.map((pd, i) =>
            h(
              'li',
              {
                key: `pack-${pd.plugin_id}-${pd.rule}-${i}`,
                class: `sws-diag-item sws-sev-${pd.severity || 'advisory'}`,
              },
              h('strong', null, `${(pd.severity || 'advisory').toUpperCase()}: ${pd.rule}`),
              h('span', { class: 'sws-diag-path' }, pd.path),
              h('p', null, pd.message),
              pd.citation ? h('p', { class: 'sws-diag-citation' }, pd.citation) : null,
              Array.isArray(pd.quick_fixes) && pd.quick_fixes.length > 0 && typeof onApplyQuickFix === 'function'
                ? h(
                    'div',
                    { class: 'sws-btn-group' },
                    pd.quick_fixes.map((fix) =>
                      h(
                        'button',
                        {
                          key: fix.id,
                          type: 'button',
                          class: 'sws-btn sws-btn-fix',
                          'data-fix-id': fix.id,
                          onClick: () => onApplyQuickFix(fix),
                        },
                        fix.title,
                      ),
                    ),
                  )
                : null,
            ),
          ),
        )
      : null,
  );
}
