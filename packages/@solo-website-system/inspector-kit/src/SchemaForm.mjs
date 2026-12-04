// Schema- and hint-driven inspector form rendered strictly from PackDescriptor (#76).
// Zero domain-specific rules or hardcoded vertical concepts belong here.
import { h } from 'preact';
import {
  getByPath,
  resolveSchemaAtPath,
  sanitizeIdSegment,
  setByPath,
} from './helpers.mjs';
import { CollectionWidget } from './CollectionWidget.mjs';
import { ScheduleWidget } from './ScheduleWidget.mjs';

function normalizeDiagSeverity(sev) {
  if (sev === 'error' || sev === 'warning' || sev === 'advisory') return sev;
  return 'advisory';
}

export function SchemaForm({
  descriptors = [],
  data = {},
  diagnostics = [],
  onSetData,
  onApplyQuickFix = null,
}) {
  if (!Array.isArray(descriptors) || descriptors.length === 0) {
    return h(
      'p',
      { class: 'sws-empty-note' },
      'No active vertical pack schema attached to this document. Use Design tokens or Node properties.',
    );
  }

  function handleFieldChange(path, nextValue) {
    const { rootKey, rootValue } = setByPath(data, path, nextValue);
    onSetData(rootKey, rootValue);
  }

  return h(
    'div',
    { class: 'sws-schema-form' },
    descriptors.map((descriptor) => {
      const sections = [...(descriptor.sections || [])].sort(
        (a, b) => (a.order ?? 0) - (b.order ?? 0),
      );
      const hints = [...(descriptor.ui_hints || [])].sort(
        (a, b) => (a.order ?? 0) - (b.order ?? 0),
      );

      return h(
        'div',
        { key: descriptor.id, class: 'sws-pack-block' },
        h(
          'p',
          { class: 'sws-pack-heading' },
          `${descriptor.name} v${descriptor.version}`,
        ),
        sections.map((section) => {
          const sectionHints = hints.filter((hint) => hint.section_id === section.id);
          if (sectionHints.length === 0) return null;

          return h(
            'fieldset',
            { key: section.id, class: 'sws-fieldset' },
            h('legend', { class: 'sws-legend' }, section.title),
            section.description
              ? h('p', { class: 'sws-section-desc' }, section.description)
              : null,
            sectionHints.map((hint) => {
              const inputId = `sws-field-${sanitizeIdSegment(descriptor.id)}-${sanitizeIdSegment(hint.path)}`;
              const helpId = `${inputId}-help`;
              const errId = `${inputId}-diag`;
              const value = getByPath(data, hint.path);
              const fieldSchema = resolveSchemaAtPath(descriptor.schema, hint.path);

              const relatedDiags = diagnostics.filter(
                (d) => d.path === hint.path || (d.path && d.path.startsWith(`${hint.path}.`)),
              );
              const hasInvalid = relatedDiags.some(
                (d) => d.severity === 'error' || d.severity === 'warning',
              );
              const describedBy = [
                hint.help_text ? helpId : null,
                relatedDiags.length > 0 ? errId : null,
              ]
                .filter(Boolean)
                .join(' ') || undefined;

              let control;
              if (hint.widget === 'schedule') {
                control = h(ScheduleWidget, {
                  idPrefix: inputId,
                  value: value && typeof value === 'object' ? value : {},
                  onChange: (nextVal) => handleFieldChange(hint.path, nextVal),
                });
              } else if (hint.widget === 'collection') {
                control = h(CollectionWidget, {
                  idPrefix: inputId,
                  label: hint.label,
                  items: Array.isArray(value) ? value : [],
                  itemSchema: fieldSchema?.items || null,
                  addLabel: hint.add_label || 'Add item',
                  itemLabelField: hint.item_label_field || null,
                  onChange: (nextVal) => handleFieldChange(hint.path, nextVal),
                });
              } else if (hint.widget === 'textarea') {
                control = h('textarea', {
                  id: inputId,
                  class: 'sws-textarea',
                  rows: 3,
                  value: value ?? '',
                  placeholder: hint.placeholder || undefined,
                  readOnly: Boolean(hint.read_only),
                  'aria-describedby': describedBy,
                  'aria-invalid': hasInvalid ? 'true' : undefined,
                  onInput: (e) =>
                    handleFieldChange(hint.path, e.currentTarget.value || null),
                });
              } else if (hint.widget === 'select') {
                control = h(
                  'select',
                  {
                    id: inputId,
                    class: 'sws-select',
                    value: value ?? '',
                    disabled: Boolean(hint.read_only),
                    'aria-describedby': describedBy,
                    onChange: (e) => handleFieldChange(hint.path, e.currentTarget.value),
                  },
                  (hint.options || []).map((opt) =>
                    h('option', { key: opt.value, value: opt.value }, opt.label),
                  ),
                );
              } else if (hint.widget === 'toggle') {
                control = h('input', {
                  id: inputId,
                  type: 'checkbox',
                  checked: Boolean(value),
                  disabled: Boolean(hint.read_only),
                  'aria-describedby': describedBy,
                  onChange: (e) =>
                    handleFieldChange(hint.path, Boolean(e.currentTarget.checked)),
                });
              } else {
                const inputType =
                  hint.widget === 'url'
                    ? 'url'
                    : hint.widget === 'number'
                      ? 'number'
                      : hint.widget === 'color'
                        ? 'color'
                        : 'text';
                control = h('input', {
                  id: inputId,
                  type: inputType,
                  class: 'sws-input',
                  value: value ?? '',
                  placeholder: hint.placeholder || undefined,
                  readOnly: Boolean(hint.read_only),
                  'aria-describedby': describedBy,
                  'aria-invalid': hasInvalid ? 'true' : undefined,
                  onInput: (e) => {
                    const raw = e.currentTarget.value;
                    if (inputType === 'number') {
                      handleFieldChange(hint.path, raw === '' ? null : Number(raw));
                    } else {
                      const nullable =
                        Array.isArray(fieldSchema?.type) && fieldSchema.type.includes('null');
                      handleFieldChange(hint.path, raw === '' && nullable ? null : raw);
                    }
                  },
                });
              }

              return h(
                'div',
                {
                  key: hint.path,
                  class: hint.widget === 'toggle' ? 'sws-field sws-field-checkbox' : 'sws-field',
                },
                hint.widget === 'schedule' || hint.widget === 'collection'
                  ? h('p', { class: 'sws-label' }, hint.label)
                  : h('label', { for: inputId, class: 'sws-label' }, hint.label),
                control,
                hint.help_text
                  ? h('p', { id: helpId, class: 'sws-help' }, hint.help_text)
                  : null,
                relatedDiags.length > 0
                  ? h(
                      'ul',
                      { id: errId, class: 'sws-inline-diags' },
                      relatedDiags.map((diag, i) =>
                        h(
                          'li',
                          {
                            key: `${diag.rule}-${i}`,
                            class: `sws-inline-diag sws-sev-${normalizeDiagSeverity(diag.severity)}`,
                          },
                          h('span', null, diag.message),
                          Array.isArray(diag.quick_fixes) && typeof onApplyQuickFix === 'function'
                            ? diag.quick_fixes.map((fix) =>
                                h(
                                  'button',
                                  {
                                    key: fix.id,
                                    type: 'button',
                                    class: 'sws-btn sws-btn-fix',
                                    onClick: () => onApplyQuickFix(fix),
                                  },
                                  fix.title,
                                ),
                              )
                            : null,
                        ),
                      ),
                    )
                  : null,
              );
            }),
          );
        }),
      );
    }),
  );
}
