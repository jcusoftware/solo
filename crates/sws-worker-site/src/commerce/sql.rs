//! Tenant-scoped, bound-parameter SQL for commerce (`0009`, `0010`, `0011`).

pub const CART_CREATE: &str = "INSERT INTO carts \
(id, tenant_slug, token_hash, visitor_id, currency, created_at, updated_at, expires_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?6, ?7)";

pub const CART_GET_BY_HASH: &str = "SELECT id, visitor_id, currency, promo_code, gift_card_code, \
shipping_zone, shipping_method, tax_region, expires_at \
FROM carts WHERE tenant_slug = ?1 AND token_hash = ?2 AND expires_at > ?3";

pub const CART_UPSERT_ITEM: &str = "INSERT INTO cart_items (cart_id, tenant_slug, variant_sku, quantity) \
VALUES (?2, ?1, ?3, ?4) \
ON CONFLICT (cart_id, variant_sku) DO UPDATE SET quantity = min(99, cart_items.quantity + excluded.quantity)";

pub const CART_SET_ITEM_QTY: &str = "INSERT INTO cart_items (cart_id, tenant_slug, variant_sku, quantity) \
VALUES (?2, ?1, ?3, ?4) \
ON CONFLICT (cart_id, variant_sku) DO UPDATE SET quantity = excluded.quantity";

pub const CART_DELETE_ITEM: &str = "DELETE FROM cart_items \
WHERE tenant_slug = ?1 AND cart_id = ?2 AND variant_sku = ?3";

pub const CART_LIST_ITEMS: &str = "SELECT variant_sku, quantity FROM cart_items \
WHERE tenant_slug = ?1 AND cart_id = ?2 ORDER BY variant_sku ASC";

pub const CART_SET_CODES: &str = "UPDATE carts SET promo_code = ?3, gift_card_code = ?4, updated_at = ?5 \
WHERE tenant_slug = ?1 AND id = ?2";

pub const CART_CLEAR_ITEMS: &str = "DELETE FROM cart_items WHERE tenant_slug = ?1 AND cart_id = ?2";

pub const ORDER_CREATE: &str = "INSERT INTO orders \
(id, tenant_slug, order_number, visitor_id, customer_email, provider, provider_mode, \
provider_session_id, status, currency, subtotal_minor, discount_minor, gift_card_minor, \
shipping_minor, tax_minor, total_minor, shipping_zone, shipping_method, tax_region, \
promo_code, gift_card_id, created_at, updated_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?21)";

pub const ORDER_ITEM_INSERT: &str = "INSERT INTO order_items \
(tenant_slug, order_id, variant_sku, title, quantity, unit_price_minor, line_total_minor, digital, digital_asset_sha256) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";

pub const ORDER_GET: &str = "SELECT id, order_number, visitor_id, customer_email, provider, provider_mode, \
status, currency, subtotal_minor, discount_minor, gift_card_minor, shipping_minor, tax_minor, total_minor, \
promo_code, gift_card_id, created_at, updated_at \
FROM orders WHERE tenant_slug = ?1 AND id = ?2";

pub const ORDER_LIST_ITEMS: &str = "SELECT variant_sku, title, quantity, unit_price_minor, line_total_minor, \
digital, digital_asset_sha256 FROM order_items WHERE tenant_slug = ?1 AND order_id = ?2";

pub const ORDER_MARK_STATUS: &str = "UPDATE orders \
SET status = ?3, provider_payment_id = COALESCE(?4, provider_payment_id), updated_at = ?5 \
WHERE tenant_slug = ?1 AND id = ?2";

pub const ORDER_SET_SESSION: &str = "UPDATE orders \
SET provider_session_id = ?3, updated_at = ?4 WHERE tenant_slug = ?1 AND id = ?2";

pub const WEBHOOK_CLAIM_EVENT: &str = "INSERT OR IGNORE INTO payment_webhook_events \
(tenant_slug, provider, event_id, event_type, processed_at) \
VALUES (?1, ?2, ?3, ?4, ?5) RETURNING event_id";

pub const DISCOUNT_GET: &str = "SELECT code, kind, value, min_subtotal_minor, max_redemptions, redemptions_used, \
active, starts_at, expires_at FROM discount_codes \
WHERE tenant_slug = ?1 AND code = ?2 AND active = 1";

pub const DISCOUNT_REDEEM: &str = "UPDATE discount_codes \
SET redemptions_used = redemptions_used + 1 \
WHERE tenant_slug = ?1 AND code = ?2 AND active = 1 \
AND (max_redemptions IS NULL OR redemptions_used < max_redemptions) \
RETURNING redemptions_used";

pub const GIFT_CARD_GET_BY_HASH: &str = "SELECT id, currency, initial_minor, active, expires_at \
FROM gift_cards WHERE tenant_slug = ?1 AND code_hash = ?2 AND active = 1";

pub const GIFT_CARD_BALANCE: &str = "SELECT balance_after_minor FROM gift_card_ledger \
WHERE tenant_slug = ?1 AND gift_card_id = ?2 ORDER BY id DESC LIMIT 1";

pub const GIFT_CARD_INSERT_LEDGER: &str = "INSERT OR IGNORE INTO gift_card_ledger \
(tenant_slug, gift_card_id, order_id, delta_minor, balance_after_minor, idempotency_key, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) RETURNING id";

pub const GIFT_CARD_REDEEM_ATOMIC: &str = "INSERT OR IGNORE INTO gift_card_ledger \
(tenant_slug, gift_card_id, order_id, delta_minor, balance_after_minor, idempotency_key, created_at) \
SELECT ?1, ?2, ?3, -?4, l.balance_after_minor - ?4, ?5, ?6 \
FROM gift_card_ledger l \
WHERE l.tenant_slug = ?1 AND l.gift_card_id = ?2 AND l.id = (\
  SELECT max(id) FROM gift_card_ledger WHERE tenant_slug = ?1 AND gift_card_id = ?2\
) AND l.balance_after_minor >= ?4 \
RETURNING id, balance_after_minor";

pub const DIGITAL_INSERT: &str = "INSERT INTO digital_entitlements \
(id, tenant_slug, order_id, variant_sku, asset_sha256, filename, max_downloads, downloads_used, expires_at, created_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9)";

pub const DIGITAL_PEEK: &str = "SELECT asset_sha256 FROM digital_entitlements \
WHERE tenant_slug = ?1 AND id = ?2";

pub const DIGITAL_CONSUME: &str = "UPDATE digital_entitlements \
SET downloads_used = downloads_used + 1 \
WHERE tenant_slug = ?1 AND id = ?2 AND downloads_used < max_downloads AND expires_at > ?3 \
RETURNING asset_sha256, filename, downloads_used, max_downloads";

pub const ORDER_LIST_BY_VISITOR: &str = "SELECT id, order_number, status, currency, total_minor, created_at \
FROM orders WHERE tenant_slug = ?1 AND visitor_id = ?2 ORDER BY created_at DESC LIMIT ?3";

pub const ORDER_GET_FOR_VISITOR: &str = "SELECT id, order_number, status, currency, subtotal_minor, discount_minor, \
gift_card_minor, shipping_minor, tax_minor, total_minor, created_at, updated_at \
FROM orders WHERE tenant_slug = ?1 AND id = ?2 AND visitor_id = ?3";

pub const ORDER_HAS_PAID_PRODUCT: &str = "SELECT 1 AS found FROM orders o \
JOIN order_items i ON i.order_id = o.id AND i.tenant_slug = o.tenant_slug \
WHERE o.tenant_slug = ?1 AND o.visitor_id = ?2 AND o.status = 'paid' AND i.variant_sku LIKE ?3 LIMIT 1";

pub const DIGITAL_LIST_BY_ORDER: &str = "SELECT id, variant_sku, asset_sha256, filename, max_downloads, downloads_used, expires_at \
FROM digital_entitlements WHERE tenant_slug = ?1 AND order_id = ?2";

pub const SUBSCRIPTION_UPSERT: &str = "INSERT INTO visitor_subscriptions \
(id, tenant_slug, visitor_id, customer_email, stripe_customer_id, stripe_subscription_id, plan_sku, status, cancel_at_period_end, current_period_end, created_at, updated_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11) \
ON CONFLICT (stripe_subscription_id) DO UPDATE SET \
status = excluded.status, \
cancel_at_period_end = excluded.cancel_at_period_end, \
current_period_end = COALESCE(excluded.current_period_end, visitor_subscriptions.current_period_end), \
stripe_customer_id = COALESCE(excluded.stripe_customer_id, visitor_subscriptions.stripe_customer_id), \
updated_at = excluded.updated_at";

pub const SUBSCRIPTION_LIST_BY_VISITOR: &str = "SELECT id, stripe_customer_id, stripe_subscription_id, plan_sku, status, cancel_at_period_end, current_period_end \
FROM visitor_subscriptions WHERE tenant_slug = ?1 AND visitor_id = ?2 ORDER BY updated_at DESC";

pub const RECOVERY_UPSERT_CONSENT: &str = "INSERT INTO abandoned_cart_recovery \
(cart_id, tenant_slug, email, consent_given, consent_at, unsubscribed, sent_count, created_at, updated_at) \
VALUES (?2, ?1, ?3, 1, ?4, 0, 0, ?4, ?4) \
ON CONFLICT (cart_id) DO UPDATE SET \
email = excluded.email, \
consent_given = CASE WHEN abandoned_cart_recovery.unsubscribed = 1 THEN 0 ELSE 1 END, \
consent_at = CASE WHEN abandoned_cart_recovery.unsubscribed = 1 THEN abandoned_cart_recovery.consent_at ELSE excluded.consent_at END, \
updated_at = excluded.updated_at";

pub const RECOVERY_UNSUBSCRIBE: &str = "UPDATE abandoned_cart_recovery \
SET unsubscribed = 1, consent_given = 0, updated_at = ?3 \
WHERE tenant_slug = ?1 AND cart_id = ?2";

pub const RECOVERY_LIST_ELIGIBLE: &str = "SELECT r.cart_id, r.email, r.sent_count, r.updated_at \
FROM abandoned_cart_recovery r \
WHERE r.tenant_slug = ?1 AND r.consent_given = 1 AND r.unsubscribed = 0 \
AND r.sent_count < 1 AND r.updated_at <= ?2 \
AND NOT EXISTS (\
  SELECT 1 FROM newsletter_subscribers n \
  WHERE lower(n.email) = lower(r.email) AND n.status = 'unsubscribed'\
) \
LIMIT ?3";

pub const REVIEW_INSERT: &str = "INSERT INTO product_reviews \
(id, tenant_slug, product_slug, visitor_id, author_name, rating, title, body, verified_buyer, status, created_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending', ?10)";

pub const REVIEW_LIST_APPROVED: &str = "SELECT id, author_name, rating, title, body, verified_buyer, status, created_at \
FROM product_reviews WHERE tenant_slug = ?1 AND product_slug = ?2 AND status = 'approved' \
ORDER BY created_at DESC LIMIT ?3";

pub const ALL: &[(&str, &str, bool)] = &[
    ("CART_CREATE", CART_CREATE, true),
    ("CART_GET_BY_HASH", CART_GET_BY_HASH, true),
    ("CART_UPSERT_ITEM", CART_UPSERT_ITEM, true),
    ("CART_SET_ITEM_QTY", CART_SET_ITEM_QTY, true),
    ("CART_DELETE_ITEM", CART_DELETE_ITEM, true),
    ("CART_LIST_ITEMS", CART_LIST_ITEMS, true),
    ("CART_SET_CODES", CART_SET_CODES, true),
    ("CART_CLEAR_ITEMS", CART_CLEAR_ITEMS, true),
    ("ORDER_CREATE", ORDER_CREATE, true),
    ("ORDER_ITEM_INSERT", ORDER_ITEM_INSERT, true),
    ("ORDER_GET", ORDER_GET, true),
    ("ORDER_LIST_ITEMS", ORDER_LIST_ITEMS, true),
    ("ORDER_MARK_STATUS", ORDER_MARK_STATUS, true),
    ("ORDER_SET_SESSION", ORDER_SET_SESSION, true),
    ("WEBHOOK_CLAIM_EVENT", WEBHOOK_CLAIM_EVENT, true),
    ("DISCOUNT_GET", DISCOUNT_GET, true),
    ("DISCOUNT_REDEEM", DISCOUNT_REDEEM, true),
    ("GIFT_CARD_GET_BY_HASH", GIFT_CARD_GET_BY_HASH, true),
    ("GIFT_CARD_BALANCE", GIFT_CARD_BALANCE, true),
    ("GIFT_CARD_INSERT_LEDGER", GIFT_CARD_INSERT_LEDGER, true),
    ("GIFT_CARD_REDEEM_ATOMIC", GIFT_CARD_REDEEM_ATOMIC, true),
    ("DIGITAL_INSERT", DIGITAL_INSERT, true),
    ("DIGITAL_PEEK", DIGITAL_PEEK, true),
    ("DIGITAL_CONSUME", DIGITAL_CONSUME, true),
    ("ORDER_LIST_BY_VISITOR", ORDER_LIST_BY_VISITOR, true),
    ("ORDER_GET_FOR_VISITOR", ORDER_GET_FOR_VISITOR, true),
    ("ORDER_HAS_PAID_PRODUCT", ORDER_HAS_PAID_PRODUCT, true),
    ("DIGITAL_LIST_BY_ORDER", DIGITAL_LIST_BY_ORDER, true),
    ("SUBSCRIPTION_UPSERT", SUBSCRIPTION_UPSERT, true),
    ("SUBSCRIPTION_LIST_BY_VISITOR", SUBSCRIPTION_LIST_BY_VISITOR, true),
    ("RECOVERY_UPSERT_CONSENT", RECOVERY_UPSERT_CONSENT, true),
    ("RECOVERY_UNSUBSCRIBE", RECOVERY_UNSUBSCRIBE, true),
    ("RECOVERY_LIST_ELIGIBLE", RECOVERY_LIST_ELIGIBLE, true),
    ("REVIEW_INSERT", REVIEW_INSERT, true),
    ("REVIEW_LIST_APPROVED", REVIEW_LIST_APPROVED, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_commerce_sql_is_tenant_scoped() {
        for (name, stmt, tenant) in ALL {
            assert!(*tenant, "{name} must be tenant-scoped");
            assert!(
                stmt.contains("tenant_slug") && stmt.contains("?1"),
                "{name} must bind tenant_slug as ?1"
            );
        }
    }
}
