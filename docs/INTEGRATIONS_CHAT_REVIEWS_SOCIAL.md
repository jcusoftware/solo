# Integrating Live Chat, Review Widgets, and Social-Posting Schedulers

Solo Website System (SWS) ships **zero bundled vendor code**, **zero third-party scripts**, and **zero cookies** by default. Published sites remain static-first, cookie-free, and WCAG 2.2 Level AA compliant out of the box.

When a site owner chooses to connect external live chat, customer review widgets, or social-posting schedulers, SWS supports three integration patterns:

1. **Consent-gated embeds** using `ConsentConfig` and `ConsentTool` (`#122`)
2. **Static feeds and API endpoints** (`/blog/rss.xml`, `/blog/atom.xml`, `/api/events`)
3. **Signed Studio outbound webhooks** ([`docs/WEBHOOKS.md`](./WEBHOOKS.md))

> [!IMPORTANT]
> **No vendor code in SWS core.** Do not add third-party chat, review, or social SDKs into `crates/` or `core/`. All examples below use the fictional Zone A demonstration venue `shirlington-hearth-demo` (`https://shirlington-hearth.example`).

---

## BYO SMS Booking Reminders (Outbound Webhooks)

Solo does not bundle an SMS vendor SDK or store phone numbers in reminder email tables. To send SMS reminders via Twilio, Vonage, or another BYO SMS gateway, subscribe your HTTPS bridge endpoint to signed Studio outbound webhooks ([`docs/WEBHOOKS.md`](./WEBHOOKS.md)) for booking lifecycle payloads emitted by `sws-worker-site`:

```json
{
  "event": "booking.reminder_due",
  "tenant": "shirlington-hearth-demo",
  "booking_ref": "bk_a1b2c3d4",
  "start_utc": "2026-12-30T19:00:00Z",
  "resource_id": "main-room"
}
```

Verify the `X-Sws-Signature` HMAC-SHA256 header and timestamp window inside your bridge before dispatching SMS messages, and honor STOP / opt-out replies in your SMS provider. See [`docs/BOOKINGS.md`](./BOOKINGS.md) for transactional email reminders and CAN-SPAM suppression.

---

## Baseline Security Headers & Consent Model

Before adding any third-party embed, review these two platform invariants:

1. **Dual security-header mandate.** SWS enforces an identical `Content-Security-Policy` on static assets (`core/public/_headers`) and Worker `/api/*` responses (`crates/sws-security/src/headers.rs::SECURITY_HEADERS`). The default `site` profile is:
   ```text
   default-src 'self'; script-src 'self' https://challenges.cloudflare.com https://static.cloudflareinsights.com; frame-src https://challenges.cloudflare.com https://www.youtube-nocookie.com https://player.vimeo.com; connect-src 'self' https://challenges.cloudflare.com https://cloudflareinsights.com; img-src 'self' data:; style-src 'self'; font-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self' https://checkout.stripe.com; frame-ancestors 'none'; upgrade-insecure-requests
   ```
   Any CSP relaxation for a third-party origin **must** be applied to **both** `core/public/_headers` and `crates/sws-security/src/headers.rs` in the same commit (and regenerated for `sites/*/public/_headers` via `npm run sites:build`), then verified with `cargo test --workspace --locked`, `npm run check:headers`, and `npm run sites:check:headers`. Never add `'unsafe-inline'` or `'unsafe-eval'` to `script-src`.

2. **Consent gating (`#122`).** Third-party scripts that set cookies, track visitors, or connect to external vendor endpoints must be configured in `SiteDocument.consent` (`ConsentConfig` / `ConsentTool` in `crates/sws-ir/src/types.rs`). When `consent` is `None` or `tools` is empty, `crates/sws-compiler/src/consent.rs` emits zero banner HTML, zero `/js/consent.js`, zero third-party scripts, and zero cookies. When `tools` is non-empty, `consent.rs` serializes tool descriptors into `<script type="application/json" id="sws-consent-config">` and loads external `<script src="https://...">` tags **only after** the visitor explicitly accepts.

---

## 1. Live Chat Widgets

### Integration Patterns

- **Preferred (zero third-party JS):** Link directly to native contact channels (`mailto:hello@shirlington-hearth.example`, `tel:+1-703-555-0142`, or the site's Turnstile-protected contact form `/contact`). This requires no CSP changes, no consent banner, and works with JavaScript disabled.
- **Consent-gated embed:** Register the chat provider's `https://` loader script as a `ConsentTool` with `"category": "functional"` (or `"marketing"` if the vendor uses cross-site tracking).

```json
{
  "consent": {
    "banner_title": "Privacy & Optional Tools",
    "banner_body": "Shirlington Hearth works without cookies. Enable optional live chat only if you choose.",
    "accept_label": "Accept",
    "reject_label": "Reject",
    "manage_label": "Privacy settings",
    "tools": [
      {
        "id": "live-chat",
        "label": "Live Chat Support",
        "script_src": "https://chat-widget.example/embed.js",
        "defer": true,
        "category": "functional"
      }
    ]
  }
}
```

### Required CSP Changes

Update both `core/public/_headers` and `crates/sws-security/src/headers.rs` (`SECURITY_HEADERS`) with only the vendor's exact origins:

- `script-src`: add the widget loader origin (e.g., `https://chat-widget.example`)
- `connect-src`: add the widget API/WebSocket origin (e.g., `https://api.chat-widget.example wss://ws.chat-widget.example`)
- `frame-src`: add the widget iframe origin if it renders inside an `<iframe>` (e.g., `https://chat-widget.example`)
- `img-src`: add the agent avatar/CDN origin if used (e.g., `https://cdn.chat-widget.example`)

### Consent Needs (`#122`)

- **Required** whenever the widget sets cookies, stores identifiers, or opens third-party connections on page load.
- Gate the script via `ConsentConfig.tools` so `/js/consent.js` injects the `<script>` tag only after explicit opt-in.
- Keep `ConsentConfig` `accept_label` and `reject_label` equal-weight; visitors must be able to reopen preferences via the `[data-consent-manage]` trigger at any time.

### WCAG 2.2 AA Accessibility Caveats

- **No focus-obscuring floating launchers (`2.4.11` Focus Not Obscured):** A fixed bottom-right chat launcher must not cover focused links, form controls, or the consent banner when tabbing through the page. Leave `scroll-padding-bottom` or place the trigger in document flow / footer.
- **Keyboard & focus management (`2.1.1`, `2.4.3`, `2.4.7`):** The launcher and close controls must be native `<button>` elements with visible `:focus-visible` indicators and `>= 24x24` CSS px hit targets (`2.5.8`). Opening the chat panel must move focus predictably; closing with `Escape` must return focus to the launcher without trapping keyboard users.
- **Contrast & semantics:** Verify text contrast is `>= 4.5:1` (`>= 3:1` for UI components) and the widget exposes a labeled `role="dialog"` or `region` with `aria-live` announcements for incoming messages.
- **No accessibility overlay widgets:** Never use live chat or third-party scripts to inject accessibility overlays (accessiBe, UserWay, AudioEye, etc.).

---

## 2. Review Widgets

### Integration Patterns

- **Preferred (build-time or static HTML):** Render curated testimonials or review excerpts directly in static IR blocks with `Review` / `AggregateRating` JSON-LD. Zero third-party scripts, zero CSP changes, and instant LCP.
- **Consent-gated embed:** If embedding a live third-party review badge or feed widget, configure it as a `ConsentTool` (`"category": "marketing"` or `"functional"` depending on vendor tracking) or render a static `<iframe>` inside an explicit user-triggered container.

```json
{
  "consent": {
    "tools": [
      {
        "id": "reviews-widget",
        "label": "Customer Review Feed",
        "script_src": "https://reviews.example/widget.js",
        "defer": true,
        "category": "functional"
      }
    ]
  }
}
```

### Required CSP Changes

Update both `core/public/_headers` and `crates/sws-security/src/headers.rs` (`SECURITY_HEADERS`):

- **Scripted widget:** add the provider origins to `script-src`, `connect-src`, and `img-src` (for reviewer avatars or star icons), plus `frame-src` if it mounts an `<iframe>`.
- **Iframe-only embed (no third-party JS on host page):** add only the embed origin to `frame-src` (e.g., `https://reviews.example`).

### Consent Needs (`#122`)

- **Required** for any third-party review script or tracking iframe that sets cookies or fingerprints visitors. Gate via `ConsentConfig.tools` so nothing loads before visitor consent.
- **Not required** for static build-time review blocks rendered into HTML by `sws-compiler`.

### WCAG 2.2 AA Accessibility Caveats

- **Heading hierarchy (`1.3.1`):** Third-party review widgets often inject `<h1>` or skipped heading levels (`<h4>` inside `<h2>`). Audit the rendered DOM or configure the widget's heading level so the page retains exactly one `<h1>` and sequential headings.
- **Star ratings & icons (`1.1.1`):** Star ratings must expose a text alternative (e.g., `aria-label="4.8 out of 5 stars"`), not decorative `<span>` glyphs alone.
- **Carousels & auto-rotation (`2.2.2`):** Disable auto-advancing review carousels or provide accessible pause/previous/next `<button>` controls (`>= 24x24` CSS px) with `prefers-reduced-motion` support.
- **Contrast & iframes (`1.4.3`, `4.1.2`):** Every `<iframe>` must have a descriptive `title` attribute (e.g., `title="Customer reviews for Shirlington Hearth"`), and widget text/links must meet `4.5:1` contrast.

---

## 3. Social-Posting Schedulers

Social-posting schedulers (e.g., Buffer, Hootsuite, Mastodon/Bluesky cross-posters, or Zapier/Make workflows) run **out-of-band** from the visitor's browser. They do not need client-side JavaScript on the published site.

### Integration Patterns

1. **RSS / Atom Feeds (Pull):**
   - `sws-compiler` automatically emits `/blog/rss.xml` (`application/rss+xml`) and `/blog/atom.xml` (`application/atom+xml`) for blog collections (`crates/sws-compiler/src/blog.rs`), or custom `rss_path` / `atom_path` routes if configured.
   - Point your social scheduler at `https://shirlington-hearth.example/blog/rss.xml` or `/blog/atom.xml` to auto-draft or publish posts when new articles are deployed.
   - For upcoming events, poll `https://shirlington-hearth.example/api/events` (JSON) when `scheduling.events.enabled` is `true` ([`docs/EVENTS_SETUP.md`](./EVENTS_SETUP.md)).

2. **Studio Outbound Webhooks (Push):**
   - Register a webhook endpoint in Studio (`POST /api/sites/{ws}/{site}/webhooks`) targeting your scheduler's HTTPS ingestion URL.
   - Studio signs every request with `X-Sws-Signature: t=<unix_seconds>,v1=<hmac_sha256_hex>` and enforces SSRF protections, `https://`-only URLs, and a 5-minute replay window. See [`docs/WEBHOOKS.md`](./WEBHOOKS.md) for payload verification and retry schedules.

3. **Outbound Social Links & OG Share Cards (`#126`):**
   - Use `SiteDocument.social_links` (`SocialLink`) for zero-JS `<nav aria-label="Social links">` icons, and `PageOpenGraph.generate_card: true` for deterministic compile-time `1200x630` SVG share cards (`/og/<page-id>.svg`).

### Required CSP Changes

- **None** for RSS/Atom feeds, `/api/events`, Studio outbound webhooks, `SocialLink` blocks, or compile-time OG share cards. Keep `core/public/_headers` and `crates/sws-security/src/headers.rs` untouched.
- If you later embed a third-party social feed timeline on a page, treat it like a **Review Widget** above: gate it with `ConsentConfig` (`"category": "marketing"`) and allowlist only its specific origins in `script-src`, `frame-src`, `connect-src`, and `img-src`.

### Consent Needs (`#122`)

- **None** for RSS/Atom polling, Studio outbound webhooks, and static `SocialLink` outbound anchors (`rel="noopener noreferrer"`). No visitor data or third-party scripts run in the browser.
- **Required** only if you embed a live third-party social timeline widget in the browser.

### WCAG 2.2 AA Accessibility Caveats

- **Social link icons (`4.1.2`):** Every `SocialLink` anchor must have an explicit accessible name (`label` / `aria-label`, e.g., `"Shirlington Hearth on Mastodon"`) with decorative inline SVGs marked `aria-hidden="true"`.
- **Target size & focus (`2.5.8`, `2.4.7`):** Social icon links must be at least `24x24` CSS px (44x44 recommended) with visible `:focus-visible` outlines.
- **Generated social post copy (`1.1.1`):** When schedulers pull from `/blog/rss.xml` or `/api/events`, ensure automated posts include descriptive alt text for any attached media and avoid "click here" link text.

---

## Verification Checklist Before Shipping an Integration

1. **Zero bundled vendor code:** Confirm `crates/` and `core/` contain no third-party widget SDKs.
2. **Header parity:** If CSP was modified, verify `core/public/_headers` and `crates/sws-security/src/headers.rs` match and run:
   ```bash
   cargo test --workspace --locked
   npm run check:headers
   npm run sites:check:headers
   ```
3. **Consent verification:** When `ConsentConfig.tools` is configured, verify in browser DevTools that zero third-party requests fire and zero non-essential cookies exist before clicking **Accept**.
4. **Accessibility verification:** Run `npm run test:a11y` and `npm run lhci` against the local dev server (`npm run dev`) with the integration enabled, and manually tab through the page to confirm `:focus-visible`, `Escape` handling, and zero obscured focus.
