# Studio Auth & Cardless Onboarding Setup (#60)

`MIT OR Apache-2.0`

This guide covers operator setup for **Solo Studio (`sws-worker-studio`)** authentication, roles, invitations, scoped CLI/MCP tokens, and owner recovery on a **fresh Cloudflare Workers Free account with no payment method**.

Cloudflare Access, credit cards, and paid third-party auth SaaS providers are **never** required dependencies.

---

## 1. Prerequisites (Cardless Workers Free)

1. A Cloudflare account on the **Workers Free** plan (no payment method attached).
2. A GitHub account for the workspace owner.
3. Local tooling: `wrangler` (authenticated via `wrangler login`) and `worker-build` (pinned in `wasm-toolchain.json`).
4. A Studio D1 database created on the account:

```sh
wrangler d1 create sws-studio-db
wrangler d1 migrations apply sws-studio-db --remote -c wrangler.jsonc
```

Start from `deploy/cloudflare/wrangler.studio.example.jsonc` as your deployment `wrangler.jsonc`. Keep the cardless default bindings (D1 + SQLite-backed `SiteSession` Durable Object + Cron Trigger `*/5 * * * *`). Do not add R2 or paid bindings unless you explicitly opt in and accept any account billing requirements.

---

## 2. GitHub OAuth App Registration

Register a standard **GitHub OAuth App** (GitHub Settings → Developer settings → OAuth Apps → New OAuth App):

- **Application name:** e.g. `Solo Studio (<your-org>)`
- **Homepage URL:** `<STUDIO_PUBLIC_ORIGIN>` (for example `https://studio.example.com`)
- **Authorization callback URL:** `<STUDIO_PUBLIC_ORIGIN>/auth/github/callback`
- **Scopes:** none requested (Solo reads only the authenticated user's numeric GitHub ID and login, then discards the GitHub access token immediately).

Configure the credentials:

- Put the public client ID in `wrangler.jsonc` under `vars`:
  - `GITHUB_OAUTH_CLIENT_ID`
- Store the client secret via Wrangler (never commit it):
  ```sh
  wrangler secret put GITHUB_OAUTH_CLIENT_SECRET -c wrangler.jsonc
  ```

For local development (`wrangler dev`), place `GITHUB_OAUTH_CLIENT_SECRET` and `TURNSTILE_SECRET_KEY` in `.dev.vars` (gitignored; see `.dev.vars.example`).

---

## 3. Owner Bootstrap (No Bootstrap Secret)

Solo uses a pre-declared numeric GitHub user ID instead of a shared bootstrap secret:

1. Find your numeric GitHub ID:
   ```sh
   curl -s https://api.github.com/users/<your-github-login> | jq .id
   ```
2. Set `STUDIO_OWNER_GITHUB_ID` (non-secret) and `STUDIO_BOOTSTRAP_WORKSPACE` (default `studio`) in `wrangler.jsonc` `vars`.
3. Sign in at `<STUDIO_PUBLIC_ORIGIN>/auth/github/start`.
   - The first sign-in from `STUDIO_OWNER_GITHUB_ID` creates the bootstrap workspace if missing and assigns `owner` (enforced by a one-owner-per-workspace unique index).
   - Any other GitHub account that is neither the configured owner, invited, nor already a member is refused and receives no `users` row.

---

## 4. Roles, Invitations & Turnstile Gate

### Role Model

| Role | Capabilities |
| --- | --- |
| `owner` | Full control, including member management and workspace invitations |
| `publisher` | Edit, draft preview, publish, activate, and rollback |
| `editor` | Edit and draft preview only |

### Invitations & Turnstile

1. Only an `owner` with a **fresh** browser session (signed in within the last 15 minutes) can create an invitation via `POST /api/workspaces/{ws}/invitations` for a specific GitHub login and role (`publisher` or `editor`; `owner` cannot be invited).
2. Invitations issue a single-use `swsi_<id>_<secret>` code valid for **7 days** (capped at 50 pending invitations per workspace).
3. The invitee visits `GET /invite`, enters the code, completes the **Cloudflare Turnstile** widget (action `studio_invite`), and submits `POST /auth/invitations/accept` to start the GitHub OAuth flow.
   - Configure `TURNSTILE_SITE_KEY` in `vars` and `TURNSTILE_SECRET_KEY` via `wrangler secret put TURNSTILE_SECRET_KEY -c wrangler.jsonc`.
   - The always-pass test keys (`1x00000000000000000000AA`) are accepted only when `DEV_MODE="true"`, which production must never set.

---

## 5. Browser Sessions & Scoped CLI/MCP Tokens

All cookies, tokens, and invitation codes are 256-bit random values stored in D1 **only as SHA-256 digests** and compared in constant time (no signing key to rotate; credentials appear only in the minting response and are redacted from logs).

### Browser Session (`__Host-sws_session`)

- Attributes: `HttpOnly; Secure; SameSite=Lax; Path=/` (host-only, no `Domain`).
- **Idle timeout:** 24 hours (`last_seen_at` updated at most every 5 minutes).
- **Absolute lifetime:** 14 days.
- **Re-authentication window:** **15 minutes** for sensitive actions (publish activation, rollback, member changes, invitation writes, and token create/rotate/revoke). Stale sessions receive `401 reauth_required`.
- **CSRF protection:** Every cookie-authenticated state-changing request must carry an `Origin` header matching `STUDIO_PUBLIC_ORIGIN` (`403 forbidden_origin`).

### Scoped CLI / MCP Tokens (`swst_<id>_<secret>`)

- Sent as `Authorization: Bearer <token>`; bound to one workspace and one scope:
  - `edit`: max **30 days**
  - `publish`: max **7 days**
  - `activate`: max **24 hours**
- **Role cap:** A token can never exceed its holder's current workspace role (an `editor` can only hold `edit` tokens; demoting a `publisher` to `editor` revokes their `publish` and `activate` tokens).
- **Limits & rotation:** Maximum **10 active tokens** per user. Tokens are created, rotated, and revoked from a **fresh browser session** (`403 session_required` for token callers, except `DELETE /api/tokens/current` for CLI logout). Rotation preserves `chain_started_at` up to a **90-day chain maximum**.

---

## 6. Revocation Bound (<= 60 s)

- **Immediate path:** Logout, token revocation/rotation, member removal, or role demotion through the Studio API calls `SiteSession` revocation immediately. Connected WebSocket clients receive `revoked` and close (`4403`), typically in **< 5 s** (fan-out capped at 25 sites per request).
- **Recheck & idle-sweep path (including across DO hibernation):** Every `SiteSession` re-checks D1 membership and credential validity. Delivery stops within `2 x SESSION_AUTHZ_RECHECK_MS` (**30 s default**, **60 s worst case** at the 30 s cap), and idle sockets close within `SESSION_IDLE_SWEEP_MS` (**60 s max**) plus one D1 read.

---

## 7. Owner Recovery Procedure (CLI Only)

By design, the Studio Worker has **no** HTTP owner-recovery route. Operators with Cloudflare account access recover or transfer ownership directly via `wrangler d1 execute`:

```sh
# 1. Inspect current workspace owners
wrangler d1 execute sws-studio-db --remote --command \
  "SELECT m.workspace_id, u.id, u.github_id, u.github_login FROM memberships m JOIN users u ON u.id = m.user_id WHERE m.role = 'owner'"

# 2. Transfer ownership to an existing user (demote old owner first; one owner per workspace)
wrangler d1 execute sws-studio-db --remote --command \
  "UPDATE memberships SET role = 'publisher' WHERE workspace_id = '<WS>' AND role = 'owner'; UPDATE memberships SET role = 'owner' WHERE workspace_id = '<WS>' AND user_id = <NEW_OWNER_USER_ID>"

# 3. Or clear the owner row so STUDIO_OWNER_GITHUB_ID can bootstrap again on next sign-in
wrangler d1 execute sws-studio-db --remote --command \
  "DELETE FROM memberships WHERE workspace_id = '<WS>' AND role = 'owner'"

# 4. Revoke all active sessions and tokens for a compromised user
wrangler d1 execute sws-studio-db --remote --command \
  "UPDATE auth_sessions SET revoked_at = strftime('%Y-%m-%dT%H:%M:%SZ','now') WHERE user_id = <USER_ID> AND revoked_at IS NULL; UPDATE api_tokens SET revoked_at = strftime('%Y-%m-%dT%H:%M:%SZ','now') WHERE user_id = <USER_ID> AND revoked_at IS NULL"
```

---

## 8. Local Reproducible Verification & Fresh Account Checklist

### Local Automated Coverage

Run the local end-to-end and auth integration suites before any remote deployment:

- `npm run test:studio:auth` — Release Worker against loopback fake GitHub OAuth (bootstrap, state/CSRF, Turnstile invite, scopes, 60 s post-hibernation revocation, log redaction).
- `flock /tmp/solo-studio-8806.lock npm run e2e:studio:local` — Full Studio control-plane harness (concurrent sync, DO hibernation, 60 s revocation, isolated preview origin, failed/stale publish, Direct Upload dedup, audited rollback, header parity, and visitor serving with Studio stopped).
- `node scripts/bench-compile-free-spike.mjs` — Repeatable local compile & artifact-delivery benchmark (`shirlington-hearth-demo` + fictional 20-page site).

### Fresh No-Payment-Method Account Checklist (#60 / #69)

- [ ] Account is on **Workers Free** with **no payment method** attached.
- [ ] `STUDIO_DB` created and migrations applied (`0001`–`0006`); no R2 or paid bindings enabled.
- [ ] GitHub OAuth App registered with callback `<STUDIO_PUBLIC_ORIGIN>/auth/github/callback` and zero scopes.
- [ ] `GITHUB_OAUTH_CLIENT_ID` and `STUDIO_OWNER_GITHUB_ID` set in `vars`; `GITHUB_OAUTH_CLIENT_SECRET` and `TURNSTILE_SECRET_KEY` set via `wrangler secret put`.
- [ ] Owner sign-in bootstraps workspace; non-owner / uninvited GitHub account is refused.
- [ ] Collaborator invitation accepted via `/invite` with Turnstile verification; login binding enforced.
- [ ] Scoped CLI tokens (`edit`, `publish`, `activate`) minted from fresh session; role caps and 15-minute re-auth enforced.
- [ ] Token/member revocation stops WebSocket delivery within 60 s across DO hibernation.
- [ ] Isolated preview (`STUDIO_PREVIEW_ORIGIN`) serves with `noindex, nofollow`, `no-store`, and no Studio cookies.
- [ ] Direct Upload publish + dedup + audited rollback succeed; published visitor site continues serving with Studio Worker stopped.
