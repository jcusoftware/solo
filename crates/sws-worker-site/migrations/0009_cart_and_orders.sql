-- SWS worker-site cart, orders, order items, and webhook idempotency (#132, #133, #134, #135, #136).
-- Tenant-scoped by tenant_slug; prices/totals stored in minor integer units.

CREATE TABLE IF NOT EXISTS carts (
    id              TEXT PRIMARY KEY
                         CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    tenant_slug     TEXT NOT NULL
                         CHECK (length(tenant_slug) BETWEEN 1 AND 64
                            AND tenant_slug GLOB '[a-z0-9]*'
                            AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    token_hash      TEXT NOT NULL UNIQUE CHECK (length(token_hash) = 64),
    visitor_id      TEXT CHECK (visitor_id IS NULL OR length(visitor_id) BETWEEN 1 AND 64),
    currency        TEXT NOT NULL DEFAULT 'USD' CHECK (length(currency) = 3),
    promo_code      TEXT CHECK (promo_code IS NULL OR length(promo_code) BETWEEN 3 AND 32),
    gift_card_code  TEXT CHECK (gift_card_code IS NULL OR length(gift_card_code) BETWEEN 6 AND 64),
    shipping_zone   TEXT CHECK (shipping_zone IS NULL OR length(shipping_zone) <= 64),
    shipping_method TEXT CHECK (shipping_method IS NULL OR length(shipping_method) <= 64),
    tax_region      TEXT CHECK (tax_region IS NULL OR length(tax_region) <= 32),
    created_at      TEXT NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    updated_at      TEXT NOT NULL CHECK (length(updated_at) = 20 AND updated_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    expires_at      TEXT NOT NULL CHECK (length(expires_at) = 20 AND expires_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')
) STRICT;

CREATE INDEX IF NOT EXISTS idx_carts_tenant_visitor
    ON carts (tenant_slug, visitor_id);
CREATE INDEX IF NOT EXISTS idx_carts_expires
    ON carts (expires_at);

CREATE TABLE IF NOT EXISTS cart_items (
    cart_id     TEXT    NOT NULL REFERENCES carts (id) ON DELETE CASCADE,
    tenant_slug TEXT    NOT NULL CHECK (length(tenant_slug) BETWEEN 1 AND 64),
    variant_sku TEXT    NOT NULL
                        CHECK (length(variant_sku) BETWEEN 1 AND 64
                           AND variant_sku NOT GLOB '*[^A-Za-z0-9_-]*'),
    quantity    INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 99),
    PRIMARY KEY (cart_id, variant_sku)
) STRICT;

CREATE TABLE IF NOT EXISTS orders (
    id                  TEXT    PRIMARY KEY
                                CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    tenant_slug         TEXT    NOT NULL
                                CHECK (length(tenant_slug) BETWEEN 1 AND 64
                                   AND tenant_slug GLOB '[a-z0-9]*'
                                   AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    order_number        TEXT    NOT NULL UNIQUE CHECK (length(order_number) BETWEEN 4 AND 48),
    visitor_id          TEXT    CHECK (visitor_id IS NULL OR length(visitor_id) BETWEEN 1 AND 64),
    customer_email      TEXT    NOT NULL CHECK (length(customer_email) BETWEEN 3 AND 254),
    provider            TEXT    NOT NULL CHECK (provider IN ('stripe', 'paypal')),
    provider_mode       TEXT    NOT NULL CHECK (provider_mode IN ('test', 'live')),
    provider_session_id TEXT    CHECK (provider_session_id IS NULL OR length(provider_session_id) <= 255),
    provider_payment_id TEXT    CHECK (provider_payment_id IS NULL OR length(provider_payment_id) <= 255),
    status              TEXT    NOT NULL CHECK (status IN (
                                    'pending',
                                    'paid',
                                    'failed',
                                    'cancelled',
                                    'refunded',
                                    'partially_refunded'
                                )),
    currency            TEXT    NOT NULL CHECK (length(currency) = 3),
    subtotal_minor      INTEGER NOT NULL CHECK (subtotal_minor >= 0),
    discount_minor      INTEGER NOT NULL DEFAULT 0 CHECK (discount_minor >= 0),
    gift_card_minor     INTEGER NOT NULL DEFAULT 0 CHECK (gift_card_minor >= 0),
    shipping_minor      INTEGER NOT NULL DEFAULT 0 CHECK (shipping_minor >= 0),
    tax_minor           INTEGER NOT NULL DEFAULT 0 CHECK (tax_minor >= 0),
    total_minor         INTEGER NOT NULL CHECK (total_minor >= 0),
    shipping_zone       TEXT    CHECK (shipping_zone IS NULL OR length(shipping_zone) <= 64),
    shipping_method     TEXT    CHECK (shipping_method IS NULL OR length(shipping_method) <= 64),
    tax_region          TEXT    CHECK (tax_region IS NULL OR length(tax_region) <= 32),
    promo_code          TEXT    CHECK (promo_code IS NULL OR length(promo_code) <= 32),
    gift_card_id        TEXT    CHECK (gift_card_id IS NULL OR length(gift_card_id) <= 64),
    created_at          TEXT    NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    updated_at          TEXT    NOT NULL CHECK (length(updated_at) = 20 AND updated_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')
) STRICT;

CREATE INDEX IF NOT EXISTS idx_orders_tenant_created
    ON orders (tenant_slug, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_orders_tenant_visitor
    ON orders (tenant_slug, visitor_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_orders_provider_session
    ON orders (tenant_slug, provider, provider_session_id);

CREATE TABLE IF NOT EXISTS order_items (
    id                   INTEGER PRIMARY KEY AUTOINCREMENT,
    tenant_slug          TEXT    NOT NULL CHECK (length(tenant_slug) BETWEEN 1 AND 64),
    order_id             TEXT    NOT NULL REFERENCES orders (id) ON DELETE CASCADE,
    variant_sku          TEXT    NOT NULL CHECK (length(variant_sku) BETWEEN 1 AND 64),
    title                TEXT    NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    quantity             INTEGER NOT NULL CHECK (quantity >= 1),
    unit_price_minor     INTEGER NOT NULL CHECK (unit_price_minor >= 0),
    line_total_minor     INTEGER NOT NULL CHECK (line_total_minor >= 0),
    digital              INTEGER NOT NULL DEFAULT 0 CHECK (digital IN (0, 1)),
    digital_asset_sha256 TEXT    CHECK (digital_asset_sha256 IS NULL OR length(digital_asset_sha256) = 64)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_order_items_order
    ON order_items (tenant_slug, order_id);

CREATE TABLE IF NOT EXISTS payment_webhook_events (
    tenant_slug  TEXT NOT NULL CHECK (length(tenant_slug) BETWEEN 1 AND 64),
    provider     TEXT NOT NULL CHECK (provider IN ('stripe', 'paypal')),
    event_id     TEXT NOT NULL CHECK (length(event_id) BETWEEN 1 AND 255),
    event_type   TEXT NOT NULL CHECK (length(event_type) BETWEEN 1 AND 128),
    processed_at TEXT NOT NULL CHECK (length(processed_at) = 20 AND processed_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    PRIMARY KEY (tenant_slug, provider, event_id)
) STRICT;
