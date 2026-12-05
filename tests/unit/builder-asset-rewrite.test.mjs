// Unit tests for the extracted pure asset-rewrite helpers (v0.4.1 builder-ui
// cluster: BUILDER-4 query/fragment/percent-encoded URLs + srcset/src
// consistency, BUILDER-5 fail-closed asset validation).
import test from 'node:test';
import assert from 'node:assert/strict';

import {
  buildAssetMap,
  lookupImportedAsset,
  rewriteDeltaForCanvas,
  rewriteHtmlWithAssetMap,
  rewriteSnapshotForCanvas,
} from '../../apps/builder/src/asset-rewrite.mjs';

function pngAsset(overrides = {}) {
  return {
    id: 'asset-1',
    src: '/assets/loaf.png',
    file: 'assets/loaf.png',
    content_type: 'image/png',
    sha256: 'abc',
    bytes: 4,
    width: 1,
    height: 1,
    source_paths: ['images/loaf.png'],
    bytes_base64: 'iVBORw0KGgo=',
    ...overrides,
  };
}

// ---------------------------------------------------------------------------
// buildAssetMap — BUILDER-5 fail-closed validation
// ---------------------------------------------------------------------------

test('buildAssetMap accepts every allowlisted raster content type case-insensitively', () => {
  const assets = ['image/png', 'image/jpeg', 'image/webp', 'image/gif', 'image/avif', 'image/PNG', 'Image/JPEG'].map(
    (type, i) => pngAsset({ id: `a-${i}`, src: `/assets/img-${i}.bin`, content_type: type }),
  );
  const map = buildAssetMap(assets);
  assert.equal(map.size, 7);
  assert.ok(map.has('/assets/img-0.bin'));
  assert.ok(map.has('/assets/img-6.bin'));
});

test('buildAssetMap keys entries with a leading slash and falls back to file', () => {
  const map = buildAssetMap([
    pngAsset({ src: 'assets/rel.png', file: 'ignored.png' }),
    pngAsset({ id: 'a-2', src: null, file: '/assets/from-file.png' }),
  ]);
  assert.ok(map.has('/assets/rel.png'));
  assert.ok(map.has('/assets/from-file.png'));
});

test('buildAssetMap rejects hostile content_type values (fail closed)', () => {
  const hostile = [
    'image/svg+xml',
    'text/html',
    'application/x-httpd-php',
    'image/png;base64,iVBORw0KGgo=',
    'image/png ',
    'image/png\n',
    'image/x-png',
  ];
  const skipped = [];
  const map = buildAssetMap(
    hostile.map((type, i) => pngAsset({ id: `h-${i}`, src: `/assets/h-${i}.png`, content_type: type })),
    { onSkip: (asset, reason) => skipped.push({ id: asset.id, reason }) },
  );
  assert.equal(map.size, 0);
  assert.equal(skipped.length, hostile.length);
  for (const s of skipped) {
    assert.equal(s.reason, 'content_type');
  }
});

test('buildAssetMap rejects hostile bytes_base64 payloads (fail closed)', () => {
  const hostile = [
    '<script>alert(1)</script>',
    'data:text/html;base64,PHN2Zz4=',
    'QQ==\nQQ==',
    'A==B',
    '====',
  ];
  const skipped = [];
  const map = buildAssetMap(
    [
      ...hostile.map((b64, i) => pngAsset({ id: `b-${i}`, src: `/assets/b-${i}.png`, bytes_base64: b64 })),
      pngAsset({ id: 'ok', src: '/assets/ok.png' }),
    ],
    { onSkip: (asset, reason) => skipped.push({ id: asset.id, reason }) },
  );
  assert.equal(map.size, 1);
  assert.ok(map.has('/assets/ok.png'));
  assert.equal(skipped.length, 5);
  for (const s of skipped) {
    assert.equal(s.reason, 'bytes_base64');
  }
});

test('buildAssetMap reports both failures and skips field-less entries silently', () => {
  const skipped = [];
  const map = buildAssetMap(
    [
      pngAsset({ id: 'both', src: '/assets/both.png', content_type: 'image/svg+xml', bytes_base64: '<x' }),
      pngAsset({ id: 'no-src', src: null, file: null }),
      pngAsset({ id: 'no-type', src: '/assets/no-type.png', content_type: null }),
      pngAsset({ id: 'no-bytes', src: '/assets/no-bytes.png', bytes_base64: '' }),
      null,
      undefined,
    ],
    { onSkip: (asset, reason) => skipped.push({ id: asset.id, reason }) },
  );
  assert.equal(map.size, 0);
  // Only the hostile-conforming entry is reported; incomplete entries stay silent.
  assert.deepEqual(skipped, [{ id: 'both', reason: 'content_type+bytes_base64' }]);
});

test('buildAssetMap tolerates null/undefined asset lists', () => {
  assert.equal(buildAssetMap().size, 0);
  assert.equal(buildAssetMap(null).size, 0);
  assert.equal(buildAssetMap([]).size, 0);
});

// ---------------------------------------------------------------------------
// lookupImportedAsset — BUILDER-4 percent-encoded + variant resolution
// ---------------------------------------------------------------------------

test('lookupImportedAsset resolves exact keys with or without a leading slash', () => {
  const map = buildAssetMap([pngAsset()]);
  assert.equal(lookupImportedAsset(map, 'assets/loaf.png')?.id, 'asset-1');
  assert.equal(lookupImportedAsset(map, '/assets/loaf.png')?.id, 'asset-1');
  assert.equal(lookupImportedAsset(map, 'assets/missing.png'), null);
});

test('lookupImportedAsset resolves compiler responsive variants to the original bytes', () => {
  const map = buildAssetMap([pngAsset()]);
  assert.equal(lookupImportedAsset(map, 'assets/loaf-800w.png')?.id, 'asset-1');
  assert.equal(lookupImportedAsset(map, 'assets/loaf-1200w.webp'), null);
});

test('lookupImportedAsset agrees on percent-encoded and raw spellings of the same path', () => {
  // Encoded map key + encoded reference: exact match.
  const encodedKey = buildAssetMap([pngAsset({ src: '/assets/my%20image.png' })]);
  assert.ok(lookupImportedAsset(encodedKey, 'assets/my%20image.png'));
  // Encoded map key + raw (decoded) reference: the decoded key index matches.
  assert.ok(lookupImportedAsset(encodedKey, 'assets/my image.png'));
  // Raw map key + encoded reference: the decoded reference candidate matches.
  const rawKey = buildAssetMap([pngAsset({ src: '/assets/my image.png' })]);
  assert.ok(lookupImportedAsset(rawKey, 'assets/my%20image.png'));
  // Raw map key + raw reference: exact match.
  assert.ok(lookupImportedAsset(rawKey, 'assets/my image.png'));
});

test('lookupImportedAsset never throws on malformed percent-encoding', () => {
  const map = buildAssetMap([pngAsset()]);
  assert.equal(lookupImportedAsset(map, 'assets/%zz.png'), null);
  assert.equal(lookupImportedAsset(map, 'assets/%E0%A4'), null);
});

test('lookupImportedAsset resolves encoded variants', () => {
  const map = buildAssetMap([pngAsset({ src: '/assets/my%20image.png' })]);
  assert.ok(lookupImportedAsset(map, 'assets/my%20image-800w.png'));
});

// ---------------------------------------------------------------------------
// rewriteHtmlWithAssetMap — BUILDER-4 query/fragment + srcset consistency
// ---------------------------------------------------------------------------

test('rewriteHtmlWithAssetMap inlines src and href data URIs', () => {
  const map = buildAssetMap([pngAsset()]);
  const html = '<img src="/assets/loaf.png" alt="loaf"><a href="/assets/loaf.png">dl</a>';
  const out = rewriteHtmlWithAssetMap(html, map);
  assert.ok(out.includes('src="data:image/png;base64,iVBORw0KGgo="'));
  assert.ok(out.includes('href="data:image/png;base64,iVBORw0KGgo="'));
  assert.ok(!out.includes('/assets/loaf.png'));
});

test('rewriteHtmlWithAssetMap tolerates a missing leading slash', () => {
  const map = buildAssetMap([pngAsset()]);
  const out = rewriteHtmlWithAssetMap('<img src="assets/loaf.png">', map);
  assert.ok(out.includes('src="data:image/png;base64,iVBORw0KGgo="'));
});

test('rewriteHtmlWithAssetMap rewrites only the path and preserves ?query/#fragment (BUILDER-4)', () => {
  const map = buildAssetMap([pngAsset()]);
  const out = rewriteHtmlWithAssetMap(
    '<img src="/assets/loaf.png?v=2"><img src="/assets/loaf.png#top"><img src="/assets/loaf.png?v=2#top">',
    map,
  );
  assert.ok(out.includes('src="data:image/png;base64,iVBORw0KGgo=?v=2"'));
  assert.ok(out.includes('src="data:image/png;base64,iVBORw0KGgo=#top"'));
  assert.ok(out.includes('src="data:image/png;base64,iVBORw0KGgo=?v=2#top"'));
});

test('rewriteHtmlWithAssetMap rewrites percent-encoded references (BUILDER-4)', () => {
  const map = buildAssetMap([pngAsset({ src: '/assets/my%20image.png' })]);
  const out = rewriteHtmlWithAssetMap('<img src="/assets/my%20image.png?v=1">', map);
  assert.ok(out.includes('src="data:image/png;base64,iVBORw0KGgo=?v=1"'));
});

test('rewriteHtmlWithAssetMap leaves non-imported assets and unquoted attributes untouched', () => {
  const map = buildAssetMap([pngAsset()]);
  const html = '<img src="/assets/other.png"><img src=/assets/loaf.png>';
  const out = rewriteHtmlWithAssetMap(html, map);
  assert.equal(out, html);
});

test('rewriteHtmlWithAssetMap strips srcset only when a candidate is imported', () => {
  const map = buildAssetMap([pngAsset()]);
  const stripped = rewriteHtmlWithAssetMap(
    '<img src="/assets/loaf.png" srcset="/assets/loaf-800w.png 800w, /assets/loaf-1200w.png 1200w">',
    map,
  );
  assert.ok(!stripped.includes('srcset'), `srcset should be stripped: ${stripped}`);
  const kept = rewriteHtmlWithAssetMap(
    '<img src="/assets/other.png" srcset="/assets/other-800w.png 800w">',
    map,
  );
  assert.ok(kept.includes('srcset="/assets/other-800w.png 800w"'), 'non-imported srcset kept');
});

test('a srcset is never removed while its src rewrite fails (BUILDER-4 consistency)', () => {
  const map = buildAssetMap([pngAsset()]);
  // Old regex failed to rewrite src="/assets/loaf.png?v=1" while still
  // stripping the srcset — leaving a broken image. Both must now succeed.
  const html = '<img src="/assets/loaf.png?v=1" srcset="/assets/loaf.png 1x">';
  const out = rewriteHtmlWithAssetMap(html, map);
  assert.ok(!out.includes('srcset'), 'srcset stripped');
  assert.ok(
    out.includes('src="data:image/png;base64,iVBORw0KGgo=?v=1"'),
    `src rewritten with query preserved: ${out}`,
  );
});

test('rewriteHtmlWithAssetMap is idempotent and never re-matches data: URIs', () => {
  const map = buildAssetMap([pngAsset()]);
  const once = rewriteHtmlWithAssetMap('<img src="/assets/loaf.png" srcset="/assets/loaf.png 1x">', map);
  const twice = rewriteHtmlWithAssetMap(once, map);
  assert.equal(twice, once);
  // A pre-existing data: URI is never touched, even when the base64 payload
  // contains the literal substring "assets/" (the base64 alphabet includes /).
  const tricky = buildAssetMap([pngAsset({ bytes_base64: 'Xassets/Y2F0' })]);
  const html = '<img src="data:image/png;base64,untouched">';
  assert.equal(rewriteHtmlWithAssetMap(html, tricky), html);
  const inlined = rewriteHtmlWithAssetMap('<img src="/assets/loaf.png">', tricky);
  assert.ok(inlined.includes('src="data:image/png;base64,Xassets/Y2F0"'));
  assert.equal(rewriteHtmlWithAssetMap(inlined, tricky), inlined);
});

test('rewriteHtmlWithAssetMap passes through empty maps and non-strings', () => {
  assert.equal(rewriteHtmlWithAssetMap('<img src="/assets/loaf.png">', new Map()), '<img src="/assets/loaf.png">');
  assert.equal(rewriteHtmlWithAssetMap(null, buildAssetMap([pngAsset()])), null);
  assert.equal(rewriteHtmlWithAssetMap('', buildAssetMap([pngAsset()])), '');
});

// ---------------------------------------------------------------------------
// rewriteSnapshotForCanvas / rewriteDeltaForCanvas
// ---------------------------------------------------------------------------

test('snapshot/delta rewrites are identity for null or empty asset maps', () => {
  const snap = { body_html: '<img src="/assets/loaf.png">' };
  assert.equal(rewriteSnapshotForCanvas(null, buildAssetMap([pngAsset()])), null);
  assert.equal(rewriteSnapshotForCanvas(snap, new Map()), snap);
  const delta = { full_body_html: '<img src="/assets/loaf.png">' };
  assert.equal(rewriteDeltaForCanvas(null, buildAssetMap([pngAsset()])), null);
  assert.equal(rewriteDeltaForCanvas(delta, new Map()), delta);
});

test('rewriteSnapshotForCanvas rewrites only body_html', () => {
  const map = buildAssetMap([pngAsset()]);
  const snap = { page_id: 'index', title: 'T', body_html: '<img src="/assets/loaf.png">', token_css: 'x' };
  const out = rewriteSnapshotForCanvas(snap, map);
  assert.notEqual(out, snap);
  assert.ok(out.body_html.includes('data:image/png;base64,'));
  assert.equal(out.title, 'T');
  assert.equal(out.token_css, 'x');
});

test('rewriteDeltaForCanvas rewrites full body and updated sections', () => {
  const map = buildAssetMap([pngAsset()]);
  const delta = {
    kind: 'sections',
    page_id: 'index',
    full_body_html: '<img src="/assets/loaf.png">',
    updated_sections: [{ uid: 'sec-1', html: '<img src="/assets/loaf.png">' }],
    recompiled_section_count: 1,
  };
  const out = rewriteDeltaForCanvas(delta, map);
  assert.ok(out.full_body_html.includes('data:image/png;base64,'));
  assert.ok(out.updated_sections[0].html.includes('data:image/png;base64,'));
  assert.equal(out.updated_sections[0].uid, 'sec-1');
  assert.equal(out.recompiled_section_count, 1);
  // Non-array updated_sections pass through untouched.
  const passthrough = rewriteDeltaForCanvas({ kind: 'tokens_only', updated_sections: null }, map);
  assert.equal(passthrough.updated_sections, null);
});