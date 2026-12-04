// Generic collection editor supporting string lists, nested object arrays,
// keyboard-accessible Move Up / Move Down, and single-pointer drag fallback (#76).
import { h } from 'preact';
import {
  defaultValueFromSchema,
  reorderArray,
  sanitizeIdSegment,
} from './helpers.mjs';

function inferScalarType(propSchema) {
  const t = Array.isArray(propSchema?.type)
    ? propSchema.type.find((x) => x !== 'null')
    : propSchema?.type;
  return t || 'string';
}

function itemSummary(item, index, labelField) {
  if (typeof item === 'string') return item || `Item ${index + 1}`;
  if (item && typeof item === 'object') {
    if (labelField && typeof item[labelField] === 'string' && item[labelField]) {
      return item[labelField];
    }
    if (typeof item.name === 'string' && item.name) return item.name;
    if (typeof item.label === 'string' && item.label) return item.label;
    if (typeof item.title === 'string' && item.title) return item.title;
  }
  return `Item ${index + 1}`;
}

export function CollectionWidget({
  idPrefix = 'col',
  label = 'Items',
  items = [],
  itemSchema = null,
  addLabel = 'Add item',
  itemLabelField = null,
  onChange,
  depth = 0,
}) {
  const list = Array.isArray(items) ? items : [];
  let dragIndex = null;

  function updateItem(idx, nextVal) {
    const copy = list.slice();
    copy[idx] = nextVal;
    onChange(copy);
  }

  function removeItem(idx) {
    onChange(list.filter((_, i) => i !== idx));
  }

  function moveItem(from, to) {
    if (to < 0 || to >= list.length || from === to) return;
    onChange(reorderArray(list, from, to));
  }

  function addItem() {
    const fallbackSchema =
      itemSchema ||
      (list.length > 0 && typeof list[0] === 'object'
        ? {
            type: 'object',
            properties: Object.fromEntries(
              Object.keys(list[0]).map((k) => [
                k,
                { type: Array.isArray(list[0][k]) ? 'array' : typeof list[0][k] === 'boolean' ? 'boolean' : 'string' },
              ]),
            ),
            required: Object.keys(list[0]).slice(0, 2),
          }
        : { type: 'string', title: label });
    onChange([...list, defaultValueFromSchema(fallbackSchema)]);
  }

  const effectiveProps = itemSchema?.properties || null;

  return h(
    'div',
    { class: `sws-collection sws-collection-depth-${depth}` },
    h(
      'ul',
      { class: 'sws-collection-list', 'aria-label': label },
      list.map((entry, idx) => {
        const title = itemSummary(entry, idx, itemLabelField);
        const itemId = `${sanitizeIdSegment(idPrefix)}-${idx}`;
        const isObj = entry !== null && typeof entry === 'object' && !Array.isArray(entry);
        const propKeys = isObj
          ? Array.from(
              new Set([
                ...Object.keys(effectiveProps || {}),
                ...Object.keys(entry),
              ]),
            )
          : [];

        return h(
          'li',
          {
            key: `${itemId}-${entry?.id || idx}`,
            class: 'sws-collection-item',
            draggable: true,
            onDragStart: (e) => {
              dragIndex = idx;
              if (e?.dataTransfer?.setData) {
                e.dataTransfer.setData('text/plain', String(idx));
              }
            },
            onDragOver: (e) => e.preventDefault(),
            onDrop: (e) => {
              e.preventDefault();
              const raw = e?.dataTransfer?.getData?.('text/plain');
              const from = raw !== '' && raw !== undefined ? Number(raw) : dragIndex;
              if (Number.isInteger(from)) {
                moveItem(from, idx);
              }
              dragIndex = null;
            },
          },
          h(
            'div',
            { class: 'sws-collection-item-bar' },
            h('span', { class: 'sws-collection-item-title' }, `${idx + 1}. ${title}`),
            h(
              'div',
              { class: 'sws-btn-group' },
              h(
                'button',
                {
                  type: 'button',
                  class: 'sws-btn sws-btn-icon',
                  disabled: idx === 0,
                  'aria-label': `Move ${title} up`,
                  onClick: () => moveItem(idx, idx - 1),
                },
                'Up',
              ),
              h(
                'button',
                {
                  type: 'button',
                  class: 'sws-btn sws-btn-icon',
                  disabled: idx === list.length - 1,
                  'aria-label': `Move ${title} down`,
                  onClick: () => moveItem(idx, idx + 1),
                },
                'Down',
              ),
              h(
                'button',
                {
                  type: 'button',
                  class: 'sws-btn sws-btn-danger',
                  'aria-label': `Remove ${title}`,
                  onClick: () => removeItem(idx),
                },
                'Remove',
              ),
            ),
          ),
          !isObj
            ? h('input', {
                id: `${itemId}-val`,
                type: 'text',
                class: 'sws-input',
                value: entry ?? '',
                'aria-label': `${label} item ${idx + 1}`,
                onInput: (e) => updateItem(idx, e.currentTarget.value),
              })
            : h(
                'div',
                { class: 'sws-collection-fields' },
                propKeys.map((propKey) => {
                  const propSchema = effectiveProps?.[propKey] || {};
                  const propLabel = propSchema.title || propKey;
                  const propVal = entry[propKey];
                  const scalarType = inferScalarType(propSchema);
                  const fieldId = `${itemId}-${sanitizeIdSegment(propKey)}`;

                  if (scalarType === 'array' || Array.isArray(propVal)) {
                    const subItemSchema = propSchema.items || null;
                    if (
                      depth < 2 &&
                      (subItemSchema?.type === 'object' ||
                        (Array.isArray(propVal) && propVal.some((x) => x && typeof x === 'object')))
                    ) {
                      return h(
                        'div',
                        { key: propKey, class: 'sws-subcollection' },
                        h('p', { class: 'sws-label' }, propLabel),
                        h(CollectionWidget, {
                          idPrefix: fieldId,
                          label: propLabel,
                          items: Array.isArray(propVal) ? propVal : [],
                          itemSchema: subItemSchema,
                          addLabel: `Add ${propLabel}`,
                          depth: depth + 1,
                          onChange: (nextSub) => updateItem(idx, { ...entry, [propKey]: nextSub }),
                        }),
                      );
                    }
                    const csvValue = Array.isArray(propVal) ? propVal.join(', ') : '';
                    return h(
                      'div',
                      { key: propKey, class: 'sws-field' },
                      h('label', { for: fieldId, class: 'sws-label' }, propLabel),
                      h('input', {
                        id: fieldId,
                        type: 'text',
                        class: 'sws-input',
                        value: csvValue,
                        onInput: (e) => {
                          const tags = e.currentTarget.value
                            .split(',')
                            .map((s) => s.trim())
                            .filter(Boolean);
                          updateItem(idx, { ...entry, [propKey]: tags });
                        },
                      }),
                    );
                  }

                  if (scalarType === 'boolean') {
                    return h(
                      'div',
                      { key: propKey, class: 'sws-field sws-field-checkbox' },
                      h('input', {
                        id: fieldId,
                        type: 'checkbox',
                        checked: Boolean(propVal),
                        onChange: (e) =>
                          updateItem(idx, { ...entry, [propKey]: Boolean(e.currentTarget.checked) }),
                      }),
                      h('label', { for: fieldId, class: 'sws-label' }, propLabel),
                    );
                  }

                  return h(
                    'div',
                    { key: propKey, class: 'sws-field' },
                    h('label', { for: fieldId, class: 'sws-label' }, propLabel),
                    h('input', {
                      id: fieldId,
                      type: scalarType === 'number' || scalarType === 'integer' ? 'number' : 'text',
                      class: 'sws-input',
                      value: propVal ?? '',
                      onInput: (e) => {
                        const raw = e.currentTarget.value;
                        const nextFieldVal =
                          raw === ''
                            ? Array.isArray(propSchema.type) && propSchema.type.includes('null')
                              ? null
                              : ''
                            : scalarType === 'number' || scalarType === 'integer'
                              ? Number(raw)
                              : raw;
                        updateItem(idx, { ...entry, [propKey]: nextFieldVal });
                      },
                    }),
                  );
                }),
              ),
        );
      }),
    ),
    h(
      'button',
      {
        type: 'button',
        class: 'sws-btn sws-btn-secondary',
        onClick: addItem,
      },
      addLabel || 'Add item',
    ),
  );
}
