// Accessible Pages & Navigation management panel (#100).
// Domain-agnostic: dispatches reducer commands via parent callbacks.
import { h } from 'preact';
import { useEffect, useState } from 'preact/hooks';

export function PagesNavPanel({
  pages = [],
  activePageId = '',
  diagnostics = [],
  onSelectPage,
  onCreatePage,
  onRenamePage,
  onMovePage,
  onRemovePage,
  onAddNavLink,
  onUpdateNavLink,
  onRemoveNavLink,
}) {
  const activePage = pages.find((p) => p.id === activePageId) || pages[0] || null;
  const activeRoutePath = activePage?.route?.path || activePage?.route?.pattern || '/';

  const [newId, setNewId] = useState('');
  const [newTitle, setNewTitle] = useState('');
  const [newPath, setNewPath] = useState('');

  const [renId, setRenId] = useState(activePage?.id || '');
  const [renTitle, setRenTitle] = useState(activePage?.title || '');
  const [renPath, setRenPath] = useState(activeRoutePath);

  const [addLinkLabel, setAddLinkLabel] = useState('');
  const [addLinkHref, setAddLinkHref] = useState('/');
  const [linkEdits, setLinkEdits] = useState({});
  const [panelError, setPanelError] = useState(null);

  useEffect(() => {
    setRenId(activePage?.id || '');
    setRenTitle(activePage?.title || '');
    setRenPath(activePage?.route?.path || activePage?.route?.pattern || '/');
  }, [activePage?.id, activePage?.title, activeRoutePath]);

  useEffect(() => {
    setLinkEdits({});
  }, [activePage?.id]);

  const linkDiags = (diagnostics || []).filter((d) =>
    d.code === 'broken_internal_link' || d.code === 'broken_fragment_link' || d.code === 'output_path_collision',
  );

  async function runAction(fn) {
    setPanelError(null);
    try {
      await fn();
    } catch (err) {
      setPanelError(err instanceof Error ? err.message : String(err));
    }
  }

  return h(
    'div',
    { class: 'sws-pages-nav-panel' },
    panelError
      ? h('p', { class: 'sws-inline-diag sws-sev-error', role: 'alert' }, panelError)
      : null,
    h(
      'section',
      { class: 'sws-card', 'aria-labelledby': 'sws-pages-mgr-heading' },
      h('h2', { id: 'sws-pages-mgr-heading', class: 'sws-pack-heading' }, `Pages (${pages.length})`),
      h(
        'ul',
        { class: 'sws-diag-list' },
        pages.map((p, idx) => {
          const isCurrent = p.id === activePage?.id;
          const pRoute = p.route?.path || p.route?.pattern || '/';
          return h(
            'li',
            { key: p.id, class: 'sws-diag-item' },
            h(
              'div',
              { class: 'sws-field' },
              h(
                'button',
                {
                  type: 'button',
                  class: isCurrent ? 'sws-btn sws-btn-primary' : 'sws-btn',
                  'aria-current': isCurrent ? 'page' : undefined,
                  onClick: () => runAction(() => onSelectPage?.(p.id)),
                },
                `${p.title || p.id} (${pRoute})`,
              ),
              p.noindex ? h('span', { class: 'sws-help' }, ' [noindex]') : null,
            ),
            h(
              'div',
              { class: 'sws-btn-group' },
              h(
                'button',
                {
                  type: 'button',
                  class: 'sws-btn',
                  disabled: idx === 0 || !onMovePage,
                  'aria-label': `Move up page ${p.id}`,
                  onClick: () => runAction(() => onMovePage?.(p.id, idx - 1)),
                },
                'Move up',
              ),
              h(
                'button',
                {
                  type: 'button',
                  class: 'sws-btn',
                  disabled: idx >= pages.length - 1 || !onMovePage,
                  'aria-label': `Move down page ${p.id}`,
                  onClick: () => runAction(() => onMovePage?.(p.id, idx + 1)),
                },
                'Move down',
              ),
              h(
                'button',
                {
                  type: 'button',
                  class: 'sws-btn',
                  disabled: pages.length <= 1 || !onRemovePage,
                  'aria-label': `Delete page ${p.id}`,
                  onClick: () => runAction(() => onRemovePage?.(p.id)),
                },
                'Delete',
              ),
            ),
          );
        }),
      ),
    ),
    activePage && activePage.route?.kind === 'static' && onRenamePage
      ? h(
          'section',
          { class: 'sws-card', 'aria-labelledby': 'sws-rename-page-heading' },
          h('h3', { id: 'sws-rename-page-heading', class: 'sws-pack-heading' }, `Rename active page (${activePage.id})`),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-ren-page-id', class: 'sws-label' }, 'Page ID'),
            h('input', {
              id: 'sws-ren-page-id',
              type: 'text',
              class: 'sws-input',
              value: renId,
              onInput: (e) => setRenId(e.currentTarget.value),
            }),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-ren-page-title', class: 'sws-label' }, 'Page title'),
            h('input', {
              id: 'sws-ren-page-title',
              type: 'text',
              class: 'sws-input',
              value: renTitle,
              onInput: (e) => setRenTitle(e.currentTarget.value),
            }),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-ren-page-path', class: 'sws-label' }, 'Route path'),
            h('input', {
              id: 'sws-ren-page-path',
              type: 'text',
              class: 'sws-input',
              value: renPath,
              onInput: (e) => setRenPath(e.currentTarget.value),
            }),
          ),
          h(
            'button',
            {
              type: 'button',
              class: 'sws-btn sws-btn-primary',
              onClick: () =>
                runAction(() =>
                  onRenamePage({
                    id: activePage.id,
                    new_id: renId.trim(),
                    title: renTitle.trim(),
                    path: renPath.trim(),
                  }),
                ),
            },
            'Rename page',
          ),
        )
      : null,
    onCreatePage
      ? h(
          'section',
          { class: 'sws-card', 'aria-labelledby': 'sws-create-page-heading' },
          h('h3', { id: 'sws-create-page-heading', class: 'sws-pack-heading' }, 'Create new page'),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-new-page-id', class: 'sws-label' }, 'New page ID'),
            h('input', {
              id: 'sws-new-page-id',
              type: 'text',
              class: 'sws-input',
              placeholder: 'about',
              value: newId,
              onInput: (e) => setNewId(e.currentTarget.value),
            }),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-new-page-title', class: 'sws-label' }, 'New page title'),
            h('input', {
              id: 'sws-new-page-title',
              type: 'text',
              class: 'sws-input',
              placeholder: 'About Our Studio',
              value: newTitle,
              onInput: (e) => setNewTitle(e.currentTarget.value),
            }),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-new-page-path', class: 'sws-label' }, 'New page path'),
            h('input', {
              id: 'sws-new-page-path',
              type: 'text',
              class: 'sws-input',
              placeholder: '/about',
              value: newPath,
              onInput: (e) => setNewPath(e.currentTarget.value),
            }),
          ),
          h(
            'button',
            {
              type: 'button',
              class: 'sws-btn',
              onClick: () =>
                runAction(async () => {
                  const id = newId.trim();
                  const title = newTitle.trim() || id;
                  const path = newPath.trim() || (id ? `/${id}` : '');
                  await onCreatePage({ id, title, path });
                  setNewId('');
                  setNewTitle('');
                  setNewPath('');
                }),
            },
            'Create page',
          ),
        )
      : null,
    activePage
      ? h(
          'section',
          { class: 'sws-card', 'aria-labelledby': 'sws-nav-mgr-heading' },
          h('h3', { id: 'sws-nav-mgr-heading', class: 'sws-pack-heading' }, `Navigation links (${activePage.nav_links?.length || 0})`),
          linkDiags.length > 0
            ? h(
                'ul',
                { class: 'sws-diag-list', 'aria-label': 'Link diagnostics' },
                linkDiags.map((d, i) =>
                  h(
                    'li',
                    { key: `${d.code}-${i}`, class: 'sws-inline-diag sws-sev-warning' },
                    `[${d.code}] ${d.message}`,
                  ),
                ),
              )
            : null,
          h(
            'ul',
            { class: 'sws-diag-list' },
            (activePage.nav_links || []).map((link, idx) => {
              const draft = linkEdits[link.uid] || { label: link.label, href: link.href };
              return h(
                'li',
                { key: link.uid, class: 'sws-diag-item' },
                h(
                  'div',
                  { class: 'sws-field' },
                  h('label', { for: `sws-nav-lbl-${idx}`, class: 'sws-label' }, `Link ${idx + 1} label`),
                  h('input', {
                    id: `sws-nav-lbl-${idx}`,
                    type: 'text',
                    class: 'sws-input',
                    value: draft.label,
                    onInput: (e) => {
                      const val = e.currentTarget.value;
                      setLinkEdits((prev) => ({
                        ...prev,
                        [link.uid]: {
                          ...(prev[link.uid] || { label: link.label || '', href: link.href || '' }),
                          label: val,
                        },
                      }));
                    },
                  }),
                ),
                h(
                  'div',
                  { class: 'sws-field' },
                  h('label', { for: `sws-nav-href-${idx}`, class: 'sws-label' }, `Link ${idx + 1} URL`),
                  h('input', {
                    id: `sws-nav-href-${idx}`,
                    type: 'text',
                    class: 'sws-input',
                    value: draft.href,
                    onInput: (e) => {
                      const val = e.currentTarget.value;
                      setLinkEdits((prev) => ({
                        ...prev,
                        [link.uid]: {
                          ...(prev[link.uid] || { label: link.label || '', href: link.href || '' }),
                          href: val,
                        },
                      }));
                    },
                  }),
                ),
                h(
                  'div',
                  { class: 'sws-btn-group' },
                  h(
                    'button',
                    {
                      type: 'button',
                      class: 'sws-btn',
                      onClick: () =>
                        runAction(async () => {
                          await onUpdateNavLink?.({
                            link,
                            label: draft.label,
                            href: draft.href,
                          });
                          setLinkEdits((prev) => {
                            const next = { ...prev };
                            delete next[link.uid];
                            return next;
                          });
                        }),
                    },
                    'Update link',
                  ),
                  h(
                    'button',
                    {
                      type: 'button',
                      class: 'sws-btn',
                      'aria-label': `Remove nav link ${link.label || idx + 1}`,
                      onClick: () => runAction(() => onRemoveNavLink?.(link.uid)),
                    },
                    'Remove',
                  ),
                ),
              );
            }),
          ),
          onAddNavLink
            ? h(
                'div',
                { class: 'sws-field' },
                h('label', { for: 'sws-add-nav-label', class: 'sws-label' }, 'New nav link label'),
                h('input', {
                  id: 'sws-add-nav-label',
                  type: 'text',
                  class: 'sws-input',
                  placeholder: 'About',
                  value: addLinkLabel,
                  onInput: (e) => setAddLinkLabel(e.currentTarget.value),
                }),
                h('label', { for: 'sws-add-nav-href', class: 'sws-label' }, 'New nav link URL'),
                h('input', {
                  id: 'sws-add-nav-href',
                  type: 'text',
                  class: 'sws-input',
                  placeholder: '/about',
                  value: addLinkHref,
                  onInput: (e) => setAddLinkHref(e.currentTarget.value),
                }),
                h(
                  'button',
                  {
                    type: 'button',
                    class: 'sws-btn',
                    onClick: () =>
                      runAction(async () => {
                        await onAddNavLink({
                          headerUid: activePage.header_uid,
                          navUid: activePage.nav_uid,
                          label: addLinkLabel.trim() || 'Link',
                          href: addLinkHref.trim() || '/',
                        });
                        setAddLinkLabel('');
                      }),
                  },
                  'Add navigation link',
                ),
              )
            : null,
        )
      : null,
  );
}
