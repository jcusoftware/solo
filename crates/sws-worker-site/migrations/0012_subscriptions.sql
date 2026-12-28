-- SWS worker-site subscriptions (#140) and abandoned-cart recovery (#143).
-- Subscription state is driven ONLY by verified Stripe Billing webhooks.
-- Abandoned-cart recovery requires explicit consent, enforces frequency cap,
-- and never emails or re-subscribes unsubscribed contacts.

CREATE TABLE IF NOT EXISTS visitor_subscriptions (
    id                     TEXT    PRIMARY KEY
                                   CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    tenant_slug            TEXT    NOT NULL
                                   CHECK (length(tenant_slug) BETWEEN 1 AND 64
                                      AND tenant_slug GLOB '[a-z0-9]*'
                                      AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    visitor_id             TEXT    CHECK (visitor_id IS NULL OR length(visitor_id) BETWEEN 1 AND 64),
    customer_email         TEXT    NOT NULL CHECK (length(customer_email) BETWEEN 3 AND 254),
    stripe_customer_id     TEXT    CHECK (stripe_customer_id IS NULL OR length(stripe_customer_id) <= 128),
    stripe_subscription_id TEXT    NOT NULL UNIQUE CHECK (length(stripe_subscription_id) BETWEEN 1 AND 128),
    plan_sku               TEXT    NOT NULL CHECK (length(plan_sku) BETWEEN 1 AND 64),
    status                 TEXT    NOT NULL CHECK (status IN (
                                       'incomplete',
                                       'trialing',
                                       'active',
                                       'past_due',
                                       'canceled',
                                       'unpaid'
                                   )),
    cancel_at_period_end   INTEGER NOT NULL DEFAULT 0 CHECK (cancel_at_period_end IN (0, 1)),
    current_period_end     TEXT    CHECK (current_period_end IS NULL OR (length(current_period_end) = 20 AND current_period_end GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')),
    created_at             TEXT    NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    updated_at             TEXT    NOT NULL CHECK (length(updated_at) = 20 AND updated_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')
) STRICT;

CREATE INDEX IF NOT EXISTS idx_visitor_subscriptions_visitor
    ON visitor_subscriptions (tenant_slug, visitor_id);
CREATE INDEX IF NOT EXISTS idx_visitor_subscriptions_stripe_id
    ON visitor_subscriptions (tenant_slug, stripe_subscription_id);

CREATE TABLE IF NOT EXISTS abandoned_cart_recovery (
    cart_id       TEXT    PRIMARY KEY REFERENCES carts (id) ON DELETE CASCADE,
    tenant_slug   TEXT    NOT NULL
                          CHECK (length(tenant_slug) BETWEEN 1 AND 64
                             AND tenant_slug GLOB '[a-z0-9]*'
                             AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    email         TEXT    NOT NULL CHECK (length(email) BETWEEN 3 AND 254),
    consent_given INTEGER NOT NULL DEFAULT 0 CHECK (consent_given IN (0, 1)),
    consent_at    TEXT    CHECK (consent_at IS NULL OR (length(consent_at) = 20 AND consent_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')),
    unsubscribed  INTEGER NOT NULL DEFAULT 0 CHECK (unsubscribed IN (0, 1)),
    sent_count    INTEGER NOT NULL DEFAULT 0 CHECK (sent_count BETWEEN 0 AND 2),
    last_sent_at  TEXT    CHECK (last_sent_at IS NULL OR (length(last_sent_at) = 20 AND last_sent_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')),
    created_at    TEXT    NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    updated_at    TEXT    NOT NULL CHECK (length(updated_at) = 20 AND updated_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z')
) STRICT;

CREATE INDEX IF NOT EXISTS idx_recovery_eligible
    ON abandoned_cart_recovery (tenant_slug, consent_given, unsubscribed, sent_count, updated_at);
