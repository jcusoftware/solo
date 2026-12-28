# Changelog

All notable changes to Solo Website System (SWS) will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.8.0] - 2026-12-28

### Added

- **Core Bookings, Resource Calendars & Encrypted Sync (`#146`–`#148`)**:
  - Promoted scheduling from `packs/hospitality` into tenant-agnostic core IR (`SiteBookingsConfig`, `BookingResourceDef`, `BookingServiceDef`, `BookingWindow`, `BookingDepositConfig`, `BookingReminderConfig`, `Command::SetBookingsConfig` with `Value`-backed serde to preserve browser Wasm budget), compiler (`sws-compiler::bookings` + `booking-client.js`), and codegen (`@solo-website-system/ir-types`).
  - Multi-resource and staff calendars (`GET /api/bookings/resources`, `resource_id`/`service_id`/`party_size` parameters, explicit IANA timezone & DST handling, blackout windows, capacity filtering, and `(tenant_slug, resource_id)`-scoped D1 overlap triggers in `migrations/0014_bookings_resources.sql`).
  - Feature-gated pure-Rust AES-256-GCM + HKDF-SHA256 credential sealing (`sws-security::seal`, AAD `(tenant_slug, provider, resource_id)`, `Zeroizing` plaintext), minimal Google Calendar/Zoom OAuth scope enforcement, generic booking event summaries, and retryable `booking_sync_jobs` (`migrations/0015_booking_sync.sql`).
  - Studio bookings management, resources, blackouts, encrypted provider credential metadata (`GET` never exposes secrets), sync-failure visibility/retry, and `#65` RBAC (`sws-worker-studio`, `migrations/0020_bookings.sql`, `migrations/0021_booking_integrations.sql`).
- **Paid Deposits, Reminders & Hospitality Reservations (`#149`–`#151`)**:
  - Hosted Stripe Checkout & PayPal Orders v2 deposits (`migrations/0016_booking_payments.sql`, `202 Accepted` redirect flow, expiring `held` slots released before listing/insert and on Cron ticks, verified webhook reconciliation for confirmation, expiry, late payment `uncertain` review, and refunds).
  - Transactional booking reminders via BYO Resend (`migrations/0017_booking_reminders.sql`, idempotent scheduling, signed `POST /api/bookings/cancel`, signed `GET /api/bookings/reminders/unsubscribe`, CAN-SPAM suppression respecting `newsletter_subscribers.status = 'unsubscribed'`, and outbound webhook payloads for BYO SMS bridges).
  - Hospitality `integrations.reservation_embed` (zero-JS outbound link + accessible `click_to_load` `<details>` disclosure without weakening CSP) and `scheduling.table_booking` mapped onto core `BookingResourceKind::Table` (`/reserve`, unchanged VA ABC lint).
  - Post-launch reference guide (`docs/BOOKINGS.md`) and BYO SMS webhook guide (`docs/INTEGRATIONS_CHAT_REVIEWS_SOCIAL.md`).

### Changed

- **Browser Wasm bundle optimization**: Converted `hospitality_data_schema`, `hospitality_ui_sections`, `hospitality_ui_hints`, `BASE_STYLES`, and `sws-compiler::bookings` style/marker emission to avoid macro/deserializer bloat, keeping `sws-wasm (default)` at ~538 KiB gz and `sws-wasm (pack-hospitality)` under the 600 KiB gz budget.

## [0.7.0] - 2026-12-28

### Added

- **Visitor Identity & Catalog (`#128`–`#131`)**:
  - Shared OAuth-only visitor identity layer (`github`, `google`, `oidc`, PKCE S256, zero passwords, tenant-isolated `__Host-sws_visitor` 14d / `__Host-sws_visitor_oauth` 10m cookies) with opt-in BYO Resend magic links (`VISITOR_MAGIC_LINK_ENABLED`, Turnstile + `VISITOR_AUTH_LIMIT`, single-use hashed tokens, non-enumerating `202 Accepted`) in `sws-worker-site` (`migrations/0007_visitor_identity.sql`, `docs/VISITOR_AUTH_SETUP.md`).
  - Product catalog with variants via `CollectionKind::Products`, `CommerceConfig`, `Command::SetCommerceConfig`, compiled `/shop`, `/shop/{slug}`, `/account/sign-in`, `commerce-catalog.json`, `Product`/`Offer`/`AggregateOffer` JSON-LD, and WCAG 2.5.8 44×44px target sizes (`sws-ir`, `sws-codegen`, `sws-compiler`, `@solo-website-system/ir-types`).
  - Claim-first TOCTOU-hardened atomic inventory tracking and adjustment endpoints across `sws-worker-site` (`migrations/0008_inventory.sql`) and `sws-worker-studio` (`migrations/0016_commerce_inventory.sql`).
- **Cart, Payments & Fulfilment (`#132`–`#138`)**:
  - Zero-JS server-rendered cart (`GET /api/cart`, `/cart`) with Turnstile-exempt non-PII `/api/cart/*` mutations, progressive-enhancement `cart.js`, and authoritative server-side pricing (`migrations/0009_cart_and_orders.sql`).
  - `PaymentProvider` trait with hosted Stripe Checkout (`2025-06-30.basil`, HMAC-SHA256 webhook verification) and PayPal Orders v2 (CSP-safe `200 OK` HTML handoff, webhook verification), enforcing strict test/sandbox vs. live key separation.
  - Manual regional basis-point tax rules (`COMMERCE_TAX_RATES_JSON`) with optional Stripe Tax (`COMMERCE_STRIPE_TAX_ENABLED`), plus flat, weight-based, free-over, and zone-based shipping (`COMMERCE_SHIPPING_ZONES_JSON`, free for digital-only carts).
  - Percentage/fixed/free-shipping discount codes and append-only gift card ledger (`BEFORE UPDATE`/`DELETE` triggers, atomic redemption, `COMMERCE_CODE_LIMIT`) across `sws-worker-site` (`migrations/0010_discounts_and_gift_cards.sql`) and `sws-worker-studio` (`migrations/0017_commerce_promotions.sql`).
  - Signed, expiring, download-capped digital fulfilment served from private R2 `DIGITAL_ASSETS` (`migrations/0011_digital_fulfilment.sql`).
- **Orders, Subscriptions & Commerce Growth (`#139`–`#145`)**:
  - Studio orders dashboard (JSON + WCAG 2.2 AA HTML), fulfilment transitions, provider refunds with webhook reconciliation, and append-only audit trail (`migrations/0018_orders_dashboard.sql`).
  - Stripe Billing subscriptions and self-serve Customer Portal (`migrations/0012_subscriptions.sql`).
  - Authoritative server-side multi-currency pricing (`GET /api/commerce/currencies`) with locale-aware zero-decimal formatting.
  - Tenant- and visitor-scoped customer order history (`GET /api/account/orders[/{id}]`) preserving guest checkout.
  - Consent-gated, frequency-capped abandoned-cart recovery with signed CAN-SPAM unsubscribe suppression.
  - Turnstile-protected moderated product reviews defaulting to `pending`, with `verified_buyer` flags and approved-only `Review`/`AggregateRating` JSON-LD (`migrations/0013_product_reviews.sql`, Studio `migrations/0019_review_moderation.sql`).
  - Deterministic publish-time `feeds/google-merchant.xml` and `feeds/meta-catalog.csv` feeds, plus aggregate zero-PII Studio sales reports (`reports/sales.{csv,json}`) with spreadsheet formula-injection neutralization.
  - Post-launch commerce and visitor identity guides (`docs/COMMERCE.md`, `docs/VISITOR_AUTH_SETUP.md`).

## [0.6.0] - 2026-12-27

### Added

- **Inbox, Contacts & Outbound Webhooks (`#117`–`#119`, PR #211)**:
  - Tenant-scoped submissions inbox with accessible HTML views, exports, and log redaction in `sws-worker-studio` (`migrations/0010_inbox.sql`).
  - Contact directory and subscription/unsubscribe management (`migrations/0011_contacts.sql`).
  - Signed outbound webhooks (`X-Sws-Signature` HMAC-SHA256 with replay protection), SSRF guards, and Cron-driven retries (`migrations/0012_webhooks.sql`, `docs/WEBHOOKS.md`).
- **Analytics, Consent & SEO Checklist (`#120`–`#123`, PR #212)**:
  - Cookie-free analytics configuration and PII-free conversion aggregates across `sws-ir`, `sws-compiler`, `sws-worker-site` (`migrations/0006_conversion_aggregates.sql`), and `sws-worker-studio` (`migrations/0013_analytics_config.sql`, `migrations/0014_conversion_aggregates.sql`).
  - Conditional opt-in consent banner (`ConsentConfig`/`ConsentTool`) emitting zero banner HTML, scripts, or cookies when unconfigured (`sws-compiler`).
  - In-Builder WCAG 2.2 AA `SeoChecklistPanel` with quick-fix actions (`@solo-website-system/inspector-kit`, `apps/builder`).
- **Campaigns, Engagement, Share Cards & Integration Docs (`#124`–`#127`, PR #213)**:
  - Bring-your-own-provider email campaigns with unsubscribe enforcement in `sws-worker-studio` (`migrations/0015_email_campaigns.sql`).
  - Accessible dismissible announcement bars and social share cards / Open Graph emission (`sws-compiler`, `sws-ir`, `packs/hospitality`).
  - Integration guide for live chat, review widgets, and social-posting schedulers (`docs/INTEGRATIONS_CHAT_REVIEWS_SOCIAL.md`).
  - Release-Wasm serialization optimization keeping browser Wasm bundles under budget (`sws-ir`, `sws-wasm`).

### Changed

- **Release version-sync & git hook guardrails**: added `scripts/check-version-sync.mjs` (`npm run check:version-sync`, wired into `npm run verify`, `.githooks/pre-push`, and `release.yml`) to verify `Cargo.toml`, `Cargo.lock`, `package.json`, `package-lock.json`, `apps/builder/package.json`, all `@solo-website-system/*` packages, and `CHANGELOG.md` stay in sync, and added `scripts/setup-hooks.mjs` (invoked via `npm` `prepare` and `npm run setup:hooks`) so local clones activate `.githooks` automatically.

## [0.5.0] - 2026-12-25

### Added

- **Collections & Content Model (`#104`–`#106`, PR #206)**:
  - Schema-driven collections and reducer commands in `sws-ir`, generated TypeScript types and JSON Schema in `sws-codegen`, and deterministic collection list/detail pages with static pagination in `sws-compiler`.
- **Blog, Search & Media Content (`#107`–`#110`, PR #208)**:
  - Blog collection with taxonomies (tags, categories, authors), `Article` JSON-LD, and RSS/Atom feeds.
  - Gallery lightbox with no-JS fallback, privacy-enhanced click-to-load embeds, and safe asset downloads (`sws-compiler`, `sws-assets`, `sws-worker-site`).
  - Bounded compile-time static search index and accessible search UI (`sws-compiler`).
  - Generic events and `Event` JSON-LD promoted from the hospitality pack to core.
- **Multilingual, Scheduling, Comments, Restore Points & JSON-LD (`#111`–`#115`, PR #209)**:
  - Per-locale pages with `hreflang` and a locale switcher (`sws-compiler`).
  - Scheduled publishing via Cloudflare Cron Triggers in `sws-worker-studio`.
  - Moderated, Turnstile-protected comments.
  - Site-wide restore points with an audit trail in `sws-worker-studio`.
  - Extended JSON-LD (`Article`, `Event`, `FAQPage`) in `sws-compiler`.

## [0.4.1] - 2026-12-05

Post-release code-review remediation of v0.4.0 "Import Static Sites" — 24 findings triaged (0 high, 6 medium, 10 low, 8 info); every actionable finding fixed with a regression test. Full findings ledger, dedup map, and won't-fix justifications in PR #204.

### Fixed

- **Import ingestion (`crates/sws-import`)**: ZIP local-header offsets now use `checked_add` — a crafted `local_offset` could wrap on `wasm32` and panic/abort the isolate; imported `title`/`description`/`name` meta text is capped on char boundaries; directory-index page URL changes are flagged via `url_changed`.
- **CLI import/export (`crates/sws-cli`)**: direct (no-alt) imported assets are verified against `assets-manifest.json` and the command fails closed on manifest gaps, tampering, or traversal; `solo import` wiring covered (ZIP staging, `--dry-run`, `--json`, exit codes).
- **Compiler (`crates/sws-compiler`)**: GIF/AVIF `og:image` no longer emits never-written responsive-variant URLs or a stray `srcset`.
- **WASM (`crates/sws-wasm`)**: oversized base64 entries are rejected before decoding.
- **IR (`crates/sws-ir`)**: `validate_media_asset` GIF allowlist covered positive and negative.
- **Builder & Studio (`apps/builder`, `packages/@solo-website-system/studio-client` & `studio-engine`)**: browser imports reject oversized input before reading bytes and surface wasm errors accessibly; the import-modal state machine no longer races dismiss/accept; project save/reopen trust boundary hardened (atomic writes, abort-on-failure, manifest/`content_type`/base64 validation); pure asset-rewrite helpers extracted and unit-tested.
- **Security (`crates/sws-security`)**: import-reference meta-CSP contract documented and pinned to the golden header profile by a parity test.
- **Scripts & tests (`scripts`, `tests`)**: import e2e gaps closed (real file-picker wiring, oversized-archive rejection, cancel-mid-flight, delta asset-rewrite); browser-launch hangs and the budget-check stale-artifact bypass fixed.

### Docs

- v0.4.0 roadmap state corrected; `solo import` added to the CLI reference; ARCHITECTURE profile-table intro, the import diagnostic code (`path_case_collision`), and the PQC/HSTS wording corrected.

## [0.4.0] - 2026-12-05

### Added

- **Import Static Sites (`#83`–`#88`, `docs/STATIC_IMPORT.md`)**:
  - Shared bounded Rust ingestion, HTML conversion, and asset pipeline (`crates/sws-import`) shared deterministically across `solo import` (folder & `.zip`), `sws-wasm` (`import_static_files`, `import_static_zip`), and `StudioEngine`:
    - `#83`: Static folder import -> native editable Solo IR -> edit -> save/reopen -> delete source -> `solo build` / `solo export --verify` proof (`scripts/test-static-import-e2e.mjs`).
    - `#84`: Allowlisted portable raster pipeline (**PNG, JPEG, WebP, GIF** validated strictly via magic bytes), pure-Rust dimension sniffing, SHA-256 `assets-manifest.json`, deterministic `assets/<id>.<ext>` byte identity preservation through `solo build` and `solo export`, and clean omission diagnostics for unsupported formats (`SVG`, fonts, video, remote/data URIs).
    - `#85`: Deterministic HTML5-subset -> Solo IR semantic converter preserving `<title>`, `<meta name="description">`, `lang`, landmarks, heading hierarchy, lists, emphasis, links, `#fragment` anchors, and copied images with zero source CSS/script/form/HTML leakage, blocked route collisions, and non-invented `alt`/component integrity.
    - `#86`: Bounded pure-Rust ZIP reader (`miniz_oxide`) enforcing caps on archive size (`20 MiB`), file count (`500`), path depth (`12`), expanded size (`50 MiB`), compression ratio (`100x`), symlink/traversal/case-collision rejection, folder-vs-ZIP byte-identical canonical IR/manifest output, and atomic staging (`write_imported_project_atomic`).
    - `#87`: Standalone Builder `ImportReviewPanel` (`@solo-website-system/inspector-kit`, `@solo-website-system/studio-client` `sws-local-project-v1` portable save/reopen, `sws-security` `HeaderProfile::ImportReference` / `import-reference.headers`) with side-by-side inert **Original reference** (`<iframe sandbox="" referrerpolicy="no-referrer">` + bounded session-only local CSS + `data:` raster inlining) and **Editable Solo draft**, explicit blocking-error vs publish-readiness warning separation, and route-collision gating.
    - `#88`: Dedicated E2E Playwright & export verification gate (`npm run test:import` wired into CI) proving zero script execution, zero form submission, zero navigation out, zero external network requests, WCAG 2.2 AA (`axe-core` = 0 violations), and save/reopen after source removal, alongside `docs/STATIC_IMPORT.md`.
- **Browser Wasm release optimization & PQC TLS audit (`core/tools/check-headers.mjs`)**:
  - Stripped redundant custom `name`/`producers` sections in release browser `wasm-bindgen` builds (`sws-wasm` default `413,483 B` / `pack-hospitality` `487,589 B` gzipped under the strict `600 KiB` budget).
  - Added opt-in `--check-pqc` (`checkPqcTls`) to `core/tools/check-headers.mjs` (verifies TLS 1.3 + `X25519MLKEM768` / hybrid ML-KEM key exchange on live `https://` deployments) and documented SWS's PQC posture & roadmap in `docs/ARCHITECTURE.md`.

### Fixed

- **Builder import previews (`#88`)**: The canvas and draft previews now resolve compiler responsive-variant URLs (`/assets/<stem>-<N>w.<ext>`) to the original imported raster bytes and drop `srcset` candidates that only exist after export resizing.

## [0.3.3] - 2026-12-05

### Added

- Visual Form Builder (`#103`, completing the `v0.3` series) built end-to-end on the existing Turnstile-protected form pipeline:
  - `sws-ir` & `sws-codegen`: `UpsertFormSchema` and `RemoveFormSchema` reducer commands with exact undo/redo inverses, `doc.forms` validation enforcing native-only `FormFieldKind` inputs, visible labels, `/api/...` actions, bounded field counts (`MAX_FORM_FIELDS = 32`) / character caps (`16 KB` body cap), and mandatory unchecked CAN-SPAM `consent` checkboxes on newsletter variants.
  - `sws-compiler`, `sws-worker-site`, & `sws-cli`: deterministic accessible HTML form renderer (`crates/sws-compiler/src/forms.rs`) matching `contact_section()` semantics (`<label for>`, `aria-describedby` errors & help hints, honeypot `aria-hidden`, `<noscript>`, `.cf-turnstile`, `role="status" aria-live="polite"`, auto-bundled `js/forms.js` + Turnstile script), compiler form diagnostics (`form_missing_turnstile`, `form_missing_live_status`, `newsletter_missing_consent`, `newsletter_consent_prechecked`), `Checkbox` & signed `Integer` validation in `sws-worker-site`, and `FORM_SCHEMAS_JSON` mirroring in `solo export`'s `wrangler.jsonc` & standalone Worker `src/lib.rs`.
  - `sws-wasm`, `@solo-website-system/studio-engine`, `@solo-website-system/inspector-kit`, & `apps/builder`: opaque `get_forms()` / `getForms()` projection, domain-agnostic `FormBuilderPanel` (contact & newsletter templates, native field add/edit/reorder/remove, block insertion onto active page), and live `Forms` tab in Builder (`npm run test:builder`, `npm run test:export:verify`).

## [0.3.2] - 2026-12-03

### Added

- Page and navigation management with script-free breakpoint preview (`Desktop (100%)`, `Laptop (1024px)`, `Tablet (768px)`, `Mobile (375px)`) across `sws-ir` (`RenamePage` preserving body node UIDs), `sws-wasm` (`get_seo()`), `sws-compiler` (`broken_internal_link` / `broken_fragment_link` diagnostics), `inspector-kit` (`PagesNavPanel`), and `apps/builder` (`#100`).
- Per-page SEO & Open Graph / Twitter Card panel (`PageOpenGraph` IR validation, `seo_missing_title` error, title/description/image-alt guidance warnings, `og:*` + `twitter:*` emission keeping valid JSON-LD, and `SeoPanel` UI, `#101`).
- Validated `_redirects` rule generation (`RedirectRule` with 200 cap, 301–308 status allowlist, open-redirect/loop/`/api/*` rejection), strict `noindex`/draft exclusion from `sitemap.xml`, `check:demo:seo` CI gate preserving `run_worker_first: ["/api/*"]`, and live redirect/sitemap checks in `test:export:verify` (`#102`).

## [0.3.1] - 2026-12-03

### Added

- Starter template gallery of 10 strictly fictional fixtures shared between `solo init --template <id>` (`solo init --list-templates`) and the Builder **New from template** gallery (`crates/sws-compiler/src/starters.rs`, `core/starters/checksums.json`, `npm run starters:check`, `npm run test:starters:e2e`, #97).
- Self-hosted OFL-1.1 WOFF2 font catalog (`core/fonts/manifest.json` with SHA-256 verification and `OFL-1.1-Liberation.txt`), `@font-face` (`font-display: swap`) + `<link rel="preload">` emission strictly for used faces, unchanged CSP (`font-src 'self'`), font license/size budget gates, and Builder `TokenEditor` font preset pickers (`sws-css`, `sws-compiler/src/fonts.rs`, #98).
- Media library on the `#63` bounded asset store: `MediaAsset`, `FocalPoint`, and `CropRect` IR types + reducer commands + validation (`1 MiB` cardless file / `50 MiB` site cap, non-empty `alt` or `decorative: true`), build-time responsive `srcset`/`sizes` + `object-position`/`aspect-ratio` CSS (`crates/sws-compiler/src/media.rs`), host-only build-time cropping and resizing (`crates/sws-cli/src/media.rs` via `image` `0.25`, excluding unreferenced assets), and `MediaLibraryPanel` in `@solo-website-system/inspector-kit` & `apps/builder` (#99).

## [0.3.0] - 2026-12-03

### Added

- Hardened standalone `solo export` with `--verify` (header parity, static accessibility, `wasm32` compilation, license check, lossless `site.ir.json` round-trip), `--static` auto-detection for form-free sites, `--hooks` (non-blocking `.githooks/pre-commit`), `--ci github` (SHA-256 verified binary `.github/workflows/deploy.yml` with zero GitHub PR/dispatch coupling), `--from-bundle`, and `solo-export.lock.json` (`solo init --hooks --ci github`, #79, #191).
- Verified downloadable GitOps export artifacts in the Studio Worker (`GET /api/sites/{workspace_id}/{site_id}/publish/{job_id}/artifact`, `artifact_download_url`, `@solo-website-system/studio-client::downloadPublishArtifact()`, and `docs/GITOPS_EXPORT.md`, #80).
- Enforceable Wasm size and startup latency budgets (`npm run check:budgets`: `sws-wasm` default `368,604 B` / `pack-hospitality` `465,223 B` gzipped <= `600 KiB`; `sws-worker-site` `329,219 B` / `sws-worker-studio` `722,452 B` gzipped <= `2.5 MiB`; `< 500 ms` compile), frontend bundle budgets (`canvas-bridge` `5,930 B` < `10 KiB`; `builder.js` `21,769 B` < `60 KiB`), and JS/Rust license gating (`npm run check:licenses`, `cargo deny check`, #81).
- Independent standalone exported site E2E verification (`npm run test:export:verify`: live `wrangler dev` + D1 local migrations on exported Rust Worker, security header parity, Playwright WCAG 2.2 AA `axe-core`, and Lighthouse `accessibility = 1.0`) plus versioned `@solo-website-system/*` npm release packaging in `.github/workflows/release.yml` (#82).
- Opaque Rust-owned Wasm editing session (`crates/sws-wasm::WasmEditingSession` backed by `sws_ir::edit::History`) and typed `@solo-website-system/studio-engine` ESM/`.d.ts` wrapper with microtask batch coalescing, single-decode JSON results, on-demand outline/selection/tokens projections, frame-throttled token scrubbing, and an optional `MessagePort`/Worker adapter (`npm run test:studio-engine`, #70).
- Incremental preview token CSS, token-only WCAG contrast diagnostics, and keyed section HTML deltas in `crates/sws-compiler/src/preview.rs` (`emit_token_css`, `emit_base_rules_css`, `check_token_diagnostics`, `evaluate_contrast_pairs`, `render_preview_page`, `compute_preview_delta`), strictly isolated from production `compile_site` output (#71).
- Isolated sandboxed canvas bridge (`packages/@solo-website-system/canvas-bridge`, bundled with `idiomorph` at `15,907 B` raw / `5,930 B` gzipped under the `10 KB` budget), `CANVAS_HEADERS` enforcement, validated `MessageChannel` nonce handshake, Constructable Stylesheets (`CSSStyleSheet.replaceSync`), script-free markup sanitizer, focus/scroll preservation, selection geometry relay, Playwright isolation/XSS/morphing suite (`tests/canvas-bridge.spec.mjs`), and release-Wasm Chromium token-scrub benchmark (`npm run bench:token-scrub`, `p95 = 1.50 ms < 16 ms`) (#72).
- Declarative pack ABI extensions in `crates/sws-plugin` (`PackDescriptor`, `PackUiSection`, `PackUiFieldHint`, `PackQuickFix`, `PackRouteDescriptor`, `PackMigrationDescriptor`) + `HospitalityPlugin` IR sync, schema, UI hints, VA ABC quick-fix batches, and optional `pack-hospitality` feature in `crates/sws-wasm` and `@solo-website-system/studio-engine` (`getPackDescriptors`, `getData`, `applyQuickFix`) (#74).
- Studio client transport and zero-account local file adapter (`packages/@solo-website-system/studio-client`: WebSocket v1 `SiteSession` queue with idempotent `op_id` reconnect, conflict resolution, streaming R2 asset/publish API client, and explicit `Saved to file` vs `Synced to Studio` vs queued state) (#75).
- Accessible schema-driven Preact + Signals inspector widgets (`packages/@solo-website-system/inspector-kit`: `SchemaForm`, `CollectionWidget`, `ScheduleWidget`, `TokenEditor`, `LayerTree`, `DiagnosticsPanel`) with zero pack-specific logic and `WCAG 2.2 AA` styling (#76).
- Local-first visual Builder shell and parent-owned selection overlay (`apps/builder`, bundled at `21,769 B` gzipped, `npm run check:builder`) plus Playwright WCAG 2.2 AA, fictional `shirlington-hearth-demo` hospitality editing, VA ABC quick-fix, and lossless `solo`/`mcp` round-trip E2E gate (`npm run test:builder`, #77, #78).

## [0.2.2] - 2026-12-03

### Changed

- Patch release `v0.2.2` superseding the un-published `v0.2.1` tag to ship the `deploy-demo` release workflow job, workflow tests, and `RUSTSEC-2026-0620` advisory ignore.

## [0.2.1] - 2026-11-29

### Added

- Automated live demo deployment job (`deploy-demo`) in `.github/workflows/release.yml` running after `release-publish` on stable `v*` tags (skipping pre-releases and skipping gracefully when `CLOUDFLARE_API_TOKEN`, `SWS_DEMO_D1_DATABASE_ID`, or `SWS_DEMO_TURNSTILE_SITE_KEY` is unset): builds `sws-worker-site`, generates a temporary `wrangler.demo.json` targeting `solo-demo.jcusoftware.com`, applies remote D1 migrations, deploys via Wrangler, and runs post-deploy health, `/takeout`, and security-header parity checks.
- Unit test coverage in `tests/unit/release-workflow.test.mjs` for `deploy-demo` tag filtering, graceful skip gating, toolchain/build parity, temporary `wrangler.demo.json` generation and cleanup, D1 migrations, deploy, and live smoke/header checks.

## [0.2.0] - 2026-11-28

### Added

- Canonical editor command reducer and undo/redo in `sws-ir` (#55, #92).
- Generated TypeScript IR types and JSON Schema from Rust in `sws-codegen` (`npm run codegen:check`, #56, #94).
- Reproducible Wasm toolchain pinning and verification (`wasm-toolchain.json`, `npm run check:toolchain`, #57, #91).
- Named security-header profiles (`site`, `studio`, `preview`, `canvas`) in `sws-security` (#180, #183).
- Scaffolded the optional Studio Worker `crates/sws-worker-studio` (#61, #96): D1 workspace registry migration (`0001_registry.sql`), tenant-scoped repository SQL, strict request bounds, `GET|HEAD /api/health`, and a separate `wrangler.studio.jsonc` with its own local D1 state (`npm run studio:dev`, `studio:db:migrate:local`, `test:studio`).
- Bounded Studio asset stores (#63, #178): new `sws-assets` crate (limits, quota reservations, validation, reconciliation, native-only local store), D1 migration `0002_asset_store.sql`, authenticated tenant-scoped asset routes with cardless D1 BLOB chunks by default and opt-in R2, `solo assets` for the local store, and the closed `auth` boundary. Commit liveness uses a fresh clock read plus a safety margin that the orphan sweep outlasts, R2 objects are per-upload keys with tombstones, R2 downloads and eligible uploads stream, and the local store is lock-protected. Limits are provisional; application caps are not provider-side hard stops. New gates: `test:studio:assets` (CI only) and `check:studio:no-dev-auth` (folded into `check:studio:release` when merged with #62).
- Hibernating per-site Durable Object command sessions for the Studio Worker (#62, #182): `GET /api/sites/{workspace_id}/{site_id}/session` WebSocket route, SQLite-backed `SiteSession` with snapshot, monotonic command log, idempotent operation ids, conservative stale-batch rebase, collaborative undo as an inverse command, soft presence, a checkpoint every 50 commands or on save/publish (one immutable `site_revisions` row), retry-safe compaction alarms, a bounded membership recheck (delivery gate, 60 s idle sweep), per-object FIFO message ordering, transactional DO SQL writes, an Origin gate on the upgrade, and retained checkpoint revision bytes for #64. `npm run test:studio:sessions` runs the local integration tests against a separate `insecure-dev-auth` build, and `npm run check:studio:release` (now also covering the former `check:studio:no-dev-auth` markers from #63) keeps that feature out of the release build. In that test build every dev-only hook, including the asset routes' `X-Sws-Dev-*` headers, is honoured only behind the runtime fence (`SWS_INSECURE_DEV_AUTH=1` AND a loopback `Host`).
- Cardless Studio authentication (#65, #184): GitHub OAuth browser sessions (`__Host-sws_session`, 15 min re-auth window, CSRF Origin gate), scoped CLI/MCP API tokens (`edit`, `save`, `publish`, `activate`; 90-day renewal chain, max 10 active tokens per user), owner recovery via CLI, D1 migration `0003_auth_sessions.sql`, and CI gate `test:studio:auth` (release build with fake GitHub OAuth).
- Asynchronous Studio publish jobs (#64, #185): D1 migration `0004_publish_jobs.sql` (`publish_jobs`, `publish_artifacts`), `POST /api/sites/{workspace_id}/{site_id}/publish` (validates a CLI artifact manifest against an immutable revision, answers `202`, never compiles) and `GET .../publish/{job_id}`, all authorized through `require_publish`. A host-tested state machine (`queued → validating → uploading → ready | failed`) uses conditional `(phase, attempt)` writes, leases, capped retries with backoff and phase-specific errors. A Cron Trigger drives and recovers jobs with no Queue (the Workers Free default); an optional Queue consumer gets a sub-1 KB pointer and runs the same driver. CLI artifacts are recorded as `origin = cli` and never as server-verified. New gates: `tests/unit/studio-publish-sql.test.mjs` (in `npm run verify`) and `test:studio:publish` (CI only).
- Direct Upload publish to standalone Cloudflare Workers with activation auth and rollback (#66, #187): D1 migration `0005_publish_targets.sql`, `PUT .../publish/bundles/{manifest_sha256}` (`SWSBNDL1` binary bundle with per-file SHA-256 byte verification and canonical `/_headers` injection), `POST .../publish/{job_id}/activate` (live `require_publish` recheck), `POST .../deployments/{published_id}/rollback` (audited, schema-compatibility checked), `docs/STUDIO_PUBLISH.md`, and CI gate `test:studio:deploy`.
- Draft previews on an isolated, non-indexed origin (#67, #186): `STUDIO_PREVIEW_ORIGIN` (a separate host; the Studio Worker dispatches on the request host before any other routing and fails closed with `503 preview_origin_not_configured` when the origin is unset, invalid, or shares a host with the Studio), `POST|DELETE /api/sites/{ws}/{site}/previews` (edit permission, pinned to a `site_revisions` row) storing a deterministic `sws-preview-bundle/1` as one generated artifact under the existing Preview budget, `GET|HEAD /p/{site}/{revision}/{token}/...` on the preview host with the `preview` header profile, `no-store`, `noindex` and `robots.txt` `Disallow: /`, 128-bit tokens stored as SHA-256, `404` for unknown and `410` for expired, revoked or evicted links, D1 migration `0006_previews.sql`, reference `docs/STUDIO_PREVIEWS.md`, and the CI-only `npm run test:studio:previews` (release build, Chromium framing/cookie/CSP checks).
- Native `solo studio` CLI subcommands (`login`, `pull`, `push`, `publish` with `SWSBNDL1` binary bundle upload, `status`, `enable-r2`) in `crates/sws-cli/src/studio_cmd.rs` using native blocking HTTP/TLS (`http_client.rs`), HTTP sync endpoint (`GET|POST /api/sites/{ws}/{site}/sync`), MCP `apply_command_batch` tool, and CI gate `test:studio:cli` (#68, #188).
- Local end-to-end Studio integration harness (`scripts/e2e-studio-local.mjs`, `npm run e2e:studio:local`), local compilation & delivery benchmark + 1-hour Workers Free spike runbook (`scripts/bench-compile-free-spike.mjs`), and operator auth setup docs (`docs/STUDIO_AUTH_SETUP.md`, `docs/STUDIO_SESSIONS.md`) (#69, #59, #60, #189).

### Changed

- Roadmap and architecture phase table now cover the v0.3.x Builder additions and milestones v0.5.0 through v1.0.0, plus post-1.0 packs and declared non-goals (refs #58, #90, #116, #176).
- Renamed `STUDIO_ORIGIN` to `STUDIO_PUBLIC_ORIGIN` in the Studio example config, which is now cardless by default (D1 + vars; R2, Queues and Durable Objects are commented opt-ins).
- Aligned `.github/workflows/release.yml` with CI gates (#179, #181), wired `LHCI_GITHUB_APP_TOKEN` in CI (#95), and updated `.gitignore` (#177).

### Pending maintainer evidence

- `#179` — First real pre-release tag verification (confirm GitHub pre-release flag and skipped landing/docs deploy).
- `#59` — 1-hour Workers Free compilation spike on an approved fresh account per `scripts/bench-compile-free-spike.mjs` runbook (local 20-page compile median `12.19 ms` vs `10 ms` Free CPU limit; CLI compile-and-upload `#68` remains default).
- `#60` — Live GitHub OAuth App, `STUDIO_SESSION_SECRET`, `STUDIO_GITHUB_CLIENT_ID`, `STUDIO_GITHUB_CLIENT_SECRET`, and `STUDIO_OWNER_RECOVERY` configuration on an approved fresh Workers Free account.
- `#64` — Cardless Cron/publish path evidence on an approved fresh Workers Free account.
- `#66` — One real Cloudflare Direct Upload publish against an approved fresh Workers Free account.
- `#69` — Live Studio Worker deployment and one real end-to-end smoke check on an approved fresh Workers Free account.

## [0.1.2] - 2026-11-25

Everything since the v0.1.1 tag lands here: the milestone-1 review remediation
wave, the milestone-2 feature ports into the hospitality pack, and the release
hardening.

### Added

- Events calendar for the hospitality pack: `events` venue schema with validation, a rendered `/events` page with `Event`/`ItemList` JSON-LD, and the worker events surface with a D1 migration (#43, #46).
- Sandbox Stripe checkout demo in the hospitality pack, config-gated: `checkout` schema, rendered checkout page, `/api/checkout/*` worker routes, and browser specs scoped like the rest of the pack (#45, #48).
- Call & booking scheduling for the hospitality pack, config-gated and ported from the pre-refactor feature line: `bookings` schema with availability validation, a `/book-a-call` page with keyboard-accessible slot selection, `/api/bookings`, Zoom meeting creation, and Google Calendar sync/auth routes with a scheduling D1 migration (#44, #50).
- Deterministic cross-process two-run byte-diff test guarding compiler output (#30).
- `solo preview` verb serving compiled output locally (#38).
- Deterministic CSS-text-to-AST parser in `sws-css` (#39).
- Accessible `<noscript>` notice inside every Turnstile-protected form, before the widget (#40).
- ABI version handshake and plugin contributions in `sws-plugin` (#41).
- `sws-wasm` surface for `sws-css` plus a wasm export smoke test (#42).
- Repository git hooks (`pre-commit` signing/Zone-B checks; `pre-push` tag/version sync, `npm run verify`, and the server-dependent browser specs) documented in CONTRIBUTING §6, with the same version-sync checks mirrored as CI steps in both `release.yml` tag jobs (#47, #51).

### Changed

- Performance: expand page bodies once and remove redundant input copies (#37).
- Synced AGENTS.md, ARCHITECTURE.md and README with implemented reality (#31); recorded the no-JS vs Turnstile boundary in AGENTS.md (#35).

### Fixed

- Fail closed on Turnstile TEST secrets and `DEV_MODE` bypasses (#27).
- Execute the emitted export bundle and unify route validation (#28).
- Give the Playwright webServer its DB and secret prerequisites so a bare run passes (#29).
- Make `npm run verify` pass on a fresh clone (#26).
- Surface silent compiler drops and enforce contrast coverage (#33).
- Cover the newsletter unsubscribed-re-subscription guard with a test (#34).
- Put cargo-deny on PATH for the CI verify job (#36).
- Untrack the accidental `node_modules` symlink and close the `.gitignore` gap (#49).
- **Release integrity:** the v0.1.1 binaries reported `solo --version` as 0.1.0 because the workspace version was not bumped at tag time. The workspace version now moves with the release, and mismatched release tags are rejected by the pre-push hook and CI.

## [0.1.1] - 2026-11-25

### Fixed

- Remediated medium and low findings from the 5-track code review (#3).

## [0.1.0] - 2026-11-24

### Changed

- Pivoted the repository into **Solo Website System (SWS)**, an industry-agnostic, deterministic website compiler and visual studio workspace organized as a Cargo + pnpm monorepo (`crates/`, `apps/`, `packages/`, `packs/`).
- Decoupled core engine crates (`crates/*`) from industry-specific vertical logic, isolating vertical-specific features, templates, and rules under `packs/` (including `packs/hospitality`).
- Replaced `main`-branch `release-plz` automation with a strictly tag-only GitHub Actions release pipeline (`.github/workflows/release.yml` triggered on `v*` and `pack-hospitality-v*` tags, with optional tag-gated Cloudflare Worker deployment).

### Fixed

- Aligned `deploy/cloudflare/wrangler.studio.example.jsonc` paths with `crates/sws-worker-studio`.
- Fixed shell operator precedence for `corepack` fallback in `.devcontainer/devcontainer.json`.
- Updated `README.md`, `CONTRIBUTING.md`, `docs/ARCHITECTURE.md`, `ROADMAP.md`, and `.github/PULL_REQUEST_TEMPLATE.md` for tag-only releases, `npm ci` onboarding, and Rust-first builder/export milestones.

### Added

- Static Landing (`sites/landing`, `sws-landing`, custom domain `solo.jcusoftware.com`) and Documentation (`sites/docs`, `sws-docs`, custom domain `docs.jcusoftware.com`) sites generated deterministically by `sites/build.mjs`, including release CLI download links, Getting Started, User Guide, CLI & MCP Reference, Packs, Live Showcase, Accessibility & Security, Deployment, FAQ & Troubleshooting, and Roadmap & Licensing pages.
- Converted the Cloudflare deploy step in `.github/workflows/release.yml` to build and deploy both static Workers Assets sites (`sws-landing` and `sws-docs`) on `v*` tags with exact release download URLs and security-header parity checks.
- Dual open-source licensing (`MIT OR Apache-2.0`) via `LICENSE-MIT` and `LICENSE-APACHE`.
- Community and governance documentation: `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, and `ROADMAP.md`.
- GitHub issue and pull request templates in `.github/ISSUE_TEMPLATE/` and `.github/PULL_REQUEST_TEMPLATE.md`.
