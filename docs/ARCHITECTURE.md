# Solo Website System (SWS) Architecture

**Solo Website System (SWS)** is a Cloudflare-native, Rust-powered open-source visual website builder (`MIT OR Apache-2.0`). SWS compiles a declarative, industry-agnostic intermediate representation (`sws-ir`) into deterministic, WCAG 2.2 AA static websites deployed on **Cloudflare Workers with Static Assets**, backed by **D1**, **Turnstile**, and optional control-plane services.

Domain verticals are isolated in pluggable packs (`packs/*`). The first open-source reference vertical pack (`MIT OR Apache-2.0`) is **`packs/hospitality`**, which provides hospitality modules (menus, hours, Toast/OpenTable/Resy integrations, advisory Virginia ABC copy linting, and the fictional `shirlington-hearth-demo` showcase fixture).

---

## 1. Cloudflare-native three-plane architecture

```
====================================================================================================
 PLANE 1: BUILD / AUTHORING PLANE (Browser Wasm + Local CLI / MCP)
====================================================================================================
  Shipped (v0.3.0): thin TypeScript Builder shell + script-free sandboxed canvas
       │  edits go through an opaque Rust/Wasm session (sws-wasm); no canonical IR in JS
       ▼
  Core Rust Engine (crates/, MIT OR Apache-2.0)
    ├── sws-ir        : Declarative page, component, token & form intermediate representation
    ├── sws-css       : Pure-Rust design-token & layout CSS emitter (zero GPL/MPL dependencies)
    ├── sws-compiler  : Deterministic HTML, JSON-LD, sitemap & asset compiler
    └── sws-plugin    : Pack ABI & extension hooks (loads packs/hospitality, etc.)
       ▲
       │  local authoring, CI builds & AI-agent automation
  `solo` CLI & MCP Server (sws-cli)

====================================================================================================
 PLANE 2: CONTROL PLANE (planned v0.2.0 Studio — optional, Cloudflare Workers)
====================================================================================================
  `sws-worker-studio` (Rust → wasm32; present: D1 registry, request bounds, /api/health, the bounded asset store (#63), the `SiteSession` Durable Object (#62), GitHub OAuth sessions, invitations and scoped tokens (#65) and the publish-job pipeline (#64, Cron-driven, optional Queue))
    ├── SQLite Durable Objects (hibernating, one command session per site)
    │     └── per-site snapshot + monotonic command log + expiring soft presence
    │         (command log, not CRDT; see §10)
    ├── D1 (SQLite)         : Workspace/site/user, token, asset & deployment metadata
    ├── Asset storage       : size-capped D1 blobs by default (cardless); R2 is opt-in (see §10, "Studio asset storage")
    └── Cloudflare Queues   : Async publish jobs (sub-1 KB pointer to an immutable revision)
                              — only if the #59 spike proves Free-plan CPU headroom;
                              otherwise the CLI compiles and uploads (#68)

====================================================================================================
 PLANE 3: EDGE PUBLISHED-SITE PLANE (Cloudflare Free-Tier Edge)
====================================================================================================
  Visitor Browser
       │  HTML + CSS + lean progressive-enhancement JS islands (forms.js)
       ▼
  Cloudflare Workers Static Assets (_headers → static security headers)
    ├── path matches static asset & not /api/*
    │     └── index.html, styles.css, js/forms.js, robots.txt, sitemap.xml, 404.html
    └── run_worker_first: ["/api/*"]
          ▼
     `sws-worker-site` (Rust → wasm32, workers-rs; `crates/sws-worker-site`)
       ├── with_security_headers(...)   ◄── byte-identical header set as _headers
       ├── GET  /api/health             → {status, service, version}
       ├── POST /api/inquire            → Turnstile siteverify → D1 form_submissions → Resend (opt.)
       ├── POST /api/newsletter         → Turnstile siteverify → D1 newsletter_subscribers
       ├── GET  /api/bookings/resources → active bookable resources & services (`#147`)
       ├── GET  /api/bookings/slots     → D1 claims ∩ blackouts ∩ Google Calendar free/busy
       ├── POST /api/bookings           → Turnstile siteverify → D1 `bookings` claim (or `held`
       │                                  deposit checkout `202` -> Stripe/PayPal webhook; `#149`)
       ├── POST /api/bookings/cancel    → signed self-serve cancel + reminder cancel (`#150`)
       ├── GET  /api/bookings/reminders/unsubscribe → CAN-SPAM reminder suppression (`#150`)
       └── POST /api/checkout           → sandbox-only hosted Stripe Checkout handoff (303; no storage)
             │                              │
             ▼                              ▼
        D1 (SQLite) binding DB       challenges.cloudflare.com / www.googleapis.com /
                                     api.zoom.us / api.resend.com / api.stripe.com
```

- **Deterministic static rendering.** Published pages are pre-rendered static HTML and CSS compiled from `sws-ir`, yielding zero runtime rendering cost and top Lighthouse performance. Edge Workers execute only on `/api/*`.
- **Progressive enhancement.** Client JS islands (`forms.js`) enhance form submission with `fetch` and `aria-live` status regions. Published pages render and navigate with zero JS; public form submission is the documented exception — the mandatory Turnstile verification (§8 of AGENTS.md) requires JavaScript, so a no-JS submission fails closed with `400 turnstile_required`.
- **Memory and size discipline.** Request bodies are capped at 16 KB, nothing is cached unboundedly in isolate memory, and no native C/OpenSSL or threaded crates are used—staying well within Cloudflare Workers' 128 MB isolate limit.

---

## 2. Target monorepo layout & multi-track release model

SWS separates its MIT OR Apache-2.0 core engine from frontend builder surfaces, TypeScript SDKs, and pluggable vertical packs:

```
crates/                       Open-source Rust workspace (MIT OR Apache-2.0)
  sws-ir/                     Core IR types, schema validation, token & route graph
  sws-css/                    Pure-Rust CSS compiler
  sws-compiler/               Deterministic static HTML/JSON-LD/asset emitter
  sws-plugin/                 Pack trait & plugin registry ABI
  sws-wasm/                   wasm-bindgen target for browser visual canvas
  sws-import/                 bounded pure-Rust static site importer (folder/ZIP -> IR + raster manifest + inert reference)
  sws-cli/                    `solo` CLI + MCP server
  sws-worker-site/            Published-site edge Worker (/api/*, Turnstile, D1, security headers)
  sws-assets/                 pure asset-store policy shared by the Studio Worker and CLI (limits, quota reservations, validation, reconciliation) + native-only local store
  sws-worker-studio/          optional studio control-plane Worker — D1 registry, request bounds, bounded D1/R2 asset store and hibernating per-site command sessions (`SiteSession` Durable Object); Queues and real auth are later issues

apps/                         shipped v0.3.0-beta.1 (#77) — thin Preact + Signals Builder shell (`MIT OR Apache-2.0`)
  builder/                    Local-first editor shell (`SchemaForm`, `LayerTree`, `TokenEditor`, `PagesNavPanel`, `SeoPanel`, `FormBuilderPanel`, `MediaLibraryPanel`, `DiagnosticsPanel`, selection overlay, export dialog)

packages/                     published JS/TS packages (`@solo-website-system/*`, MIT OR Apache-2.0)
  @solo-website-system/ir-types/       shipped v0.2.0-alpha.1 (#56) — generated `.d.ts` + Draft 2020-12 JSON Schema, no JS runtime
  @solo-website-system/studio-engine/  shipped v0.3.0-alpha.1 (#70) — typed wrapper & `MessagePort` adapter over `WasmEditingSession`
  @solo-website-system/canvas-bridge/  shipped v0.3.0-alpha.1 (#72) — sandboxed iframe bridge + Constructable Stylesheets + Idiomorph (< 10 KB gzipped)
  @solo-website-system/studio-client/  shipped v0.3.0-beta.1 (#75) — Studio WebSocket/HTTP transport, R2 asset/publish client, and local IR file adapter
  @solo-website-system/inspector-kit/  shipped v0.3.0-beta.1 (#76) — accessible schema-driven Preact widgets and live Rust diagnostics panel

packs/                        Industry verticals & domain plugins
  hospitality/                Open-source reference hospitality pack (`pack-hospitality`, MIT OR Apache-2.0)

integrations/                 Standalone integrations (per-package licensing)
  devvit-release-bot/         Devvit subreddit release bot (BSD-3-Clause)

core/                         Tenant-agnostic rendered demo output & CLI tools (the Rust engine lives in `crates/`)
  public/                     Deterministic rendered static output + _headers
  tools/                      CLI utilities (header parity check)

D1 migrations live at `crates/sws-worker-site/migrations/` (`0001_init.sql`, `0002_public_events.sql`, `0003_event_sync.sql`, `0004_scheduling_bookings.sql`). The Studio registry has its own migration directory, `crates/sws-worker-studio/migrations/` (`0001_registry.sql`, `0002_asset_store.sql`, `0003_auth.sql`, `0004_publish_jobs.sql`, `0006_previews.sql`), applied to a separate `STUDIO_DB` database via `wrangler.studio.jsonc`.
```

Entries above reflect current workspace layout: `packages/@solo-website-system/{ir-types,studio-engine,canvas-bridge,studio-client,inspector-kit}` and `apps/builder/` are shipped alongside `crates/`, `packs/`, `integrations/`, `core/`, `sites/`, `docs/`, and `tests/`.

### Multi-track release model

| Track | Artifact / Registry | Cadence & Tooling | License |
| --- | --- | --- | --- |
| Core releases (`v*` tags) | GitHub Releases (`solo` CLI binaries when present) + optional Cloudflare static-site deploys (`sws-landing` at `solo.jcusoftware.com` and `sws-docs` at `docs.jcusoftware.com` when `CLOUDFLARE_API_TOKEN` is configured) | Tag-only GitHub Actions (`.github/workflows/release.yml`, triggered strictly on pushed `v*` tags; merges to `main` run CI only and never trigger releases or deploys) | `MIT OR Apache-2.0` |
| Vertical packs (`pack-hospitality-v*` tags) | `pack-hospitality` (open-source vertical pack bundle & schemas) | Independent tag-only GitHub Actions track (`.github/workflows/release.yml` on `pack-hospitality-v*` tags) | `MIT OR Apache-2.0` |

Release tags are created only from the verified final squash commit on `main` (see §10 and CONTRIBUTING §7). Versioned npm packages (planned, #82) ship alongside signed-tag CLI artifacts and checksums; the hospitality pack tag workflow stays separate.

---

## 3. Core edge data model (D1)

The optional [Stripe pickup demo](STRIPE_DEMO.md) is separate from D1: its static `/takeout` page posts to `/api/checkout`, which requires Turnstile and can only redirect to a verified sandbox Stripe Checkout Session. It records no orders, handles no webhooks, and does not fulfill anything.

The published-site edge Worker (`sws-worker-site`, using `crates/sws-worker-site/migrations/0001_init.sql`) uses bound SQLite parameters in Cloudflare D1:

- **`form_submissions` (Phase 0/1 table: `inquiries`).** Stores structured form payloads (`kind` such as `contact` or pack-defined kinds like `private_event`), contact fields, `message`, `source_route`, `status` (`new` | `responded` | `closed` | `spam`), and `created_at`.
- **`newsletter_subscribers`.** Stores `email` (unique, `NOCASE`), `status` (`subscribed` | `unsubscribed` | `bounced`), `consent_timestamp` (ISO-8601 UTC stamped by the Worker), `source_route`, `consent_text`, `created_at`, `updated_at`, and `unsubscribed_at`.
  - Public web forms never flip `unsubscribed` or `bounced` rows back to `subscribed` (re-subscription requires explicit double opt-in).
- **Pack-extended tables (e.g., `events` and `bookings` in `packs/hospitality`).** Optional schema tables are enabled when the corresponding pack feature is active: `events` (`slug`, `title`, `description`, legacy `starts_at`/`ends_at`/`is_ticketed`, public-event columns `external_uid`, `location`, `start_utc`, `end_utc`, `is_free`, `updated_at`) in `migrations/0002_public_events.sql`, the one-row `event_sync_state` snapshot marker (with the reserved `identity_fingerprint` column carried over from the old `0004_event_snapshot_identity.sql`) in `migrations/0003_event_sync.sql`, and the call-booking claims table `bookings` (with pending/uncertain/confirmed/cancelled status and half-open overlap-guard triggers) in `migrations/0004_scheduling_bookings.sql`. All queries bind parameters.

---

## 4. Reference vertical pack: `packs/hospitality`

All hospitality-specific schemas, UI templates, third-party restaurant integrations, and compliance linters live in `packs/hospitality` rather than SWS core. Its showcase fixture is the 100% fictional **`shirlington-hearth-demo`** (`packs/hospitality/demo/venue.json`).

### Hospitality module map (M1–M11)

| Module | Name | Routes | Data | Default flag | Status |
| --- | --- | --- | --- | --- | --- |
| M1 | Core Shell & NAP | `/` (header, footer, NAP, hours), `LocalBusiness` JSON-LD | `venue.json` | on (required) | Phase 0 ✅ |
| M2 | Semantic Menus | `/menu`, `/happy-hour` | `venue.json` `menu`, `happy_hour` | on (required) | Phase 0 on `/`; Phase 1 routes |
| M3 | Private Events Inquiry | `/book-an-event` → `POST /api/inquire` (`kind=private_event`) | D1 `inquiries` / `form_submissions` | on | API ✅, page Phase 1 |
| M4 | Contact | `/contact` → `POST /api/inquire` (`kind=contact`) | D1 `inquiries` / `form_submissions` | on | API ✅, page Phase 1 |
| M5 | Newsletter + CAN-SPAM Consent | Footer form → `POST /api/newsletter` | D1 `newsletter_subscribers` | on | Phase 0 ✅ |
| M6 | Events Calendar | `/events`, `Event` JSON-LD | `scheduling.events`, D1 `events` + `event_sync_state` | on in demo (`d1_or_cms`) | API + render ✅ (port #43) |
| M7 | Call Booking | `/book-a-call`, `GET /api/bookings/slots`, `POST /api/bookings` | `scheduling.bookings`, D1 `bookings`, Google Calendar free/busy + invitations, optional Zoom | off (on in demo) | API + render ✅ (port #44); Zoom/Google require setup |
| M8 | Visit | `/visit` (hours, holiday overrides, directions, venue accessibility) | `venue.json` | on | Phase 1 |
| M9 | About / Story / Gallery | `/about` | `venue.json` + optimized images | off in demo until Phase 1 | Phase 1 |
| M10 | SEO & Discovery | `sitemap.xml`, `robots.txt`, NAP drift audit | `venue.json` | on (required) | Phase 0 ✅ |
| M11 | Security, a11y & Observability Gate | `_headers` + `with_security_headers`, `/api/health`, CI gates | — | on (required) | Phase 0 ✅ |

The Phase 1 hospitality showcase exposes 11 routes: `/`, `/menu`, `/happy-hour`, `/events`, `/book-a-call`, `/book-an-event`, `/visit`, `/about`, `/contact`, `/accessibility`, `/privacy`. `/events` and `/book-a-call` are independently opt-in through their manifest flags.

### Hospitality pluggable integrations (`venue.json` `integrations`)

| Key | Values | Default | Notes |
| --- | --- | --- | --- |
| `toast` | `{enabled, restaurant_guid}` | `enabled: false` | Online ordering is link-out only; no Toast API keys in Phase 0/1 |
| `seating_policy` | `"walk_in_only"` \| `"opentable"` \| `"resy"` | `"walk_in_only"` | Controls the reservation CTA. A plain link is preferred over an embed (CSP and a11y) |
| `opentable` / `resy` | `{restaurant_id}` / `{venue_id}` | `null` | Used only when matching `seating_policy` |
| `inkind` | `{enabled}` | `false` | House-account / inKind promo link, off by default |
| `turnstile` | `{site_key, test_key}` | test key | Production Turnstile key per tenant |

### Public events calendar (M6 — `scheduling.events`)

Venues with `scheduling.events.enabled: true` in `venue.json` render a deterministic `/events` page (semantic list hydrated by `/js/events-client.js`, `noscript` link to the JSON API, per-event `.ics` downloads) and emit `events-config.json` plus `js/events-client.js` as build assets. The Worker routes `GET /api/events` and `GET /api/events/:id/ics` stay inert (404) unless the enabled marker asset is present, so zero-backend sites are unaffected. An optional Google Calendar import (`source: "google_calendar_sync"`) runs only on a Cron trigger and only with the `GOOGLE_SA_EMAIL`, `GOOGLE_SA_PRIVATE_KEY`, `GOOGLE_SYNC_SUBJECT`, and `GOOGLE_SYNC_CALENDAR_ID` secrets provisioned in the Worker environment; it atomically replaces the importer's own `gcal:` rows and is fully inert without configuration. Setup details: `docs/EVENTS_SETUP.md`.

### Call booking (M7 — `scheduling.bookings`)

Venues with `scheduling.bookings.enabled: true` render a deterministic `/book-a-call` page (native date input, keyboard-selectable time slots hydrated by `/js/booking-client.js`, hidden form with a `noscript` phone fallback because Turnstile verification is mandatory) and emit `booking-config.json` plus `js/booking-client.js`. The Worker routes `GET /api/bookings/slots` (rate-limited by the `BOOKING_SLOTS_LIMIT` binding) and `POST /api/bookings` stay inert (404) without the marker. Slots derive from `scheduling.bookings.working_hours` in `scheduling.events.timezone`; the free-slot listing intersects D1 claims (`bookings` table, atomically overlap-guarded by triggers) with Google Calendar free/busy, and the POST claims the buffered slot in D1 before writing the Calendar invitation and — when `auto_zoom` is on and the `ZOOM_*` secrets are provisioned — a Zoom meeting. Everything is config-gated: without the enabled marker or the provisioning secrets the endpoints answer 404/503 fail-closed. Setup, the API contract, and the pending/uncertain reconciliation runbook: `docs/SCHEDULING_SETUP.md`.

### Advisory Virginia ABC copy lint (`packs/hospitality`)

`packs/hospitality` includes an advisory copy linter (implemented in Node and Rust) covering 3 VAC 5-20-10 to -100 and 3 VAC 5-50-160. It flags phrases such as `"bottomless"`, `"2-for-1"` / `"2 for 1"` / `"2for1"`, `"two for one"` / `"two-for-one"`, `"unlimited drinks"`, and happy-hour start or end times from `21:00` through `05:59` (the overnight window, midnight wrap included). It is advisory only (not legal advice) and requires human review on drink-related copy.

---

## 5. Dual security headers

Cloudflare `_headers` (`core/public/_headers`) applies to **static assets only**. Every edge Worker response from `sws-worker-site` (including 4xx and 5xx errors on `/api/*`) must emit the byte-identical header set from `with_security_headers` (`crates/sws-security/src/headers.rs::with_security_headers`).

The shared header set enforces:
- `Strict-Transport-Security`: 2 years, `includeSubDomains`, `preload`
- `X-Content-Type-Options: nosniff`
- `X-Frame-Options: DENY`
- `Referrer-Policy: strict-origin-when-cross-origin`
- Restrictive `Permissions-Policy`
- `Cross-Origin-Opener-Policy: same-origin`
- Strict `Content-Security-Policy` with `default-src 'self'`, Cloudflare Turnstile allowlisted on `https://challenges.cloudflare.com` (`script-src`, `frame-src`, `connect-src`), `frame-ancestors 'none'`, `object-src 'none'`, and `upgrade-insecure-requests`

Header parity is enforced by:
1. `cargo test` (parses `_headers` and asserts exact parity with `with_security_headers`)
2. `npm run check:headers` (static)
3. `npm run check:headers:live` (live `/` vs `/api/health`)
4. `tests/headers.spec.mjs`

See the `cloudflare-rust-headers` skill.

### Named security-header profiles

`crates/sws-security/src/headers.rs` defines one `HeaderProfile` per kind of surface. The `site` profile is the set above (`SECURITY_HEADERS`) and is unchanged; the other five cover Studio, preview, canvas and the standalone Import surfaces. Every profile keeps HSTS preload, `X-Content-Type-Options: nosniff`, the restrictive `Permissions-Policy` and `Cross-Origin-Opener-Policy: same-origin`. No profile carries `Cache-Control` (Worker responses set `no-store` where they are built) or `Set-Cookie`.

| Profile | Applied to | Differs from `site` | Why |
| --- | --- | --- | --- |
| `site` (`SECURITY_HEADERS`) | Published site: static `_headers` and `sws-worker-site` responses | — | — |
| `studio` (`STUDIO_HEADERS`) | Every `sws-worker-studio` response (JSON API, attachment downloads, sign-in redirects and plain message pages, future Builder shell) except the invitation form | CSP is `default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`; adds `Cross-Origin-Resource-Policy: same-origin` | These responses load no script, style, image or Turnstile, so nothing is allowed to load. CORP stops other origins from embedding Studio responses as subresources. |
| `studio-form` (`STUDIO_FORM_HEADERS`) | `GET /invite` only, the public invitation form (#65) | As `studio`, but the CSP adds `script-src`, `frame-src` and `connect-src https://challenges.cloudflare.com` and widens `form-action` to `'self' https://github.com`: `default-src 'none'; script-src https://challenges.cloudflare.com; frame-src https://challenges.cloudflare.com; connect-src https://challenges.cloudflare.com; frame-ancestors 'none'; base-uri 'none'; form-action 'self' https://github.com` | The form embeds the Turnstile widget (script, iframe, verification requests). A valid submission answers with a 303 to GitHub's authorize URL, and browsers apply `form-action` to redirects after a form submission, so GitHub must be allowed. The page has no stylesheet, inline style, inline script or image, so there is no `style-src`, `img-src` or `'unsafe-inline'`. The form's POST target and its error pages keep `studio`. A `GITHUB_OAUTH_BASE_URL` other than `https://github.com` (the local test server) is not added to `form-action`. |
| `preview` (`PREVIEW_HEADERS`) | Every response on the draft preview origin (#67, `docs/STUDIO_PREVIEWS.md`), errors included | CSP: no Turnstile or Stripe, `script-src 'self'`, `connect-src 'none'`, `frame-src 'none'`, `form-action 'none'`, `frame-ancestors <studio origin>`. No `X-Frame-Options`. `Referrer-Policy: no-referrer`. Adds `X-Robots-Tag: noindex, nofollow`. | A draft renders the compiled site but must not fetch, submit forms or start a checkout. The Studio must be able to frame it, and `X-Frame-Options` cannot name an allowed origin, so CSP `frame-ancestors` is the only framing control. The draft origin is kept out of referrers and search indexes. |
| `canvas` (`CANVAS_HEADERS`) | Builder editing canvas iframe (#72; actively verified in `tests/canvas-bridge.spec.mjs` with `<iframe sandbox="allow-scripts" referrerpolicy="no-referrer">` + Constructable Stylesheets) | As `preview`, but CSP `default-src 'none'` with an explicit allowlist (`script-src`, `style-src`, `font-src` `'self'`; `img-src 'self' data:`) and `base-uri 'none'` | The canvas is a Solo-controlled shell rather than arbitrary compiled output, so it can use a closed allowlist. |
| `import-reference` (`IMPORT_REFERENCE_HEADERS`) | Documents the meta-CSP contract for the Standalone Import Review reference preview (`#87`; paired with `<iframe sandbox="" referrerpolicy="no-referrer">`). Enforcement is client-side: the srcdoc carries `INERT_REFERENCE_CSP` (`crates/sws-import/src/reference.rs`) as a `<meta http-equiv>` tag. No Worker emits this profile today. | `default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'` + `Referrer-Policy: no-referrer` + `X-Robots-Tag: noindex, nofollow` | Untrusted static site HTML is rendered strictly inert with session-only bounded inline CSS and `data:` raster previews; scripts, forms, fonts, and outbound network requests are blocked unconditionally, and the `sandbox=""` attribute is strictly stronger than any emitted header set. |

Preview and canvas framing depends on the Studio origin, which is configured at runtime. Their consts carry `frame-ancestors 'none'`, so they fail closed. `HeaderProfile::resolve(Some(origin))` swaps in the origin only after `frame_origin` accepts it: `https://host[:port]`, or `http://` for `localhost` and `127.0.0.1` only. Host labels are ASCII letters, digits and inner hyphens. The result is lowercased and a default port is dropped. A path (even a trailing `/`), a wildcard, userinfo, quotes, `;`, `,`, whitespace, an IPv6 literal or any other scheme leaves `'none'` in place. Preview and canvas responses also set `Cache-Control: no-store` where they are built. `import-reference` groups with `preview` and `canvas` in `resolve()` and is pinned by the same fail-closed and hostile-input tests, but nothing resolves it at runtime today: its application point is the client-side `sandbox=""` srcdoc iframe, enforced by the embedded `INERT_REFERENCE_CSP` meta tag, so the profile stays a checked-in contract copy.

Header merging (`merge_headers`) keeps every existing response header the profile does not set, including each separate `Set-Cookie`, and replaces any header the profile does set. The wasm glue reads `Set-Cookie` with `getAll`, so cookies are never comma-folded whatever the runtime's iteration does.

Parity: each non-site profile has a checked-in golden file, `crates/sws-security/profiles/<name>.headers` (`_headers` format, never served). `cargo test -p sws-security` asserts both directions: the const rendered and parsed equals the golden file, the golden file parsed equals the const, and there are no duplicates. `tests/unit/check-headers.test.mjs` checks that the Node parser reads each const as its golden file, and that the `import-reference` golden CSP equals `INERT_REFERENCE_CSP` (from `crates/sws-import/src/reference.rs`) plus `frame-ancestors 'none'` — the exact intended delta between the header contract and the srcdoc meta CSP. The `site` profile keeps its parity with `core/public/_headers` and the sites' `_headers`, plus a test pinning it to the pre-profile values. `npm run studio:check:live`, `npm run test:studio:assets`, `npm run test:studio:sessions` and `npm run test:studio:publish` assert the `studio` profile on real Studio responses. `npm run test:studio:auth` asserts `studio-form` on `/invite` and `studio` on the JSON, redirect and message auth responses, including those that set cookies. `npm run test:studio:previews` asserts the `preview` profile, resolved against the Studio origin, on every preview-origin response (files, redirects, 404/405/410), and `studio` on the producer routes.

### Post-Quantum Cryptography (PQC) Posture & Roadmap

SWS's static-assets + pure-Rust architecture enforces hybrid post-quantum transport readiness without third-party runtime leaks:

- **Published websites & Studio Worker edge TLS (`X25519MLKEM768`):** Every exported Solo site hosted on Cloudflare Workers with Static Assets and `sws-worker-studio` terminates TLS 1.3 at Cloudflare's edge with NIST FIPS 203 hybrid key exchange (`X25519MLKEM768`). Strict `Strict-Transport-Security: max-age=63072000; includeSubDomains; preload` (`SECURITY_HEADERS`) keeps visitors on HTTPS so the edge's TLS 1.3 + hybrid ML-KEM posture always applies — HSTS itself blocks plaintext downgrade, not key-exchange downgrade; the negotiated KX is what `--check-pqc` audits — and self-hosted fonts/styles/images ensure zero visitor subrequests leak to third-party origins lacking PQC. Live HTTPS deployments can be audited directly via `node core/tools/check-headers.mjs --url https://<domain> --check-pqc` (`checkPqcTls` verifies TLS 1.3 + hybrid ML-KEM key exchange alongside header parity).
- **Content-addressed & symmetric integrity:** `sws-assets` and `sws-import` use `SHA-256` for content addressing and asset manifests (symmetric 128-bit post-quantum collision/preimage resistance, unaffected by Shor's algorithm).
- **Tooling & planned PQC upgrades:**
  - `rustup >= 1.29.4` ensures PQC key-exchange preference for toolchain downloads.
  - `sws-cli` (`crates/sws-cli/src/http_client.rs`) currently uses `rustls` with `rustls-rustcrypto = "0.1.0-pre.0"` (tracked via scoped advisory exception `RUSTSEC-2026-0620` in `deny.toml`). Upgrading to a permissively licensed pure-Rust hybrid `X25519MLKEM768` provider restricted to TLS 1.3 on Cloudflare Studio endpoints will enable end-to-end PQ key exchange for CLI sync and retire `RUSTSEC-2026-0620`.
  - **Signed forms/webhooks (`v0.6.0`+):** Planned Cloudflare Workers `webcrypto_modern_algorithms` support will enable optional hybrid ML-KEM / ML-DSA signatures for outgoing webhooks and encrypted form/lead exports without non-permissive native C crates.

---

## 6. Gate 1 — Rust/Wasm fallback criteria

**Ceiling:** 15 cumulative hours of *toolchain or runtime* debugging in Phase 0/1. That covers `worker-build` and `wasm-bindgen` breakage, `workers-rs` API gaps, D1 binding issues, wasm size or startup limits, and Rust-only CI failures. Feature work and normal bugs do not count.

**Triggers:**
- the ceiling is exceeded
- a blocking `workers-rs` limitation has no workaround within 2 hours
- the wasm bundle can't stay inside the Workers free-plan size limit
- cold-start or CPU limits are exceeded on the free plan

**Fallback target:** Astro (static output) for pages, and TypeScript + Hono on Workers for `/api/*`.
- **What carries over unchanged:** the IR/pack schema contracts and JSON Schema, the D1 migrations, `_headers`, the Playwright, axe and Lighthouse tests, pack linters (Node), the header parity check, and CI.
- **What gets rewritten:** `crates/sws-security` and `crates/sws-worker-site` become TypeScript/Hono modules under `core/api/src/*.ts`, with the same routes, JSON bodies, validation rules and middleware (`app.use('*', securityHeaders)`).
- **Layout:**
  - `core/web/` holds Astro, reading tenant/site configuration.
  - `core/api/` holds Hono.
  - `wrangler.jsonc` keeps the same `assets` and `run_worker_first`.

**Decision rule:** when a trigger fires, stop, log it below, and get explicit sign-off from the user before switching.

### Gate 1 log
| Date | Hours | Cumulative | Issue | Outcome |
| --- | --- | --- | --- | --- |
| 2026-11-24 | 0 | 0 | Phase 0 scaffold: `cargo test`, `cargo check --target wasm32`, `worker-build` and `wrangler dev` all working first time | — |
| 2026-11-27 | 0 | 0 | #61 Studio Worker scaffold: wasm32 clippy, `worker-build --release`, local D1 migration and `wrangler dev` all worked first time; no toolchain debugging | — |
| 2026-11-27 | 0 | 0 | #63 bounded asset stores: D1 BLOB bind/read (`Uint8Array` in, `Vec<u8>` out), atomic D1 batches, R2 put/get/list/delete and `worker-build --features` all worked against local `wrangler dev` first time; the only debugging was SQLite semantics (`INSERT OR IGNORE` also swallows CHECK failures), which is feature work, not toolchain. Independent-review fixes (streamed `FixedLengthStream` R2 puts and `Response::from_stream` worked first time in workers-rs 0.9; no toolchain debugging). Final race-closing round (commit safety margin, ambiguous-batch re-read, download slot deadline, local-store repair): no toolchain debugging | — |
| 2026-11-27 | 0.5 | 0.5 | #62 hibernating Durable Object sessions: `#[durable_object]` needs `worker::wasm_bindgen` in scope (minutes); an echoed close code 1005 is rejected by workerd (minutes); local workerd delays the Node client's close event ~10 s when the server closes from an alarm, although the close frame is on the wire within ms (investigated with a raw socket, worked around in the test). No blocker; the WebSocket Hibernation API, DO SQLite and alarms all worked | Under the 15 h ceiling |
| 2026-11-27 | 0.4 | 0.9 | #62 review fixes: workers-rs 0.9 has no `storage.transactionSync` wrapper (only the async KV `transaction`); reached it through `js_sys::Reflect` plus `ScopedClosure::borrow_mut` (a borrowed, non-`'static` closure; compiled first try) and proved in workerd that it exists and rolls DO SQL back; the Node client again does not report the close event when the server closes from a non-message path (`/internal/revoke`), so the test stopped awaiting it. No blocker | Under the 15 h ceiling |
| 2026-11-27 | 0.2 | 1.1 | #62 wake-up and transaction edge-case fixes: the pure transaction wrapper, the guarded `ALTER TABLE` and the `workspace_id` resolution all compiled for wasm32 on the first try; no toolchain or runtime debugging beyond reading the workerd log of a failing test | Under the 15 h ceiling |

---

## 7. Two-zone IP & trademark firewall

- **Zone A, public or publishable:**
  - Open-source SWS core (`crates/`, `apps/`, `packages/`, `core/`, `sites/`), licensed under `MIT OR Apache-2.0`
  - Open-source reference pack `packs/hospitality/` (`MIT OR Apache-2.0`), including its fictional showcase fixture `packs/hospitality/demo/venue.json`
  - Fixtures, tests, docs, and screenshots or portfolio material
- **Zone B, private:** `private/` (gitignored), real client tenants (kept in a private repo or under NDA), prospect dossiers, client exports such as zone files and subscriber CSVs, and credentials (`*.env`, `.dev.vars`).

**Rules:**
1. Zone A never contains real third-party venue names, logos, photos, menus, colors copied from a real brand, addresses or phone numbers. Never include real client or prospect trademarks in demos, fixtures, tests, docs, screenshots or commit messages.
2. Demo data uses fictional conventions: invented street names, the `555-01xx` phone range, and `.example` domains.
3. Material never flows from Zone B into Zone A. A pattern learned from a client engagement may be generalized into SWS core or a pack only after removing every client-identifying detail.
4. SWS core (`crates/`, `core/`) must stay tenant-agnostic and industry-agnostic: tools take paths or IR inputs, there are no hard-coded tenant names, and rendered output (`core/public`) is build output only.
5. Pre-commit check: keep any real-client denylist regex in a gitignored local pre-commit hook or `private/` so Zone A never stores real business names.

---

## 8. Licensing plan for SWS core

- **Core licenses:** Dual **`MIT OR Apache-2.0`** across `crates/*`, `apps/*`, `packages/*`, `core/`, `sites/*`, and `packs/hospitality/`.
- **Integrations:** Tracked integration packages under `integrations/` carry their own license; `integrations/devvit-release-bot` is **`BSD-3-Clause`** (permissive, never a Rust crate dependency, so the `cargo deny` gate is unaffected).
- **Dependency gate:** `cargo deny check` (`deny.toml`) allows only `MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unicode-DFS-2016`, and `CC0-1.0`, plus narrowly scoped per-crate `Unicode-3.0` exceptions for ICU/`unicode-ident` crates. Copyleft (GPL/AGPL/LGPL/MPL) and source-available (SSPL/BUSL) licenses are rejected. (Notably, `sws-css` is pure Rust without `lightningcss` or `cssparser`.)
- **External vertical packs:** Third-party or external industry packs are decoupled behind `sws-plugin` and may be distributed on independent release tracks under their own licenses.

---

## 9. Compliance summary

- **WCAG 2.2 AA (SWS Core):**
  - Native semantic HTML, exactly one `<h1>` per page, sequential headings with no skipped levels, landmark regions (`header`, `nav`, `main`, `footer`), skip links, `lang` attribute.
  - Contrast >= 4.5:1 for normal text (>= 3:1 for large text/UI), visible `:focus-visible` outlines, targets >= 24x24 CSS px, `<label>` + `aria-describedby` + `aria-live` status regions on progressive-enhancement forms.
  - Zero accessibility overlay widgets (no accessiBe, UserWay, AudioEye, etc.).
  - Automated gates: `npm run test:a11y` (axe `wcag22aa`) and `npm run lhci` (Lighthouse accessibility = `1.0`).
- **CAN-SPAM (SWS Core `/api/newsletter`):**
  - Explicit unchecked consent checkbox, server-stamped `consent_timestamp` and `source_route` in D1, unsubscribes/bounces never silently re-subscribed, and physical mailing address in outbound emails.
- **Semantic Menus & Virginia ABC (`packs/hospitality`):**
  - Menus render as semantic HTML plus `Menu`/`MenuSection`/`MenuItem` JSON-LD (never PDF-only).
  - Advisory VA ABC linter (Node + Rust) flags prohibited drink promo language and happy-hour start or end times inside the 21:00–05:59 overnight window per 3 VAC 5-20 and 3 VAC 5-50-160; human sign-off is required before client publication (not legal advice).

---

## 10. Studio and Builder design alignment (v0.2 onward)

This section records the decisions stated by the Studio and Builder release issues (#54 to #88). The design document those issues cite is not in this repository. Where an issue does not decide something, it is labelled **assumption** or **open question** below and in `ROADMAP.md` ("Open assumptions and questions"). Nothing here weakens §5 (dual security headers), §6 (Gate 1) or §7 (two-zone firewall).

### Rust core, thin TypeScript shell

- Canonical IR, the command reducer, undo/redo, validation, contrast diagnostics and compilation stay in Rust (`sws-ir`, `sws-compiler`, `sws-css`). One versioned command batch with an atomic Rust apply path is shared by the CLI, MCP, browser and Studio (#55), keyed by stable node IDs (#54).
- The browser parses IR once into an opaque Rust-owned Wasm session (`crates/sws-wasm::WasmEditingSession`) and never mirrors canonical IR or validation in JavaScript (#70). The TypeScript layer is limited to generated types and schemas (#56), the `StudioEngine` wrapper (#70, `@solo-website-system/studio-engine` with optional `MessagePort` adapter), client transport (#75) and the editor shell (#77, Preact and Signals). The earlier "pure-Rust Studio frontend" wording is retired.
- The canvas is script-free: compiler-produced markup (`crates/sws-compiler/src/preview.rs`) in an opaque sandboxed iframe (`sandbox="allow-scripts"`, `referrerpolicy="no-referrer"`, `CANVAS_HEADERS`) with a validated `MessageChannel` nonce handshake, Constructable Stylesheets (`CSSStyleSheet.replaceSync`), and Idiomorph keyed section morphing (`@solo-website-system/canvas-bridge`, `5,930 B` gzipped), and no user scripts or third-party widgets (#72). Release-Wasm Chromium benchmarking (`npm run bench:token-scrub`) records `p50 = 1.30 ms`, `p95 = 1.50 ms` (< 16 ms budget) from input event through Wasm and visible CSS update during sustained token scrubbing (#71).
- Pack frontends stay out of Rust and hospitality rules stay out of the generic UI (#74).

### Command log instead of CRDT

Each site's Durable Object session keeps a snapshot, a monotonic command log and expiring soft presence, and checkpoints every 50 commands or on save/publish (#62). Stale batches are rebased only for explicitly tested independent field updates. Stale structural commands and incompatible undo are rejected with actionable conflicts. Collaborative undo is a new inverse command, and operation IDs are idempotent. The former `ProjectRoom` CRDT/patch wording is retired. The class is `SiteSession` (binding `SITE_SESSION`, one object per `workspace_id/site_id`, SQLite-backed so it stays cardless). The protocol, conflict rules, checkpoint policy, bounds and the authorization recheck bound are in `docs/STUDIO_SESSIONS.md`.

### Cardless default, opt-in R2

- Default asset storage is size-capped D1 blobs when R2 is unbound. R2 is an explicit opt-in. R2 uploads that declare a `Content-Length` are streamed through a counting, hashing tee; all other uploads are buffered (see "Memory model" below). Both use concurrency-safe quota reservations and count actual bytes (#63). Local filesystem storage stays out of Wasm.
- Authentication is self-hosted GitHub OAuth with one bootstrapped owner and explicit invitations. Cloudflare Access, a card or an auth SaaS is never a default dependency (#60, #65). Edit-only credentials cannot publish or activate production.
- Provisional cardless envelope (#63, to be tested with #69): up to 20 pages, 1 MiB per uploaded asset, 50 MiB of stored assets per site.
- Application caps and alerts reduce billing risk but are not provider-side hard stops.

### Studio asset storage (#63)

Implemented in `crates/sws-assets` (pure policy plus a native-only local store), `crates/sws-worker-studio` (`assets_api`, `asset_repo`, wasm glue `assets_http`) and `migrations/0002_asset_store.sql`. **Every number below is a provisional project constant, not a platform fact. They stay assumptions until verified on a fresh Cloudflare account (#59, #69).**

**Application caps and alerts reduce billing risk but are not provider-side hard stops.** The caps below are enforced by this Worker's code and by `CHECK` constraints; they do not stop Cloudflare from billing if the account is configured with a payment method, if another Worker or tool writes to the same resources, or if a limit changes. Set provider-side usage notifications and budgets yourself, and keep R2 unbound (the cardless default) if you do not want any chance of R2 charges.

| Limit (provisional) | Cardless D1 (default) | Opt-in R2 | Constant |
| --- | --- | --- | --- |
| Pages per site | 20 (checked by the compiler/IR work, #69) | 20 | `MAX_PAGES_PER_SITE` |
| Bytes per uploaded asset | 1 MiB | 5 MiB | `AssetLimits::max_asset_bytes` |
| Stored plus reserved bytes per site | 50 MiB | 500 MiB | `max_site_bytes` |
| Stored plus reserved bytes per workspace | 150 MiB | 2 GiB | `max_workspace_bytes` |
| Assets per site | 500 | 5000 | `max_site_assets` |
| Generated preview: per artifact / per site / retention / keep newest | 5 MiB / 10 MiB / 24 h / 3 | same | `PREVIEW` |
| Generated export: per artifact / per site / retention / keep newest | 10 MiB / 20 MiB / 7 d / 2 | same | `EXPORT` |
| Generated artifacts, whole workspace | 40 MiB (separate from the asset budget) | same | `MAX_WORKSPACE_GENERATED_BYTES` |
| D1 BLOB chunk | 256 KiB (a `CHECK` rejects rows over 512 KiB) | n/a | `CHUNK_BYTES` |
| Reservation lifetime | 10 min | 10 min | `RESERVATION_TTL_SECS` |
| Upload working memory per isolate | 12 MiB, then `503 upload_busy` + `Retry-After` (each upload is charged its real copies: 3x reserved for D1, 2x for buffered R2, 512 KiB for streamed R2) | same | `MAX_INFLIGHT_UPLOAD_BYTES`, `upload_memory_cost` |
| Concurrent downloads per isolate | 16, then `503 download_busy` + `Retry-After` | same | `MAX_INFLIGHT_DOWNLOADS` |
| Blob bytes in the whole D1 database (all workspaces: D1 assets, generated artifacts, live reservations) | 400 MiB, then `503 database_capacity_exceeded` | not applied (bytes are in R2) | `MAX_DATABASE_BLOB_BYTES` (provisional, vs an assumed 500 MB database) |

Assumptions to verify: a D1 row/value tops out around 2 MB (`D1_ROW_LIMIT_ASSUMED_BYTES`, hence 256 KiB chunks); a Worker isolate has 128 MB of memory (hence the in-flight guard); Workers Free D1 and request limits leave room for 50 MiB per site; R2 needs a payment method. The preview budget is used by the draft-preview route (#67, `docs/STUDIO_PREVIEWS.md`); export producers arrive with later issues. The budgets, reservations, retention SQL and reconciliation are in place and tested now.

**Generated artifacts (what is enforced today).** `RESERVE_GENERATED` counts only UNEXPIRED artifacts and reservations toward the per-site and per-workspace budgets, enforces `max_artifact_bytes` and the database-wide cap in SQL, and `GENERATED_COMMIT` (built by `generated_commit`, which clamps `expires_at` to `created_at + retention`; the SQL refuses anything longer) commits only against a clock read immediately before the commit. Generated artifacts are **D1-only** (`CHECK (storage_backend = 'd1')`) until #64/#66 define an R2 key scheme and an R2 sweep for them, so an R2 generated row, and therefore an unswept generated R2 object, cannot exist. Deleting an artifact (retention sweeps included) deletes its chunks through an `AFTER DELETE` trigger. The excess sweep is batched like the others.

**Backend selection.** New uploads go to D1 BLOB chunks unless `STUDIO_ASSET_BACKEND=r2` is set. R2 additionally needs the `MEDIA_BUCKET` binding (a commented opt-in in `deploy/cloudflare/wrangler.studio.example.jsonc`). `STUDIO_ASSET_BACKEND=r2` without the binding answers `503 r2_not_configured` with the fix in the message; there is no silent fallback, because the caps differ. Each `assets` row records its own backend, so existing assets keep being served after the setting changes. The local filesystem store exists only in native code (`sws_assets::local`, `solo assets`), never in the Worker.

**Routes** (all authenticated with a session cookie or a bearer token (#65, `docs/STUDIO_SESSIONS.md`) and tenant-scoped; without a credential `401 unauthenticated`; cookie-borne writes need the Studio `Origin`): `GET /api/sites/{ws}/{site}/assets` (list, usage, limits, backend diagnostics), `PUT|GET|DELETE /api/sites/{ws}/{site}/assets/{sha256}`, `POST /api/sites/{ws}/{site}/assets/reconcile`. A caller must be a member of `{ws}` (otherwise a uniform `403 forbidden`). Assets are served only as an allowlisted non-HTML type (`png`, `jpeg`, `gif`, `webp`, `avif`, `woff2`; no SVG or PDF), as an attachment, with `nosniff`, the `studio` security-header profile (§5) and `Cache-Control: no-store`. The declared `Content-Type` must match the file's magic bytes.

**Reservation algorithm.** Usage is `committed rows + live reservations` (no counter to drift). A reservation is one conditional `INSERT ... SELECT ... WHERE` that checks the site bytes, workspace bytes and site asset count in the same statement; D1 serialises writes, so two concurrent requests can never both pass a check that only one of them fits. The reserved size is the validated `Content-Length`, or the per-asset cap when it is absent (chunked uploads). The body is read through a byte counter limited to that reservation: `Content-Length` is never trusted, over-cap bytes are rejected mid-stream (`asset_too_large`, or `content_length_mismatch` if a declared length is exceeded), and SHA-256 and the sniffed type are verified before the asset is committed. Commit is one atomic D1 batch (asset row with the actual size, chunks, reservation delete). **Commit liveness is judged against a clock read immediately before the commit batch** (`ASSET_COMMIT ?11`), not the request-start time (which only stamps `created_at` and the reservation): a slow upload that outlives its reservation is refused with `409 reservation_expired`, its own R2 object is deleted, the reservation is released and nothing is stored. The commit statement is bound to that read PLUS a 30 s safety margin (`COMMIT_SAFETY_SECS`; the same for generated artifacts), so a commit inside the last 30 s of a reservation is refused too. That is what makes the orphan sweep's age rule true with room to spare: the sweep waits for the reservation TTL plus 300 s (`ORPHAN_MIN_AGE_SECS` = 900 s, a host test asserts it exceeds TTL + commit margin), so an object old enough to sweep belongs to a reservation that stopped being able to commit at least 330 s earlier, which absorbs clock differences and the duration of the commit batch. (A database-clock floor on the commit bound was considered and declined: it would couple the SQL tests to wall-clock time.) If the commit batch itself errors, the outcome is ambiguous (the batch may have committed): the Worker re-reads whether a row references its object key and discards the object only when none does; if the re-read also fails the object is kept and the age-gated sweep decides later. Generated-artifact commits clamp `expires_at` into `created_at + 1 ..= created_at + retention`. Any failure releases the reservation; an abandoned request's reservation simply stops counting at `expires_at`. The database-wide cap is part of the same conditional `INSERT` (`?10`; D1 assets + generated artifacts + live reservations of every workspace, as one aggregate). Reservations are counted whatever their backend, which is conservative for R2.

**Memory model.** D1 uploads are buffered (the body must be hashed and sniffed before any chunk is written), allocated at the reserved size up front and charged three copies to the in-flight guard (body, chunk statements, binding copy). R2 uploads with a `Content-Length` are streamed through a counting, sniffing and hashing tee into a fixed-length R2 put and are charged only a stream window; the object is kept only if the size, type and hash verify, otherwise it is deleted. R2 uploads without a `Content-Length` are buffered (two copies). Downloads are streamed one D1 chunk (or one R2 stream window) at a time behind a separate admission guard, hashed as they flow; a size or hash mismatch errors the stream at its end (the client sees a failed transfer, never silently wrong bytes) rather than buffering the whole asset; downloads therefore never carry a `Content-Length`. Each download slot records its admit time and a slot older than 120 s counts as free, so a response stream the runtime drops without cancelling cannot leak a slot forever (a download slower than that merely admits one extra). The usage returned by the list route and by quota refusals carries the caller's own site and workspace figures plus a `database_has_headroom` boolean; the database-wide byte total spans every tenant and is never returned. The first D1 chunk is read before the response starts, so a missing asset is a clean `502 store_failed`.

**R2 object keys.** Every upload writes its OWN object, `<workspace>/<site>/<sha256>/<reservation-id>`, recorded in `assets.object_key` (unique; `CHECK` ties it to the `r2` backend). A delete, a re-upload of identical bytes and the orphan sweep can therefore never act on the same object: a delete removes only the key of the row it deleted, a losing duplicate upload removes only its own key, and the sweep removes only keys no row references. Deleting a row by any route, including a site or workspace cascade, runs an `AFTER DELETE` trigger that removes its D1 chunks and tombstones its R2 key in the same transaction (`r2_tombstones`); the delete route (an exact delete: it binds the object key it read, so a replaced row is left alone) and every reconcile in that workspace drain the tombstones. Tombstones left by deleting a whole workspace or the last site of a workspace, and R2 prefixes under a deleted site, cannot be drained through a site-scoped reconcile route (none can authorise it any more): they need an operator-level drain job, owned by the publish/offboarding work in #64 and #66 (open).

**Reconciliation** (`POST .../assets/reconcile`, bounded to 100 rows per step, idempotent, `more: true` means call again): delete expired reservations, expired and excess (beyond keep-newest) generated artifacts, D1 assets whose chunks do not add up to their size, chunks whose owner is gone, tombstoned R2 objects, and (with R2 bound) R2 objects that no asset row references (exact `object_key` match) and that are older than `ORPHAN_MIN_AGE_SECS` (reservation TTL plus 300 s; a younger object may belong to an in-flight upload). The R2 listing is paged: the response carries `next_cursor` when more objects remain; pass it back as `?cursor=` to continue past the first page. There is no scheduled trigger yet; call it from the publish pipeline or a cron trigger added later. The Workers runtime is not asked to run it implicitly.

**Error codes** (`{"ok":false,"error":...,"message":<actionable hint>}`): `unauthenticated`, `forbidden`, `site_not_found`, `asset_not_found`, `invalid_sha256`, `empty_asset`, `content_length_mismatch`, `asset_too_large`, `unsupported_content_type`, `content_type_mismatch`, `sha256_mismatch`, `site_quota_exceeded`, `workspace_quota_exceeded`, `site_asset_count_exceeded`, `generated_budget_exceeded`, `reservation_expired`, `r2_not_configured`, `asset_backend_invalid`, `upload_busy`, `download_busy`, `database_capacity_exceeded`, `store_failed`.

**Local store.** `sws_assets::local` keeps all state on disk under an exclusive `File::lock` on `<root>/.lock` (held around reserve, commit, delete and reconcile, not while a body streams), so separate handles or processes can never over-commit. Uploads stream to `create_new` temp files (`.up-<pid>-<nanos>-<n>.tmp`) that never clobber another upload's file, hash while streaming, and re-read the clock at commit (refusing `reservation_expired`, including inside the 30 s safety window) and are `fsync`ed before the rename. A re-upload of bytes whose committed file is truncated or tampered with repairs it (the verified temp file replaces it). Reconciliation reads the store's own injectable clock, never a caller-supplied time, and removes only temp files and unreadable (empty or unparsable) reservation files whose mtime is older than `ORPHAN_MIN_AGE_SECS`; `get` re-hashes the file and fails closed on tampering.

**Tests.** Host unit tests (`cargo test -p sws-assets -p sws-worker-studio`), SQL-level tests against the real migrations (`tests/unit/studio-assets.test.mjs`, part of `npm run verify`), and the server-dependent local integration test (`npm run test:studio:assets`, CI only) that builds the Worker with the test-only `insecure-dev-auth` feature into a separate output directory and runs D1, R2 (local simulation, binding present only in the generated test config) and unbound-R2 servers. `npm run check:studio:release` (static, in `npm run verify`; CI adds `--require-artifact` to scan the release Wasm for every `X-Sws-Dev-*` header name, the fence var and `/api/dev/`) guards that no release build contains that feature. The test build alone honours `X-Sws-Dev-Now` (an offset in seconds from the real clock), `X-Sws-Dev-Commit-Skew` (extra seconds at the commit clock read, simulating a slow body), `X-Sws-Dev-Batch` (a smaller reconcile batch) and `X-Sws-Dev-Fail-Put` (an injected R2 put failure), `X-Sws-Dev-Fail-Batch-After-Commit` (the commit batch reports an error after it committed) and `X-Sws-Dev-Hold-Slot` (leaks that request's download slot). Like the session route, the asset routes honour every `X-Sws-Dev-*` header only behind the dev-auth runtime fence (`SWS_INSECURE_DEV_AUTH=1`, passed by the test with `--var`, AND a loopback `Host`); otherwise they are ignored and the routes answer 401. The integration test also corrupts a D1 chunk and an R2 object with same-size bytes through the local Wrangler tools and asserts the client transfer fails, and aborts downloads mid-stream to prove the slots come back.

### Cloud quota values are assumptions

All Cloudflare Workers, D1, Durable Object, Queue and R2 limits, quotas and prices are **assumptions until verified** against current Cloudflare documentation and evidence from a fresh Workers Free account (#59, #63, #69). This document intentionally states no authoritative platform numbers; the sub-1 KB queue pointer (#64), the 50-command checkpoint (#62) and the 20-page/1 MiB/50 MiB envelope are project targets, not platform facts.

### Publish path

- Publishing compiles against an immutable revision, off HTTP handlers, through an asynchronous job pipeline (#64). Studio uploads compiled static assets to the standalone edge Worker through Cloudflare Direct Upload Assets, preserving `run_worker_first: ["/api/*"]` and the existing D1/Turnstile bindings (#66). Visitors are served with Studio unavailable.
- Server-side compilation is the default only if #59 shows repeatable Free-plan headroom (queue wall time is not CPU time). Otherwise the documented cardless path is CLI compile, local shared Rust verification, then upload of a revision-pinned artifact manifest with a publish-scoped credential (#59, #64, #68). CLI-built artifacts are labelled as such and never presented as independently server-built.
- Draft previews are served from a separate, non-indexed origin (#67; `STUDIO_PREVIEW_ORIGIN`, reference in `docs/STUDIO_PREVIEWS.md`). Rollback is a new audited action on a retained verified deployment and never rewinds editable IR (#66).
- The Direct Upload sequence, the per-target activation lease and revision order, ambiguous-outcome reconciliation, rollback compatibility rules and the API token scope are in `docs/STUDIO_PUBLISH.md` (#66).
- Static and Worker security-header parity (§5) must hold for published and exported sites (#69, #82).

### Studio publish jobs (#64)

Implemented in `crates/sws-worker-studio/src/publish/` (pure: `job.rs` state machine, `manifest.rs`, `sql.rs`, routing and step decisions in `mod.rs`; wasm glue: `authz.rs`, `http.rs`, `drive.rs`) and `migrations/0004_publish_jobs.sql` (`publish_jobs`, `publish_artifacts`). Per the maintainer decision on #59, the CLI compile-and-upload path (#68) is the v0.2.0 default and server-side compilation is a later opt-in.

- **Enqueue.** `POST /api/sites/{workspace_id}/{site_id}/publish` takes a JSON body (at most 256 KiB) with a client idempotency key and a manifest (`sws-artifact-manifest/1`: the `revision_id`, the revision IR SHA-256 the CLI compiled, compiler name and version, and every file's relative path, SHA-256 and size, plus the declared count and total). The handler validates the manifest, checks that the revision exists in this site with that digest, writes the job and its canonical manifest in one D1 batch, and answers `202` with the job. It never compiles. A retry with the same key and manifest returns the same job; the same key with another manifest is `409 idempotency_conflict`. That check runs before the revision check, so the conflict holds even when the new manifest names a missing or mismatched revision. `GET .../publish/{job_id}` returns the job. Limits (`sws_assets::limits::PUBLISH_ARTIFACT`, provisional) are 1,000 files, 5 MiB per file, 100 MiB in total, 256-byte paths and 16 segments; at most 3 unfinished and 50 new jobs per site per day (`429 publish_busy`); finished jobs are pruned after 30 days except each site's newest `ready` job.
- **Manifest rules.** Paths are relative, `/`-separated `[A-Za-z0-9._~-]` segments with no empty, `.` or `..` segment, no dot-segment other than `.well-known`, and no exact or case-folded duplicate. The Cloudflare control files `_headers`, `_redirects`, `_routes.json` and `_worker.js` are refused (`reserved_path`): Studio owns them, so a published build cannot weaken the security headers (§5) or ship Worker code. Studio stores no file bytes in this phase; checking the bytes against these digests belongs to the upload step (#66).
- **Authorization.** Every publish route (enqueue and job status) goes through one function, `publish::authz::require_publish`, using the #65 credentials and policy (`docs/STUDIO_SESSIONS.md`): authenticate a session cookie or bearer token (`401 unauthenticated`), require the Studio `Origin` on a cookie-borne `POST` (`403 forbidden_origin`), read the caller's current role in the workspace from D1, then `auth::policy::authorize` with the publish permission, then the site (`404 site_not_found`). Owner and publisher roles only (`403 forbidden_role`); a token must be bound to this workspace (`403 forbidden`, the same answer as a non-member) with scope `publish` or `activate` (`403 insufficient_scope` for an edit-only token); a browser session must have signed in within the last 15 minutes (`401 reauth_required`). The dev identity exists only in the `insecure-dev-auth` test build, behind its runtime fence.
- **State machine.** `queued → validating → uploading → ready`, any unfinished phase `→ failed`; a `server` job goes `queued → compiling`, which is not implemented and fails with `server_compile_disabled` (or `server_compile_unimplemented` when `STUDIO_SERVER_COMPILE=1`). A driver first claims a job with one conditional `UPDATE … WHERE phase = ? AND attempt = ?` that increments `attempt` and takes a 120 s lease; every later write is guarded by the same `(phase, attempt)`, so a duplicate delivery or a racing or late driver changes zero rows. Transient failures stay in their phase and back off (30 s doubling, capped at 1 h) for at most 5 attempts, then fail with `retries_exhausted` and the phase kept in `error_phase`; permanent failures record their own code (`revision_missing`, `artifact_missing`, `manifest_invalid`, `revision_mismatch`). A driver that crashes leaves its lease; once it expires the next run resumes the job from the phase it reached. `validating` re-checks, off the request path, that the revision still exists with the compiled digest and that the stored manifest is intact and within today's limits. `uploading` is the seam #66 fills (`drive::stage_for_activation`); today it calls no Cloudflare API, and `ready` means validated and ready to publish, not live.
- **Origin.** CLI jobs are `origin = cli` with `server_verified = 0`, and a table CHECK makes a verified CLI job impossible. Responses say the same; nothing presents a CLI artifact as compiled or verified by Studio.
- **Drivers.** The Cron Trigger (`#[event(scheduled)]`, `*/5 * * * *` in the deploy example) is the Workers Free driver and the recovery sweep everywhere: it drives up to 5 due jobs per run (queued, backing off, or with an expired lease), sized to stay within an assumed 50 D1 queries per invocation. A Queue is optional: when a `PUBLISH_QUEUE` producer is bound, enqueue also sends a pointer (`{v, workspace_id, site_id, job_id, revision_id}`, asserted under 1 KiB) and the `#[event(queue)]` consumer runs the same driver. A lost message or failed send only adds latency, because the cron recovers the job. Asset reconciliation is not run by the cron: it is per site, needs an R2 listing cursor, and stays on its authenticated route.
- **Tests.** Host tests for every transition, illegal edges, duplicate delivery, interleaved and crashed drivers, retry exhaustion, backoff and the pointer size; manifest tests with hostile input; SQL tests against the real migrations (`tests/unit/studio-publish-sql.test.mjs`, in `npm run verify`); and `npm run test:studio:publish` (CI only), which runs a queue-less server driven through `wrangler dev --test-scheduled` and a server with a local Queue, and proves authorization with real sessions and scoped tokens seeded into local D1 (edit-only token, other-workspace token, editor session, stale session and a cookie `POST` without the Studio `Origin` refused; publish and activate tokens and a fresh owner session accepted). That test build alone has `POST /api/dev/publish-drive` (behind the dev-auth runtime fence), which runs the same driver with a clock offset and injected crashes or transient failures.

### Studio CLI sync, publish and opt-in R2 (#68)

- **Native CLI (`solo studio ...`).** Implemented in `crates/sws-cli/src/studio_cmd.rs` and `crates/sws-cli/src/http_client.rs` using blocking HTTP/1.1 over `TcpStream` and pure-Rust TLS (`rustls` + `rustls-rustcrypto` + `rustls-native-certs`; plain `http://` is permitted only for loopback hosts in local `wrangler dev` tests), with zero Node.js, `wrangler`, or `curl` subprocesses.
  - `solo studio login` saves the Studio URL and bearer token outside the repository with mode `0600` (`$XDG_CONFIG_HOME/solo/studio.json` or `$HOME/.config/solo/studio.json`).
  - `solo studio pull` / `solo studio push` use `GET|POST /api/sites/{ws}/{site}/sync`, which forwards to the site's `SiteSession` Durable Object (`/internal/sync`) so CLI clients and live WebSocket clients share one monotonic log, rebase/conflict engine, `op_id` idempotency, and `site_revisions` checkpointing. Cookie `POST`s require the Studio `Origin` (CSRF check); `batch`, `undo`, and `save` checkpoints require `Permission::Edit`, while `seed` and `publish` checkpoints require `Permission::Publish`.
  - `solo studio publish` is the v0.2.0 cardless default path: it runs local shared Rust verification and deterministic compilation, refuses on any error, obtains/pins an immutable `(revision_id, revision_sha256)`, submits the manifest to `POST /api/sites/{ws}/{site}/publish` (and optionally uploads the bundle to `PUT /api/sites/{ws}/{site}/publish/bundles/{manifest_sha256}` when `--bundle` is passed and the endpoint is present), and reports **compile**, **upload**, and **activation** stages distinctly with `origin: cli` (`server_verified: false`). `solo studio status` inspects `GET /api/sites/{ws}/{site}/publish/{job_id}` and distinguishes `origin: cli` from `server`.
  - `solo studio enable-r2` prints exact `wrangler` commands, the `wrangler.studio.jsonc` diff (`MEDIA_BUCKET` + `STUDIO_ASSET_BACKEND="r2"`), and cardless vs. R2 quotas without implicitly provisioning any cloud resources.
- **MCP reducer wiring (`crates/sws-cli/src/mcp.rs`).** `apply_command_batch` executes versioned `CommandBatch` mutations through `sws_ir::edit` (uid addressing, lossless gate, atomic batch, restorable check) without baking pack contributions into saved IR. Legacy `apply_ir_patch` is retained as a deprecated wrapper routed through the shared `sws_ir::edit` reducer without baking pack contributions. All MCP tools run locally without Node.js.
- **Tests.** `npm run test:studio:cli` (`scripts/test-studio-cli.mjs`, ports `8804-8805`, lock `/tmp/solo-studio-8804.lock`) exercises the compiled `solo` binary against local `wrangler dev` for `pull → solo edit → push → pull` round-trips, `409` conflict reporting, token scope rejections (`edit` vs `publish`), and `solo studio publish` / `status` / `enable-r2`.

### Saves, sync and export

- File saves are explicit. `Saved to file` appears only after a successful write, `Synced to Studio` only after the revision is acknowledged, and queued edits are neither (#75, #77). Automatic browser draft recovery is deferred until tested.
- Local IR open and edit work without a Studio account (#75). `solo export` output runs with no Studio dependency (#79, #82: verified via `solo export --verify` and `npm run test:export:verify`), supports opt-in `.githooks/pre-commit`, `.github/workflows/deploy.yml`, and `--static` Wrangler config (#191), and enforces Wasm, frontend bundle, startup, and permissive license budgets (`npm run check:budgets`, `npm run check:licenses`, #81). GitOps uses a verified downloadable export (`docs/GITOPS_EXPORT.md`, #80). GitHub PR creation, `repository_dispatch` and automated production deployment are out of scope for v0.3.
- Built-in 10-starter catalog (`crates/sws-compiler/src/starters.rs`, #97), self-hosted OFL-1.1 WOFF2 font catalog (`core/fonts/manifest.json`, #98), `#63`-bounded responsive media resizing & crop/focal CSS (`crates/sws-compiler/src/media.rs`, `crates/sws-cli/src/media.rs`, #99), and bounded offline static site folder/ZIP import (`crates/sws-import`, `docs/STATIC_IMPORT.md`, #83–#88) operate strictly without third-party font/image CDNs or remote runtime dependencies.
- Third-party runtime pack loading is deferred (#73). Statically linked Rust packs, including `packs/hospitality`, cover launch (#74, #78).

### Phase exits

| Milestone | Phase exit |
| --- | --- |
| `v0.2.0-alpha.1` IR Command & Schema Foundation | Local native/Wasm editing slice passes before Studio: stable IDs, explicit legacy upgrade, undo/redo, lossless save/reopen, byte-identical production output, schema drift check, reproducible Wasm tooling |
| `v0.2.0-beta.1` Studio Control Plane Core | Hibernating multi-client sessions, conservative conflicts, revocation, bounded cardless and opt-in R2 storage, async publish pipeline with an evidence-justified default compile path |
| `v0.2.0` Publish Bridge, Auth & CLI Sync | Small-site publish on a fresh no-payment-method account with the CLI and a reference sync client; R2 tested separately; failure recovery, audited rollback, header parity, independent visitor traffic |
| `v0.3.0-alpha.1` Opaque Wasm Session & Isolated Canvas | Script-free sandboxed canvas, p95 input-to-preview under 16 ms in a controlled token scrub, verified focus, scroll, instrumentation and origin isolation |
| `v0.3.0-beta.1` Builder, Inspector & Pack Hooks | Accessible editing of fictional demo menus, hours and tokens with the existing Rust pack, explicit file saves, distinct sync status, live diagnostics, lossless CLI/MCP round-trips |
| `v0.3.0` Standalone Export & Release Hardening | Verified downloadable standalone export, independent Builder/canvas/export checks, Wasm and licensing budgets, signed tag-only releases from verified squash commits |
| `v0.3.1` Templates, Fonts & Media Library | Starter template exports pass the WCAG 2.2 AA gates; images resized at build time with no third-party font or image CDN |
| `v0.3.2` Pages, Navigation & SEO | Sitemap and redirects verified in CI (`check:demo:seo`, `test:export:verify`); Lighthouse SEO score does not regress |
| `v0.3.3` Visual Form Builder | Generated forms pass the WCAG 2.2 AA gates, keep native semantics, enforce unchecked CAN-SPAM consent on newsletters, mirror bounded schemas in standalone `solo export` Workers, and fail closed with `400 turnstile_required` without Turnstile (`#103`, `test:builder`, `test:export:verify`) |
| `v0.4.0` Import Static Sites | Two-page static fixture imports deterministically from folder and ZIP, edits, saves (`sws-local-project-v1`), reopens, and exports with rewritten links/copied rasters after source deletion, while side-by-side Original reference stays strictly inert (`sandbox=""`, zero scripts/forms/external requests; `#83`–`#88`, `npm run test:import`) |
| `v0.5.0-alpha.1` Collections & Content Model | Collections round-trip losslessly, native and Wasm output stay byte-identical, legacy files build without writes |
| `v0.5.0-beta.1` Blog, Search & Media Content | Demo gains a blog and gallery passing the a11y and header gates |
| `v0.5.0` Multilingual, Scheduling & Restore Points | Scheduled post publishes on time on a cardless account; restore returns to an earlier revision with an audit trail |
| `v0.6.0-alpha.1` Inbox, Contacts & Webhooks | Tenant-scoped, exportable, log-redacted submissions; signed, safely retried webhooks |
| `v0.6.0-beta.1` Analytics & Consent | Default site sets no cookies and ships no third-party scripts |
| `v0.6.0` Campaigns & Engagement | Campaign sends through a BYO provider and never re-subscribes an unsubscribed contact |
| `v0.7.0-alpha.1` Visitor Identity & Catalog | Visitor sign-in on a cardless account (OAuth-only default, opt-in magic link); catalog passes a11y gates |
| `v0.7.0-beta.1` Cart, Payments & Fulfilment | Test-mode order completes with webhook-verified state and atomic inventory decrement |
| `v0.7.0` Orders, Subscriptions & Growth | Refunds and subscriptions verified in Stripe test mode; store passes a11y and header gates |
| `v0.8.0-beta.1` Core Bookings | Hospitality pack runs on the core bookings API with no regressions |
| `v0.8.0` Paid Bookings & Reminders | Deposit booking completes in Stripe test mode; reminders respect consent |
| `v0.9.0-beta.1` Gated Content & Memberships | Gated content never served to unauthorised visitors |
| `v0.9.0` Community, Courses & Loyalty | Moderation, rate limits and a11y gates pass for member-generated content |
| `v0.10.0-beta.1` Builder Import Adapters | Fixture exports from WordPress, Squarespace, Shopify and Wix import deterministically with a migration report |
| `v0.10.0` URL Mapping & GitHub Sync | Old URLs keep working through generated redirects; repo sync round-trips without data loss |
| `v0.11.0-beta.1` Setup Wizard & Domains | Non-technical tester publishes to a custom domain on a fresh cardless account using only the wizard |
| `v0.11.0` Operations & Support | Backup and restore verified end to end; PWA Studio passes the a11y gates |
| `v1.0.0-rc.1` Audits & API Freeze | Audit findings resolved or documented; pack API and IR compatibility policy published |
| `v1.0.0` Initial Release | All prior milestone exits hold on the release commit |

The separate `v0.2 — Hospitality pack feature ports` GitHub milestone (#43, #44, #45) is not part of this table.

### Names and baseline

- `workers-rs` baseline: `worker` 0.9 (`Cargo.toml`, `Cargo.lock`) with `worker-build` 0.9. It is not downgraded.
- The GitHub milestone names above are canonical. `sws-worker-studio` is the Studio Worker crate (scaffolded in #61: D1 registry, request bounds, `/api/health`; configured separately via `wrangler.studio.jsonc`); `sws-worker-site` remains the visitor Worker.
- Related runbook: `docs/WASM_TOOLCHAIN.md` (#57).

### Merge and release discipline

All pull requests into `main` are squash-merged with a conventional PR title. A PR uses a closing reference (`Closes #N`) only for issues it fully completes and `Refs #N` otherwise, and it includes its verification results. Release tags are signed and created from the verified final squash commit on `main`, never from feature-branch commits. See CONTRIBUTING §6 and §7.
