// Accessible media library panel enforcing #63 cardless asset bounds,
// required alt/decorative metadata, focal-point & crop controls, and page insertion (#99).
import { h } from 'preact';
import { useState } from 'preact/hooks';
import { sanitizeIdSegment } from './helpers.mjs';

const ALLOWED_TYPES = new Set(['image/png', 'image/jpeg', 'image/webp', 'image/avif']);

function slugifyId(name) {
  const base = String(name || 'image')
    .toLowerCase()
    .replace(/\.[a-z0-9]+$/i, '')
    .replace(/[^a-z0-9._-]+/g, '-')
    .replace(/^-+|-+$/g, '');
  const trimmed = base.slice(0, 48);
  return /^[a-z0-9]/.test(trimmed) ? trimmed : `img-${trimmed || 'asset'}`;
}

function extForType(type, name) {
  if (type === 'image/png') return 'png';
  if (type === 'image/jpeg') return 'jpg';
  if (type === 'image/webp') return 'webp';
  if (type === 'image/avif') return 'avif';
  const m = String(name || '').toLowerCase().match(/\.([a-z0-9]+)$/);
  return m ? m[1] : 'png';
}

function clamp01(val, fallback) {
  const num = Number(val);
  if (!Number.isFinite(num)) return fallback;
  return Math.min(1, Math.max(0, Math.round(num * 1000) / 1000));
}

function probeDimensions(file) {
  return new Promise((resolve) => {
    if (typeof Image !== 'function' || typeof URL?.createObjectURL !== 'function') {
      resolve({ width: 800, height: 600 });
      return;
    }
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const w = img.naturalWidth || 800;
      const h = img.naturalHeight || 600;
      URL.revokeObjectURL(url);
      resolve({ width: w, height: h });
    };
    img.onerror = () => {
      URL.revokeObjectURL(url);
      resolve({ width: 800, height: 600 });
    };
    img.src = url;
  });
}

function MediaItemEditor({ asset, onUpsertAsset, onRemoveAsset, onInsertAsset }) {
  const safeKey = sanitizeIdSegment(asset.id);
  const [alt, setAlt] = useState(asset.alt || '');
  const [decorative, setDecorative] = useState(Boolean(asset.decorative));
  const [fx, setFx] = useState(String(asset.focal_point?.x ?? 0.5));
  const [fy, setFy] = useState(String(asset.focal_point?.y ?? 0.5));
  const [cx, setCx] = useState(String(asset.crop?.x ?? 0));
  const [cy, setCy] = useState(String(asset.crop?.y ?? 0));
  const [cw, setCw] = useState(String(asset.crop?.width ?? 1));
  const [ch, setCh] = useState(String(asset.crop?.height ?? 1));
  const [err, setErr] = useState('');

  const handleSave = (e) => {
    e.preventDefault();
    if (!decorative && !alt.trim()) {
      setErr('Non-decorative images require descriptive alt text.');
      return;
    }
    const nextCropX = clamp01(cx, 0);
    const nextCropY = clamp01(cy, 0);
    const nextCropW = clamp01(cw, 1);
    const nextCropH = clamp01(ch, 1);
    if (nextCropW <= 0 || nextCropH <= 0 || nextCropX + nextCropW > 1.001 || nextCropY + nextCropH > 1.001) {
      setErr('Crop coordinates plus dimensions must remain within 0.0 to 1.0.');
      return;
    }
    setErr('');
    const isFullCrop = nextCropX === 0 && nextCropY === 0 && nextCropW === 1 && nextCropH === 1;
    onUpsertAsset?.({
      ...asset,
      alt: decorative ? '' : alt.trim(),
      decorative,
      focal_point: { x: clamp01(fx, 0.5), y: clamp01(fy, 0.5) },
      crop: isFullCrop ? undefined : { x: nextCropX, y: nextCropY, width: nextCropW, height: nextCropH },
    });
  };

  return h(
    'li',
    { class: 'sws-card sws-media-item' },
    h('div', { class: 'sws-collection-head' }, h('strong', null, asset.id), h('span', { class: 'sws-help' }, `${asset.width}x${asset.height} (${Math.ceil(asset.bytes / 1024)} KiB)`)),
    h('p', { class: 'sws-help' }, asset.src),
    err ? h('p', { class: 'sws-alert sws-alert-error', role: 'alert' }, err) : null,
    h(
      'form',
      { onSubmit: handleSave, class: 'sws-media-form' },
      h(
        'div',
        { class: 'sws-field' },
        h('label', { for: `sws-media-alt-${safeKey}`, class: 'sws-label' }, 'Alt text'),
        h('input', {
          id: `sws-media-alt-${safeKey}`,
          type: 'text',
          class: 'sws-input',
          disabled: decorative,
          value: decorative ? '' : alt,
          onInput: (e) => setAlt(e.currentTarget.value),
        }),
      ),
      h(
        'label',
        { class: 'sws-checkbox-row' },
        h('input', {
          type: 'checkbox',
          checked: decorative,
          onChange: (e) => setDecorative(e.currentTarget.checked),
        }),
        h('span', null, 'Decorative image (empty alt="")'),
      ),
      h(
        'div',
        { class: 'sws-media-grid' },
        [
          ['Focal X', fx, setFx, 'focal-x'],
          ['Focal Y', fy, setFy, 'focal-y'],
          ['Crop X', cx, setCx, 'crop-x'],
          ['Crop Y', cy, setCy, 'crop-y'],
          ['Crop W', cw, setCw, 'crop-w'],
          ['Crop H', ch, setCh, 'crop-h'],
        ].map(([label, val, setter, slug]) =>
          h(
            'div',
            { key: slug, class: 'sws-field' },
            h('label', { for: `sws-media-${slug}-${safeKey}`, class: 'sws-label' }, label),
            h('input', {
              id: `sws-media-${slug}-${safeKey}`,
              type: 'number',
              step: '0.05',
              min: '0',
              max: '1',
              class: 'sws-input',
              value: val,
              onInput: (e) => setter(e.currentTarget.value),
            }),
          ),
        ),
      ),
      h(
        'div',
        { class: 'sws-btn-group' },
        h('button', { type: 'submit', class: 'sws-btn sws-btn-primary' }, 'Save metadata'),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn',
            onClick: () => onInsertAsset?.(asset),
          },
          'Insert into page',
        ),
        h(
          'button',
          {
            type: 'button',
            class: 'sws-btn sws-btn-danger',
            onClick: () => onRemoveAsset?.(asset.id),
          },
          'Delete asset',
        ),
      ),
    ),
  );
}

export function MediaLibraryPanel({
  media = {},
  totalBytes = 0,
  maxAssetBytes = 1048576,
  maxSiteBytes = 52428800,
  onUpsertAsset,
  onRemoveAsset,
  onInsertAsset,
}) {
  const [error, setError] = useState('');
  const [altInput, setAltInput] = useState('');
  const [replaceId, setReplaceId] = useState('');
  const assets = Object.values(media || {});

  const handleFilePick = async (e) => {
    const file = e.currentTarget.files?.[0];
    e.currentTarget.value = '';
    if (!file) return;
    if (!ALLOWED_TYPES.has(file.type)) {
      setError(`Unsupported image type '${file.type || 'unknown'}'. Use PNG, JPEG, WebP, or AVIF.`);
      return;
    }
    if (file.size <= 0 || file.size > maxAssetBytes) {
      setError(
        `File exceeds #63 cardless asset limit (${Math.ceil(file.size / 1024)} KiB > ${Math.floor(maxAssetBytes / 1024)} KiB).`,
      );
      return;
    }
    const targetId = replaceId || slugifyId(file.name);
    const existingBytes = replaceId && media[replaceId] ? media[replaceId].bytes : 0;
    if (totalBytes - existingBytes + file.size > maxSiteBytes) {
      setError('Site media quota exceeded (#63 50 MiB site limit).');
      return;
    }
    const dims = await probeDimensions(file);
    const ext = extForType(file.type, file.name);
    const nextAlt = altInput.trim() || media[targetId]?.alt || targetId.replace(/[-_]+/g, ' ');
    setError('');
    setReplaceId('');
    setAltInput('');
    onUpsertAsset?.({
      id: targetId,
      src: `/assets/${targetId}.${ext}`,
      content_type: file.type,
      bytes: file.size,
      width: dims.width,
      height: dims.height,
      alt: nextAlt,
      decorative: false,
      focal_point: media[targetId]?.focal_point || { x: 0.5, y: 0.5 },
      crop: media[targetId]?.crop,
    });
  };

  return h(
    'div',
    { class: 'sws-media-panel' },
    h(
      'p',
      { class: 'sws-help' },
      `Site media: ${Math.ceil(totalBytes / 1024)} KiB / ${Math.floor(maxSiteBytes / 1048576)} MiB (max ${Math.floor(maxAssetBytes / 1024)} KiB per upload).`,
    ),
    error ? h('p', { class: 'sws-alert sws-alert-error', role: 'alert' }, error) : null,
    h(
      'fieldset',
      { class: 'sws-fieldset' },
      h('legend', { class: 'sws-legend' }, 'Add or replace image'),
      h(
        'div',
        { class: 'sws-field' },
        h('label', { for: 'sws-media-upload-alt', class: 'sws-label' }, 'Initial alt description'),
        h('input', {
          id: 'sws-media-upload-alt',
          type: 'text',
          class: 'sws-input',
          placeholder: 'Describe the image content',
          value: altInput,
          onInput: (e) => setAltInput(e.currentTarget.value),
        }),
      ),
      assets.length > 0
        ? h(
            'div',
            { class: 'sws-field' },
            h('label', { for: 'sws-media-replace-id', class: 'sws-label' }, 'Replace existing (optional)'),
            h(
              'select',
              {
                id: 'sws-media-replace-id',
                class: 'sws-select',
                value: replaceId,
                onChange: (e) => setReplaceId(e.currentTarget.value),
              },
              h('option', { value: '' }, 'Add as new asset'),
              assets.map((a) => h('option', { key: a.id, value: a.id }, a.id)),
            ),
          )
        : null,
      h(
        'div',
        { class: 'sws-field' },
        h('label', { for: 'sws-media-file-input', class: 'sws-label' }, 'Image file (PNG, JPEG, WebP, AVIF)'),
        h('input', {
          id: 'sws-media-file-input',
          type: 'file',
          accept: 'image/png,image/jpeg,image/webp,image/avif',
          class: 'sws-input',
          onChange: handleFilePick,
        }),
      ),
    ),
    assets.length === 0
      ? h('p', { class: 'sws-empty-note' }, 'No media assets yet. Upload an image above to build responsive srcset variants.')
      : h(
          'ul',
          { class: 'sws-collection-list' },
          assets.map((asset) =>
            h(MediaItemEditor, {
              key: asset.id,
              asset,
              onUpsertAsset,
              onRemoveAsset,
              onInsertAsset,
            }),
          ),
        ),
  );
}
