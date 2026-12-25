# Moderated Comments (`#113`)

Solo Website System supports Turnstile-protected, moderated blog comments stored in Cloudflare D1 (`crates/sws-worker-site/migrations/0005_comments.sql` and `crates/sws-worker-studio/migrations/0009_comment_moderation.sql`).

## Enabling comments

Set `comments_enabled: true` inside a `BlogConfig` (`collections[].blog`) in your `SiteDocument`. When enabled, `sws-compiler` renders an accessible comment section (`#comments`) on each blog post detail page with:

- `<ul id="comments-list">` populated via `GET /api/comments?post=<slug>` using `textContent` (no `innerHTML`).
- A semantic `<form action="/api/comments" method="post">` with `<label>`, `aria-describedby`, `role="status"` (`aria-live="polite"`), `<noscript>` notice, honeypot field, and Turnstile widget (`data-action="comment"`).

## Security & moderation invariants

- **Default `pending` status:** Every `POST /api/comments` inserts with `status = 'pending'`. Public `GET /api/comments` returns only `status = 'approved'` rows and never exposes `author_email`.
- **Turnstile fail-closed:** `POST /api/comments` requires a valid `cf-turnstile-response` token (`400 turnstile_required` when missing, `403 turnstile_failed` when invalid).
- **Bounded inputs & output escaping:** `author_name` is capped at 100 chars, `author_email` at 254 chars, `body` at 2,000 chars, and request bodies at `MAX_FORM_BODY_BYTES`. All rendered comment text is HTML-escaped on output and inserted via `textContent` in `js/comments.js`.
- **Studio moderation queue & role checks:**
  - `GET /api/sites/{ws}/{site}/comments` (`Permission::Read`): lists comments by status (`pending`, `approved`, `rejected`, `spam`).
  - `POST /api/sites/{ws}/{site}/comments/{id}/moderate` (`Permission::Publish`): requires `owner` or `publisher` role (`editor` is refused with `403 forbidden_role`) and records an append-only row in `comment_moderation_audit`.

## Spam & rate limits

- **Honeypot:** Submissions filling the hidden `website` field are rejected with `400 submission_rejected`.
- **Edge rate limiting:** Configure a Cloudflare Workers `ratelimits` binding in `wrangler.jsonc` (e.g. 5–10 `POST /api/comments` requests per IP per minute) in addition to Turnstile. Note that Cloudflare Workers rate limits are per-location (edge PoP) counters, not a global distributed lock.
