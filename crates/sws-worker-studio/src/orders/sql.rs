//! Tenant-scoped bound-parameter SQL for Studio orders & reports (`migrations/0018_orders_dashboard.sql`).

pub const ORDER_LIST: &str = "SELECT id, order_number, customer_email, provider, provider_mode, \
payment_status, fulfilment_status, currency, subtotal_minor, discount_minor, shipping_minor, \
tax_minor, total_minor, refunded_minor, created_at, updated_at \
FROM site_orders WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC LIMIT ?3";

pub const ORDER_GET: &str = "SELECT id, order_number, customer_email, provider, provider_mode, \
provider_payment_id, payment_status, fulfilment_status, currency, total_minor, refunded_minor \
FROM site_orders WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const ORDER_UPDATE_FULFILMENT: &str = "UPDATE site_orders \
SET fulfilment_status = ?4, updated_at = ?5 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const REFUND_INSERT: &str = "INSERT INTO site_order_refunds \
(id, workspace_id, site_id, order_id, amount_minor, reason, provider_refund_id, status, actor_id, created_at, updated_at) \
VALUES (?3, ?1, ?2, ?4, ?5, ?6, ?7, 'pending', ?8, ?9, ?9)";

pub const REFUND_MARK_SUCCEEDED: &str = "UPDATE site_order_refunds \
SET status = 'succeeded', provider_refund_id = COALESCE(?4, provider_refund_id), updated_at = ?5 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3 AND status = 'pending' \
RETURNING order_id, amount_minor";

pub const ORDER_APPLY_REFUND: &str = "UPDATE site_orders \
SET refunded_minor = refunded_minor + ?4, \
payment_status = CASE WHEN refunded_minor + ?4 >= total_minor THEN 'refunded' ELSE 'partially_refunded' END, \
updated_at = ?5 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3 AND refunded_minor + ?4 <= total_minor \
RETURNING refunded_minor, payment_status";

pub const ORDER_AUDIT_INSERT: &str = "INSERT INTO site_order_audit \
(workspace_id, site_id, order_id, action, detail, actor_id, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) RETURNING id";

pub const SALES_REPORT_AGGREGATE: &str = "SELECT substr(created_at, 1, 10) AS day_utc, currency, \
COUNT(*) AS order_count, \
SUM(subtotal_minor) AS gross_minor, \
SUM(discount_minor) AS discount_minor, \
SUM(shipping_minor) AS shipping_minor, \
SUM(tax_minor) AS tax_minor, \
SUM(total_minor) AS total_minor, \
SUM(refunded_minor) AS refunded_minor \
FROM site_orders \
WHERE workspace_id = ?1 AND site_id = ?2 AND payment_status IN ('paid', 'partially_refunded', 'refunded') \
GROUP BY day_utc, currency ORDER BY day_utc DESC, currency ASC";

pub const ALL: &[(&str, &str, bool)] = &[
    ("ORDER_LIST", ORDER_LIST, true),
    ("ORDER_GET", ORDER_GET, true),
    ("ORDER_UPDATE_FULFILMENT", ORDER_UPDATE_FULFILMENT, true),
    ("REFUND_INSERT", REFUND_INSERT, true),
    ("REFUND_MARK_SUCCEEDED", REFUND_MARK_SUCCEEDED, true),
    ("ORDER_APPLY_REFUND", ORDER_APPLY_REFUND, true),
    ("ORDER_AUDIT_INSERT", ORDER_AUDIT_INSERT, true),
    ("SALES_REPORT_AGGREGATE", SALES_REPORT_AGGREGATE, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_orders_sql_is_tenant_scoped() {
        for (name, stmt, tenant) in ALL {
            assert!(*tenant, "{name} must be tenant-scoped");
            assert!(stmt.contains("workspace_id") && stmt.contains("?1"), "{name}");
            assert!(stmt.contains("site_id") && stmt.contains("?2"), "{name}");
        }
    }
}
