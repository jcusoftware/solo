-- SWS worker-site moderated product reviews (#144).
-- Reviews default to 'pending'; Review/AggregateRating JSON-LD emits ONLY for 'approved'.

CREATE TABLE IF NOT EXISTS product_reviews (
    id             TEXT    PRIMARY KEY
                           CHECK (length(id) BETWEEN 1 AND 64 AND id NOT GLOB '*[^a-z0-9_-]*'),
    tenant_slug    TEXT    NOT NULL
                           CHECK (length(tenant_slug) BETWEEN 1 AND 64
                              AND tenant_slug GLOB '[a-z0-9]*'
                              AND tenant_slug NOT GLOB '*[^a-z0-9_-]*'),
    product_slug   TEXT    NOT NULL
                           CHECK (length(product_slug) BETWEEN 1 AND 120
                              AND product_slug GLOB '[a-z0-9]*'
                              AND product_slug NOT GLOB '*[^a-z0-9-]*'),
    visitor_id     TEXT    CHECK (visitor_id IS NULL OR length(visitor_id) BETWEEN 1 AND 64),
    author_name    TEXT    NOT NULL CHECK (length(author_name) BETWEEN 1 AND 100),
    rating         INTEGER NOT NULL CHECK (rating BETWEEN 1 AND 5),
    title          TEXT    NOT NULL DEFAULT '' CHECK (length(title) <= 140),
    body           TEXT    NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    verified_buyer INTEGER NOT NULL DEFAULT 0 CHECK (verified_buyer IN (0, 1)),
    status         TEXT    NOT NULL DEFAULT 'pending'
                           CHECK (status IN ('pending', 'approved', 'rejected', 'spam')),
    created_at     TEXT    NOT NULL CHECK (length(created_at) = 20 AND created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'),
    moderated_at   TEXT    CHECK (moderated_at IS NULL OR (length(moderated_at) = 20 AND moderated_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_product_reviews_public
    ON product_reviews (tenant_slug, product_slug, status, created_at DESC);
