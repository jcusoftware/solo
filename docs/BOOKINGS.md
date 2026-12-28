# Core Bookings, Resource Calendars, Deposits & Reminders

Solo Website System (SWS) `v0.8.0` provides a tenant-agnostic core bookings engine (`sws-ir`, `sws-compiler`, `sws-worker-site`, `sws-worker-studio`, and `sws-security::seal`). Vertical packs (such as `packs/hospitality` native table booking) build on top of this engine without placing vertical logic in `crates/`.

See also [`SCHEDULING_SETUP.md`](./SCHEDULING_SETUP.md) for Google Calendar / Zoom provisioning and [`COMMERCE.md`](./COMMERCE.md) for Stripe / PayPal hosted payment configuration.

## 1. IR Configuration (`SiteDocument.bookings`)

Enable bookings declaratively via `SiteDocument.bookings` (`SiteBookingsConfig`), updated atomically in the editor via `Command::SetBookingsConfig`:

- `enabled`: emits the configured booking page (default `/book`), `booking-config.json`, and `js/booking-client.js`.
- `timezone`: IANA time zone (e.g. `America/New_York`). All slot calculation uses runtime `Intl.DateTimeFormat` wall-clock rules, skipping DST spring-forward gaps and returning both distinct UTC instants across fall-back folds.
- `slot_duration_minutes` (5–480), `buffer_minutes` (0–1440), `lookahead_days` (1–365).
- `windows`: weekly recurring windows (`weekday: 0..=6`, `0` = Sunday, `HH:MM` start/end).
- `resources`: optional staff, room, equipment, table, or generic resources (`BookingResourceDef`) with independent `capacity`, optional `timezone` override, `windows`, and `calendar_id`.
- `services`: optional service definitions (`BookingServiceDef`) with duration/buffer overrides, `min_party_size` / `max_party_size`, allowed `resource_ids`, `auto_video`, and optional `deposit`.
- `deposit`: optional hosted checkout deposit config (`enabled`, `amount_cents`, 3-letter ISO `currency`, `provider`: `"stripe"` | `"paypal"`, `hold_minutes`: 5–60).
- `reminders`: optional transactional reminder config (`enabled`, `offsets_hours`: 1–5 entries in `1..=168`, `include_cancel_link`).

When `bookings` is absent or disabled, sites remain zero-JS and `/api/bookings/*` returns `404`.

## 2. Database Schema & Concurrency Safety

D1 migrations in `crates/sws-worker-site/migrations/`:

| Migration | Purpose |
| --- | --- |
| `0004_scheduling_bookings.sql` | Base `bookings` table and overlap guard triggers |
| `0014_bookings_resources.sql` | `booking_resources`, `booking_blackouts`, resource/service/party-size columns, triggers re-scoped to `(tenant_slug, resource_id)` |
| `0015_booking_sync.sql` | `booking_provider_credentials` (encrypted envelopes only) and retryable `booking_sync_jobs` |
| `0016_booking_payments.sql` | Rebuilds `bookings` with `'held'` / `'expired'` statuses, `booking_ref`, deposit & hold columns, and updated overlap triggers |
| `0017_booking_reminders.sql` | `booking_reminders` (idempotent per booking + offset) and `booking_reminder_suppressions` |

Concurrent inserts for the same `(tenant_slug, resource_id)` are serialized by SQLite and rejected atomically with `booking_overlap` while simultaneous bookings on distinct resources succeed.

Studio D1 migrations in `crates/sws-worker-studio/migrations/`:

| Migration | Purpose |
| --- | --- |
| `0020_bookings.sql` | `studio_booking_resources`, `studio_booking_blackouts`, `studio_bookings`, `studio_booking_audit` |
| `0021_booking_integrations.sql` | `studio_booking_credentials` (encrypted envelopes only) and `studio_booking_sync_failures` |

## 3. Site Worker Endpoints

All `/api/bookings/*` responses pass through `with_security_headers` and set `Cache-Control: no-store`.

- `GET /api/bookings/resources` — returns active public resources, services, timezone, and lookahead horizon (never returns credentials).
- `GET /api/bookings/slots?date=YYYY-MM-DD[&resource_id=&service_id=&party_size=]` — rate-limited by `BOOKING_SLOTS_LIMIT`; expires stale holds first, subtracts blackouts, resource-scoped claims, and Google Calendar free/busy.
- `POST /api/bookings` — requires Turnstile (`cf-turnstile-response`). Free bookings confirm synchronously (`201`). Deposit bookings create a `held` slot and return `202 Accepted` with `{ status: "payment_required", booking_ref, checkout_url, hold_expires_at }`. If checkout session creation fails, the hold immediately flips to `expired` / `failed`.
- `POST /api/bookings/cancel` — self-serve cancellation requiring a signed HMAC-SHA256 `token` bound to `(tenant_slug, booking_ref)`. Cancels pending reminders and enqueues a calendar/Zoom cancel sync job.
- `GET /api/bookings/reminders/unsubscribe` — verifies signed `token`, adds `(tenant_slug, email_norm)` to `booking_reminder_suppressions`, suppresses pending reminders, and never alters or re-subscribes `newsletter_subscribers`.

## 4. Encrypted Provider Credentials & Sync Retries

Per-resource OAuth tokens are sealed at rest with `sws_security::seal` (behind the `seal` Cargo feature so `sws-wasm` stays unaffected):

- Cipher: AES-256-GCM with HKDF-SHA256 key derivation (`BOOKING_TOKEN_ENCRYPTION_KEY`, minimum 16 bytes; recommended 32 random bytes stored via `wrangler secret put`).
- Associated data (AAD): `(tenant_slug, provider, resource_id)` prevents transplanting ciphertexts across tenants, providers, or resources.
- Minimal scopes enforced:
  - Google Calendar: `https://www.googleapis.com/auth/calendar.events` and `https://www.googleapis.com/auth/calendar.freebusy`
  - Zoom: `meeting:write:meeting` (or `meeting:write:admin` / `meeting:delete:meeting`)
- Sync failures are written to `booking_sync_jobs` with exponential retry backoff (capped at 1 hour) and transition to `dead_letter` after `max_attempts`.

## 5. Paid Deposits & Webhook Reconciliation

Deposits run strictly through hosted checkout pages (Stripe Checkout or PayPal Orders v2). No card data ever touches Solo.

When `POST /api/webhooks/stripe` or `POST /api/webhooks/paypal` receives a signature-verified event carrying a `bk_*` reference:

- Payment succeeded while `held` → transitions to `confirmed` (`paid`), enqueues sync, and schedules reminders.
- Payment succeeded after hold already `expired` → transitions to `uncertain` (`paid`) for operator review (never silently double-books).
- `checkout.session.expired` / `PAYMENT.CAPTURE.DENIED` while `held` → transitions to `expired`, releasing the slot immediately.
- Refunded → transitions to `cancelled` (`refunded`), cancels pending reminders, and enqueues cancel sync.

Unpaid holds are also expired deterministically before `GET /api/bookings/slots`, before `POST /api/bookings`, and on every `#[event(scheduled)]` Cron tick.

## 6. Transactional Reminders & BYO SMS

Email reminders dispatch only through a BYO provider (`RESEND_API_KEY` + `RESEND_FROM`) on the Cron Trigger (bounded batch of 25/tick, inert when Resend secrets are unset). Every reminder includes:

- Booking time, optional meeting join URL, and optional self-serve cancel link
- Signed `List-Unsubscribe` header and link
- Pre-send suppression checks against both `booking_reminder_suppressions` and `newsletter_subscribers` (`status = 'unsubscribed'`)

For SMS reminders, subscribe your BYO SMS bridge (e.g. Twilio or Vonage) to outbound webhook events (`booking.confirmed`, `booking.reminder_due`, `booking.cancelled`) as documented in [`INTEGRATIONS_CHAT_REVIEWS_SOCIAL.md`](./INTEGRATIONS_CHAT_REVIEWS_SOCIAL.md).

## 7. Studio Bookings Management & RBAC

All Studio routes live under `/api/sites/{workspace_id}/{site_id}/bookings` and enforce `#65` workspace RBAC and CSRF checks on mutations:

- `GET /bookings` (`Permission::Read`) — JSON or WCAG 2.2 AA HTML table
- `POST /bookings/{id}/status` (`Permission::Publish`) — audited transition
- `GET|POST /bookings/resources`, `PUT|DELETE /bookings/resources/{resource_id}`
- `GET|POST /bookings/blackouts`, `DELETE /bookings/blackouts/{blackout_id}`
- `GET|PUT|DELETE /bookings/integrations/{provider}` (`GET` returns metadata/scopes/status only — never ciphertext or plaintext secrets)
- `GET /bookings/sync-failures`, `POST /bookings/sync-failures/{job_id}/retry`

## 8. Hospitality Reservation Embeds & Native Table Booking

Inside `packs/hospitality/` (Zone A vertical pack):

- `integrations.reservation_embed`: optional `{ provider, url, mode, button_label }`. `mode: "link"` (default) renders a zero-JS outbound anchor with `rel="noopener noreferrer"`; `mode: "click_to_load"` adds an accessible `<details>` disclosure without weakening the default `_headers` CSP.
- `scheduling.table_booking`: optional native dining table booking configuration with `tables` zones, party-size min/max, turn duration, and large-party phone fallback. Compiles onto core `SiteBookingsConfig` (`BookingResourceKind::Table`) at `/reserve` (or configured `path`) with `booking-config.json` and `js/booking-client.js`.
- Virginia ABC advertising lint (`packs/hospitality/crate/src/abc.rs` and `packs/hospitality/tools/abc-lint.mjs`) is unaffected by reservation embeds or table booking.
