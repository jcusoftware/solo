# Downloadable Verified Export & User-Controlled GitOps (`#79`, `#80`, `#191`)

Solo supports Git-first standalone deployments without giving Studio GitHub OAuth write tokens, opening automated pull requests, or triggering `repository_dispatch`. Production publishing remains tag-gated and human-controlled.

## 1. Local Export & Verification (`solo export --verify`)

Export a self-contained bundle from any `SiteDocument` (`site.ir.json`) or vertical manifest (`venue.json`):

```sh
# Stateful Worker + Static Assets + D1 export (when forms or /api/* handlers are present)
solo export venue.json dist --verify --hooks --ci github

# Form-free static-assets-only Wrangler export (no Cargo, worker-build, or D1 needed)
solo export site.ir.json dist --static --verify --hooks --ci github
```

Every verified export writes:

- `public/` — deterministic static HTML, CSS, `sitemap.xml`, `robots.txt`, and Cloudflare `_headers` (`SECURITY_HEADERS`), with zero preview instrumentation (`data-sws-uid` / `data-sws-section`).
- `site.ir.json` — canonical, unbaked `SiteDocument` IR that can be re-imported cleanly into CLI, MCP, or Builder.
- `solo-export.lock.json` — version lock (`sws-export-lock-v1`), `ir_sha256`, toolchain pin (`1.100.0`, `worker-build 0.9.0`), license (`MIT OR Apache-2.0`), and per-file SHA-256 digests.
- `wrangler.jsonc` (+ `Cargo.toml`, `src/lib.rs`, `migrations/0001_init.sql` in Worker mode).
- Optional `--hooks` (`.gitignore`, non-blocking `.githooks/pre-commit`) and `--ci github` (`.github/workflows/deploy.yml` with pinned SHA-256-verified `solo` CLI binary and fail-closed `CLOUDFLARE_API_TOKEN`).

`solo export --verify` enforces:

1. Header parity between `public/_headers` (plus embedded `src/lib.rs` headers in Worker mode) and `sws-security::SECURITY_HEADERS`.
2. Static accessibility/compiler checks (`solo check`), clean landmark structure, and zero preview instrumentation.
3. Lossless IR round-trip and SHA-256 lock parity across emitted `public/` assets.
4. Permissive `MIT OR Apache-2.0` crate license and clean `cargo check --target wasm32-unknown-unknown` in Worker mode.

## 2. Downloading Verified Studio Publish Artifacts (`#80`)

When a publish job reaches phase `ready` in Studio (`GET /api/sites/{ws}/{site}/publish/{job_id}`), the response advertises `artifact_download_url`:

```text
GET /api/sites/{workspace_id}/{site_id}/publish/{job_id}/artifact
```

The Studio Worker re-verifies every chunk against the stored `manifest_sha256` before streaming the revision-pinned `SWSBNDL1` archive with `X-SWS-Revision-Id`, `X-SWS-Manifest-Sha256`, and `Content-Disposition: attachment`.

Unpack and verify the downloaded archive locally or in your own CI pipeline with zero GitHub integration required:

```sh
solo export --from-bundle hearth-rev-42.swsbndl ./gitops-out --verify
```

This extracts `public/`, `public/_headers`, `worker/`, and `solo-export.lock.json`, checks `SECURITY_HEADERS` parity, and confirms zero preview instrumentation before your team commits the verified artifact or cuts a signed release tag.
