// Pure, host-testable helpers for inlining imported raster assets into preview
// HTML (canvas snapshots, import draft previews, and preview deltas). Extracted
// from app.mjs without behavior change except the documented v0.4.1 fixes:
// BUILDER-4 (query/fragment + percent-encoded asset URLs, srcset/src
// consistency) and BUILDER-5 (fail-closed content_type/base64 validation).

// Raster allowlist mirrors crates/sws-ir/src/validate.rs ("image/png" |
// "image/jpeg" | "image/webp" | "image/gif" | "image/avif") and the studio-client
// local-file.mjs parse-time allowlist. Anything else is rejected, not inlined.
const IMAGE_CONTENT_TYPE_RE = /^image\/(png|jpeg|webp|gif|avif)$/i;

// Standard base64 alphabet with at most two trailing '=' padding characters
// (same charset check as studio-client local-file.mjs BASE64_RE).
const BASE64_RE = /^[A-Za-z0-9+/]*={0,2}$/;

// Flat `/assets/<file>` references (the importer never emits subdirectories).
// `%` is tolerated so percent-encoded URLs match; optional `?query`/`#fragment`
// suffixes are preserved verbatim and never part of the rewritten path.
const ASSET_PATH_CLASS = 'A-Za-z0-9._%\\-';

// srcset/imagesrcset value stripper: drops the attribute only when at least one
// candidate URL resolves to an imported asset. Uses the same URL charset and
// lookup as the src/href rewriter below so a srcset is never removed while its
// img src rewrite would fail (BUILDER-4).
const SRCSET_ATTR_RE = /\s(?:srcset|imagesrcset)=(["'])([^"']*)\1/gi;
const SRCSET_URL_RE = new RegExp(String.raw`\/?assets\/[${ASSET_PATH_CLASS}]+`, 'g');

// src/href inliner: rewrites only the path portion of `/assets/<file>`
// references, preserving any trailing ?query/#fragment suffix.
const SRC_HREF_ASSET_RE = new RegExp(
  String.raw`(src|href)=("|')\/?(assets\/[${ASSET_PATH_CLASS}]+)((?:[?#][^"']*)?)\2`,
  'gi',
);

/**
 * Build the `/assets/<file>` → asset payload lookup map from importer output.
 *
 * BUILDER-5 (fail closed): entries are accepted only when `content_type`
 * matches the raster allowlist and `bytes_base64` is well-formed base64;
 * non-conforming entries are skipped and reported via the optional `onSkip`
 * callback (asset, reason) so callers can surface a diagnostic. Entries that
 * lack src/file/content_type/bytes_base64 are skipped silently, as before.
 *
 * BUILDER-4: each entry is additionally indexed under its decoded spelling
 * (when that differs) so percent-encoded and raw references to the same asset
 * agree regardless of which side is encoded. Distinct sources that decode to
 * the same key are last-wins, mirroring the raw-key behavior.
 */
export function buildAssetMap(assets = [], { onSkip } = {}) {
  const map = new Map();
  for (const a of assets || []) {
    const srcPath = a?.src || (a?.file ? `/${a.file.replace(/^\/+/, '')}` : null);
    if (!srcPath || !a.content_type || !a.bytes_base64) continue;
    const badType = !IMAGE_CONTENT_TYPE_RE.test(a.content_type);
    const badBytes = !BASE64_RE.test(a.bytes_base64);
    if (badType || badBytes) {
      onSkip?.(a, badType && badBytes ? 'content_type+bytes_base64' : badType ? 'content_type' : 'bytes_base64');
      continue;
    }
    const key = srcPath.startsWith('/') ? srcPath : `/${srcPath}`;
    map.set(key, a);
    const decodedKey = safeDecodeURIComponent(key);
    if (decodedKey !== key) map.set(decodedKey, a);
  }
  return map;
}

function safeDecodeURIComponent(value) {
  try {
    return decodeURIComponent(value);
  } catch {
    // Malformed percent-encoding: keep the raw form.
    return value;
  }
}

/**
 * Resolve an asset reference against the map, tolerating a leading slash,
 * compiler responsive variants (`/assets/<stem>-<N>w.<ext>`), and
 * percent-encoded URLs (BUILDER-4): both the raw and decoded reference forms
 * are tried so encoded and raw spellings of the same path agree.
 */
export function lookupImportedAsset(assetMap, rel) {
  // Tolerate a leading slash on `rel` (internal callers strip it, but direct
  // lookups should agree either way).
  const key = rel.startsWith('/') ? rel : `/${rel}`;
  const candidates = [key];
  const decoded = safeDecodeURIComponent(key);
  if (decoded !== key) candidates.push(decoded);
  for (const candidate of candidates) {
    const exact = assetMap.get(candidate);
    if (exact) return exact;
    const variant = candidate.match(/^(.+)-\d+w(\.[A-Za-z0-9]+)$/);
    if (variant) {
      const base = assetMap.get(`${variant[1]}${variant[2]}`);
      if (base) return base;
    }
  }
  return null;
}

/**
 * Inline every imported `/assets/...` reference in `html` as a data: URI.
 * Idempotent: rewritten `data:` values never re-match the src/href regex, and
 * srcset candidates and src share one matching rule (BUILDER-4).
 */
export function rewriteHtmlWithAssetMap(html, assetMap) {
  if (typeof html !== 'string' || !html || !assetMap || assetMap.size === 0) return html;
  return html
    .replace(SRCSET_ATTR_RE, (full, _quote, value) => {
      const urls = value.match(SRCSET_URL_RE) || [];
      const imported = urls.some((u) => lookupImportedAsset(assetMap, u.replace(/^\//, '')));
      return imported ? '' : full;
    })
    .replace(SRC_HREF_ASSET_RE, (full, attr, quote, rel, suffix = '') => {
      const entry = lookupImportedAsset(assetMap, rel);
      if (!entry) return full;
      // The ?query/#fragment suffix stays inside the attribute quotes.
      return `${attr}=${quote}data:${entry.content_type};base64,${entry.bytes_base64}${suffix}${quote}`;
    });
}

/** Rewrite a rendered preview snapshot's body HTML for the isolated canvas. */
export function rewriteSnapshotForCanvas(snap, assetMap) {
  if (!snap || !assetMap || assetMap.size === 0) return snap;
  return {
    ...snap,
    body_html: rewriteHtmlWithAssetMap(snap.body_html, assetMap),
  };
}

/** Rewrite a preview delta (full body and updated sections) for the canvas. */
export function rewriteDeltaForCanvas(delta, assetMap) {
  if (!delta || !assetMap || assetMap.size === 0) return delta;
  return {
    ...delta,
    full_body_html: delta.full_body_html
      ? rewriteHtmlWithAssetMap(delta.full_body_html, assetMap)
      : delta.full_body_html,
    updated_sections: Array.isArray(delta.updated_sections)
      ? delta.updated_sections.map((sec) => ({
          ...sec,
          html: rewriteHtmlWithAssetMap(sec.html, assetMap),
        }))
      : delta.updated_sections,
  };
}