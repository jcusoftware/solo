//! Product catalog compiler (`#130`) and visitor sign-in page generator (`#128`, `#129`).
//!
//! Compiles [`CollectionKind::Products`] collections into WCAG 2.2 AA semantic
//! listing (`/shop`) and product detail (`/shop/{slug}`) pages with zero-JS
//! add-to-cart forms, out-of-stock indicators, `Product` + `Offer`/`AggregateOffer`
//! schema.org JSON-LD, and a deterministic `commerce-catalog.json` asset used by
//! `sws-worker-site` for server-side price/SKU authority.
//!
//! Non-commerce sites (no `Products` collection and no `commerce` config) emit
//! zero extra files and remain byte-identical.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use sws_ir::{
    CollectionDef, CollectionItem, CollectionKind, CollectionRouting, JsonLdBlock, Node, Page,
    RoutePattern, SiteDocument,
};

use crate::collections::{
    PlannedCollectionPage, build_footer, build_nav_header, build_pagination_nav, detail_route,
    elem, normalize_route, output_path_for_route, paginated_route, text,
};
use crate::diagnostics::CompilerDiagnostic;
use crate::expand::expand_page_body_with_scope;

/// Minimal progressive-enhancement cart script (`#132`).
pub const DEFAULT_CART_JS: &str = include_str!("cart.js");

/// Minimal WCAG 2.2 AA CSS emitted only when a site enables commerce or has products.
pub const COMMERCE_CSS: &str = "\n.sws-oauth-list{display:flex;flex-wrap:wrap;gap:0.75rem;list-style:none;padding:0;margin:0.75rem 0}\n.sws-button,.sws-oauth-link{display:inline-flex;align-items:center;min-height:44px;min-width:44px;padding:0.5rem 1rem;box-sizing:border-box}\n";

/// Normalized product variant extracted from IR JSON.
#[derive(Debug, Clone)]
pub struct CompiledVariant {
    pub sku: String,
    pub title: String,
    pub price_minor: i64,
    pub compare_at_minor: Option<i64>,
    pub currency: String,
    pub track_inventory: bool,
    pub in_stock: bool,
    pub digital: bool,
    pub weight_grams: i64,
}

/// Normalized product extracted from a `CollectionKind::Products` item.
#[derive(Debug, Clone)]
pub struct CompiledProduct {
    pub slug: String,
    pub title: String,
    pub description: Option<String>,
    pub image_src: Option<String>,
    pub image_alt: Option<String>,
    pub currency: String,
    pub variants: Vec<CompiledVariant>,
}

/// Format minor-unit price (`1250`, `"USD"`) into `"12.50"` for JSON-LD.
#[must_use]
pub fn format_price_decimal(price_minor: i64) -> String {
    let abs = price_minor.unsigned_abs();
    let sign = if price_minor < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

/// Format minor-unit price for display (`"$12.50"` or `"12.50 EUR"`).
#[must_use]
pub fn format_price_display(price_minor: i64, currency: &str) -> String {
    let dec = format_price_decimal(price_minor);
    match currency {
        "USD" => format!("${dec}"),
        "GBP" => format!("£{dec}"),
        "EUR" => format!("€{dec}"),
        other => format!("{dec} {other}"),
    }
}

fn default_site_currency(doc: &SiteDocument) -> &str {
    doc.commerce
        .as_ref()
        .map(|c| c.currency.as_str())
        .filter(|s| s.len() == 3)
        .unwrap_or("USD")
}

/// Parse a `CollectionItem` into a [`CompiledProduct`] when it has valid variants.
#[must_use]
pub fn parse_product(doc: &SiteDocument, item: &CollectionItem) -> Option<CompiledProduct> {
    let default_curr = default_site_currency(doc);
    let currency = item
        .fields
        .get("currency")
        .and_then(Value::as_str)
        .filter(|s| s.len() == 3)
        .unwrap_or(default_curr)
        .to_string();

    let description = item
        .fields
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let (image_src, image_alt) = item
        .fields
        .get("images")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_object)
        .map(|img| {
            (
                img.get("src").and_then(Value::as_str).map(str::to_string),
                img.get("alt").and_then(Value::as_str).map(str::to_string),
            )
        })
        .unwrap_or((None, None));

    let raw_variants = item.fields.get("variants")?.as_array()?;
    let mut variants = Vec::with_capacity(raw_variants.len());
    for v in raw_variants {
        let Some(obj) = v.as_object() else {
            continue;
        };
        let Some(sku) = obj.get("sku").and_then(Value::as_str) else {
            continue;
        };
        let Some(title) = obj.get("title").and_then(Value::as_str) else {
            continue;
        };
        let Some(price_minor) = obj.get("price_minor").and_then(Value::as_i64) else {
            continue;
        };
        variants.push(CompiledVariant {
            sku: sku.to_string(),
            title: title.to_string(),
            price_minor,
            compare_at_minor: obj.get("compare_at_minor").and_then(Value::as_i64),
            currency: currency.clone(),
            track_inventory: obj
                .get("track_inventory")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            in_stock: obj.get("in_stock").and_then(Value::as_bool).unwrap_or(true),
            digital: obj.get("digital").and_then(Value::as_bool).unwrap_or(false),
            weight_grams: obj.get("weight_grams").and_then(Value::as_i64).unwrap_or(0),
        });
    }
    if variants.is_empty() {
        return None;
    }

    Some(CompiledProduct {
        slug: item.slug.clone(),
        title: item.title.clone(),
        description,
        image_src,
        image_alt,
        currency,
        variants,
    })
}

/// Build schema.org `Product` JSON-LD with `Offer` or `AggregateOffer`.
#[must_use]
pub fn build_product_json_ld(doc: &SiteDocument, product: &CompiledProduct, route: &str) -> JsonLdBlock {
    let base = doc.base_url.trim_end_matches('/');
    let url = format!("{base}{route}");
    let primary_sku = product.variants[0].sku.clone();

    let offers = if product.variants.len() == 1 {
        let v = &product.variants[0];
        let availability = if v.in_stock {
            "https://schema.org/InStock"
        } else {
            "https://schema.org/OutOfStock"
        };
        json!({
            "@type": "Offer",
            "sku": v.sku,
            "price": format_price_decimal(v.price_minor),
            "priceCurrency": v.currency,
            "availability": availability,
            "url": url,
        })
    } else {
        let low = product
            .variants
            .iter()
            .map(|v| v.price_minor)
            .min()
            .unwrap_or(0);
        let high = product
            .variants
            .iter()
            .map(|v| v.price_minor)
            .max()
            .unwrap_or(0);
        let nested: Vec<Value> = product
            .variants
            .iter()
            .map(|v| {
                json!({
                    "@type": "Offer",
                    "name": v.title,
                    "sku": v.sku,
                    "price": format_price_decimal(v.price_minor),
                    "priceCurrency": v.currency,
                    "availability": if v.in_stock {
                        "https://schema.org/InStock"
                    } else {
                        "https://schema.org/OutOfStock"
                    },
                    "url": url,
                })
            })
            .collect();
        json!({
            "@type": "AggregateOffer",
            "priceCurrency": product.currency,
            "lowPrice": format_price_decimal(low),
            "highPrice": format_price_decimal(high),
            "offerCount": product.variants.len(),
            "offers": nested,
        })
    };

    let mut data = json!({
        "@context": "https://schema.org",
        "@type": "Product",
        "name": product.title,
        "sku": primary_sku,
        "url": url,
        "offers": offers,
    });
    if let Some(desc) = &product.description {
        data["description"] = json!(desc);
    }
    if let Some(src) = &product.image_src {
        let abs = if src.starts_with("https://") {
            src.clone()
        } else {
            format!("{base}/{}", src.trim_start_matches('/'))
        };
        data["image"] = json!([abs]);
    }
    JsonLdBlock {
        id: Some(format!("product-{}", product.slug)),
        data,
    }
}

fn price_summary(product: &CompiledProduct) -> String {
    let min_p = product
        .variants
        .iter()
        .map(|v| v.price_minor)
        .min()
        .unwrap_or(0);
    let max_p = product
        .variants
        .iter()
        .map(|v| v.price_minor)
        .max()
        .unwrap_or(0);
    if min_p == max_p {
        format_price_display(min_p, &product.currency)
    } else {
        format!("From {}", format_price_display(min_p, &product.currency))
    }
}

fn skip_link() -> Node {
    elem(
        "a",
        BTreeMap::from([("href".to_string(), "#main".to_string())]),
        vec!["skip-link"],
        vec![text("Skip to main content")],
    )
}

fn build_product_list_body(
    doc: &SiteDocument,
    col: &CollectionDef,
    list_path: &str,
    detail_pattern: &str,
    products: &[CompiledProduct],
    page_num: usize,
    total_pages: usize,
) -> Vec<Node> {
    let mut cards = Vec::with_capacity(products.len());
    for prod in products {
        let href = detail_route(detail_pattern, &prod.slug);
        let any_in_stock = prod.variants.iter().any(|v| v.in_stock);
        let mut inner = Vec::new();
        if let Some(src) = &prod.image_src {
            inner.push(elem(
                "img",
                BTreeMap::from([
                    ("src".to_string(), src.clone()),
                    (
                        "alt".to_string(),
                        prod.image_alt.clone().unwrap_or_else(|| prod.title.clone()),
                    ),
                    ("loading".to_string(), "lazy".to_string()),
                ]),
                vec!["sws-product-image"],
                Vec::new(),
            ));
        }
        inner.push(elem(
            "h2",
            BTreeMap::new(),
            vec!["sws-product-card-title"],
            vec![elem(
                "a",
                BTreeMap::from([("href".to_string(), href)]),
                Vec::new(),
                vec![text(&prod.title)],
            )],
        ));
        inner.push(elem(
            "p",
            BTreeMap::new(),
            vec!["sws-product-price"],
            vec![text(price_summary(prod))],
        ));
        if !any_in_stock {
            inner.push(elem(
                "p",
                BTreeMap::new(),
                vec!["sws-stock-badge", "sws-out-of-stock"],
                vec![text("Out of stock")],
            ));
        }
        cards.push(elem(
            "article",
            BTreeMap::new(),
            vec!["sws-product-card"],
            inner,
        ));
    }

    let mut main_children = vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text(&col.name)])];
    if let Some(desc) = &col.description {
        main_children.push(elem("p", BTreeMap::new(), vec!["sws-product-intro"], vec![text(desc)]));
    }
    if cards.is_empty() {
        main_children.push(elem(
            "p",
            BTreeMap::new(),
            Vec::new(),
            vec![text("No products are currently available.")],
        ));
    } else {
        main_children.push(elem("div", BTreeMap::new(), vec!["sws-product-grid"], cards));
    }
    if total_pages > 1 {
        main_children.push(build_pagination_nav(list_path, page_num, total_pages));
    }

    vec![
        skip_link(),
        build_nav_header(doc),
        elem(
            "main",
            BTreeMap::from([
                ("id".to_string(), "main".to_string()),
                ("tabindex".to_string(), "-1".to_string()),
            ]),
            vec!["sws-shop-list"],
            main_children,
        ),
        build_footer(doc),
    ]
}

fn build_product_detail_body(
    doc: &SiteDocument,
    col: &CollectionDef,
    list_path: &str,
    product_route: &str,
    product: &CompiledProduct,
) -> Vec<Node> {
    let any_in_stock = product.variants.iter().any(|v| v.in_stock);
    let mut main_children = vec![
        elem(
            "nav",
            BTreeMap::from([("aria-label".to_string(), "Breadcrumb".to_string())]),
            vec!["sws-breadcrumb"],
            vec![elem(
                "a",
                BTreeMap::from([("href".to_string(), normalize_route(list_path))]),
                Vec::new(),
                vec![text(format!("Back to {}", col.name))],
            )],
        ),
        elem("h1", BTreeMap::new(), Vec::new(), vec![text(&product.title)]),
    ];

    if let Some(src) = &product.image_src {
        main_children.push(elem(
            "img",
            BTreeMap::from([
                ("src".to_string(), src.clone()),
                (
                    "alt".to_string(),
                    product
                        .image_alt
                        .clone()
                        .unwrap_or_else(|| product.title.clone()),
                ),
            ]),
            vec!["sws-product-hero-image"],
            Vec::new(),
        ));
    }

    main_children.push(elem(
        "p",
        BTreeMap::new(),
        vec!["sws-product-price"],
        vec![text(price_summary(product))],
    ));

    if let Some(desc) = &product.description {
        main_children.push(elem(
            "section",
            BTreeMap::new(),
            vec!["sws-product-description"],
            vec![
                elem("h2", BTreeMap::new(), Vec::new(), vec![text("Description")]),
                elem("p", BTreeMap::new(), Vec::new(), vec![text(desc)]),
            ],
        ));
    }

    let stock_text = if any_in_stock {
        "In stock"
    } else {
        "Out of stock"
    };
    let mut stock_attrs = BTreeMap::from([
        ("role".to_string(), "status".to_string()),
        ("aria-live".to_string(), "polite".to_string()),
        (
            "data-sws-availability".to_string(),
            "/api/catalog/availability".to_string(),
        ),
    ]);
    if !any_in_stock {
        stock_attrs.insert("data-sws-out-of-stock".to_string(), "true".to_string());
    }
    main_children.push(elem(
        "div",
        stock_attrs,
        vec![
            "sws-stock-status",
            if any_in_stock {
                "sws-in-stock"
            } else {
                "sws-out-of-stock"
            },
        ],
        vec![text(stock_text)],
    ));

    // Zero-JS accessible variant & add-to-cart form.
    let mut options_nodes = Vec::with_capacity(product.variants.len());
    for v in &product.variants {
        let mut label = format!("{} — {}", v.title, format_price_display(v.price_minor, &v.currency));
        if !v.in_stock {
            label.push_str(" (Out of stock)");
        }
        let mut attrs = BTreeMap::from([("value".to_string(), v.sku.clone())]);
        if !v.in_stock {
            attrs.insert("disabled".to_string(), "disabled".to_string());
        }
        options_nodes.push(elem("option", attrs, Vec::new(), vec![text(label)]));
    }

    let mut submit_attrs = BTreeMap::from([("type".to_string(), "submit".to_string())]);
    let submit_label = if any_in_stock {
        "Add to cart"
    } else {
        submit_attrs.insert("disabled".to_string(), "disabled".to_string());
        "Out of stock"
    };

    let form_node = elem(
        "form",
        BTreeMap::from([
            ("method".to_string(), "POST".to_string()),
            ("action".to_string(), "/api/cart/items".to_string()),
            ("data-sws-cart-form".to_string(), "true".to_string()),
        ]),
        vec!["sws-add-to-cart-form"],
        vec![
            elem(
                "input",
                BTreeMap::from([
                    ("type".to_string(), "hidden".to_string()),
                    ("name".to_string(), "return_to".to_string()),
                    ("value".to_string(), product_route.to_string()),
                ]),
                Vec::new(),
                Vec::new(),
            ),
            elem(
                "div",
                BTreeMap::new(),
                vec!["sws-field"],
                vec![
                    elem(
                        "label",
                        BTreeMap::from([("for".to_string(), "variant-sku".to_string())]),
                        Vec::new(),
                        vec![text("Option")],
                    ),
                    elem(
                        "select",
                        BTreeMap::from([
                            ("id".to_string(), "variant-sku".to_string()),
                            ("name".to_string(), "sku".to_string()),
                            ("required".to_string(), "required".to_string()),
                        ]),
                        Vec::new(),
                        options_nodes,
                    ),
                ],
            ),
            elem(
                "div",
                BTreeMap::new(),
                vec!["sws-field"],
                vec![
                    elem(
                        "label",
                        BTreeMap::from([("for".to_string(), "quantity".to_string())]),
                        Vec::new(),
                        vec![text("Quantity")],
                    ),
                    elem(
                        "input",
                        BTreeMap::from([
                            ("id".to_string(), "quantity".to_string()),
                            ("type".to_string(), "number".to_string()),
                            ("name".to_string(), "quantity".to_string()),
                            ("min".to_string(), "1".to_string()),
                            ("max".to_string(), "99".to_string()),
                            ("value".to_string(), "1".to_string()),
                            ("required".to_string(), "required".to_string()),
                        ]),
                        Vec::new(),
                        Vec::new(),
                    ),
                ],
            ),
            elem("button", submit_attrs, vec!["sws-button"], vec![text(submit_label)]),
        ],
    );

    main_children.push(elem(
        "section",
        BTreeMap::new(),
        vec!["sws-product-purchase"],
        vec![
            elem("h2", BTreeMap::new(), Vec::new(), vec![text("Select options")]),
            form_node,
        ],
    ));

    vec![
        skip_link(),
        build_nav_header(doc),
        elem(
            "main",
            BTreeMap::from([
                ("id".to_string(), "main".to_string()),
                ("tabindex".to_string(), "-1".to_string()),
            ]),
            vec!["sws-product-detail"],
            main_children,
        ),
        build_footer(doc),
    ]
}

/// Plan listing and detail pages for a [`CollectionKind::Products`] collection.
pub(crate) fn plan_product_collection<F>(
    doc: &SiteDocument,
    c_idx: usize,
    col: &CollectionDef,
    routing: &CollectionRouting,
    register_route: &mut F,
) -> (Vec<PlannedCollectionPage>, Vec<CompiledProduct>)
where
    F: FnMut(&str, &str) -> bool,
{
    let mut planned = Vec::new();
    let products: Vec<CompiledProduct> = col
        .items
        .iter()
        .filter(|it| !it.draft)
        .filter_map(|it| parse_product(doc, it))
        .collect();

    let page_size = usize::try_from(routing.page_size.max(1)).unwrap_or(12);
    let total_pages = products.len().div_ceil(page_size).max(1);

    for page_num in 1..=total_pages {
        let route = paginated_route(&routing.list_path, page_num);
        let diag_path = format!("collections[{c_idx}].routing.list_path");
        if !register_route(&route, &diag_path) {
            continue;
        }
        let start = (page_num - 1) * page_size;
        let end = (start + page_size).min(products.len());
        let slice = if start < products.len() {
            &products[start..end]
        } else {
            &[][..]
        };
        let title = if page_num > 1 {
            format!("{} — Page {page_num}", col.name)
        } else {
            col.name.clone()
        };
        let body = build_product_list_body(
            doc,
            col,
            &routing.list_path,
            &routing.detail_pattern,
            slice,
            page_num,
            total_pages,
        );
        let expanded = expand_page_body_with_scope(doc, &route, &body, BTreeMap::new());
        let page = Page {
            id: format!("products-{}-page-{page_num}", col.id),
            route: RoutePattern::Static { path: route },
            title,
            description: col.description.clone(),
            canonical: None,
            noindex: false,
            is_not_found: false,
            open_graph: None,
            json_ld: Vec::new(),
            scripts: Vec::new(),
            body,
            translations: BTreeMap::new(),
        };
        planned.push(PlannedCollectionPage {
            page,
            expanded,
            diag_path,
        });
    }

    for product in &products {
        let route = detail_route(&routing.detail_pattern, &product.slug);
        let diag_path = format!("collections[{c_idx}].items[{}]", product.slug);
        if !register_route(&route, &diag_path) {
            continue;
        }
        let body = build_product_detail_body(doc, col, &routing.list_path, &route, product);
        let expanded = expand_page_body_with_scope(doc, &route, &body, BTreeMap::new());
        let json_ld = vec![build_product_json_ld(doc, product, &route)];
        let page = Page {
            id: format!("product-{}-{}", col.id, product.slug),
            route: RoutePattern::Static { path: route },
            title: product.title.clone(),
            description: product.description.clone(),
            canonical: None,
            noindex: false,
            is_not_found: false,
            open_graph: None,
            json_ld,
            scripts: Vec::new(),
            body,
            translations: BTreeMap::new(),
        };
        planned.push(PlannedCollectionPage {
            page,
            expanded,
            diag_path,
        });
    }

    (planned, products)
}

/// Build the deterministic `commerce-catalog.json` manifest consumed by `sws-worker-site`.
#[must_use]
pub fn build_catalog_json(doc: &SiteDocument, products: &[CompiledProduct]) -> String {
    let currency = default_site_currency(doc);
    let shop_path = doc
        .commerce
        .as_ref()
        .map(|c| c.shop_path.as_str())
        .unwrap_or("/shop");
    let cart_path = doc
        .commerce
        .as_ref()
        .map(|c| c.cart_path.as_str())
        .unwrap_or("/cart");
    let prod_values: Vec<Value> = products
        .iter()
        .map(|p| {
            let vars: Vec<Value> = p
                .variants
                .iter()
                .map(|v| {
                    json!({
                        "sku": v.sku,
                        "title": v.title,
                        "price_minor": v.price_minor,
                        "compare_at_minor": v.compare_at_minor,
                        "currency": v.currency,
                        "track_inventory": v.track_inventory,
                        "in_stock": v.in_stock,
                        "digital": v.digital,
                        "weight_grams": v.weight_grams,
                    })
                })
                .collect();
            json!({
                "slug": p.slug,
                "title": p.title,
                "currency": p.currency,
                "variants": vars,
            })
        })
        .collect();
    serde_json::to_string_pretty(&json!({
        "currency": currency,
        "shop_path": shop_path,
        "cart_path": cart_path,
        "products": prod_values,
    }))
    .unwrap_or_else(|_| "{}".to_string())
}

/// Plan the accessible `/account/sign-in` page when visitor identity is enabled (`#128`, `#129`).
pub(crate) fn plan_visitor_sign_in_page<F>(
    doc: &SiteDocument,
    register_route: &mut F,
) -> Option<PlannedCollectionPage>
where
    F: FnMut(&str, &str) -> bool,
{
    let commerce = doc.commerce.as_ref()?;
    if !commerce.visitor_identity_enabled {
        return None;
    }
    let route = "/account/sign-in";
    let diag_path = "commerce.visitor_identity_enabled";
    if !register_route(route, diag_path) {
        return None;
    }

    let mut sections = vec![
        elem("h1", BTreeMap::new(), Vec::new(), vec![text("Sign in")]),
        elem(
            "p",
            BTreeMap::new(),
            Vec::new(),
            vec![text("Sign in using an external provider to manage your account.")],
        ),
    ];

    let providers: Vec<&str> = if commerce.oauth_providers.is_empty() {
        vec!["github"]
    } else {
        commerce.oauth_providers.iter().map(String::as_str).collect()
    };

    let mut oauth_items = Vec::with_capacity(providers.len());
    for prov in providers {
        let label = match prov {
            "github" => "Continue with GitHub",
            "google" => "Continue with Google",
            "oidc" => "Continue with SSO",
            _ => continue,
        };
        oauth_items.push(elem(
            "li",
            BTreeMap::new(),
            Vec::new(),
            vec![elem(
                "a",
                BTreeMap::from([(
                    "href".to_string(),
                    format!("/api/auth/visitor/{prov}/start"),
                )]),
                vec!["sws-button", "sws-oauth-link"],
                vec![text(label)],
            )],
        ));
    }

    if !oauth_items.is_empty() {
        sections.push(elem(
            "section",
            BTreeMap::new(),
            vec!["sws-signin-providers"],
            vec![
                elem(
                    "h2",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![text("OAuth providers")],
                ),
                elem("ul", BTreeMap::new(), vec!["sws-oauth-list"], oauth_items),
            ],
        ));
    }

    if commerce.magic_link_enabled {
        sections.push(elem(
            "section",
            BTreeMap::new(),
            vec!["sws-signin-magic-link"],
            vec![
                elem(
                    "h2",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![text("Sign in with email")],
                ),
                elem(
                    "div",
                    BTreeMap::from([
                        ("id".to_string(), "magic-link-status".to_string()),
                        ("role".to_string(), "status".to_string()),
                        ("aria-live".to_string(), "polite".to_string()),
                    ]),
                    vec!["sws-form-status"],
                    Vec::new(),
                ),
                elem(
                    "form",
                    BTreeMap::from([
                        ("method".to_string(), "POST".to_string()),
                        ("action".to_string(), "/api/auth/visitor/magic-link".to_string()),
                        ("aria-describedby".to_string(), "magic-link-status".to_string()),
                    ]),
                    vec!["sws-magic-link-form"],
                    vec![
                        elem(
                            "label",
                            BTreeMap::from([("for".to_string(), "visitor-email".to_string())]),
                            Vec::new(),
                            vec![text("Email address")],
                        ),
                        elem(
                            "input",
                            BTreeMap::from([
                                ("id".to_string(), "visitor-email".to_string()),
                                ("name".to_string(), "email".to_string()),
                                ("type".to_string(), "email".to_string()),
                                ("autocomplete".to_string(), "email".to_string()),
                                ("required".to_string(), "required".to_string()),
                            ]),
                            Vec::new(),
                            Vec::new(),
                        ),
                        elem(
                            "div",
                            BTreeMap::from([(
                                "data-action".to_string(),
                                "visitor_magic_link".to_string(),
                            )]),
                            vec!["cf-turnstile"],
                            Vec::new(),
                        ),
                        elem(
                            "button",
                            BTreeMap::from([("type".to_string(), "submit".to_string())]),
                            vec!["sws-button"],
                            vec![text("Send sign-in link")],
                        ),
                    ],
                ),
                elem(
                    "noscript",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![elem(
                        "p",
                        BTreeMap::new(),
                        Vec::new(),
                        vec![text(
                            "Email sign-in requires JavaScript for bot verification. Use an OAuth provider above.",
                        )],
                    )],
                ),
            ],
        ));
    }

    let body = vec![
        skip_link(),
        build_nav_header(doc),
        elem(
            "main",
            BTreeMap::from([
                ("id".to_string(), "main".to_string()),
                ("tabindex".to_string(), "-1".to_string()),
            ]),
            vec!["sws-signin-page"],
            sections,
        ),
        build_footer(doc),
    ];
    let expanded = expand_page_body_with_scope(doc, route, &body, BTreeMap::new());
    let page = Page {
        id: "account-sign-in".to_string(),
        route: RoutePattern::Static {
            path: route.to_string(),
        },
        title: "Sign in".to_string(),
        description: Some("Sign in to your visitor account.".to_string()),
        canonical: None,
        noindex: true,
        is_not_found: false,
        open_graph: None,
        json_ld: Vec::new(),
        scripts: Vec::new(),
        body,
        translations: BTreeMap::new(),
    };
    Some(PlannedCollectionPage {
        page,
        expanded,
        diag_path: diag_path.to_string(),
    })
}

/// Plan the accessible `/cart` page with no-JS link/form fallback (`#132`).
pub(crate) fn plan_cart_page<F>(
    doc: &SiteDocument,
    register_route: &mut F,
) -> Option<PlannedCollectionPage>
where
    F: FnMut(&str, &str) -> bool,
{
    if !has_commerce(doc) {
        return None;
    }
    let route = doc
        .commerce
        .as_ref()
        .map(|c| normalize_route(&c.cart_path))
        .unwrap_or_else(|| "/cart".to_string());
    let shop_path = doc
        .commerce
        .as_ref()
        .map(|c| normalize_route(&c.shop_path))
        .unwrap_or_else(|| "/shop".to_string());
    let diag_path = "commerce.cart_path";
    if !register_route(&route, diag_path) {
        return None;
    }

    let body = vec![
        skip_link(),
        build_nav_header(doc),
        elem(
            "main",
            BTreeMap::from([
                ("id".to_string(), "main".to_string()),
                ("tabindex".to_string(), "-1".to_string()),
            ]),
            vec!["sws-cart-page"],
            vec![
                elem("h1", BTreeMap::new(), Vec::new(), vec![text("Your cart")]),
                elem(
                    "div",
                    BTreeMap::from([
                        ("id".to_string(), "cart-status".to_string()),
                        ("role".to_string(), "status".to_string()),
                        ("aria-live".to_string(), "polite".to_string()),
                    ]),
                    vec!["sws-form-status"],
                    Vec::new(),
                ),
                elem(
                    "section",
                    BTreeMap::from([("data-sws-cart-view".to_string(), "/api/cart".to_string())]),
                    vec!["sws-cart-summary"],
                    vec![
                        elem("h2", BTreeMap::new(), Vec::new(), vec![text("Items")]),
                        elem(
                            "p",
                            BTreeMap::new(),
                            Vec::new(),
                            vec![elem(
                                "a",
                                BTreeMap::from([("href".to_string(), "/api/cart".to_string())]),
                                vec!["sws-button"],
                                vec![text("View or edit cart")],
                            )],
                        ),
                        elem(
                            "p",
                            BTreeMap::new(),
                            Vec::new(),
                            vec![elem(
                                "a",
                                BTreeMap::from([("href".to_string(), shop_path)]),
                                Vec::new(),
                                vec![text("Continue shopping")],
                            )],
                        ),
                    ],
                ),
                elem(
                    "section",
                    BTreeMap::new(),
                    vec!["sws-cart-promo"],
                    vec![
                        elem("h2", BTreeMap::new(), Vec::new(), vec![text("Promo code or gift card")]),
                        elem(
                            "form",
                            BTreeMap::from([
                                ("method".to_string(), "POST".to_string()),
                                ("action".to_string(), "/api/cart/promo".to_string()),
                            ]),
                            vec!["sws-promo-form"],
                            vec![
                                elem(
                                    "label",
                                    BTreeMap::from([("for".to_string(), "promo-code".to_string())]),
                                    Vec::new(),
                                    vec![text("Code")],
                                ),
                                elem(
                                    "input",
                                    BTreeMap::from([
                                        ("id".to_string(), "promo-code".to_string()),
                                        ("name".to_string(), "code".to_string()),
                                        ("type".to_string(), "text".to_string()),
                                    ]),
                                    Vec::new(),
                                    Vec::new(),
                                ),
                                elem(
                                    "button",
                                    BTreeMap::from([("type".to_string(), "submit".to_string())]),
                                    vec!["sws-button"],
                                    vec![text("Apply")],
                                ),
                            ],
                        ),
                    ],
                ),
                elem(
                    "section",
                    BTreeMap::new(),
                    vec!["sws-cart-checkout"],
                    vec![
                        elem("h2", BTreeMap::new(), Vec::new(), vec![text("Checkout")]),
                        elem(
                            "form",
                            BTreeMap::from([
                                ("method".to_string(), "POST".to_string()),
                                ("action".to_string(), "/api/commerce/checkout".to_string()),
                                ("aria-describedby".to_string(), "cart-status".to_string()),
                            ]),
                            vec!["sws-checkout-form"],
                            vec![
                                elem(
                                    "label",
                                    BTreeMap::from([("for".to_string(), "checkout-email".to_string())]),
                                    Vec::new(),
                                    vec![text("Email address")],
                                ),
                                elem(
                                    "input",
                                    BTreeMap::from([
                                        ("id".to_string(), "checkout-email".to_string()),
                                        ("name".to_string(), "customer_email".to_string()),
                                        ("type".to_string(), "email".to_string()),
                                        ("autocomplete".to_string(), "email".to_string()),
                                        ("required".to_string(), "required".to_string()),
                                    ]),
                                    Vec::new(),
                                    Vec::new(),
                                ),
                                elem(
                                    "label",
                                    BTreeMap::from([("for".to_string(), "checkout-country".to_string())]),
                                    Vec::new(),
                                    vec![text("Country code")],
                                ),
                                elem(
                                    "input",
                                    BTreeMap::from([
                                        ("id".to_string(), "checkout-country".to_string()),
                                        ("name".to_string(), "country".to_string()),
                                        ("type".to_string(), "text".to_string()),
                                        ("value".to_string(), "US".to_string()),
                                        ("maxlength".to_string(), "2".to_string()),
                                    ]),
                                    Vec::new(),
                                    Vec::new(),
                                ),
                                elem(
                                    "div",
                                    BTreeMap::from([(
                                        "data-action".to_string(),
                                        "commerce_checkout".to_string(),
                                    )]),
                                    vec!["cf-turnstile"],
                                    Vec::new(),
                                ),
                                elem(
                                    "button",
                                    BTreeMap::from([("type".to_string(), "submit".to_string())]),
                                    vec!["sws-button"],
                                    vec![text("Proceed to hosted checkout")],
                                ),
                            ],
                        ),
                    ],
                ),
            ],
        ),
        build_footer(doc),
    ];
    let expanded = expand_page_body_with_scope(doc, &route, &body, BTreeMap::new());
    let page = Page {
        id: "commerce-cart".to_string(),
        route: RoutePattern::Static { path: route },
        title: "Your cart".to_string(),
        description: Some("Review your cart before hosted checkout.".to_string()),
        canonical: None,
        noindex: true,
        is_not_found: false,
        open_graph: None,
        json_ld: Vec::new(),
        scripts: vec![sws_ir::ScriptRef {
            src: "/js/cart.js".to_string(),
            defer: true,
            async_load: false,
        }],
        body,
        translations: BTreeMap::new(),
    };
    Some(PlannedCollectionPage {
        page,
        expanded,
        diag_path: diag_path.to_string(),
    })
}

/// Escape XML text for RSS/Google Merchant feeds (`#145`).
fn xml_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Neutralize spreadsheet formula injection and quote RFC 4180 CSV field (`#145`).
fn csv_cell(s: &str) -> String {
    let safe = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

/// Deterministic Google Merchant RSS 2.0 XML feed (`feeds/google-merchant.xml`, `#145`).
#[must_use]
pub fn build_google_merchant_feed_xml(doc: &SiteDocument, products: &[CompiledProduct]) -> String {
    let base = doc.base_url.trim_end_matches('/');
    let shop_path = doc
        .commerce
        .as_ref()
        .map(|c| normalize_route(&c.shop_path))
        .unwrap_or_else(|| "/shop".to_string());
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <rss version=\"2.0\" xmlns:g=\"http://base.google.com/ns/1.0\"><channel>\n\
         <title>{}</title><link>{base}</link><description>Product catalog</description>\n",
        xml_esc(&doc.name)
    );
    for p in products {
        let link = format!("{base}{shop_path}/{}", p.slug);
        let desc = p.description.as_deref().unwrap_or(&p.title);
        for v in &p.variants {
            let avail = if v.in_stock { "in_stock" } else { "out_of_stock" };
            out.push_str(&format!(
                "<item><g:id>{}</g:id><g:title>{}</g:title><g:description>{}</g:description>\
                 <g:link>{}</g:link><g:price>{} {}</g:price><g:availability>{avail}</g:availability>\
                 <g:condition>new</g:condition></item>\n",
                xml_esc(&v.sku),
                xml_esc(&format!("{} — {}", p.title, v.title)),
                xml_esc(desc),
                xml_esc(&link),
                format_price_decimal(v.price_minor),
                xml_esc(&v.currency)
            ));
        }
    }
    out.push_str("</channel></rss>\n");
    out
}

/// Deterministic Meta catalog CSV feed (`feeds/meta-catalog.csv`, `#145`).
#[must_use]
pub fn build_meta_catalog_csv(doc: &SiteDocument, products: &[CompiledProduct]) -> String {
    let base = doc.base_url.trim_end_matches('/');
    let shop_path = doc
        .commerce
        .as_ref()
        .map(|c| normalize_route(&c.shop_path))
        .unwrap_or_else(|| "/shop".to_string());
    let mut out = String::from("id,title,description,availability,condition,price,link,image_link\n");
    for p in products {
        let link = format!("{base}{shop_path}/{}", p.slug);
        let img = p
            .image_src
            .as_deref()
            .map(|s| {
                if s.starts_with("https://") {
                    s.to_string()
                } else {
                    format!("{base}/{}", s.trim_start_matches('/'))
                }
            })
            .unwrap_or_default();
        let desc = p.description.as_deref().unwrap_or(&p.title);
        for v in &p.variants {
            let avail = if v.in_stock { "in stock" } else { "out of stock" };
            let price = format!("{} {}", format_price_decimal(v.price_minor), v.currency);
            out.push_str(&format!(
                "{},{},{},{},new,{},{},{}\n",
                csv_cell(&v.sku),
                csv_cell(&format!("{} — {}", p.title, v.title)),
                csv_cell(desc),
                csv_cell(avail),
                csv_cell(&price),
                csv_cell(&link),
                csv_cell(&img)
            ));
        }
    }
    out
}

/// Helper used by tests and diagnostics to check whether a site declares products.
#[must_use]
pub fn has_commerce(doc: &SiteDocument) -> bool {
    doc.commerce.as_ref().is_some_and(|c| c.enabled)
        || doc
            .collections
            .iter()
            .any(|c| c.kind == CollectionKind::Products)
}

#[allow(dead_code)]
fn _keep_types_used(_: (&CompilerDiagnostic, fn(&str) -> String)) {
    let _ = output_path_for_route;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonld::validate_schema_org_json_ld;
    use crate::{CompileOptions, compile_site};
    use sws_ir::{
        CollectionFieldKind, CollectionFieldSchema, ContrastPair, DesignTokens, FontTokens,
        SeoMeta,
    };

    fn sample_commerce_doc(magic_link_enabled: bool) -> SiteDocument {
        let product = CollectionItem {
            uid: Some("prod-1".into()),
            slug: "hearth-coffee".into(),
            title: "Hearth Roast Coffee".into(),
            summary: Some("Small-batch fictional coffee.".into()),
            draft: false,
            fields: BTreeMap::from([
                ("description".into(), json!("Small-batch fictional coffee.")),
                (
                    "images".into(),
                    json!([{"src": "/images/coffee.jpg", "alt": "Bag of Hearth Roast Coffee"}]),
                ),
                (
                    "variants".into(),
                    json!([
                        {"sku": "COFFEE-12OZ", "title": "12 oz Whole Bean", "price_minor": 1600, "in_stock": true, "track_inventory": true},
                        {"sku": "COFFEE-2LB", "title": "2 lb Bag", "price_minor": 3200, "in_stock": false, "track_inventory": true}
                    ]),
                ),
            ]),
        };
        SiteDocument {
            schema_version: 1,
            slug: "commerce-demo".into(),
            name: "Shirlington Hearth Shop".into(),
            locale: "en-US".into(),
            base_url: "https://shop.shirlington-hearth.example".into(),
            tokens: DesignTokens {
                colors: BTreeMap::from([
                    ("ink".into(), "#241207".into()),
                    ("paper".into(), "#E9E2D2".into()),
                ]),
                fonts: FontTokens::default(),
                spacing: BTreeMap::new(),
                radii: BTreeMap::new(),
                contrast_pairs: vec![ContrastPair {
                    foreground: "ink".into(),
                    background: "paper".into(),
                    min_ratio: 4.5,
                    usage: Some("body".into()),
                }],
            },
            commerce: Some(sws_ir::CommerceConfig {
                enabled: true,
                currency: "USD".into(),
                shop_path: "/shop".into(),
                cart_path: "/cart".into(),
                visitor_identity_enabled: true,
                oauth_providers: vec!["github".into(), "google".into()],
                magic_link_enabled,
            }),
            collections: vec![CollectionDef {
                uid: Some("col-products".into()),
                id: "products".into(),
                name: "Shop".into(),
                kind: CollectionKind::Products,
                description: Some("Fictional pantry goods.".into()),
                fields: vec![CollectionFieldSchema {
                    name: "description".into(),
                    label: "Description".into(),
                    kind: CollectionFieldKind::Text,
                    required: false,
                    default_value: None,
                    description: None,
                }],
                routing: Some(CollectionRouting {
                    list_path: "/shop".into(),
                    detail_pattern: "/shop/{slug}".into(),
                    page_size: 12,
                    list_component: None,
                    detail_component: None,
                }),
                blog: None,
                items: vec![product],
            }],
            pages: vec![Page {
                id: "home".into(),
                route: RoutePattern::Static { path: "/".into() },
                title: "Home".into(),
                description: Some("Home page.".into()),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body: vec![
                    skip_link(),
                    elem("header", BTreeMap::new(), Vec::new(), Vec::new()),
                    elem(
                        "main",
                        BTreeMap::from([
                            ("id".to_string(), "main".to_string()),
                            ("tabindex".to_string(), "-1".to_string()),
                        ]),
                        Vec::new(),
                        vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text("Home")])],
                    ),
                    elem("footer", BTreeMap::new(), Vec::new(), Vec::new()),
                ],
                translations: BTreeMap::new(),
            }],
            seo: SeoMeta::default(),
            ..SiteDocument::default()
        }
    }

    #[test]
    fn compiles_catalog_product_jsonld_and_signin() {
        let doc = sample_commerce_doc(false);
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile");
        let list_html = compiled.files.get("shop/index.html").expect("shop listing");
        assert!(list_html.contains("Hearth Roast Coffee"));
        assert!(list_html.contains("From $16.00"));

        let detail_html = compiled
            .files
            .get("shop/hearth-coffee/index.html")
            .expect("product detail");
        assert!(detail_html.contains("action=\"/api/cart/items\""));
        assert!(detail_html.contains("(Out of stock)"));
        assert!(detail_html.contains("data-sws-availability=\"/api/catalog/availability\""));

        let needle = "<script type=\"application/ld+json\">";
        let start = detail_html.find(needle).expect("json-ld") + needle.len();
        let end = detail_html[start..].find("</script>").expect("end") + start;
        let ld: Value = serde_json::from_str(&detail_html[start..end]).expect("parse ld");
        assert_eq!(ld["@type"], "Product");
        assert_eq!(ld["offers"]["@type"], "AggregateOffer");
        validate_schema_org_json_ld(&ld).expect("valid Product JSON-LD");

        let catalog: Value =
            serde_json::from_str(compiled.files.get("commerce-catalog.json").expect("catalog"))
                .expect("parse catalog");
        assert_eq!(catalog["products"][0]["variants"][0]["price_minor"], 1600);

        let signin_html = compiled
            .files
            .get("account/sign-in/index.html")
            .expect("sign-in page");
        assert!(signin_html.contains("/api/auth/visitor/github/start"));
        assert!(signin_html.contains("/api/auth/visitor/google/start"));
        assert!(!signin_html.contains("/api/auth/visitor/magic-link"));
    }

    #[test]
    fn signin_page_includes_magic_link_form_only_when_enabled() {
        let doc = sample_commerce_doc(true);
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile");
        let signin_html = compiled
            .files
            .get("account/sign-in/index.html")
            .expect("sign-in page");
        assert!(signin_html.contains("action=\"/api/auth/visitor/magic-link\""));
        assert!(signin_html.contains("<noscript>"));

        let g_feed = compiled.files.get("feeds/google-merchant.xml").expect("google feed");
        assert!(g_feed.contains("<g:id>COFFEE-12OZ</g:id>"));
        assert!(g_feed.contains("<g:price>16.00 USD</g:price>"));
        let m_feed = compiled.files.get("feeds/meta-catalog.csv").expect("meta feed");
        assert!(m_feed.starts_with("id,title,description,availability,condition,price,link,image_link\n"));
        assert!(m_feed.contains("\"COFFEE-12OZ\""));
    }
}
