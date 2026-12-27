// Accessible Page SEO, Open Graph, robots.txt, and _redirects panel (#101, #102).
// All validation happens authoritatively in Rust on commit; errors surface in role="alert".
import { h } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { SeoChecklistPanel } from './SeoChecklistPanel.mjs';

export function SeoPanel({
  page = null,
  pages = [],
  activePageId = '',
  seo = null,
  media = {},
  diagnostics = [],
  onSetPageSeo,
  onSetSiteSeo,
  onSelectPage = null,
  onFocusFix = null,
}) {
  const [title, setTitle] = useState(page?.title || '');
  const [description, setDescription] = useState(page?.description || '');
  const [canonical, setCanonical] = useState(page?.canonical || '');
  const [noindex, setNoindex] = useState(Boolean(page?.noindex));
  const [ogTitle, setOgTitle] = useState(page?.open_graph?.title || '');
  const [ogDescription, setOgDescription] = useState(page?.open_graph?.description || '');
  const [ogImage, setOgImage] = useState(page?.open_graph?.image || '');
  const [ogImageAlt, setOgImageAlt] = useState(page?.open_graph?.image_alt || '');
  const [ogType, setOgType] = useState(page?.open_graph?.og_type || 'website');
  const [twitterCard, setTwitterCard] = useState(page?.open_graph?.twitter_card || 'summary');

  const [titleTemplate, setTitleTemplate] = useState(seo?.title_template || '');
  const [defaultDesc, setDefaultDesc] = useState(seo?.default_description || '');
  const [robotsDisallow, setRobotsDisallow] = useState((seo?.robots_disallow || []).join(', '));

  const [redirFrom, setRedirFrom] = useState('');
  const [redirTo, setRedirTo] = useState('/');
  const [redirStatus, setRedirStatus] = useState('301');
  const [panelError, setPanelError] = useState(null);

  useEffect(() => {
    setTitle(page?.title || '');
    setDescription(page?.description || '');
    setCanonical(page?.canonical || '');
    setNoindex(Boolean(page?.noindex));
    setOgTitle(page?.open_graph?.title || '');
    setOgDescription(page?.open_graph?.description || '');
    setOgImage(page?.open_graph?.image || '');
    setOgImageAlt(page?.open_graph?.image_alt || '');
    setOgType(page?.open_graph?.og_type || 'website');
    setTwitterCard(page?.open_graph?.twitter_card || 'summary');
  }, [page?.id, page?.title, page?.description, page?.canonical, page?.noindex, JSON.stringify(page?.open_graph || null)]);

  useEffect(() => {
    setTitleTemplate(seo?.title_template || '');
    setDefaultDesc(seo?.default_description || '');
    setRobotsDisallow((seo?.robots_disallow || []).join(', '));
  }, [seo?.title_template, seo?.default_description, JSON.stringify(seo?.robots_disallow || [])]);

  const seoDiags = (diagnostics || []).filter((d) => d.code.startsWith('seo_'));
  const mediaList = Object.values(media || {});
  const checklistPages = pages && pages.length > 0 ? pages : page ? [page] : [];
  const currentActivePageId = activePageId || page?.id || '';

  async function runAction(fn) {
    setPanelError(null);
    try {
      await fn();
    } catch (err) {
      setPanelError(err instanceof Error ? err.message : String(err));
    }
  }

  function buildOpenGraphPayload() {
    const clean = (s) => (s && s.trim() ? s.trim() : null);
    const og = {
      title: clean(ogTitle),
      description: clean(ogDescription),
      image: clean(ogImage),
      image_alt: clean(ogImageAlt),
      og_type: clean(ogType),
      twitter_card: clean(twitterCard),
    };
    const anyNonDefault =
      og.title ||
      og.description ||
      og.image ||
      og.image_alt ||
      (og.og_type && og.og_type !== 'website') ||
      (og.twitter_card && og.twitter_card !== 'summary');
    return anyNonDefault ? og : null;
  }

  function nextSiteSeo(overrides = {}) {
    const disallowList = robotsDisallow
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    return {
      title_template: titleTemplate.trim() ? titleTemplate.trim() : null,
      default_description: defaultDesc.trim() ? defaultDesc.trim() : null,
      robots_allow: seo?.robots_allow?.length ? seo.robots_allow : ['/'],
      robots_disallow: disallowList,
      sitemap_routes: seo?.sitemap_routes || [],
      redirects: seo?.redirects || [],
      ...overrides,
    };
  }

  return h(
    'div',
    { class: 'sws-seo-panel' },
    panelError
      ? h('p', { class: 'sws-inline-diag sws-sev-error', role: 'alert' }, panelError)
      : null,
    seoDiags.length > 0
      ? h(
          'ul',
          { class: 'sws-diag-list', 'aria-label': 'SEO diagnostics' },
          seoDiags.map((d, i) =>
            h(
              'li',
              {
                key: `${d.code}-${i}`,
                class:
                  d.level === 'error'
                    ? 'sws-inline-diag sws-sev-error'
                    : 'sws-inline-diag sws-sev-warning',
              },
              `[${d.code}] ${d.message}`,
            ),
          ),
        )
      : null,
    h(SeoChecklistPanel, {
      pages: checklistPages,
      activePageId: currentActivePageId,
      diagnostics,
      onSelectPage,
      onFocusFix,
    }),
    page
      ? h(
          'section',
          { class: 'sws-card', 'aria-labelledby': 'sws-page-seo-heading' },
          h('h2', { id: 'sws-page-seo-heading', class: 'sws-pack-heading' }, `Page SEO (${page.id})`),
          h(
            'div',
            { class: 'sws-field' },
            h(
              'label',
              { for: 'sws-seo-title', class: 'sws-label' },
              `SEO title (${title.trim().length} / 70 chars)`,
            ),
            h('input', {
              id: 'sws-seo-title',
              type: 'text',
              class: 'sws-input',
              value: title,
              onInput: (e) => setTitle(e.currentTarget.value),
            }),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h(
              'label',
              { for: 'sws-seo-desc', class: 'sws-label' },
              `Meta description (${description.trim().length} / 160 chars)`,
            ),
            h('textarea', {
              id: 'sws-seo-desc',
              rows: 3,
              class: 'sws-textarea',
              value: description,
              onInput: (e) => setDescription(e.currentTarget.value),
            }),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-seo-canonical', class: 'sws-label' }, 'Canonical URL (https://...)'),
            h('input', {
              id: 'sws-seo-canonical',
              type: 'url',
              class: 'sws-input',
              value: canonical,
              onInput: (e) => setCanonical(e.currentTarget.value),
            }),
          ),
          h(
            'div',
            { class: 'sws-field sws-field-checkbox' },
            h('input', {
              id: 'sws-seo-noindex',
              type: 'checkbox',
              checked: noindex,
              onChange: (e) => setNoindex(e.currentTarget.checked),
            }),
            h('label', { for: 'sws-seo-noindex', class: 'sws-label' }, 'Exclude from search indexing & sitemap (noindex)'),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-og-title', class: 'sws-label' }, 'Open Graph title (og:title)'),
            h('input', {
              id: 'sws-og-title',
              type: 'text',
              class: 'sws-input',
              value: ogTitle,
              onInput: (e) => setOgTitle(e.currentTarget.value),
            }),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-og-desc', class: 'sws-label' }, 'Open Graph description (og:description)'),
            h('textarea', {
              id: 'sws-og-desc',
              rows: 2,
              class: 'sws-textarea',
              value: ogDescription,
              onInput: (e) => setOgDescription(e.currentTarget.value),
            }),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-og-type', class: 'sws-label' }, 'Open Graph type'),
            h(
              'select',
              {
                id: 'sws-og-type',
                class: 'sws-select',
                value: ogType,
                onChange: (e) => setOgType(e.currentTarget.value),
              },
              ['website', 'article', 'profile'].map((v) => h('option', { key: v, value: v }, v)),
            ),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-twitter-card', class: 'sws-label' }, 'Twitter card'),
            h(
              'select',
              {
                id: 'sws-twitter-card',
                class: 'sws-select',
                value: twitterCard,
                onChange: (e) => setTwitterCard(e.currentTarget.value),
              },
              ['summary', 'summary_large_image'].map((v) => h('option', { key: v, value: v }, v)),
            ),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-og-image', class: 'sws-label' }, 'Social share image (https://, /path, or media:<id>)'),
            h('input', {
              id: 'sws-og-image',
              type: 'text',
              class: 'sws-input',
              value: ogImage,
              onInput: (e) => setOgImage(e.currentTarget.value),
            }),
          ),
          mediaList.length > 0
            ? h(
                'div',
                { class: 'sws-field' },
                h('label', { for: 'sws-og-media-pick', class: 'sws-label' }, 'Pick image from media library'),
                h(
                  'select',
                  {
                    id: 'sws-og-media-pick',
                    class: 'sws-select',
                    value: ogImage.startsWith('media:') ? ogImage : '',
                    onChange: (e) => {
                      const val = e.currentTarget.value;
                      if (val) {
                        setOgImage(val);
                        const asset = media[val.slice('media:'.length)];
                        if (asset?.alt && !ogImageAlt.trim()) {
                          setOgImageAlt(asset.alt);
                        }
                      }
                    },
                  },
                  [h('option', { value: '' }, 'Custom path or URL')].concat(
                    mediaList.map((a) => h('option', { key: a.id, value: `media:${a.id}` }, `${a.id} (${a.width}x${a.height})`)),
                  ),
                ),
              )
            : null,
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-og-image-alt', class: 'sws-label' }, 'Social image alt text (og:image:alt)'),
            h('input', {
              id: 'sws-og-image-alt',
              type: 'text',
              class: 'sws-input',
              value: ogImageAlt,
              onInput: (e) => setOgImageAlt(e.currentTarget.value),
            }),
          ),
          h(
            'button',
            {
              type: 'button',
              class: 'sws-btn sws-btn-primary',
              onClick: () =>
                runAction(() =>
                  onSetPageSeo?.({
                    id: page.id,
                    title: title.trim(),
                    description: description.trim() ? description.trim() : null,
                    canonical: canonical.trim() ? canonical.trim() : null,
                    noindex,
                    open_graph: buildOpenGraphPayload(),
                  }),
                ),
            },
            'Save page SEO',
          ),
        )
      : null,
    h(
      'section',
      { class: 'sws-card', 'aria-labelledby': 'sws-site-seo-heading' },
      h('h3', { id: 'sws-site-seo-heading', class: 'sws-pack-heading' }, 'Site SEO, robots.txt & redirects'),
      h(
        'div',
        { class: 'sws-field' },
        h('label', { for: 'sws-title-template', class: 'sws-label' }, 'Title template (uses %s)'),
        h('input', {
          id: 'sws-title-template',
          type: 'text',
          class: 'sws-input',
          value: titleTemplate,
          onInput: (e) => setTitleTemplate(e.currentTarget.value),
        }),
      ),
      h(
        'div',
        { class: 'sws-field' },
        h('label', { for: 'sws-default-desc', class: 'sws-label' }, 'Default site description'),
        h('input', {
          id: 'sws-default-desc',
          type: 'text',
          class: 'sws-input',
          value: defaultDesc,
          onInput: (e) => setDefaultDesc(e.currentTarget.value),
        }),
      ),
      h(
        'div',
        { class: 'sws-field' },
        h('label', { for: 'sws-robots-disallow', class: 'sws-label' }, 'robots.txt Disallow paths (comma-separated)'),
        h('input', {
          id: 'sws-robots-disallow',
          type: 'text',
          class: 'sws-input',
          value: robotsDisallow,
          onInput: (e) => setRobotsDisallow(e.currentTarget.value),
        }),
      ),
      h(
        'button',
        {
          type: 'button',
          class: 'sws-btn',
          onClick: () => runAction(() => onSetSiteSeo?.(nextSiteSeo())),
        },
        'Save site SEO',
      ),
      h('h4', { class: 'sws-label' }, `Redirects (${seo?.redirects?.length || 0} / 200)`),
      h(
        'ul',
        { class: 'sws-diag-list' },
        (seo?.redirects || []).map((rule, idx) =>
          h(
            'li',
            { key: `${rule.from}-${idx}`, class: 'sws-diag-item' },
            h('span', null, `${rule.from} -> ${rule.to} (${rule.status}) `),
            h(
              'button',
              {
                type: 'button',
                class: 'sws-btn',
                'aria-label': `Remove redirect ${rule.from}`,
                onClick: () =>
                  runAction(() =>
                    onSetSiteSeo?.(
                      nextSiteSeo({
                        redirects: (seo?.redirects || []).filter((_, i) => i !== idx),
                      }),
                    ),
                  ),
              },
              'Remove',
            ),
          ),
        ),
      ),
      h(
        'div',
        { class: 'sws-field' },
        h('label', { for: 'sws-redir-from', class: 'sws-label' }, 'Redirect from path'),
        h('input', {
          id: 'sws-redir-from',
          type: 'text',
          class: 'sws-input',
          placeholder: '/old-path',
          value: redirFrom,
          onInput: (e) => setRedirFrom(e.currentTarget.value),
        }),
        h('label', { for: 'sws-redir-to', class: 'sws-label' }, 'Redirect to path'),
        h('input', {
          id: 'sws-redir-to',
          type: 'text',
          class: 'sws-input',
          placeholder: '/new-path',
          value: redirTo,
          onInput: (e) => setRedirTo(e.currentTarget.value),
        }),
        h('label', { for: 'sws-redir-status', class: 'sws-label' }, 'HTTP status'),
        h(
          'select',
          {
            id: 'sws-redir-status',
            class: 'sws-select',
            value: redirStatus,
            onChange: (e) => setRedirStatus(e.currentTarget.value),
          },
          ['301', '302', '303', '307', '308'].map((code) => h('option', { key: code, value: code }, code)),
        ),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn',
            onClick: () =>
              runAction(async () => {
                const nextRule = {
                  from: redirFrom.trim(),
                  to: redirTo.trim(),
                  status: Number.parseInt(redirStatus, 10) || 301,
                };
                await onSetSiteSeo?.(
                  nextSiteSeo({
                    redirects: [...(seo?.redirects || []), nextRule],
                  }),
                );
                setRedirFrom('');
              }),
          },
          'Add redirect',
        ),
      ),
    ),
  );
}
