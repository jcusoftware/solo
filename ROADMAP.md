# Solo Website System (SWS) Roadmap

This document outlines the planned milestones for Solo Website System (SWS). Priorities and milestone details may evolve based on contributor feedback and architectural reviews.

## Current status

Tracked on GitHub Project #3 (`Solo Initial Launch`, `jcusoftware` organization): **60 of 138 issues closed (`Done`)**, **78 open (`Backlog`)**; **10 of 31 milestones closed**, **21 open**.

Published releases: `v0.1.0`, `v0.1.1`, `v0.1.2` (`pack-hospitality-v0.1.2`), `v0.2.0` (`pack-hospitality-v0.2.0`), `v0.2.1`, `v0.2.2`, `v0.3.0` (`pack-hospitality-v0.3.0`), `v0.3.1`, `v0.3.2`, `v0.3.3`, `v0.4.0`, and `v0.4.1`.

| Milestone | GitHub State | Issues Done | Notes |
| --- | --- | --- | --- |
| `v0.1.0 — Core Engine, CLI & Vertical Pack Foundation (remaining remediation)` | Closed | 19/19 | Shipped in `v0.1.0`–`v0.1.2` |
| `v0.2 — Hospitality pack feature ports` | Closed | 3/3 | Shipped in `v0.1.2` / `pack-hospitality-v0.1.2` |
| `v0.2.0-alpha.1 — IR Command & Schema Foundation` | Closed | 5/5 | Shipped in `v0.2.0` |
| `v0.2.0-beta.1 — Studio Control Plane Core` | Open | 3/6 | Code landed in `v0.2.0`; `#59`, `#60`, `#64` await live Workers Free evidence |
| `v0.2.0 — Publish Bridge, Auth & CLI Sync` | Open | 4/7 | Code shipped in `v0.2.0`; `#66`, `#69`, `#179` await live Free-account / pre-release tag evidence |
| `v0.3.0-alpha.1 — Opaque Wasm Session & Isolated Canvas` | Closed | 3/3 | Shipped on `main` (`#70`, `#71`, `#72`) |
| `v0.3.0-beta.1 — Builder, Inspector & Pack Hooks` | Closed | 5/5 | Shipped on `main` (`#74`, `#75`, `#76`, `#77`, `#78`) |
| `v0.3.0 — Standalone Export & Release Hardening` | Closed | 5/5 | Shipped in `v0.3.0` (`#79`, `#80`, `#191`, `#81`, `#82`) |
| `v0.3.1 — Templates, Fonts & Media Library` | Closed | 3/3 | Shipped in `v0.3.1` (`#97`, `#98`, `#99`) |
| `v0.3.2 — Pages, Navigation & SEO` | Closed | 3/3 | Shipped in `v0.3.2` (`#100`, `#101`, `#102`) |
| `v0.3.3 — Visual Form Builder` | Closed | 1/1 | Shipped in `v0.3.3` (`#103`; full `v0.3` series shipped) |
| `v0.4.0 — Import Static Sites` | Closed | 6/6 | Shipped in `v0.4.0` (`#83`–`#88`; bounded folder/ZIP import, inert reference preview, portable rasters, E2E + docs) and `v0.4.1` remediation (PR #204) |
| `v0.5.0` through `v1.0.0` (19 milestones) | Open (Backlog) | 0/71 | Planned milestones |
| Unmilestoned (`#73`, post-launch) | Open (Backlog) | 0/1 | Post-launch evaluation |

---

## `v0.1.0` — Core Engine, CLI & Vertical Pack Foundation

**Status:** Shipped (`v0.1.0`–`v0.1.2`); GitHub milestone `v0.1.0 — Core Engine, CLI & Vertical Pack Foundation (remaining remediation)` is closed (19/19 issues done: #4–#8, #10–#13, #15, #17–#22, #24–#25, #32).

**Goal:** Deliver a deterministic, dual-licensed (`MIT OR Apache-2.0`) Rust/Wasm compilation pipeline, local CLI/MCP tooling, and the first vertical pack.

- **`sws-ir`** — Strongly typed, industry-agnostic Site Intermediate Representation (pages, sections, semantic blocks, design tokens, routes, metadata, and structured JSON-LD).
- **`sws-css`** — Permissively licensed (`MIT OR Apache-2.0`) CSS AST, parser, validator, and emitter without MPL/copyleft dependencies.
- **`sws-compiler`** — Deterministic HTML/CSS compiler with built-in WCAG 2.2 Level AA structural enforcement (single `<h1>`, sequential headings, contrast checks, landmarks, progressive-enhancement forms).
- **`sws-plugin`** — Stable plugin ABI for extending IR transforms, block renderers, and post-compile lint/audit passes.
- **`sws-cli`** — Command-line interface (`solo`) and `stdio` Model Context Protocol (MCP) server for validating, compiling, auditing, and previewing Solo sites locally.
- **`sws-wasm`** — WebAssembly browser bridge exposing `sws-ir`, `sws-css`, and `sws-compiler` to browser-based tooling with zero server round-trips.
- **`packs/hospitality`** — Open-source reference vertical pack (`MIT OR Apache-2.0`) containing hospitality-specific schemas, domain templates, integration descriptors, and optional advisory compliance linters, cleanly isolated from `crates/*`.

---

## Design principles for v0.2 onward

These are the decisions recorded by the Studio and Builder release issues (#54 to #88). The design document those issues cite ("Studio Control Plane and Visual Builder design") is not part of this repository, so anything the issues do not state is listed under [Open assumptions and questions](#open-assumptions-and-questions) instead of being presented as decided.

- **Rust core, thin TypeScript shell.** Canonical IR, command reduction, undo/redo, validation, contrast diagnostics and compilation live in Rust. The browser holds an opaque Wasm editing session and never mirrors canonical IR or validation in JavaScript (#70). TypeScript is limited to generated IR types and schemas (#56), the typed `StudioEngine` wrapper (#70), transport (#75) and the editor shell (#77, Preact and Signals). The earlier "pure-Rust Studio frontend" wording is retired.
- **Command log instead of CRDT.** Collaboration uses one versioned command batch applied atomically by the Rust reducer (#55). Each site has a monotonic command log and snapshots (#62). Stale batches are rebased only for explicitly tested independent field updates, and stale structural commands and incompatible undo are rejected with an actionable conflict. Collaborative undo is a new inverse command, not a shared history rewind. There is no CRDT.
- **Cardless by default, R2 opt-in.** The default path needs no payment method: size-capped D1 blobs when R2 is unbound (#63), GitHub OAuth instead of Cloudflare Access or an auth SaaS (#60), and a cardless-ready config with R2 unbound by default (#68). R2 is an explicit, separately tested opt-in and never substitutes for cardless evidence (#69). The CLI never provisions cloud resources implicitly.
- **Cloud quota values are assumptions until verified.** Every Cloudflare limit, quota or price mentioned in this repository is an assumption until verified against current Cloudflare documentation and a fresh Workers Free account (#59, #63, #69). Application caps and alerts reduce billing risk but are not provider-side hard stops (#63).
- **The Hospitality port milestone stays separate.** The `v0.2 — Hospitality pack feature ports` GitHub milestone (#43, #44, #45) is now closed and shipped (in `v0.1.2` / `pack-hospitality-v0.1.2`) and stays independent of the `v0.2.0-*` Studio milestones below. The names are close, so always cite the full milestone title.
- **Baseline.** `workers-rs` stays on `worker` 0.9 with `worker-build` 0.9 (see `Cargo.toml` and `Cargo.lock`). Nothing in this roadmap downgrades it.

### Approved launch contracts

| Contract | Source |
| --- | --- |
| The local native/Wasm editing gate must pass before any Studio integration. | #55, #61, #70 |
| Onboarding works on a fresh Workers Free account with no payment method. | #60, #69 |
| Collaboration is narrow: hibernating per-site sessions, conservative conflicts, revocation, soft presence. | #62, #65 |
| The native CLI is the fallback for compile and upload when Free Queue CPU headroom is not proven. | #59, #64, #68 |
| The editing canvas is script-free: compiler-produced markup only, opaque sandboxed iframe, trusted bridge only. | #72, #77 |
| Saves are explicit file saves. `Saved to file` appears only after a successful write, `Synced to Studio` only after the revision is acknowledged, and queued is neither. In-memory edits are never implied to be persisted. | #75, #77 |
| Third-party runtime pack loading is deferred. Only statically linked Rust packs ship at launch. | #73, #74, #78 |
| GitHub PR creation, `repository_dispatch` and automated production deployment are out of scope. GitOps uses a verified downloadable export. | #80 |

---

## `v0.2.0` — Studio Control Plane, Publish Bridge & CLI Sync

**Goal:** Add an optional, cardless-first Studio control plane (Cloudflare Workers) and CLI sync, built on a shared Rust command reducer, without changing the standalone published-site Worker. Three GitHub milestones deliver it in order.

**Status:** Implementation shipped in `Solo v0.2.0`. `v0.2.0-alpha.1` is closed (5/5); `v0.2.0-beta.1` (3/6) and `v0.2.0` (4/7) remain open only for live Cloudflare Workers Free account and first pre-release tag maintainer evidence.

### `v0.2.0-alpha.1` — IR Command & Schema Foundation (Phase 0)

**Status:** Closed (5/5 issues done — shipped in `v0.2.0`).

**Exit:** the local native/Wasm editing slice passes before Studio integration: stable IDs, explicit legacy upgrade, undo/redo, lossless save/reopen, byte-identical native and Wasm production output, schema drift check and reproducible Wasm tooling.

- [x] #54 IR compatibility and stable node ID audit. The public format does not change in the audit. Valid v0.1.2 files keep building and checking without writes.
- [x] #55 canonical Rust command reducer and undo/redo, with the automated legacy-demo edit, undo/redo, save, reopen and native-versus-Wasm gate.
- [x] #56 generated TypeScript types and Draft 2020-12 JSON Schema in `packages/@solo-website-system/ir-types`, with no JS runtime and `npm run verify` failing on drift. This is the first `packages/` content, so `packages/` landed in `v0.2.0-alpha.1`, not `v0.3.0`.
- [x] #57 pinned, reproducible Wasm toolchain (see `docs/WASM_TOOLCHAIN.md`). Gate 1 criteria stay intact (see ARCHITECTURE §6).
- [x] #58 documentation alignment (`ROADMAP.md` and `docs/ARCHITECTURE.md`).
- Note on #70: pulls forward only the minimal Wasm session work the #55 gate needs; the full wrapper stays open in `v0.3.0-alpha.1`.

### `v0.2.0-beta.1` — Studio Control Plane Core (Phase 1)

**Status:** Open (3/6 issues closed; implementation landed in `v0.2.0`, 3 open issues await live Workers Free evidence).

**Exit:** hibernating multi-client sessions with conservative conflict handling and revocation, bounded cardless and opt-in R2 storage, and an asynchronous publish pipeline whose default compile path is justified by Free-account evidence.

- [ ] #59 time-boxed Workers Free Queue CPU spike. Maintainer decision recorded: `v0.2.0` defaults to CLI compile-and-upload (#68) with server compilation as a later opt-in (`scripts/bench-compile-free-spike.mjs`, PR #189: `shirlington-hearth-demo` compile median `8.13 ms`, 20-page fixture compile median `12.19 ms` vs assumed `10 ms` Free CPU limit). Queue wall time is not CPU time; open for 1-hour live Workers Free account spike evidence.
- [ ] #60 cardless GitHub OAuth model: self-hosted OAuth app, one bootstrapped owner, explicit collaborator invitations. Magic links, passkeys and Cloudflare Access are not launch dependencies. Maintainer decisions finalized (owner bootstrap via pre-declared GitHub numeric ID, `owner`/`publisher`/`editor` roles, session/token lifetimes, `60 s` worst-case revocation bound, CLI owner recovery via `wrangler d1 execute`) and operator guides merged (`docs/STUDIO_AUTH_SETUP.md`, `docs/STUDIO_SESSIONS.md`, PR #189); open for production GitHub OAuth app registration and live Workers Free validation.
- [x] #61 optional wasm32 Studio Worker and D1 workspace registry (`crates/sws-worker-studio`, `wrangler.studio.jsonc`, `0001_registry.sql`; PR #96), configured separately from the visitor Worker. D1 checkpoint writes do not happen on each edit.
- [x] #62 hibernating Durable Object command sessions (`SiteSession`, `docs/STUDIO_SESSIONS.md`; PR #182). Checkpoint every 50 commands or on save/publish; sessions are authenticated via #65.
- [x] #63 bounded cardless D1, opt-in R2 and local asset stores (`crates/sws-assets`, `0002_asset_store.sql`; PR #178).
- [ ] #64 asynchronous publish job pipeline against an immutable revision (`0004_publish_jobs.sql`, Cron Trigger Free-tier default + optional Queue consumer, PR #185; per-file bundle byte verification, PR #187). Compilation never runs inside HTTP handlers; open for live Workers Free cron/publish evidence.

### `v0.2.0` — Publish Bridge, Auth & CLI Sync (Phase 2)

**Status:** Open (4/7 issues closed; implementation shipped in `v0.2.0`, 3 open issues await live Free-account and pre-release tag evidence).

**Exit:** small-site publishing is verified on a fresh no-payment-method account using the CLI and a reference sync client (no Builder dependency), with opt-in R2 tested separately. Failure recovery, audited rollback, header parity and independent visitor traffic are demonstrated. A failed cardless run blocks the release.

- [x] #65 cardless authentication, Turnstile on public forms and scoped, rotating, revocable CLI/MCP tokens (`0003_auth_sessions.sql`; PR #184). Edit-only credentials cannot publish or activate production.
- [ ] #66 publish compiled assets to the standalone edge Worker through Direct Upload Assets (`0005_publish_targets.sql`, `SWSBNDL1` bundle verification, `run_worker_first` preservation for `/api/*`, activation auth, audited rollback, `docs/STUDIO_PUBLISH.md`; PR #187). Open for one real publish against an approved fresh Workers Free account.
- [x] #67 draft previews on an isolated, non-indexed origin (`STUDIO_PREVIEW_ORIGIN`, `0006_previews.sql`, `docs/STUDIO_PREVIEWS.md`; PR #186).
- [x] #68 `solo studio` sync, publish and opt-in R2 onboarding in the native CLI (`login`, `pull`, `push`, `publish`, `status`, `enable-r2`) plus MCP reducer batching (`apply_command_batch`; PR #188).
- [ ] #69 end-to-end verification in cardless and R2 modes. Local 7-stage E2E harness (`npm run e2e:studio:local`, PR #189) passes locally and in CI; open for live fresh Workers Free deployment and smoke-check evidence (with separate R2 opt-in check).
- [ ] #179 align the release workflow with CI and fix repository drift. Workflow alignment and drift fixes landed in PR #181; open until the first real pre-release tag confirms the GitHub pre-release flag and skipped landing/docs deploy.
- [x] #180 named security-header profiles (`site`, `studio`, `preview`, `canvas`) in `sws-security` with parity tests and multi-`Set-Cookie` preservation (PR #183).

Visitor traffic must keep working when Studio is unavailable. The Studio Worker never replaces `sws-worker-site`.

---

## `v0.3.0` — Builder, Standalone Export & Release Hardening

**Goal:** Ship the browser Builder as a thin TypeScript shell over the Rust/Wasm core, plus hardened standalone Rust Worker export, without a Studio account being required to edit or export. Builder additions (templates, pages, SEO, form builder) follow in the `v0.3.x` releases below.

### `v0.3.0-alpha.1` — Opaque Wasm Session & Isolated Canvas (Phase 3)

**Status:** Closed (3/3 issues done — shipped on `main`).

**Exit:** script-free sandboxed canvas (trusted bridge only), p95 input-to-preview under 16 ms in a controlled token scrub (`p95 = 1.50 ms` on release Wasm in Chromium), and verified focus, scroll, preview instrumentation and origin isolation.

- [x] #70 opaque Wasm editing session (`crates/sws-wasm::WasmEditingSession`) and typed `@solo-website-system/studio-engine` wrapper (including `MessagePort`/Worker adapter and batch coalescing).
- [x] #71 incremental token CSS (`emit_token_css`, `check_token_diagnostics`) and keyed section HTML deltas (`crates/sws-compiler/src/preview.rs`). Preview IDs and hooks never reach production or export output.
- [x] #72 isolated canvas bridge (`packages/@solo-website-system/canvas-bridge`, `5,930 B` gzipped with `idiomorph`, opaque `sandbox="allow-scripts"` iframe, `CANVAS_HEADERS`, Constructable Stylesheets, validated `MessageChannel` handshake, Idiomorph section morphing, Playwright isolation/XSS/focus/scroll suite).

### `v0.3.0-beta.1` — Builder, Inspector & Pack Hooks (Phase 4)

**Status:** Closed (5/5 issues done — shipped on `main`).

**Exit:** accessible editing of fictional demo menus, hours and tokens using the existing Rust pack, explicit local file saves, distinct Studio sync status, live diagnostics and lossless CLI/MCP round-trips. Third-party runtime packs are deferred.

- [x] #74 Rust pack ABI extension (`sws-plugin` `PackDescriptor`, `PackUiSection`, `PackUiFieldHint`, `PackQuickFix`, `PackRouteDescriptor`, `PackMigrationDescriptor`, optional `pack-hospitality` in `sws-wasm`) for statically linked Rust packs.
- [x] #75 `@solo-website-system/studio-client` WebSocket v1 / HTTP `/sync` transport, streaming R2 asset/publish client, and offline-first local IR open/save adapter (`Saved to file` vs `Synced to Studio` vs queued).
- [x] #76 `@solo-website-system/inspector-kit` accessible schema-driven forms, collections, weekly schedules, token contrast editor, layer tree, and Rust diagnostics UI with zero pack-specific rules.
- [x] #77 `@solo-website-system/builder` (`apps/builder`) Preact + Signals visual editor shell and parent-owned selection overlay over the isolated canvas bridge (explicitly noting widgets/scripts do not execute in preview).
- [x] #78 Hospitality editing (`shirlington-hearth-demo` menus, hours, happy hour, VA ABC quick-fix, tokens) and lossless CLI (`solo build`/`check`) + MCP (`read_site_ir`, `run_a11y_and_plugin_checks`, `compile_preview`) round-trip E2E validation (`npm run test:builder`).

### `v0.3.0` — Standalone Export & Release Hardening (Phase 5)

**Status:** Closed (5/5 issues done — shipped in `v0.3.0`).

**Exit:** downloadable verified standalone Rust Worker export, independent Builder, canvas and export checks, Wasm and licensing budgets, and signed tag-only releases from verified squash commits on `main`. No automated GitHub PR or dispatch publishing.

- [x] #79 hardened `solo export` with `--verify` (header parity, static accessibility, wasm32 build, dependency licensing, canonical `site.ir.json`, and `--static` auto-detection). The export runs with no Studio account or runtime dependency.
- [x] #80 verified, downloadable export artifact (`GET /api/sites/{ws}/{site}/publish/{job_id}/artifact`, `downloadPublishArtifact()`, `docs/GITOPS_EXPORT.md`) for user-controlled GitOps.
- [x] #191 opt-in standalone CLI scaffolding for local Git hooks (`.githooks/pre-commit`), a pinned-binary GitHub Actions verification/deploy workflow (`.github/workflows/deploy.yml`), and a static-assets-only Wrangler config for form-free sites (local files only; no GitHub API credentials or automated PR/dispatch).
- [x] #81 Wasm, frontend, startup and licensing budgets and gates (`npm run check:budgets`, `npm run check:licenses`, `cargo deny check`).
- [x] #82 exported and published site verification (`npm run test:export:verify`), versioned `@solo-website-system/*` npm packages alongside signed-tag CLI artifacts, and the squash-only `main` workflow (see CONTRIBUTING §6 and §7).

---

## `v0.3.x` — Builder additions

**Goal:** Extend the standalone Builder after `v0.3.0`, one release at a time, without requiring a Studio account.

### `v0.3.1` — Templates, Fonts & Media Library

**Status:** Closed (3/3 issues done — shipped in `v0.3.1`).

**Exit:** a starter template produces an exported site that passes the WCAG 2.2 AA gates, and images are resized at build time with no third-party font or image CDN.

- [x] #97 starter template gallery (10 templates in `sws-compiler::starters`, fictional fixtures only, `solo init --template`, Builder gallery, `starters:check` drift checksums, and `test:starters:e2e` WCAG 2.2 AA + Lighthouse accessibility = 1.0).
- [x] #98 self-hosted font picker (`core/fonts/` OFL-1.1 WOFF2 catalog, `@font-face` `font-display: swap` + `<link rel="preload">` only for used faces, CSP unchanged, license/size budgets).
- [x] #99 media library on the `#63` asset store with responsive resizing (`400w`/`800w`/`1200w`) and non-destructive crop/focal metadata applied at compile (`MediaLibraryPanel`, `sws-cli` `image` resize, unreferenced asset exclusion).

### `v0.3.2` — Pages, Navigation & SEO

**Status:** Closed (3/3 issues done — shipped in `v0.3.2`).

**Exit:** sitemap and redirects are verified in CI and the Lighthouse SEO score does not regress.

- [x] #100 page and navigation management with breakpoint preview (`RenamePage` preserving body node UIDs, `PagesNavPanel`, broken internal/fragment link warnings, CSS-class breakpoint toolbar at `100%`/`1024px`/`768px`/`375px`).
- [x] #101 SEO panel (title, description, canonical, `noindex`, `PageOpenGraph` & Twitter Card metadata with Rust validation and JSON-LD preservation).
- [x] #102 sitemap, robots and `_redirects` generation (`RedirectRule` loop/open-redirect/`/api/*` validation, `noindex` exclusion from `sitemap.xml`, `check:demo:seo`, `run_worker_first` unaffected).

### `v0.3.3` — Visual Form Builder

**Status:** Closed (1/1 issues done — shipped in `v0.3.3`; full `v0.3` series shipped).

**Exit:** generated forms pass the WCAG 2.2 AA gates, keep native semantics, and fail closed without Turnstile.

- [x] #103 visual form block on the existing Turnstile-protected form pipeline (`sws-ir` `UpsertFormSchema`/`RemoveFormSchema` commands & bounded `16 KB` / native-input / unchecked CAN-SPAM consent validation, `sws-compiler` accessible `<form data-form-id>` rendering & diagnostics, `FORM_SCHEMAS_JSON` export mirroring with fail-closed `400 turnstile_required`, `FormBuilderPanel` & `Forms` tab in Builder, verified in `test:builder` & `test:export:verify`).

---

## `v0.4.0` — Import Static Sites

**Status:** Shipped (`v0.4.0`, with `v0.4.1` review remediation in PR #204); GitHub milestone `v0.4.0 — Import Static Sites` is closed (6/6 issues done).

**Goal:** Import built static HTML, CSS and local assets from a folder or ZIP in the standalone Builder, show a best-effort inert reference, and produce an editable native Solo draft with a migration report (#83 to #88). No Studio account or network is required.

**Exit:** a two-page fixture imports, edits, saves, reopens and exports with working links and images after the source is removed. Identical inputs are deterministic, and the preview cannot execute source code or make external requests. Wix/Squarespace adapters, GitHub integrations, crawling and pixel-perfect conversion are out of scope.

- [x] #83 prove static folder import through standalone export (`crates/sws-import`, `solo import`, `solo export --verify`).
- [x] #84 make imported images portable through Solo build and export (PNG/JPEG/WebP/GIF magic-byte allowlist, SHA-256 `assets-manifest.json`, omitted SVG/fonts/video diagnostics, byte-identical build/export copy).
- [x] #85 convert supported static HTML, routes and links into editable Solo IR (route normalization, anchor/link rewriting, collision blocking, zero source CSS/HTML leakage, non-invented `alt`/component integrity).
- [x] #86 add bounded ZIP input and safe creation of imported Solo projects (`miniz_oxide` bounded archive reader, ratio/depth/count caps, traversal/symlink/case-collision rejection, atomic staging).
- [x] #87 build the standalone Import review and inert reference preview (`ImportReviewPanel`, `sandbox=""` + `ImportReference` profile, side-by-side draft preview, `sws-local-project-v1` portable save/reopen).
- [x] #88 verify and document v0.4 static import through standalone export (`npm run test:import`, `docs/STATIC_IMPORT.md`, `docs/ARCHITECTURE.md` PQC posture & `--check-pqc`).

---

## `v0.5.0` — Content & CMS

**Goal:** Schema-driven content in the canonical IR, a blog, search and media content, multilingual sites, scheduling and restore points.

### `v0.5.0-alpha.1` — Collections & Content Model

**Status:** Shipped on `main` (PR #206; `#104`–`#106`).

**Exit:** collections round-trip losslessly through the Rust reducer, native and Wasm output stay byte-identical, and legacy files keep building without writes.

- [x] #104 collections in the canonical IR.
- [x] #105 generated TypeScript types and JSON Schema for collections.
- [x] #106 collection list and detail pages.

### `v0.5.0-beta.1` — Blog, Search & Media Content

**Status:** Shipped on `main` (PR #208; `#107`–`#110`).

**Exit:** the fictional demo gains a blog and gallery that pass the a11y and header gates.

- [x] #107 blog collection (posts, tags, categories, authors) with RSS/Atom.
- [x] #108 galleries with a no-JS fallback, privacy-enhanced click-to-load embeds and downloads.
- [x] #109 static site search index generated at compile.
- [x] #110 generic events promoted from the hospitality pack to core.

### `v0.5.0` — Multilingual, Scheduling & Restore Points

**Status:** Implementation ready for review (`#111`, `#113`, `#114`, `#115` verified locally; `#112` verified locally and awaiting live cardless Workers Free Cron Trigger verification per `#69`).

**Exit:** a scheduled post publishes on time on a cardless account, and a restore returns a site to an earlier revision with an audited trail.

- [x] #111 per-locale pages with hreflang and a locale switcher.
- [ ] #112 scheduled publishing through Cron Triggers and the #64 pipeline (local implementation & tests complete; live cardless Workers Free Cron verification pending maintainer approval).
- [x] #113 moderated, Turnstile-protected comments.
- [x] #114 site-wide restore points over #62 revisions.
- [x] #115 extended JSON-LD (Article, Event, FAQ).

---

## `v0.6.0` — Growth

**Goal:** Capture and act on visitor interest without breaking the cookie-free default.

- `v0.6.0-alpha.1` — Inbox, Contacts & Webhooks (#117–#119; Open, 0/3 closed; includes evaluating Cloudflare Workers `webcrypto_modern_algorithms` for ML-KEM / ML-DSA webhook signatures). **Exit:** submissions are tenant-scoped, exportable and redacted in logs; webhooks (using the #65 scoped tokens) are signed and retried safely.
- `v0.6.0-beta.1` — Analytics & Consent (#120–#123; Open, 0/4 closed). **Exit:** the default site sets no cookies and ships no third-party scripts.
- `v0.6.0` — Campaigns & Engagement (#124–#127; Open, 0/4 closed). **Exit:** a campaign sends through a bring-your-own provider and never re-subscribes an unsubscribed contact.

---

## `v0.7.0` — Commerce

**Goal:** Full commerce on a shared visitor identity layer (OAuth-only by default, magic-link email opt-in with a bring-your-own provider) that v0.9.0 Members reuses.

**Status:** Implementation and local verification completed across stacked release branches (`feat/v0.7.0-alpha.1`, `feat/v0.7.0-beta.1`, `feat/v0.7.0`, `chore/release-v0.7.0`); awaiting PR/push/tag confirmation.

- [x] `v0.7.0-alpha.1` — Visitor Identity & Catalog (`#128`–`#131`; implemented locally, verified by unit tests, clippy/wasm, and Playwright a11y).
- [x] `v0.7.0-beta.1` — Cart, Payments & Fulfilment (`#132`–`#138`; implemented locally, verified by SQL/unit tests, clippy/wasm, and Playwright a11y).
- [x] `v0.7.0` — Orders, Subscriptions & Growth (`#139`–`#145`; implemented locally, verified by SQL/unit tests, clippy/wasm, budgets, Playwright a11y, and reference docs `docs/COMMERCE.md` / `docs/VISITOR_AUTH_SETUP.md`).

---

## `v0.8.0` — Services & bookings

**Goal:** Promote hospitality scheduling to a generic core bookings feature.

- `v0.8.0-beta.1` — Core Bookings (#146–#148; Open, 0/3 closed). **Exit:** the hospitality pack runs on the core bookings API with no regressions.
- `v0.8.0` — Paid Bookings & Reminders (#149–#151; Open, 0/3 closed). **Exit:** a deposit booking completes in Stripe test mode and reminders respect consent.

---

## `v0.9.0` — Members

**Goal:** Member features on the v0.7.0 visitor identity layer.

- `v0.9.0-beta.1` — Gated Content & Memberships (#152–#154; Open, 0/3 closed). **Exit:** gated content is never served to unauthorised visitors, verified by tests.
- `v0.9.0` — Community, Courses & Loyalty (#155–#157; Open, 0/3 closed). **Exit:** moderation, rate limits and a11y gates pass for all member-generated content.

---

## `v0.10.0` — Migration

**Goal:** Move existing sites into Solo. Builds on the v0.4.0 import pipeline.

- `v0.10.0-beta.1` — Builder Import Adapters (WordPress WXR, Squarespace, Shopify, Wix) (#158–#160; Open, 0/3 closed). **Exit:** fictional fixture exports from each source import deterministically into editable drafts with a migration report.
- `v0.10.0` — URL Mapping & GitHub Sync (#161–#162; Open, 0/2 closed). GitHub repository sync is in scope here by maintainer decision; #80 still keeps GitHub integration out of v0.3.0. **Exit:** an imported site keeps its old URLs working through generated redirects, and repo sync round-trips without data loss.

---

## `v0.11.0` — Onboarding & operations

**Goal:** Make setup and day-two operations approachable. Separate from v0.10.0.

- `v0.11.0-beta.1` — Setup Wizard & Domains (#163–#165; Open, 0/3 closed). **Exit:** a non-technical tester publishes to a custom domain on a fresh cardless account using only the wizard.
- `v0.11.0` — Operations & Support (#166–#169; Open, 0/4 closed). **Exit:** backup and restore are verified end to end and the installable PWA Studio passes the a11y gates.

---

## `v1.0.0`

- `v1.0.0-rc.1` — Audits & API Freeze (#170–#172; Open, 0/3 closed). External security and accessibility audits, a frozen public pack API, and IR upgrade and migration guarantees. **Exit:** audit findings are resolved or documented and the pack API and IR compatibility policy are published.
- `v1.0.0` — Initial Release (#173–#175; Open, 0/3 closed). User guides, support process and response policy, and a signed tag-only release from a verified squash commit on `main`. **Exit:** all prior milestone exits hold on the release commit.

### Ground rules for v0.5.0 onward

- The cardless default keeps working. Paid services are optional and bring-your-own-key.
- Generic features live in core, vertical features in packs.
- Every public form gets Turnstile and the WCAG 2.2 AA gates.
- Cloudflare quotas stay assumptions until verified.

---

## Post-launch and separate tracks

- [ ] #73 evaluate third-party data-only pack loading (open, Backlog, no milestone). Existing statically linked Rust packs are covered by #74 and #78. Whether executable component plugins are deferred to v0.4+ is part of that evaluation.
- [x] Hospitality pack feature ports (`v0.2 — Hospitality pack feature ports`, closed — 3/3 done, shipped in `v0.1.2` / `pack-hospitality-v0.1.2`: #43 events calendar, #44 call and booking scheduling, #45 sandbox Stripe checkout), tracked separately from the Studio milestones above.
- Post-1.0 industry packs, tracked with the GitHub label `post-1.0 pack` (label exists in GitHub; no issues filed yet): salon/spa, contractor/trades, nonprofit, professional services, fitness, retail, creator/portfolio, real estate and medical (non-PHI).
- A curated, data-only pack registry follows the #73 evaluation, after 1.0.

### Non-goals

- POS hardware, an ad campaign manager, domain reselling and hosted email mailboxes (Cloudflare Email Routing forwarding is used instead).
- Native mobile apps (an installable PWA Studio is the plan).
- A hosted stock media catalog.
- AI assist is not planned.
- Custom code in the editor: the canvas stays script-free, and custom code is possible only via export.
- One-click third-party code extensions (deferred).

---

## Open assumptions and questions

The Studio and Builder design document is unavailable to this repository. The items below are not determined by the issues or milestones and must not be read as approved decisions.

1. **Cloudflare limits and pricing.** All Workers, D1, Durable Object, Queue, R2 and size or CPU values remain unverified assumptions until checked against current Cloudflare documentation and a fresh Free account (#59, #63, #69). This includes the limits that the 2.5 MiB compressed Worker target and 600 KiB gzipped browser Wasm budget (#81) are measured against, and the #59 local 20-page compile median (`12.19 ms` vs an assumed `10 ms` Free CPU limit).
2. **Provisional cardless envelope.** Up to 20 pages, 1 MiB per uploaded asset and 50 MiB of stored assets per site (#63), plus provisional workspace (`150 MiB`), preview (`5 MiB` per artifact / `10 MiB` per site / `24 h` / keep 3), and export (`10 MiB` per artifact / `20 MiB` per site / `7 d` / keep 2) caps encoded in `crates/sws-assets` (see `docs/ARCHITECTURE.md` §10), remain provisional until fresh-account evidence (#69).
3. **Default compile path.** Per the recorded #59 maintainer decision, `v0.2.0` defaults to CLI compile-and-upload (#68); server-side compilation is a later opt-in and only switches to default if the #59 Workers Free spike proves repeatable headroom (needs approved staging/Free account access).
4. **Studio frontend layout.** The issues fix Preact and Signals for the shell (#77) and `packages/@solo-website-system/ir-types` (#56), but not the exact `apps/` directory names, the npm package list beyond `ir-types`, or the build tool.
5. **Legacy ID and extension handling details.** Settled and implemented (#54, #55, #56): nodes carry non-rendered unique `uid` fields, upgraded documents keep `schema_version: 1` with `metadata["sws.ir"] = {"uid_scheme": 1}`, and `assign_stable_ids` runs as an explicit deterministic upgrade on ejected IR only.
6. **Production hostnames, retention periods and revocation delay.** Revocation delay is settled and tested (`60 s` worst case including after Durable Object hibernation, under `5 s` typical; #60, #62, #65), and provisional retention defaults are in code (`24 h` previews, `7 d` exports, `30 d` finished publish jobs). Production Studio and preview hostnames (`STUDIO_PUBLIC_ORIGIN`, `STUDIO_PREVIEW_ORIGIN`) remain open until live deployment (#60, #69).
7. **Durable Object class names.** The per-site command session class is `SiteSession` (`SITE_SESSION`, implemented in #62); `ProjectRoom` is retired and was never CRDT synchronization. A `RateLimiter` class, if one is ever needed, remains open.
