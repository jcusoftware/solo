// Design token editor wired directly to StudioEngine ephemeral scrub + commit
// and displaying Rust-computed WCAG 2.2 AA contrast results (#76).
import { h } from 'preact';
import { sanitizeIdSegment } from './helpers.mjs';

function isHexColor(val) {
  return typeof val === 'string' && /^#[0-9a-fA-F]{6}$/.test(val.trim());
}

export function TokenEditor({
  tokens = { colors: {}, fonts: {} },
  contrast = [],
  diagnostics = [],
  bundledFonts = [],
  hasEphemeral = false,
  onScrubTokens,
  onCommitTokens,
  onCancelTokens,
  onSetFontToken,
}) {
  const colors = tokens?.colors || {};
  const fonts = tokens?.fonts || {};
  const colorKeys = Object.keys(colors);
  const presetFonts = Array.isArray(bundledFonts) ? bundledFonts : [];

  return h(
    'div',
    { class: 'sws-token-editor' },
    h(
      'div',
      { class: 'sws-token-actions' },
      h('span', { class: 'sws-label' }, 'Color tokens'),
      hasEphemeral
        ? h(
            'div',
            { class: 'sws-btn-group' },
            h(
              'button',
              {
                type: 'button',
                class: 'sws-btn sws-btn-primary',
                onClick: () => onCommitTokens?.(),
              },
              'Commit token change',
            ),
            h(
              'button',
              {
                type: 'button',
                class: 'sws-btn sws-btn-secondary',
                onClick: () => onCancelTokens?.(),
              },
              'Cancel',
            ),
          )
        : null,
    ),
    h(
      'div',
      { class: 'sws-color-grid' },
      colorKeys.map((key) => {
        const val = colors[key] || '#000000';
        const pickerVal = isHexColor(val) ? val : '#000000';
        const inputId = `sws-color-${sanitizeIdSegment(key)}`;
        return h(
          'div',
          { key, class: 'sws-color-row' },
          h('label', { for: `${inputId}-hex`, class: 'sws-label' }, `--${key}`),
          h(
            'div',
            { class: 'sws-color-controls' },
            h('input', {
              id: inputId,
              type: 'color',
              class: 'sws-color-swatch',
              value: pickerVal,
              'aria-label': `${key} color picker`,
              onInput: (e) => onScrubTokens?.({ colors: { [key]: e.currentTarget.value.toUpperCase() } }),
              onChange: (e) => {
                onScrubTokens?.({ colors: { [key]: e.currentTarget.value.toUpperCase() } });
                onCommitTokens?.();
              },
            }),
            h('input', {
              id: `${inputId}-hex`,
              type: 'text',
              class: 'sws-input sws-hex-input',
              value: val,
              'aria-label': `${key} hex value`,
              onInput: (e) => {
                const next = e.currentTarget.value.trim();
                if (isHexColor(next)) {
                  onScrubTokens?.({ colors: { [key]: next.toUpperCase() } });
                }
              },
              onBlur: (e) => {
                const next = e.currentTarget.value.trim();
                if (isHexColor(next)) {
                  onScrubTokens?.({ colors: { [key]: next.toUpperCase() } });
                  onCommitTokens?.();
                }
              },
            }),
          ),
        );
      }),
    ),
    h(
      'fieldset',
      { class: 'sws-fieldset' },
      h('legend', { class: 'sws-legend' }, 'Self-hosted fonts'),
      ['body', 'heading', 'mono'].map((slot) => {
        const id = `sws-font-${slot}`;
        const presetId = `${id}-preset`;
        const currentStack = fonts[slot] || '';
        const slotPresets = presetFonts.filter((font) =>
          slot === 'mono' ? font.category === 'monospace' : font.category !== 'monospace',
        );
        const matchedPreset = slotPresets.find((font) => font.css_stack === currentStack);
        const selectValue = matchedPreset ? matchedPreset.id : 'custom';
        return h(
          'div',
          { key: slot, class: 'sws-field' },
          slotPresets.length > 0
            ? h(
                'div',
                { class: 'sws-font-preset-row' },
                h('label', { for: presetId, class: 'sws-label' }, `${slot} font preset`),
                h(
                  'select',
                  {
                    id: presetId,
                    class: 'sws-select',
                    value: selectValue,
                    onChange: (e) => {
                      const picked = slotPresets.find((font) => font.id === e.currentTarget.value);
                      if (picked) {
                        onSetFontToken?.(slot, picked.css_stack);
                      }
                    },
                  },
                  slot !== 'body'
                    ? h('option', { value: 'custom' }, matchedPreset ? 'Custom / inherit' : 'Custom / inherit (active)')
                    : h('option', { value: 'custom', disabled: selectValue !== 'custom' }, 'Custom stack'),
                  slotPresets.map((font) =>
                    h(
                      'option',
                      { key: font.id, value: font.id },
                      `${font.name} (${font.license === 'System' ? 'System' : `${font.license} self-hosted`})`,
                    ),
                  ),
                ),
              )
            : null,
          h('label', { for: id, class: 'sws-label' }, `${slot} CSS font stack`),
          h('input', {
            id,
            type: 'text',
            class: 'sws-input',
            value: currentStack,
            placeholder: slot === 'body' ? 'system-ui, sans-serif' : '(inherit / none)',
            onChange: (e) => onSetFontToken?.(slot, e.currentTarget.value),
          }),
        );
      }),
    ),
    h(
      'fieldset',
      { class: 'sws-fieldset' },
      h('legend', { class: 'sws-legend' }, 'Rust WCAG contrast check'),
      contrast.length === 0
        ? h('p', { class: 'sws-empty-note' }, 'No contrast pairs configured.')
        : h(
            'ul',
            { class: 'sws-contrast-list' },
            contrast.map((pair, idx) =>
              h(
                'li',
                {
                  key: `${pair.foreground}-${pair.background}-${idx}`,
                  class: pair.passes ? 'sws-contrast-pass' : 'sws-contrast-fail',
                },
                h(
                  'span',
                  { class: 'sws-contrast-pair' },
                  `${pair.foreground} on ${pair.background}`,
                ),
                h(
                  'span',
                  { class: 'sws-contrast-ratio' },
                  pair.ratio !== null && pair.ratio !== undefined
                    ? `${pair.ratio.toFixed(2)}:1 (min ${pair.required_ratio}:1) — ${pair.passes ? 'PASS' : 'FAIL'}`
                    : 'Unresolved hex',
                ),
              ),
            ),
          ),
      diagnostics.length > 0
        ? h(
            'ul',
            { class: 'sws-inline-diags' },
            diagnostics.map((d, i) =>
              h(
                'li',
                { key: `${d.code}-${i}`, class: `sws-inline-diag sws-sev-${d.level}` },
                d.message,
              ),
            ),
          )
        : null,
    ),
  );
}
