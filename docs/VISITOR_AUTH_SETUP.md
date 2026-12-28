# Visitor Identity & Auth Setup (`#128`, `#129`, `#142`)

`MIT OR Apache-2.0`

This guide documents the shared **visitor identity layer** on the standalone site Worker (`sws-worker-site`). It backs commerce customer accounts (`v0.7.0`) and is designed to be reused by future member features (`v0.9.0`).

Visitor identity is **strictly isolated** from Studio operator authentication (`docs/STUDIO_AUTH_SETUP.md`). It uses a separate D1 database binding (`DB` vs `STUDIO_DB`), separate tables, and distinct `__Host-` cookie names.

---

## 1. Security Model & Cookie Isolation

- **OAuth-only by default, zero passwords.** Solo stores no password hashes, salts, or reset tokens for site visitors.
- **Tenant isolation.** Every row in `visitors`, `visitor_oauth_identities`, `visitor_sessions`, and `visitor_magic_links` is scoped by `tenant_id` (`TENANT_SLUG`).
- **PKCE S256 & token discarding.** OAuth authorization uses PKCE (`S256`) and a short-lived state cookie. Provider access tokens are used once to read identity claims and discarded immediately.
- **CSRF protection.** State-changing endpoints (`POST`) validate the request `Origin` header against `VISITOR_AUTH_ORIGIN`.
- **Distinct `__Host-` cookies** (always `Path=/; HttpOnly; Secure; SameSite=Lax`, no `Domain` attribute):

| Cookie | Purpose | Lifetime | Studio Equivalent (isolated) |
| --- | --- | --- | --- |
| `__Host-sws_visitor` | Signed/hashed visitor session token | **14 days** (`1,209,600 s`) | `__Host-sws_session` |
| `__Host-sws_visitor_oauth` | Transient OAuth `provider` + `state` + PKCE verifier | **10 minutes** (`600 s`) | `__Host-sws_oauth` |

Raw session tokens and raw magic-link tokens are never stored in D1; only SHA-256 digests are persisted.

---

## 2. Database Schema

Apply the site Worker migration on `DB`:

```sh
wrangler d1 migrations apply DB --local
```

Migration: `crates/sws-worker-site/migrations/0007_visitor_identity.sql` (creates `visitors`, `visitor_oauth_identities`, `visitor_sessions`, and `visitor_magic_links`).

---

## 3. HTTP Endpoints

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/auth/visitor/{provider}/start` | Starts OAuth flow (`github`, `google`, or `oidc`) and sets `__Host-sws_visitor_oauth` |
| `GET` | `/api/auth/visitor/{provider}/callback` | Verifies state/PKCE, links or creates visitor, clears OAuth cookie, sets `__Host-sws_visitor` |
| `POST` | `/api/auth/visitor/magic-link` | Opt-in BYO email magic-link request (non-enumerating `202 Accepted`) |
| `GET` | `/api/auth/visitor/magic-link/verify` | Single-use atomic token verification (`CONSUME_MAGIC_LINK`), sets `__Host-sws_visitor` |
| `GET` | `/api/auth/visitor/me` | Returns the current visitor profile (or `401` when signed out) |
| `POST` | `/api/auth/visitor/logout` | Deletes the active session in D1 and clears `__Host-sws_visitor` |

The compiled sign-in page is emitted at `/account/sign-in` when `commerce.visitor_identity_enabled` is enabled in the IR (`CommerceConfig`).

---

## 4. OAuth Providers (Default)

Configure only the providers you want to expose:

| Provider | Required Variables / Secrets | Optional Overrides |
| --- | --- | --- |
| `github` | `VISITOR_GITHUB_CLIENT_ID` (var), `VISITOR_GITHUB_CLIENT_SECRET` (secret) | `VISITOR_GITHUB_OAUTH_BASE`, `VISITOR_GITHUB_API_BASE` |
| `google` | `VISITOR_GOOGLE_CLIENT_ID` (var), `VISITOR_GOOGLE_CLIENT_SECRET` (secret) | `VISITOR_GOOGLE_AUTH_URL`, `VISITOR_GOOGLE_TOKEN_URL`, `VISITOR_GOOGLE_USERINFO_URL` |
| `oidc` | `VISITOR_OIDC_CLIENT_ID` (var), `VISITOR_OIDC_CLIENT_SECRET` (secret), `VISITOR_OIDC_AUTH_URL`, `VISITOR_OIDC_TOKEN_URL`, `VISITOR_OIDC_USERINFO_URL` | — |

Set `VISITOR_AUTH_ORIGIN` to the canonical site origin (for example `https://shop.example`) so OAuth callbacks and CSRF origin checks resolve consistently.

Store secrets via `wrangler secret put` (never commit secrets or print them). For local development, place them in `.dev.vars` (gitignored).

---

## 5. Opt-In BYO Magic Links (`#129`)

Email magic links are **disabled by default** so sites stay cardless with zero email dependency.

To enable magic-link sign-in:

1. Configure a Bring-Your-Own Resend account:
   - Set secret `RESEND_API_KEY` (`wrangler secret put RESEND_API_KEY`).
   - Set var `RESEND_FROM` (for example `Shop <noreply@shop.example>`).
2. Set var `VISITOR_MAGIC_LINK_ENABLED = "true"`.
3. Confirm Turnstile and the `VISITOR_AUTH_LIMIT` rate-limiter binding are configured in `wrangler.jsonc` (default: `10` requests per `60 s`, namespace `1002`).

When enabled:

- Every `POST /api/auth/visitor/magic-link` requires valid Turnstile verification and passes through `VISITOR_AUTH_LIMIT`.
- The endpoint always returns a **non-enumerating `202 Accepted`** response regardless of whether the email already belongs to a visitor.
- Tokens expire after **15 minutes** (`900 s`), are stored only as hashes, and are consumed atomically on a single `GET /api/auth/visitor/magic-link/verify` (`CONSUME_MAGIC_LINK`). Replayed or expired tokens are rejected.
- `MAX_EMAIL_LEN = 254` and `MAX_RETURN_TO_LEN = 256` prevent oversized payloads and open redirects.

---

## 6. Graceful Degradation When Disabled

When no OAuth providers are configured and `VISITOR_MAGIC_LINK_ENABLED` is not `"true"`:

- No visitor cookies are set on normal browsing.
- Visitor auth endpoints refuse sign-in cleanly without crashing the Worker.
- Guest checkout and all public static pages continue operating normally.
