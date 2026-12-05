// Accessible Visual Form Builder panel (#103).
// Domain-agnostic: edits SiteDocument.forms schemas via canonical Rust reducer commands.
// Native HTML field kinds only; Turnstile is always included on public forms;
// newsletter variants preserve an unchecked required CAN-SPAM consent checkbox.
import { h } from 'preact';
import { useEffect, useState } from 'preact/hooks';

const NATIVE_FIELD_KINDS = [
  { value: 'text', label: 'Text input' },
  { value: 'textarea', label: 'Multi-line text (textarea)' },
  { value: 'email', label: 'Email' },
  { value: 'phone', label: 'Phone number' },
  { value: 'date', label: 'Date' },
  { value: 'integer', label: 'Integer' },
  { value: 'select', label: 'Select dropdown' },
  { value: 'checkbox', label: 'Checkbox' },
  { value: 'hidden', label: 'Hidden input' },
  { value: 'route', label: 'Route (current path)' },
];

function buildStarterForm(id, variant) {
  if (variant === 'newsletter') {
    return {
      id,
      action: '/api/newsletter',
      method: 'POST',
      turnstile_action: 'newsletter',
      fields: [
        {
          name: 'email',
          label: 'Email address',
          kind: 'email',
          required: true,
          placeholder: 'you@example.test',
          help_text: null,
          default_value: null,
          options: [],
          max_chars: 254,
          min: null,
          max: null,
          autocomplete: 'email',
        },
        {
          name: 'consent',
          label: 'I agree to receive email updates and can unsubscribe at any time.',
          kind: 'checkbox',
          required: true,
          placeholder: null,
          help_text: null,
          default_value: null,
          options: [],
          max_chars: null,
          min: null,
          max: null,
          autocomplete: null,
        },
        {
          name: 'source_route',
          label: '',
          kind: 'route',
          required: false,
          placeholder: null,
          help_text: null,
          default_value: null,
          options: [],
          max_chars: null,
          min: null,
          max: null,
          autocomplete: null,
        },
      ],
    };
  }
  return {
    id,
    action: `/api/forms/${id}`,
    method: 'POST',
    turnstile_action: id,
    fields: [
      {
        name: 'name',
        label: 'Name',
        kind: 'text',
        required: true,
        placeholder: null,
        help_text: null,
        default_value: null,
        options: [],
        max_chars: 120,
        min: null,
        max: null,
        autocomplete: 'name',
      },
      {
        name: 'email',
        label: 'Email',
        kind: 'email',
        required: true,
        placeholder: null,
        help_text: null,
        default_value: null,
        options: [],
        max_chars: 254,
        min: null,
        max: null,
        autocomplete: 'email',
      },
      {
        name: 'message',
        label: 'Message',
        kind: 'textarea',
        required: true,
        placeholder: null,
        help_text: null,
        default_value: null,
        options: [],
        max_chars: 4000,
        min: null,
        max: null,
        autocomplete: null,
      },
      {
        name: 'source_route',
        label: '',
        kind: 'route',
        required: false,
        placeholder: null,
        help_text: null,
        default_value: null,
        options: [],
        max_chars: null,
        min: null,
        max: null,
        autocomplete: null,
      },
    ],
  };
}

function defaultFieldDraft(name, label, kind) {
  const cleanName = name.trim();
  const cleanLabel = kind === 'hidden' || kind === 'route' ? '' : (label.trim() || cleanName);
  const field = {
    name: cleanName,
    label: cleanLabel,
    kind,
    required: kind !== 'hidden' && kind !== 'route',
    placeholder: null,
    help_text: null,
    default_value: null,
    options: [],
    max_chars: kind === 'textarea' ? 4000 : kind === 'text' ? 200 : kind === 'email' ? 254 : kind === 'phone' ? 32 : null,
    min: kind === 'integer' ? 0 : null,
    max: kind === 'integer' ? 1000 : null,
    autocomplete: kind === 'email' ? 'email' : null,
  };
  if (kind === 'select') {
    field.options = [
      { value: 'option_one', label: 'Option One' },
      { value: 'option_two', label: 'Option Two' },
    ];
  }
  return field;
}

function parseOptionsLines(text) {
  return text
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const idx = line.indexOf(':');
      if (idx === -1) {
        return { value: line, label: line };
      }
      return {
        value: line.slice(0, idx).trim(),
        label: line.slice(idx + 1).trim() || line.slice(0, idx).trim(),
      };
    });
}

function formatOptionsLines(options) {
  return (options || []).map((opt) => `${opt.value}:${opt.label}`).join('\n');
}

function isNewsletterFormSchema(form) {
  return form?.id === 'newsletter' || form?.action === '/api/newsletter';
}

function normalizeFormPayload(draft) {
  const isNl = isNewsletterFormSchema(draft);
  return {
    id: draft.id.trim(),
    action: isNl ? '/api/newsletter' : draft.action.trim(),
    method: 'POST',
    turnstile_action: (draft.turnstile_action || draft.id || '').trim(),
    fields: (draft.fields || []).map((f) => {
      const hiddenOrRoute = f.kind === 'hidden' || f.kind === 'route';
      const isConsent = f.name === 'consent' && f.kind === 'checkbox';
      const cleanStr = (v) => (typeof v === 'string' && v.trim() ? v.trim() : null);
      const parseIntOrNull = (v) => {
        if (v === '' || v === null || v === undefined) return null;
        const n = Number.parseInt(String(v), 10);
        return Number.isFinite(n) ? n : null;
      };
      return {
        name: f.name.trim(),
        label: hiddenOrRoute ? (f.label || '').trim() : (f.label || '').trim(),
        kind: f.kind,
        required: isNl && (f.name === 'email' || isConsent) ? true : Boolean(f.required),
        placeholder: cleanStr(f.placeholder),
        help_text: cleanStr(f.help_text),
        default_value: isConsent ? null : cleanStr(f.default_value),
        options: f.kind === 'select' ? (f.options || []) : [],
        max_chars: parseIntOrNull(f.max_chars),
        min: f.kind === 'integer' ? parseIntOrNull(f.min) : null,
        max: f.kind === 'integer' ? parseIntOrNull(f.max) : null,
        autocomplete: cleanStr(f.autocomplete),
      };
    }),
  };
}

export function FormBuilderPanel({
  forms = {},
  placements = [],
  maxFields = 32,
  maxBodyBytes = 16384,
  diagnostics = [],
  onUpsertForm,
  onRemoveForm,
  onInsertFormBlock,
}) {
  const formList = Object.values(forms || {});
  const [selectedId, setSelectedId] = useState(formList[0]?.id || '');
  const activeForm = forms?.[selectedId] || formList[0] || null;
  const activeFormJson = activeForm ? JSON.stringify(activeForm) : '';

  const [draftForm, setDraftForm] = useState(() => (activeForm ? structuredClone(activeForm) : null));
  const [newFormId, setNewFormId] = useState('');
  const [newVariant, setNewVariant] = useState('contact');

  const [addFieldName, setAddFieldName] = useState('');
  const [addFieldLabel, setAddFieldLabel] = useState('');
  const [addFieldKind, setAddFieldKind] = useState('text');
  const [panelError, setPanelError] = useState(null);

  useEffect(() => {
    if (!activeForm && formList.length > 0) {
      setSelectedId(formList[0].id);
      return;
    }
    if (activeForm && activeForm.id !== selectedId) {
      setSelectedId(activeForm.id);
      return;
    }
    setDraftForm(activeForm ? structuredClone(activeForm) : null);
  }, [activeForm?.id, activeFormJson]);

  const formDiags = (diagnostics || []).filter(
    (d) => d.code.startsWith('form_') || d.code.startsWith('newsletter_') || d.code === 'unresolved_form_schema',
  );

  async function runAction(fn) {
    setPanelError(null);
    try {
      await fn();
    } catch (err) {
      setPanelError(err instanceof Error ? err.message : String(err));
    }
  }

  function updateField(index, patch) {
    setDraftForm((prev) => {
      if (!prev) return prev;
      const fields = prev.fields.map((f, idx) => (idx === index ? { ...f, ...patch } : f));
      return { ...prev, fields };
    });
  }

  function moveField(index, delta) {
    setDraftForm((prev) => {
      if (!prev) return prev;
      const target = index + delta;
      if (target < 0 || target >= prev.fields.length) return prev;
      const fields = [...prev.fields];
      const [item] = fields.splice(index, 1);
      fields.splice(target, 0, item);
      return { ...prev, fields };
    });
  }

  function removeField(index) {
    setDraftForm((prev) => {
      if (!prev) return prev;
      const fields = prev.fields.filter((_, idx) => idx !== index);
      return { ...prev, fields };
    });
  }

  const newsletterLocked = isNewsletterFormSchema(draftForm);

  return h(
    'div',
    { class: 'sws-forms-panel' },
    panelError
      ? h('p', { class: 'sws-inline-diag sws-sev-error', role: 'alert' }, panelError)
      : null,
    formDiags.length > 0
      ? h(
          'ul',
          { class: 'sws-diag-list', 'aria-label': 'Form diagnostics' },
          formDiags.map((d, idx) =>
            h(
              'li',
              {
                key: `${d.code}-${idx}`,
                class: d.level === 'error' ? 'sws-inline-diag sws-sev-error' : 'sws-inline-diag sws-sev-warning',
              },
              `[${d.code}] ${d.message}`,
            ),
          ),
        )
      : null,
    h(
      'section',
      { class: 'sws-card', 'aria-labelledby': 'sws-forms-list-heading' },
      h('h2', { id: 'sws-forms-list-heading', class: 'sws-pack-heading' }, `Forms (${formList.length})`),
      h(
        'p',
        { class: 'sws-help' },
        `Turnstile is always enabled on public forms (POST, fail-closed 400 turnstile_required, ${Math.round(maxBodyBytes / 1024)} KB body cap, max ${maxFields} fields).`,
      ),
      formList.length === 0
        ? h('p', { class: 'sws-empty' }, 'No custom form schemas yet. Create a contact or newsletter form below.')
        : h(
            'ul',
            { class: 'sws-diag-list' },
            formList.map((form) => {
              const count = (placements || []).filter((p) => p.form_id === form.id).length;
              const isSelected = activeForm?.id === form.id;
              return h(
                'li',
                { key: form.id, class: 'sws-diag-item' },
                h(
                  'div',
                  { class: 'sws-field' },
                  h(
                    'button',
                    {
                      type: 'button',
                      class: isSelected ? 'sws-btn sws-btn-primary' : 'sws-btn',
                      'aria-current': isSelected ? 'true' : undefined,
                      onClick: () => setSelectedId(form.id),
                    },
                    `${form.id} (${form.action})`,
                  ),
                  h('span', { class: 'sws-help' }, ` ${form.fields.length} field(s), placed ${count}x`),
                ),
                h(
                  'div',
                  { class: 'sws-btn-group' },
                  onInsertFormBlock
                    ? h(
                        'button',
                        {
                          type: 'button',
                          class: 'sws-btn',
                          'aria-label': `Insert block for form ${form.id}`,
                          onClick: () => runAction(() => onInsertFormBlock(form.id)),
                        },
                        'Insert block',
                      )
                    : null,
                  onRemoveForm
                    ? h(
                        'button',
                        {
                          type: 'button',
                          class: 'sws-btn',
                          'aria-label': `Delete form ${form.id}`,
                          onClick: () => runAction(() => onRemoveForm(form.id)),
                        },
                        'Delete',
                      )
                    : null,
                ),
              );
            }),
          ),
    ),
    onUpsertForm
      ? h(
          'section',
          { class: 'sws-card', 'aria-labelledby': 'sws-create-form-heading' },
          h('h3', { id: 'sws-create-form-heading', class: 'sws-pack-heading' }, 'Create form schema'),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-new-form-variant', class: 'sws-label' }, 'Variant'),
            h(
              'select',
              {
                id: 'sws-new-form-variant',
                class: 'sws-select',
                value: newVariant,
                onChange: (e) => {
                  const nextVar = e.currentTarget.value;
                  setNewVariant(nextVar);
                  if (nextVar === 'newsletter' && !newFormId.trim()) {
                    setNewFormId('newsletter');
                  }
                },
              },
              h('option', { value: 'contact' }, 'Contact / Inquiry (/api/forms/<id>)'),
              h('option', { value: 'newsletter' }, 'Newsletter (/api/newsletter, CAN-SPAM consent)'),
            ),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-new-form-id', class: 'sws-label' }, 'Form ID'),
            h('input', {
              id: 'sws-new-form-id',
              type: 'text',
              class: 'sws-input',
              placeholder: newVariant === 'newsletter' ? 'newsletter' : 'quote',
              value: newFormId,
              onInput: (e) => setNewFormId(e.currentTarget.value),
            }),
          ),
          h(
            'button',
            {
              type: 'button',
              class: 'sws-btn sws-btn-primary',
              onClick: () =>
                runAction(async () => {
                  const cleanId = (newFormId.trim() || (newVariant === 'newsletter' ? 'newsletter' : '')).toLowerCase();
                  const starter = buildStarterForm(cleanId, newVariant);
                  await onUpsertForm(starter);
                  setSelectedId(starter.id);
                  setDraftForm(structuredClone(starter));
                  setNewFormId('');
                }),
            },
            'Create form',
          ),
        )
      : null,
    draftForm
      ? h(
          'section',
          { class: 'sws-card', 'aria-labelledby': 'sws-edit-form-heading' },
          h('h3', { id: 'sws-edit-form-heading', class: 'sws-pack-heading' }, `Edit form: ${draftForm.id}`),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-edit-form-action', class: 'sws-label' }, 'Action endpoint'),
            h('input', {
              id: 'sws-edit-form-action',
              type: 'text',
              class: 'sws-input',
              value: draftForm.action,
              disabled: newsletterLocked,
              onInput: (e) => setDraftForm((prev) => ({ ...prev, action: e.currentTarget.value })),
            }),
          ),
          h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-edit-form-turnstile', class: 'sws-label' }, 'Turnstile action tag'),
            h('input', {
              id: 'sws-edit-form-turnstile',
              type: 'text',
              class: 'sws-input',
              value: draftForm.turnstile_action || '',
              onInput: (e) => setDraftForm((prev) => ({ ...prev, turnstile_action: e.currentTarget.value })),
            }),
          ),
          h('h4', { class: 'sws-label' }, `Fields (${draftForm.fields.length})`),
          h(
            'ul',
            { class: 'sws-diag-list' },
            draftForm.fields.map((field, idx) => {
              const isConsent = field.name === 'consent' && field.kind === 'checkbox';
              const isLockedNewsletterField = newsletterLocked && (field.name === 'email' || isConsent);
              const prefix = `sws-f-${idx}`;
              return h(
                'li',
                { key: `${draftForm.id}-${field.name}-${idx}`, class: 'sws-card' },
                h(
                  'div',
                  { class: 'sws-field' },
                  h('label', { for: `${prefix}-name`, class: 'sws-label' }, 'Field name'),
                  h('input', {
                    id: `${prefix}-name`,
                    type: 'text',
                    class: 'sws-input',
                    value: field.name,
                    disabled: isLockedNewsletterField,
                    onInput: (e) => updateField(idx, { name: e.currentTarget.value }),
                  }),
                ),
                h(
                  'div',
                  { class: 'sws-field' },
                  h('label', { for: `${prefix}-kind`, class: 'sws-label' }, 'Native input kind'),
                  h(
                    'select',
                    {
                      id: `${prefix}-kind`,
                      class: 'sws-select',
                      value: field.kind,
                      disabled: isLockedNewsletterField,
                      onChange: (e) => {
                        const nextKind = e.currentTarget.value;
                        const patch = { kind: nextKind };
                        if (nextKind === 'select' && (!field.options || field.options.length === 0)) {
                          patch.options = [{ value: 'choice_1', label: 'Choice 1' }];
                        }
                        if (nextKind === 'integer' && (field.min === null || field.min === undefined)) {
                          patch.min = 0;
                          patch.max = 1000;
                        }
                        updateField(idx, patch);
                      },
                    },
                    NATIVE_FIELD_KINDS.map((k) => h('option', { key: k.value, value: k.value }, k.label)),
                  ),
                ),
                field.kind !== 'hidden' && field.kind !== 'route'
                  ? h(
                      'div',
                      { class: 'sws-field' },
                      h('label', { for: `${prefix}-label`, class: 'sws-label' }, 'Visible label'),
                      h('input', {
                        id: `${prefix}-label`,
                        type: 'text',
                        class: 'sws-input',
                        value: field.label || '',
                        onInput: (e) => updateField(idx, { label: e.currentTarget.value }),
                      }),
                    )
                  : null,
                h(
                  'div',
                  { class: 'sws-field' },
                  h('label', { for: `${prefix}-required`, class: 'sws-label' }, 'Required'),
                  h('input', {
                    id: `${prefix}-required`,
                    type: 'checkbox',
                    checked: Boolean(field.required),
                    disabled: isLockedNewsletterField,
                    onChange: (e) => updateField(idx, { required: Boolean(e.currentTarget.checked) }),
                  }),
                ),
                isConsent
                  ? h(
                      'p',
                      { class: 'sws-help' },
                      'CAN-SPAM notice: consent checkboxes are rendered unchecked by default and cannot be pre-checked.',
                    )
                  : null,
                field.kind !== 'hidden' && field.kind !== 'route' && field.kind !== 'checkbox'
                  ? h(
                      'div',
                      { class: 'sws-field' },
                      h('label', { for: `${prefix}-help`, class: 'sws-label' }, 'Help text (aria-describedby)'),
                      h('input', {
                        id: `${prefix}-help`,
                        type: 'text',
                        class: 'sws-input',
                        value: field.help_text || '',
                        onInput: (e) => updateField(idx, { help_text: e.currentTarget.value }),
                      }),
                    )
                  : null,
                field.kind === 'text' || field.kind === 'textarea' || field.kind === 'email' || field.kind === 'phone'
                  ? h(
                      'div',
                      { class: 'sws-field' },
                      h('label', { for: `${prefix}-maxchars`, class: 'sws-label' }, 'Max chars'),
                      h('input', {
                        id: `${prefix}-maxchars`,
                        type: 'number',
                        min: 1,
                        max: 8000,
                        class: 'sws-input',
                        value: field.max_chars ?? '',
                        onInput: (e) => updateField(idx, { max_chars: e.currentTarget.value }),
                      }),
                    )
                  : null,
                field.kind === 'integer'
                  ? h(
                      'div',
                      { class: 'sws-btn-group' },
                      h(
                        'div',
                        { class: 'sws-field' },
                        h('label', { for: `${prefix}-min`, class: 'sws-label' }, 'Min integer'),
                        h('input', {
                          id: `${prefix}-min`,
                          type: 'number',
                          class: 'sws-input',
                          value: field.min ?? '',
                          onInput: (e) => updateField(idx, { min: e.currentTarget.value }),
                        }),
                      ),
                      h(
                        'div',
                        { class: 'sws-field' },
                        h('label', { for: `${prefix}-max`, class: 'sws-label' }, 'Max integer'),
                        h('input', {
                          id: `${prefix}-max`,
                          type: 'number',
                          class: 'sws-input',
                          value: field.max ?? '',
                          onInput: (e) => updateField(idx, { max: e.currentTarget.value }),
                        }),
                      ),
                    )
                  : null,
                field.kind === 'select'
                  ? h(
                      'div',
                      { class: 'sws-field' },
                      h('label', { for: `${prefix}-opts`, class: 'sws-label' }, 'Options (value:Label, one per line)'),
                      h('textarea', {
                        id: `${prefix}-opts`,
                        rows: 3,
                        class: 'sws-textarea',
                        value: formatOptionsLines(field.options),
                        onInput: (e) => updateField(idx, { options: parseOptionsLines(e.currentTarget.value) }),
                      }),
                    )
                  : null,
                h(
                  'div',
                  { class: 'sws-btn-group' },
                  h(
                    'button',
                    {
                      type: 'button',
                      class: 'sws-btn',
                      disabled: idx === 0,
                      'aria-label': `Move up field ${field.name || idx}`,
                      onClick: () => moveField(idx, -1),
                    },
                    'Move up',
                  ),
                  h(
                    'button',
                    {
                      type: 'button',
                      class: 'sws-btn',
                      disabled: idx >= draftForm.fields.length - 1,
                      'aria-label': `Move down field ${field.name || idx}`,
                      onClick: () => moveField(idx, 1),
                    },
                    'Move down',
                  ),
                  h(
                    'button',
                    {
                      type: 'button',
                      class: 'sws-btn',
                      disabled: isLockedNewsletterField || draftForm.fields.length <= 1,
                      'aria-label': `Remove field ${field.name || idx}`,
                      onClick: () => removeField(idx),
                    },
                    'Remove',
                  ),
                ),
              );
            }),
          ),
          h(
            'div',
            { class: 'sws-card' },
            h('h4', { class: 'sws-label' }, 'Add field'),
            h(
              'div',
              { class: 'sws-field' },
              h('label', { for: 'sws-add-field-name', class: 'sws-label' }, 'New field name'),
              h('input', {
                id: 'sws-add-field-name',
                type: 'text',
                class: 'sws-input',
                placeholder: 'company',
                value: addFieldName,
                onInput: (e) => setAddFieldName(e.currentTarget.value),
              }),
            ),
            h(
              'div',
              { class: 'sws-field' },
              h('label', { for: 'sws-add-field-label', class: 'sws-label' }, 'New field label'),
              h('input', {
                id: 'sws-add-field-label',
                type: 'text',
                class: 'sws-input',
                placeholder: 'Company name',
                value: addFieldLabel,
                onInput: (e) => setAddFieldLabel(e.currentTarget.value),
              }),
            ),
            h(
              'div',
              { class: 'sws-field' },
              h('label', { for: 'sws-add-field-kind', class: 'sws-label' }, 'New field type'),
              h(
                'select',
                {
                  id: 'sws-add-field-kind',
                  class: 'sws-select',
                  value: addFieldKind,
                  onChange: (e) => setAddFieldKind(e.currentTarget.value),
                },
                NATIVE_FIELD_KINDS.map((k) => h('option', { key: k.value, value: k.value }, k.label)),
              ),
            ),
            h(
              'button',
              {
                type: 'button',
                class: 'sws-btn',
                onClick: () => {
                  const cleanName = addFieldName.trim();
                  if (!cleanName) {
                    setPanelError('invalid_field_name: enter a snake_case field name before adding');
                    return;
                  }
                  setPanelError(null);
                  const next = defaultFieldDraft(cleanName, addFieldLabel, addFieldKind);
                  setDraftForm((prev) => (prev ? { ...prev, fields: [...prev.fields, next] } : prev));
                  setAddFieldName('');
                  setAddFieldLabel('');
                },
              },
              'Add field',
            ),
          ),
          h(
            'div',
            { class: 'sws-btn-group' },
            onUpsertForm
              ? h(
                  'button',
                  {
                    type: 'button',
                    class: 'sws-btn sws-btn-primary',
                    onClick: () => runAction(() => onUpsertForm(normalizeFormPayload(draftForm))),
                  },
                  'Save form',
                )
              : null,
            onInsertFormBlock
              ? h(
                  'button',
                  {
                    type: 'button',
                    class: 'sws-btn',
                    onClick: () => runAction(() => onInsertFormBlock(draftForm.id)),
                  },
                  'Insert form block',
                )
              : null,
          ),
        )
      : null,
  );
}
