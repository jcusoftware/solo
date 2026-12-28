//! Bounded, tamper-proof cart calculation and no-JS HTML renderer (`#132`).
//!
//! All prices are recomputed server-side from `commerce-catalog.json` — client
//! form inputs never carry price, discount, tax, or shipping amounts.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::catalog::ResolvedSku;
use super::discounts::{compute_discount_minor, compute_gift_card_apply};
use super::shipping::{ShippingConfig, ShippingQuote};
use super::tax::TaxConfig;

pub const CART_COOKIE: &str = "__Host-sws_cart";
pub const CART_MAX_AGE_SECS: i64 = 7 * 24 * 3600; // 7 days
pub const MAX_CART_LINES: usize = 25;
pub const MAX_LINE_QTY: i64 = 99;
pub const MAX_CART_TOTAL_MINOR: i64 = 100_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CartLineInput {
    pub sku: String,
    pub quantity: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedDiscount {
    pub code: String,
    pub kind: String,
    pub value: i64,
    pub min_subtotal_minor: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricedLine {
    pub sku: String,
    pub title: String,
    pub quantity: i64,
    pub unit_price_minor: i64,
    pub line_total_minor: i64,
    pub digital: bool,
    pub track_inventory: bool,
    pub weight_grams: i64,
    pub digital_asset_sha256: Option<String>,
    pub digital_filename: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CartQuote {
    pub currency: String,
    pub items: Vec<PricedLine>,
    pub subtotal_minor: i64,
    pub discount_minor: i64,
    pub shipping: ShippingQuote,
    pub shipping_minor: i64,
    pub tax_minor: i64,
    pub gift_card_minor: i64,
    pub total_minor: i64,
    pub all_digital: bool,
}

/// Parameters for authoritative server-side cart calculation.
pub struct QuoteParams<'a> {
    pub currency: &'a str,
    pub lines: &'a [CartLineInput],
    pub catalog: &'a BTreeMap<String, ResolvedSku>,
    pub discount: Option<&'a AppliedDiscount>,
    pub gift_card_balance_minor: i64,
    pub country: &'a str,
    pub region: Option<&'a str>,
    pub shipping_cfg: &'a ShippingConfig,
    pub tax_cfg: &'a TaxConfig,
}

/// Authoritatively compute cart totals from catalog prices + rules.
pub fn compute_quote(p: QuoteParams<'_>) -> Result<CartQuote, &'static str> {
    let QuoteParams {
        currency,
        lines,
        catalog,
        discount,
        gift_card_balance_minor,
        country,
        region,
        shipping_cfg,
        tax_cfg,
    } = p;
    if lines.len() > MAX_CART_LINES {
        return Err("cart_too_many_lines");
    }
    let mut items = Vec::with_capacity(lines.len());
    let mut subtotal_minor = 0i64;
    let mut total_weight_grams = 0i64;
    let mut all_digital = !lines.is_empty();

    for line in lines {
        if !(1..=MAX_LINE_QTY).contains(&line.quantity) {
            return Err("invalid_quantity");
        }
        let Some(resolved) = catalog.get(&line.sku) else {
            return Err("unknown_sku");
        };
        let unit = resolved.variant.price_minor;
        if unit < 0 {
            return Err("invalid_price");
        }
        let line_total = unit.saturating_mul(line.quantity);
        subtotal_minor = subtotal_minor.saturating_add(line_total);
        if subtotal_minor > MAX_CART_TOTAL_MINOR {
            return Err("cart_total_exceeded");
        }
        if !resolved.variant.digital {
            all_digital = false;
            total_weight_grams = total_weight_grams
                .saturating_add(resolved.variant.weight_grams.saturating_mul(line.quantity));
        }
        items.push(PricedLine {
            sku: resolved.variant.sku.clone(),
            title: format!("{} — {}", resolved.product_title, resolved.variant.title),
            quantity: line.quantity,
            unit_price_minor: unit,
            line_total_minor: line_total,
            digital: resolved.variant.digital,
            track_inventory: resolved.variant.track_inventory,
            weight_grams: resolved.variant.weight_grams,
            digital_asset_sha256: resolved.variant.digital_asset_sha256.clone(),
            digital_filename: resolved.variant.digital_filename.clone(),
        });
    }

    let discount_minor = match discount {
        Some(d) => compute_discount_minor(&d.kind, d.value, subtotal_minor, d.min_subtotal_minor),
        None => 0,
    };
    let discounted_subtotal = subtotal_minor.saturating_sub(discount_minor);
    let shipping = if items.is_empty() {
        ShippingQuote {
            zone_id: "empty".into(),
            method: "none".into(),
            amount_minor: 0,
        }
    } else {
        shipping_cfg.quote(country, discounted_subtotal, total_weight_grams, all_digital)
    };
    let shipping_minor = shipping.amount_minor;
    let tax_minor = if items.is_empty() {
        0
    } else {
        tax_cfg.compute_tax_minor(discounted_subtotal, shipping_minor, country, region)
    };
    let pre_gift_total = discounted_subtotal
        .saturating_add(shipping_minor)
        .saturating_add(tax_minor);
    let gift_card_minor = compute_gift_card_apply(gift_card_balance_minor, pre_gift_total);
    let total_minor = pre_gift_total.saturating_sub(gift_card_minor);

    Ok(CartQuote {
        currency: currency.to_string(),
        items,
        subtotal_minor,
        discount_minor,
        shipping,
        shipping_minor,
        tax_minor,
        gift_card_minor,
        total_minor,
        all_digital,
    })
}

fn fmt_money(minor: i64, currency: &str) -> String {
    let abs = minor.unsigned_abs();
    let sign = if minor < 0 { "-" } else { "" };
    let dec = format!("{sign}{}.{:02}", abs / 100, abs % 100);
    match currency {
        "USD" => format!("${dec}"),
        "GBP" => format!("£{dec}"),
        "EUR" => format!("€{dec}"),
        other => format!("{dec} {other}"),
    }
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Server-rendered WCAG 2.2 AA zero-JS cart page (`GET /api/cart` with `Accept: text/html`).
pub fn render_nojs_cart_html(quote: &CartQuote, shop_path: &str, cart_path: &str) -> String {
    let mut rows = String::new();
    if quote.items.is_empty() {
        rows.push_str("<p>Your cart is empty.</p>");
    } else {
        rows.push_str("<ul class=\"sws-cart-list\">");
        for item in &quote.items {
            let sku = esc_html(&item.sku);
            let title = esc_html(&item.title);
            let line_total = fmt_money(item.line_total_minor, &quote.currency);
            rows.push_str(&format!(
                "<li><strong>{title}</strong> ({line_total})\
                 <form method=\"POST\" action=\"/api/cart/update\">\
                 <input type=\"hidden\" name=\"sku\" value=\"{sku}\">\
                 <input type=\"hidden\" name=\"return_to\" value=\"/api/cart\">\
                 <label for=\"qty-{sku}\">Qty</label>\
                 <input id=\"qty-{sku}\" type=\"number\" name=\"quantity\" min=\"0\" max=\"99\" value=\"{}\">\
                 <button type=\"submit\">Update</button>\
                 </form>\
                 <form method=\"POST\" action=\"/api/cart/remove\">\
                 <input type=\"hidden\" name=\"sku\" value=\"{sku}\">\
                 <input type=\"hidden\" name=\"return_to\" value=\"/api/cart\">\
                 <button type=\"submit\">Remove</button>\
                 </form></li>",
                item.quantity
            ));
        }
        rows.push_str("</ul>");
    }

    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>Your cart</title></head>\
         <body><a class=\"skip-link\" href=\"#main\">Skip to main content</a>\
         <header><nav aria-label=\"Primary\"><a href=\"{shop}\">Continue shopping</a></nav></header>\
         <main id=\"main\" tabindex=\"-1\"><h1>Your cart</h1>{rows}\
         <section><h2>Summary</h2><dl>\
         <dt>Subtotal</dt><dd>{sub}</dd>\
         <dt>Discount</dt><dd>-{disc}</dd>\
         <dt>Shipping</dt><dd>{ship}</dd>\
         <dt>Tax</dt><dd>{tax}</dd>\
         <dt>Gift card</dt><dd>-{gc}</dd>\
         <dt>Total</dt><dd><strong>{tot}</strong></dd>\
         </dl><p><a href=\"{cart}\">Proceed to checkout</a></p></section></main>\
         <footer><p>Server-calculated totals.</p></footer></body></html>",
        shop = esc_html(shop_path),
        cart = esc_html(cart_path),
        sub = fmt_money(quote.subtotal_minor, &quote.currency),
        disc = fmt_money(quote.discount_minor, &quote.currency),
        ship = fmt_money(quote.shipping_minor, &quote.currency),
        tax = fmt_money(quote.tax_minor, &quote.currency),
        gc = fmt_money(quote.gift_card_minor, &quote.currency),
        tot = fmt_money(quote.total_minor, &quote.currency),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::catalog::{CatalogManifest, CatalogProduct, CatalogVariant};

    #[test]
    fn recomputes_totals_server_side_and_renders_nojs_html() {
        let manifest = CatalogManifest {
            currency: "USD".into(),
            shop_path: "/shop".into(),
            cart_path: "/cart".into(),
            products: vec![CatalogProduct {
                slug: "coffee".into(),
                title: "Coffee".into(),
                currency: "USD".into(),
                variants: vec![CatalogVariant {
                    sku: "C-12".into(),
                    title: "12 oz".into(),
                    price_minor: 1600,
                    compare_at_minor: None,
                    currency: "USD".into(),
                    track_inventory: true,
                    in_stock: true,
                    digital: false,
                    weight_grams: 340,
                    digital_asset_sha256: None,
                    digital_filename: None,
                }],
            }],
        };
        let idx = manifest.index_by_sku();
        let lines = vec![CartLineInput { sku: "C-12".into(), quantity: 2 }];
        let disc = AppliedDiscount {
            code: "SAVE10".into(),
            kind: "percent".into(),
            value: 10,
            min_subtotal_minor: 1000,
        };
        let ship = ShippingConfig::from_json(Some(
            r#"[{"id":"us","label":"US Flat","countries":["US"],"rate":{"kind":"flat","rate_minor":500}}]"#,
        ));
        let tax = TaxConfig::from_json(
            Some(r#"[{"country":"US","region":"VA","rate_bps":600,"shipping_taxable":false}]"#),
            false,
        );
        let quote = compute_quote(QuoteParams {
            currency: "USD",
            lines: &lines,
            catalog: &idx,
            discount: Some(&disc),
            gift_card_balance_minor: 200,
            country: "US",
            region: Some("VA"),
            shipping_cfg: &ship,
            tax_cfg: &tax,
        })
        .expect("quote");
        // 3200 - 320 = 2880; tax = 6% of 2880 = 173; shipping = 500; total before gc = 3553; minus 200 = 3353.
        assert_eq!(quote.subtotal_minor, 3200);
        assert_eq!(quote.discount_minor, 320);
        assert_eq!(quote.tax_minor, 173);
        assert_eq!(quote.shipping_minor, 500);
        assert_eq!(quote.gift_card_minor, 200);
        assert_eq!(quote.total_minor, 3353);

        let html = render_nojs_cart_html(&quote, "/shop", "/cart");
        assert!(html.contains("action=\"/api/cart/update\""));
        assert!(html.contains("action=\"/api/cart/remove\""));
        assert!(html.contains("$33.53"));
    }

    #[test]
    fn rejects_unknown_sku_and_excess_qty() {
        let idx = BTreeMap::new();
        assert_eq!(
            compute_quote(QuoteParams {
                currency: "USD",
                lines: &[CartLineInput { sku: "NOPE".into(), quantity: 1 }],
                catalog: &idx,
                discount: None,
                gift_card_balance_minor: 0,
                country: "US",
                region: None,
                shipping_cfg: &ShippingConfig::default(),
                tax_cfg: &TaxConfig::default(),
            }),
            Err("unknown_sku")
        );
        assert_eq!(
            compute_quote(QuoteParams {
                currency: "USD",
                lines: &[CartLineInput { sku: "NOPE".into(), quantity: 100 }],
                catalog: &idx,
                discount: None,
                gift_card_balance_minor: 0,
                country: "US",
                region: None,
                shipping_cfg: &ShippingConfig::default(),
                tax_cfg: &TaxConfig::default(),
            }),
            Err("invalid_quantity")
        );
    }
}
