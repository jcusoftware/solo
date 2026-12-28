# Solo Commerce Reference (`v0.7.0`)

`MIT OR Apache-2.0`

Solo Commerce runs on the standalone site Worker (`sws-worker-site`) with optional back-office management in Studio (`sws-worker-studio`). It preserves Solo's core invariants: zero-JS browsing and cart mutation, native WCAG 2.2 AA semantics, dual security-header parity, and hosted payments so card data never touches Solo.

For visitor sign-in and customer account authentication, see [VISITOR_AUTH_SETUP.md](VISITOR_AUTH_SETUP.md).

---

## 1. Product Catalog & IR (`#130`)

Commerce sites declare products using the generic IR collection kind `CollectionKind::Products` and configure storefront behavior on `SiteDocument::commerce` (`CommerceConfig`, updated via reducer command `Command::SetCommerceConfig`).

`CommerceConfig` fields:

| Field | Default | Purpose |
| --- | --- | --- |
| `enabled` | `false` | Enables storefront compilation (`/shop`, `/cart`, catalog manifest, feeds) |
| `currency` | `"USD"` | ISO 4217 uppercase 3-letter base currency (`^[A-Z]{3}$`) |
| `shop_path` | `"/shop"` | Storefront listing prefix |
| `cart_path` | `"/cart"` | Cart page path |
| `visitor_identity_enabled` | `false` | Emits `/account/sign-in` and links account order history |
| `oauth_providers` | `[]` | Advertised visitor OAuth providers (`github`, `google`, `oidc`) |
| `magic_link_enabled` | `false` | Shows the Turnstile-protected magic-link form on `/account/sign-in` |

The compiler validates site-wide SKU uniqueness, variant fields, prices, and currency codes, and emits:

- Static catalog pages: `/shop`, `/shop/{slug}`, `/cart`, and (when enabled) `/account/sign-in`.
- `Product` and `Offer` / `AggregateOffer` JSON-LD (validated in `crates/sws-compiler/src/jsonld.rs`).
- `commerce-catalog.json`: authoritative server-side SKU, pricing, weight, and digital-flag manifest read by `sws-worker-site`.
- Accessible styles (`COMMERCE_CSS`) meeting WCAG 2.5.8 target sizes (minimum `44×44` CSS px for interactive controls).

### Migrating from legacy `POST /api/checkout` (`/takeout`)

The existing hospitality/takeout route (`POST /api/checkout` backed by `STRIPE_DEMO_SECRET_KEY` and `STRIPE_DEMO_PRICE_IDS`) remains **unchanged and supported** for simple sandbox demos (`docs/STRIPE_DEMO.md`).

To migrate to the generalized v0.7.0 catalog:

1. Create a `CollectionKind::Products` collection with product entries and unique variant SKUs matching your Stripe/PayPal catalog items.
2. Enable `commerce` (`CommerceConfig { enabled: true, .. }`) via `Command::SetCommerceConfig` or directly in your site IR JSON.
3. Apply site D1 migrations `0007`–`0013` and configure `STRIPE_SECRET_KEY` / `STRIPE_WEBHOOK_SECRET` (or PayPal credentials) and `COMMERCE_ORIGIN`.
4. Route storefront links to `/shop` and `/cart` (which submit to `POST /api/commerce/checkout`). Once verified, you can retire legacy `/takeout` links and `STRIPE_DEMO_*` secrets.

---

## 2. Atomic Inventory Tracking (`#131`)

- **Site Worker (`0008_inventory.sql`):** Tracks per-SKU stock with a claim-first ledger (`INSERT_LEDGER` before `DECREMENT_ATOMIC`, with `DELETE_LEDGER_BY_ID` rollback on conflict) to prevent TOCTOU oversells across concurrent checkouts.
- **Public availability:** `GET /api/catalog/availability` exposes current stock counts from D1.
- **Studio (`0016_commerce_inventory.sql`):**
  - `GET /api/sites/{ws}/{site}/inventory`
  - `GET /api/sites/{ws}/{site}/inventory/{sku}`
  - `POST /api/sites/{ws}/{site}/inventory/{sku}/adjust`

---

## 3. Zero-JS Cart & Authoritative Pricing (`#132`)

- Non-PII cart mutations (`/api/cart/*`) are exempted from Turnstile so shoppers can add, update, and remove items cleanly with JavaScript disabled.
- `GET /api/cart` supports both JSON and server-rendered zero-JS WCAG 2.2 AA HTML (`Accept: text/html`) with native `POST` forms to `/api/cart/update` and `/api/cart/remove`.
- `cart.js` is progressive enhancement only.
- Checkout totals (`POST /api/commerce/checkout`) are always recomputed server-side from `commerce-catalog.json`, D1 inventory/discounts, tax rules, and shipping rules. Client-supplied prices are ignored.

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/cart` | Returns JSON cart or server-rendered zero-JS HTML cart |
| `POST` | `/api/cart/items` | Adds an item/variant (`return_to` sanitized to relative path) |
| `POST` | `/api/cart/update` | Updates quantity (`0` removes line item) |
| `POST` | `/api/cart/remove` | Removes a line item |
| `POST` | `/api/cart/promo` | Applies a discount or gift card code (rate-limited by `COMMERCE_CODE_LIMIT`) |

---

## 4. Hosted Payments & Webhooks (`#133`, `#134`)

`crates/sws-worker-site/src/commerce/payments.rs` defines the `PaymentProvider` trait with two hosted adapters so card data never touches Solo:

1. **Stripe Checkout** (`COMMERCE_PAYMENT_PROVIDER="stripe"`, default) — uses `STRIPE_API_VERSION = "2025-06-30.basil"`, `STRIPE_SECRET_KEY`, and `STRIPE_WEBHOOK_SECRET` (HMAC-SHA256 verification with `300 s` replay window at `POST /api/webhooks/stripe`).
2. **PayPal Orders v2** (`COMMERCE_PAYMENT_PROVIDER="paypal"`) — uses `PAYPAL_CLIENT_ID`, `PAYPAL_CLIENT_SECRET`, and `PAYPAL_WEBHOOK_ID` (or `PAYPAL_WEBHOOK_SECRET` in HMAC shared-secret mode) at `POST /api/webhooks/paypal`.

**Environment separation:** `COMMERCE_PAYMENT_MODE` defaults to `"test"`. The Worker strictly validates test/sandbox vs. live key prefixes and rejects mismatched credentials (e.g., live keys in `test` mode or test keys in `live` mode).

**CSP safety for PayPal:** Redirects to PayPal hand off through a `200 OK` HTML confirmation page containing a standard top-level `GET` link so Solo's strict `form-action` CSP directive never needs to be widened.

---

## 5. Tax Calculation (`#135`)

- **Manual regional rates:** Configure `COMMERCE_TAX_RATES_JSON` with basis-point rates per region/country.
- **Optional Stripe Tax:** Set `COMMERCE_STRIPE_TAX_ENABLED="true"` when using Stripe Checkout to delegate automatic tax calculation to Stripe.

> **Disclaimer:** The site owner is responsible for tax compliance in their jurisdictions. Solo's tax configuration and calculations are not legal or tax advice.

---

## 6. Shipping (`#136`)

Configure `COMMERCE_SHIPPING_ZONES_JSON` with `flat`, `weight_based`, `free_over`, and zone-based shipping rates. Carts containing only digital items automatically calculate zero shipping.

> **Note:** Shipping label printing is an external fulfilment integration and is not built into Solo.

---

## 7. Discounts & Gift Cards (`#137`)

- Supports percentage, fixed-amount, and free-shipping discount codes plus gift cards.
- Backed by an append-only ledger (`0010_discounts_and_gift_cards.sql` on site; `0017_commerce_promotions.sql` on Studio) enforced with `BEFORE UPDATE` and `BEFORE DELETE` SQLite triggers and atomic redemption (`GIFT_CARD_REDEEM_ATOMIC`).
- `POST /api/cart/promo` is guarded by the `COMMERCE_CODE_LIMIT` rate-limiter binding (`10` requests per `60 s`, namespace `1003`).
- Studio promotion endpoints:
  - `GET|POST /api/sites/{ws}/{site}/promotions/discounts`
  - `GET|PATCH|DELETE /api/sites/{ws}/{site}/promotions/discounts/{code}`
  - `GET|POST /api/sites/{ws}/{site}/promotions/gift-cards`

---

## 8. Digital Product Delivery (`#138`)

Digital product files must be stored in a **private R2 bucket** bound as `DIGITAL_ASSETS` — never in public static `ASSETS`.

- Entitlements and atomic download counters live in `0011_digital_fulfilment.sql`.
- Download links take the form `GET /api/commerce/downloads/{entitlement_id}?exp=<unix>&sig=<hex>`, signed with HMAC-SHA256 using `DIGITAL_DOWNLOAD_SECRET`.
- Expired links, invalid signatures, and exhausted download caps fail closed.

---

## 9. Studio Orders Dashboard, Refunds & Notifications (`#139`)

Backed by Studio migration `0018_orders_dashboard.sql`, serving both JSON and accessible WCAG 2.2 AA HTML views with an append-only audit trail:

| Method | Path | Permission | Purpose |
| --- | --- | --- | --- |
| `GET` | `/api/sites/{ws}/{site}/orders` | Read | Lists orders (JSON or HTML) |
| `POST` | `/api/sites/{ws}/{site}/orders/{id}/fulfilment` | Publish | Records fulfilment state transitions |
| `POST` | `/api/sites/{ws}/{site}/orders/{id}/refund` | Publish | Initiates provider refund |
| `POST` | `/api/sites/{ws}/{site}/orders/reconcile-refund` | Publish | Reconciles refund webhook state |

Optional order notification emails use a bring-your-own Resend API key (`RESEND_API_KEY` + `RESEND_FROM`).

---

## 10. Subscriptions & Customer Portal (`#140`)

- Schema: `0012_subscriptions.sql` (`visitor_subscriptions` and `abandoned_cart_recovery`).
- `POST /api/commerce/subscriptions/checkout` starts a hosted Stripe Billing Checkout session using `STRIPE_SUBSCRIPTION_PRICE_IDS` and `STRIPE_SECRET_KEY` (mode-checked against `COMMERCE_PAYMENT_MODE`).
- `GET /api/account/subscriptions` returns subscriptions for the signed-in visitor.
- `POST /api/commerce/subscriptions/portal` generates a self-serve Stripe Customer Portal link for plan management and cancellation.

---

## 11. Multi-Currency Pricing (`#141`)

- Configure `COMMERCE_BASE_CURRENCY` (default `"USD"`) and explicit per-SKU minor-unit prices in `COMMERCE_CURRENCY_PRICES_JSON`.
- `GET /api/commerce/currencies` returns supported currency codes and authoritative pricing metadata.
- Locale-aware formatting handles zero-decimal currencies (such as `JPY` and `KRW`) without floating-point rounding bugs.

---

## 12. Customer Accounts & Order History (`#142`)

Built on the shared visitor identity layer (`docs/VISITOR_AUTH_SETUP.md`):

- `GET /api/account/orders` returns orders scoped strictly to `(tenant_id, visitor_id)`.
- `GET /api/account/orders/{order_id}` returns `404` for any order belonging to another customer or tenant.
- Guest checkout remains supported at all times without requiring an account.

---

## 13. Abandoned-Cart Recovery (`#143`)

- `POST /api/cart/recovery-consent` records explicit prior opt-in consent before any reminder email can be scheduled.
- Frequency capped at `MAX_RECOVERY_SENDS = 1` per abandoned cart.
- `GET /api/cart/recovery-unsubscribe?cart_id=...&token=...` verifies a signed token (`RECOVERY_UNSUB_SECRET`, falling back to `DIGITAL_DOWNLOAD_SECRET`) and enforces CAN-SPAM unsubscribe suppression so unsubscribed contacts are never re-subscribed.
- Delivery requires a bring-your-own email provider (`RESEND_API_KEY` + `RESEND_FROM`).

---

## 14. Moderated Product Reviews (`#144`)

- Site schema: `0013_product_reviews.sql`; Studio schema: `0019_review_moderation.sql`.
- `POST /api/reviews` is Turnstile-protected and always inserts new reviews as **`pending`** (never auto-published), attaching a `verified_buyer` flag when matched against a paid order.
- `GET /api/reviews?product={slug}` returns only **approved** reviews along with approved-only `Review` and `AggregateRating` JSON-LD.
- Studio moderation endpoints:
  - `GET /api/sites/{ws}/{site}/reviews`
  - `POST /api/sites/{ws}/{site}/reviews/{id}/moderate`

---

## 15. Commerce Feeds & Aggregate Sales Reports (`#145`)

- **Publish-time feeds** (generated deterministically by `sws-compiler`):
  - `feeds/google-merchant.xml` (Google Merchant Center RSS/XML)
  - `feeds/meta-catalog.csv` (Meta catalog CSV)
- **Aggregate zero-PII Studio sales reports** (Editor+ `Permission::Read`):
  - `GET /api/sites/{ws}/{site}/reports/sales.csv` (with spreadsheet formula-injection neutralization)
  - `GET /api/sites/{ws}/{site}/reports/sales.json`

---

## 16. Migrations & Worker Bindings Summary

| Worker | Migrations |
| --- | --- |
| `sws-worker-site` (`DB`) | `0007_visitor_identity.sql`, `0008_inventory.sql`, `0009_cart_and_orders.sql`, `0010_discounts_and_gift_cards.sql`, `0011_digital_fulfilment.sql`, `0012_subscriptions.sql`, `0013_product_reviews.sql` |
| `sws-worker-studio` (`STUDIO_DB`) | `0016_commerce_inventory.sql`, `0017_commerce_promotions.sql`, `0018_orders_dashboard.sql`, `0019_review_moderation.sql` |

Key `wrangler.jsonc` bindings for `sws-worker-site`:

- `VISITOR_AUTH_LIMIT` (rate limiter, namespace `1002`, `10` req / `60 s`)
- `COMMERCE_CODE_LIMIT` (rate limiter, namespace `1003`, `10` req / `60 s`)
- `DIGITAL_ASSETS` (optional private R2 bucket binding for digital downloads; never public `ASSETS`)
