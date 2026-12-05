# Static Site Import (`v0.4.0`)

Solo Website System (`v0.4.0`, `#83`–`#88`) imports built static HTML, bounded session-only local CSS references, and allowlisted raster images from a **local folder** or **ZIP archive** into an editable, native Solo IR project with a migration report and side-by-side **Original reference** / **Editable Solo draft** review. Everything executes offline in Rust (`crates/sws-import` and `crates/sws-wasm`) — no Studio account, server upload, package install, or remote fetch is required.

---

## 1. Shared Normalized Contract (`crates/sws-import`)

Both the native CLI (`solo import`) and the browser Builder (`sws-wasm` -> `StudioEngine.importStaticFiles` / `StudioEngine.importStaticZip`) run the exact same bounded Rust crate (`crates/sws-import`):

1. **Normalized Input (`input.rs`, `zip.rs`, `fs_io.rs`)**:
   - Unwraps a single top-level wrapper directory automatically so equivalent folders and ZIP archives produce **byte-identical** `site.ir.json`, `assets-manifest.json`, and copied `assets/<id>.<ext>` files.
   - Rejects unsafe relative paths (`..`, leading `/` or `\`, Windows drive letters, NUL bytes, control chars), symlinks (`fs::symlink_metadata` + POSIX ZIP `0o120000`), duplicate paths, and case-insensitive path collisions (`path_case_collision`).
   - Enforces hard complexity caps (`ImportLimits::default()`):
     - Compressed ZIP archive: `20 MiB` (`max_archive_bytes`)
     - File count: `500` (`max_file_count`)
     - Relative path depth: `12` segments (`max_path_depth`), `256` bytes max
     - Single file size: `2 MiB` (`max_file_bytes`); single HTML page: `1 MiB` (`max_html_bytes`)
     - Aggregate session-only reference CSS: `256 KiB` (`max_css_bytes`)
     - Expanded payload total: `50 MiB` (`max_total_expanded_bytes`)
     - Zip-bomb compression ratio cap: `100x` for entries `> 4 KiB` (`max_compression_ratio`); rejects encrypted ZIP entries and CRC-32 mismatches
     - HTML page cap: `20` pages (`max_pages`, aligned with Solo's cardless envelope)

2. **Supported HTML, Routes & Links (`html.rs`, `routes.rs`, `convert.rs`)**:
   - Parses a bounded HTML5 subset (`MAX_DOM_NODES = 20_000`, `MAX_DOM_DEPTH = 96`) in pure Rust with permissive licensing (`MIT OR Apache-2.0`).
   - Preserves semantic landmarks (`header`, `nav`, `main`, `footer`, `section`, `article`, `aside`), headings (`h1`–`h6`), paragraphs, inline emphasis (`strong`, `em`, `code`, `small`), lists (`ul`, `ol`, `li`), links, tables/quotes, and `<title>`, `<meta name="description">`, and `lang`.
   - Normalizes filenames to canonical Solo routes (`index.html` -> `/`, `about.html` or `about/index.html` -> `/about`, `404.html` -> `is_not_found: true`), tracks `url_changed`, and rewrites internal links and `#fragment` anchors against discovered targets.
   - **Blocks route collisions** (`route_collision`) instead of silently overwriting a winner.
   - **Zero source CSS or raw HTML leakage** into publishable output: native IR nodes use Solo theme tokens, and existing source `<script>`, inline `on*` handlers, `<style>`, `<form>` elements, and unknown embeds are stripped with clear diagnostics (`form_omitted_rebuild_manually`, etc.) rather than guessing component or form behavior.
   - **Accessibility integrity**: repairs structural landmark/heading order where safe, never invents missing `alt` text (emits `missing_image_alt` warning at import time while `sws-compiler`'s `img_missing_alt` blocks publish until the author fills in `alt`).

3. **Portable Raster Asset Pipeline (`assets.rs`, `crates/sws-cli/src/media.rs`)**:
   - Allowlists strictly **PNG, JPEG, WebP, and GIF** determined by **magic-byte inspection** (`sws-assets::validate::sniff`), never trusting filename extensions.
   - Extracts pixel dimensions (`width`, `height`) and computes `sha256` digests, emitting `assets-manifest.json` (`sws-asset-manifest-v1`) and deterministic `assets/<id>.<ext>` files whose bytes are preserved identically across Builder save/reopen, `solo build`, and `solo export --verify`.
   - Omits SVG (`image/svg+xml`), fonts, video/audio, remote `http(s)://` media URLs, and `data:` URIs with explicit non-blocking warnings (`unsupported_asset_format`, `remote_asset_omitted`, etc.).
   - Enforces cardless per-file (`1 MiB`) and total-site (`50 MiB`) bounds.

---

## 2. Standalone CLI & Atomic Project Staging

```sh
# Import a local folder or ZIP archive into a new atomic Solo project directory
solo import ./old-static-site ./my-solo-project
solo import ./old-static-site.zip ./my-solo-project --json

# Dry-run route, asset, and diagnostics inspection without writing files
solo import ./old-static-site --dry-run

# After editing my-solo-project/site.ir.json (and adding any missing alt text), delete the source and export:
rm -rf ./old-static-site
solo build ./my-solo-project/site.ir.json ./dist
solo export ./my-solo-project/site.ir.json ./export-out --static --verify
```

`write_imported_project_atomic` stages `site.ir.json`, `assets-manifest.json`, `import-report.json`, and verified `assets/*` into a temporary sibling directory, verifies editable IR and asset SHA-256 digests, and atomically renames into place so failed imports leave zero partial output.

**Adding assets after import:** `solo build`/`solo export` verify every referenced asset against `assets-manifest.json` and fail closed when the manifest exists but lacks an entry for an asset. If you add a new image to `my-solo-project/assets/` and reference it from `site.ir.json` (directly or via `solo edit apply` `upsert_media_asset`), register it in `assets-manifest.json` first — an entry with `id`, `src`, `file`, `content_type`, `sha256` (of the actual file bytes), `bytes`, `width`, `height`, `source_paths` — and bump `total_bytes` by the new file size. Imported projects always ship a manifest; projects without one keep the historical unverified (opt-in) behavior.

---

## 3. Standalone Builder Review & Inert Reference Preview (`#87`)

In the offline Preact + Signals Builder (`apps/builder`), clicking **Import static site** opens `ImportReviewPanel`:

- **Original reference (left)**: Renders untrusted HTML + session-only bounded local CSS + `data:` inlined allowlisted rasters inside `<iframe id="sws-import-reference-frame" sandbox="" referrerpolicy="no-referrer">` with hardened `INERT_REFERENCE_CSP` (`default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'`) embedded as a `<meta http-equiv="Content-Security-Policy">` tag. The `import-reference` profile (`crates/sws-security/profiles/import-reference.headers`) is the checked-in contract copy of that CSP plus `frame-ancestors 'none'`; no Worker emits it today because the frame is client-side, and `sandbox=""` is strictly stronger than any header set. Scripts cannot execute, forms cannot submit, links cannot navigate out, and zero external requests occur.
- **Editable Solo draft (right)**: Compiles the converted Solo IR draft offline via `sws-wasm` (`WasmEditingSession::render_preview_page`) with copied rasters resolved in preview memory only.
- **Blocking vs Warning separation**: Blocking errors (such as route collisions, traversal attempts, oversized/corrupted ZIPs, or exceeded page/file limits) disable **Open in Builder** and **Save new project**, while publish-readiness warnings (such as missing `alt` text or omitted SVGs/forms) remain editable in the Builder without blocking draft creation.
- **Portable Local Project (`sws-local-project-v1`)**: Saving an imported project in the browser either writes `site.ir.json`, `assets-manifest.json`, and `assets/*` via directory picker or downloads a self-contained JSON bundle (`sws-local-project-v1`) with Web Crypto SHA-256 verification on reopen — surviving complete deletion of the original folder/ZIP.
