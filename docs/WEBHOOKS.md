# Studio Outbound Webhooks

Studio supports signed outbound webhooks per site with idempotent delivery queuing, SSRF protection, and Cron-driven retries.

## Supported Events

- `form.submitted`
- `order.paid`
- `booking.created`

## Signature & Replay Protection

Every delivery includes:

- `X-Sws-Signature: t=<unix_seconds>,v1=<hmac_sha256_hex>`
- `X-Sws-Event-Id: <event_id>`
- `X-Sws-Event-Type: <event_type>`
- `Content-Type: application/json`

The signature is computed over `<unix_seconds>.<raw_request_body>` using HMAC-SHA256 with the endpoint's `whsec_...` signing secret (returned once when the endpoint is created).

Receivers should reject requests where `|now - t| > 300` seconds (5-minute replay window) and compare `v1` in constant time.

### Verification Pseudocode (Node.js)

```js
import { createHmac, timingSafeEqual } from 'node:crypto';

function verifyWebhook(secret, header, rawBody, nowSecs = Math.floor(Date.now() / 1000)) {
  const parts = Object.fromEntries(header.split(',').map((p) => p.trim().split('=')));
  const ts = Number(parts.t);
  if (!Number.isFinite(ts) || Math.abs(nowSecs - ts) > 300) return false;
  const expected = createHmac('sha256', secret).update(`${ts}.${rawBody}`).digest('hex');
  const a = Buffer.from(parts.v1 || '', 'utf8');
  const b = Buffer.from(expected, 'utf8');
  return a.length === b.length && timingSafeEqual(a, b);
}
```

## Retry & Backoff Schedule

- Maximum attempts: **5**
- Delivery timeout: **5000 ms**
- Redirects: **disabled** (`RequestRedirect::Manual` — `3xx` responses are not followed)
- Backoff delays after failed attempts:
  - Attempt 1: **60s**
  - Attempt 2: **300s** (5m)
  - Attempt 3: **900s** (15m)
  - Attempt 4: **3600s** (1h)
  - Attempt 5: marked **`dead`**
- Permanent `4xx` responses (other than `408` and `429`) are marked **`dead`** immediately without retrying.

## SSRF Rules

Webhook endpoint URLs must:

- Use `https://` only, length `12..=512`, no whitespace/control characters, no userinfo (`@`), no `#` fragment, and only default port or `:443`.
- Not target single-label hostnames, `localhost`, `*.localhost`, `*.local`, `*.internal`, or `*.home.arpa`.
- Not target private, loopback, link-local, CGNAT, multicast, documentation, or reserved IPv4/IPv6 ranges (including decimal/hex/octal obfuscated IPv4 literals and `::ffff:0:0/96`).

## Secret Setup

Endpoint creation (`POST /api/sites/{ws}/{site}/webhooks`) and Cron delivery require the `WEBHOOK_SECRET_KEY` Worker secret:

```bash
wrangler secret put WEBHOOK_SECRET_KEY --config wrangler.studio.jsonc
```

In local dev, set `WEBHOOK_SECRET_KEY` in `.dev.vars` (gitignored). If unset, endpoint creation fails closed with `503 webhook_secret_not_configured` and the Cron sweep skips delivery.
