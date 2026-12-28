//! Pure logic, CSV export, and accessible HTML dashboard renderer (`#139`, `#145`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderSummary {
    pub id: String,
    pub order_number: String,
    pub customer_email: String,
    pub payment_status: String,
    pub fulfilment_status: String,
    pub currency: String,
    pub total_minor: i64,
    pub refunded_minor: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalesReportRow {
    pub day_utc: String,
    pub currency: String,
    pub order_count: i64,
    pub gross_minor: i64,
    pub discount_minor: i64,
    pub shipping_minor: i64,
    pub tax_minor: i64,
    pub total_minor: i64,
    pub refunded_minor: i64,
}

pub fn is_valid_fulfilment_status(status: &str) -> bool {
    matches!(status, "unfulfilled" | "packed" | "shipped" | "delivered")
}

pub fn is_valid_refund_amount(amount_minor: i64, total_minor: i64, refunded_minor: i64) -> bool {
    let remaining = total_minor.saturating_sub(refunded_minor);
    amount_minor > 0 && amount_minor <= remaining
}

fn csv_cell(s: &str) -> String {
    let safe = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

/// Export aggregate sales rows as RFC 4180 CSV with formula-injection neutralization (zero PII).
pub fn render_sales_csv(rows: &[SalesReportRow]) -> String {
    let mut out = String::from(
        "day_utc,currency,order_count,gross_minor,discount_minor,shipping_minor,tax_minor,total_minor,refunded_minor\n",
    );
    for r in rows {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            csv_cell(&r.day_utc),
            csv_cell(&r.currency),
            r.order_count,
            r.gross_minor,
            r.discount_minor,
            r.shipping_minor,
            r.tax_minor,
            r.total_minor,
            r.refunded_minor
        ));
    }
    out
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn fmt_minor(minor: i64, currency: &str) -> String {
    let abs = minor.unsigned_abs();
    format!("{}.{:02} {currency}", abs / 100, abs % 100)
}

/// Render accessible WCAG 2.2 AA Studio orders dashboard HTML (`Accept: text/html`).
pub fn render_orders_dashboard_html(ws: &str, site: &str, orders: &[OrderSummary]) -> String {
    let mut rows = String::new();
    for o in orders {
        let oid = esc_html(&o.id);
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc_html(&o.order_number),
            esc_html(&o.customer_email),
            esc_html(&o.payment_status),
            esc_html(&o.fulfilment_status),
            esc_html(&fmt_minor(o.total_minor, &o.currency)),
            format_args!(
                "<form method=\"POST\" action=\"/api/sites/{}/{}/orders/{oid}/fulfilment\">\
                 <label for=\"st-{oid}\">Status</label>\
                 <select id=\"st-{oid}\" name=\"status\">\
                 <option value=\"unfulfilled\">Unfulfilled</option>\
                 <option value=\"packed\">Packed</option>\
                 <option value=\"shipped\">Shipped</option>\
                 <option value=\"delivered\">Delivered</option>\
                 </select><button type=\"submit\">Update</button></form>",
                esc_html(ws),
                esc_html(site),
            )
        ));
    }
    let csv_href = format!("/api/sites/{}/{}/reports/sales.csv", esc_html(ws), esc_html(site));
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>Orders dashboard</title></head>\
         <body><a class=\"skip-link\" href=\"#main\">Skip to main content</a>\
         <header><nav aria-label=\"Orders\"><a href=\"{csv_href}\">Download sales CSV</a></nav></header>\
         <main id=\"main\" tabindex=\"-1\"><h1>Orders</h1>\
         <table><caption>Recent orders</caption>\
         <thead><tr><th scope=\"col\">Order</th><th scope=\"col\">Customer</th>\
         <th scope=\"col\">Payment</th><th scope=\"col\">Fulfilment</th>\
         <th scope=\"col\">Total</th><th scope=\"col\">Action</th></tr></thead>\
         <tbody>{rows}</tbody></table></main>\
         <footer><p>Solo Studio Orders</p></footer></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_refunds_csv_neutralization_and_dashboard_html() {
        assert!(is_valid_fulfilment_status("shipped"));
        assert!(!is_valid_fulfilment_status("lost"));
        assert!(is_valid_refund_amount(500, 1000, 500));
        assert!(!is_valid_refund_amount(501, 1000, 500));
        assert!(!is_valid_refund_amount(0, 1000, 0));

        let csv = render_sales_csv(&[SalesReportRow {
            day_utc: "=SUM(A1)".into(),
            currency: "USD".into(),
            order_count: 3,
            gross_minor: 5000,
            discount_minor: 500,
            shipping_minor: 800,
            tax_minor: 270,
            total_minor: 5570,
            refunded_minor: 0,
        }]);
        assert!(csv.contains("\"'=SUM(A1)\""));
        assert!(csv.contains(",3,5000,500,800,270,5570,0"));

        let html = render_orders_dashboard_html(
            "ws-a",
            "site-1",
            &[OrderSummary {
                id: "ord_1".into(),
                order_number: "SWS-1001".into(),
                customer_email: "buyer@example.com".into(),
                payment_status: "paid".into(),
                fulfilment_status: "unfulfilled".into(),
                currency: "USD".into(),
                total_minor: 2500,
                refunded_minor: 0,
                created_at: "2026-12-27T12:00:00Z".into(),
            }],
        );
        assert!(html.contains("<caption>Recent orders</caption>"));
        assert!(html.contains("Download sales CSV"));
    }
}
