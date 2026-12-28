//! Deterministic collection list and item-detail page planning and accessible
//! zero-JS rendering (`#106`).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use sws_ir::{CollectionDef, CollectionFieldKind, CollectionItem, Node, Page, RoutePattern, SiteDocument};

use crate::diagnostics::CompilerDiagnostic;
use crate::expand::{ExpandedBody, expand_page_body_with_scope};
use crate::output_path_for_page;

/// A compiled virtual page synthesized from a [`CollectionDef`].
pub(crate) struct PlannedCollectionPage {
    pub(crate) page: Page,
    pub(crate) expanded: ExpandedBody,
    pub(crate) diag_path: String,
}

/// All synthesized pages, extra files (e.g. RSS/Atom feeds), and diagnostics
/// produced while planning collections.
pub(crate) struct PlannedCollectionsBundle {
    pub(crate) pages: Vec<PlannedCollectionPage>,
    pub(crate) extra_files: BTreeMap<String, String>,
    pub(crate) diagnostics: Vec<CompilerDiagnostic>,
}

pub(crate) fn normalize_route(raw: &str) -> String {
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn paginated_route(list_path: &str, page_num: usize) -> String {
    let base = normalize_route(list_path);
    if page_num <= 1 {
        base
    } else if base == "/" {
        format!("/page/{page_num}")
    } else {
        format!("{base}/page/{page_num}")
    }
}

pub(crate) fn detail_route(pattern: &str, slug: &str) -> String {
    normalize_route(&pattern.replace("{slug}", slug))
}

pub(crate) fn output_path_for_route(route: &str) -> String {
    let trimmed = route.trim_matches('/');
    if trimmed.is_empty() {
        "index.html".to_string()
    } else if trimmed == "404" || trimmed == "404.html" {
        "404.html".to_string()
    } else {
        format!("{trimmed}/index.html")
    }
}

pub(crate) fn elem(
    tag: &str,
    attrs: BTreeMap<String, String>,
    classes: Vec<&str>,
    children: Vec<Node>,
) -> Node {
    Node::Element {
        uid: None,
        id: attrs.get("id").cloned(),
        tag: tag.to_string(),
        attrs,
        classes: classes.into_iter().map(str::to_string).collect(),
        style_refs: Vec::new(),
        children,
    }
}

pub(crate) fn text(value: impl Into<String>) -> Node {
    Node::Text {
        uid: None,
        value: value.into(),
    }
}

pub(crate) fn build_nav_header(doc: &SiteDocument) -> Node {
    let mut nav_links = Vec::new();
    let mut seen_routes = BTreeSet::new();
    for p in &doc.pages {
        if p.is_not_found || p.noindex {
            continue;
        }
        if let RoutePattern::Static { path } = &p.route {
            let norm = normalize_route(path);
            if seen_routes.insert(norm.clone()) {
                nav_links.push(elem(
                    "li",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![elem(
                        "a",
                        BTreeMap::from([("href".to_string(), norm)]),
                        Vec::new(),
                        vec![text(&p.title)],
                    )],
                ));
            }
        }
    }
    for col in &doc.collections {
        if let Some(routing) = &col.routing {
            let norm = normalize_route(&routing.list_path);
            if seen_routes.insert(norm.clone()) {
                nav_links.push(elem(
                    "li",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![elem(
                        "a",
                        BTreeMap::from([("href".to_string(), norm)]),
                        Vec::new(),
                        vec![text(&col.name)],
                    )],
                ));
            }
        }
    }

    elem(
        "header",
        BTreeMap::new(),
        vec!["sws-collection-header"],
        vec![elem(
            "nav",
            BTreeMap::from([("aria-label".to_string(), "Primary".to_string())]),
            Vec::new(),
            vec![elem("ul", BTreeMap::new(), Vec::new(), nav_links)],
        )],
    )
}

pub(crate) fn build_footer(doc: &SiteDocument) -> Node {
    elem(
        "footer",
        BTreeMap::new(),
        vec!["sws-collection-footer"],
        vec![elem("p", BTreeMap::new(), Vec::new(), vec![text(&doc.name)])],
    )
}

pub(crate) fn build_pagination_nav(list_path: &str, current: usize, total_pages: usize) -> Node {
    let mut items = Vec::new();
    if current > 1 {
        items.push(elem(
            "li",
            BTreeMap::new(),
            Vec::new(),
            vec![elem(
                "a",
                BTreeMap::from([
                    ("href".to_string(), paginated_route(list_path, current - 1)),
                    ("rel".to_string(), "prev".to_string()),
                ]),
                Vec::new(),
                vec![text("Previous")],
            )],
        ));
    }
    for p in 1..=total_pages {
        let mut attrs = BTreeMap::from([("href".to_string(), paginated_route(list_path, p))]);
        if p == current {
            attrs.insert("aria-current".to_string(), "page".to_string());
        }
        items.push(elem(
            "li",
            BTreeMap::new(),
            Vec::new(),
            vec![elem("a", attrs, Vec::new(), vec![text(p.to_string())])],
        ));
    }
    if current < total_pages {
        items.push(elem(
            "li",
            BTreeMap::new(),
            Vec::new(),
            vec![elem(
                "a",
                BTreeMap::from([
                    ("href".to_string(), paginated_route(list_path, current + 1)),
                    ("rel".to_string(), "next".to_string()),
                ]),
                Vec::new(),
                vec![text("Next")],
            )],
        ));
    }
    elem(
        "nav",
        BTreeMap::from([("aria-label".to_string(), "Pagination".to_string())]),
        vec!["sws-pagination"],
        vec![elem("ul", BTreeMap::new(), Vec::new(), items)],
    )
}

fn build_default_list_nodes(
    doc: &SiteDocument,
    col: &CollectionDef,
    list_path: &str,
    detail_pattern: &str,
    page_items: &[&CollectionItem],
    page_num: usize,
    total_pages: usize,
) -> Vec<Node> {
    let heading_text = if page_num > 1 {
        format!("{} — Page {page_num}", col.name)
    } else {
        col.name.clone()
    };

    let mut main_children = vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text(heading_text)])];
    if let Some(desc) = col.description.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        main_children.push(elem("p", BTreeMap::new(), Vec::new(), vec![text(desc)]));
    }

    if page_items.is_empty() {
        main_children.push(elem(
            "p",
            BTreeMap::new(),
            Vec::new(),
            vec![text("No items published yet.")],
        ));
    } else {
        let list_entries = page_items
            .iter()
            .map(|item| {
                let href = detail_route(detail_pattern, &item.slug);
                let mut article_children = vec![elem(
                    "h2",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![elem(
                        "a",
                        BTreeMap::from([("href".to_string(), href)]),
                        Vec::new(),
                        vec![text(&item.title)],
                    )],
                )];
                if let Some(summary) = item.summary.as_deref().map(str::trim).filter(|s| !s.is_empty())
                {
                    article_children.push(elem("p", BTreeMap::new(), Vec::new(), vec![text(summary)]));
                }
                elem(
                    "li",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![elem("article", BTreeMap::new(), Vec::new(), article_children)],
                )
            })
            .collect();
        main_children.push(elem(
            "ul",
            BTreeMap::new(),
            vec!["sws-collection-list"],
            list_entries,
        ));
    }

    if total_pages > 1 {
        main_children.push(build_pagination_nav(list_path, page_num, total_pages));
    }

    vec![
        elem(
            "a",
            BTreeMap::from([("href".to_string(), "#main".to_string())]),
            vec!["skip-link"],
            vec![text("Skip to main content")],
        ),
        build_nav_header(doc),
        elem(
            "main",
            BTreeMap::from([
                ("id".to_string(), "main".to_string()),
                ("tabindex".to_string(), "-1".to_string()),
            ]),
            Vec::new(),
            main_children,
        ),
        build_footer(doc),
    ]
}

fn format_field_value(kind: CollectionFieldKind, val: &Value) -> Option<String> {
    match (kind, val) {
        (_, Value::Null) => None,
        (CollectionFieldKind::Boolean, Value::Bool(b)) => {
            Some(if *b { "Yes" } else { "No" }.to_string())
        }
        (CollectionFieldKind::StringList, Value::Array(arr)) => {
            let joined: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
            if joined.is_empty() {
                None
            } else {
                Some(joined.join(", "))
            }
        }
        (_, Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        (_, Value::Number(n)) => Some(n.to_string()),
        (_, other) => Some(other.to_string()),
    }
}

fn build_default_detail_nodes(
    doc: &SiteDocument,
    col: &CollectionDef,
    list_path: &str,
    item: &CollectionItem,
) -> Vec<Node> {
    let mut article_children = vec![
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
        elem("h1", BTreeMap::new(), Vec::new(), vec![text(&item.title)]),
    ];
    if let Some(summary) = item.summary.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        article_children.push(elem("p", BTreeMap::new(), Vec::new(), vec![text(summary)]));
    }

    let mut dl_children = Vec::new();
    for field in &col.fields {
        if let Some(val) = item.fields.get(&field.name)
            && let Some(rendered) = format_field_value(field.kind, val)
        {
            let label = if field.label.trim().is_empty() {
                field.name.as_str()
            } else {
                field.label.as_str()
            };
            dl_children.push(elem("dt", BTreeMap::new(), Vec::new(), vec![text(label)]));
            dl_children.push(elem("dd", BTreeMap::new(), Vec::new(), vec![text(rendered)]));
        }
    }
    if !dl_children.is_empty() {
        article_children.push(elem(
            "dl",
            BTreeMap::new(),
            vec!["sws-collection-fields"],
            dl_children,
        ));
    }

    vec![
        elem(
            "a",
            BTreeMap::from([("href".to_string(), "#main".to_string())]),
            vec!["skip-link"],
            vec![text("Skip to main content")],
        ),
        build_nav_header(doc),
        elem(
            "main",
            BTreeMap::from([
                ("id".to_string(), "main".to_string()),
                ("tabindex".to_string(), "-1".to_string()),
            ]),
            Vec::new(),
            vec![elem("article", BTreeMap::new(), Vec::new(), article_children)],
        ),
        build_footer(doc),
    ]
}

fn item_scope_value(item: &CollectionItem, detail_pattern: &str) -> Value {
    json!({
        "slug": item.slug,
        "title": item.title,
        "summary": item.summary,
        "url": detail_route(detail_pattern, &item.slug),
        "fields": item.fields,
    })
}

/// Collect all normalized routes that routed collections will publish (for link checking and sitemap).
pub(crate) fn planned_collection_routes(doc: &SiteDocument) -> Vec<String> {
    let mut routes = Vec::new();
    for col in &doc.collections {
        let Some(routing) = &col.routing else {
            continue;
        };
        let published: Vec<&CollectionItem> = col.items.iter().filter(|it| !it.draft).collect();
        let page_size = usize::try_from(routing.page_size.max(1)).unwrap_or(10);
        let total_pages = published.len().div_ceil(page_size).max(1);
        for p in 1..=total_pages {
            routes.push(paginated_route(&routing.list_path, p));
        }
        for item in published {
            routes.push(detail_route(&routing.detail_pattern, &item.slug));
        }
    }
    routes.extend(crate::blog::planned_blog_taxonomy_routes(doc));
    routes
}

/// Register a collection route in the case-insensitive collision map.
pub(crate) fn register_collection_route(
    used_lower: &mut BTreeMap<String, String>,
    diags: &mut Vec<CompilerDiagnostic>,
    route: &str,
    diag_path: &str,
) -> bool {
    let out_path = output_path_for_route(route);
    let lower = out_path.to_ascii_lowercase();
    if let Some(prev) = used_lower.get(&lower) {
        diags.push(CompilerDiagnostic::error(
            "collection_route_collision",
            diag_path,
            format!(
                "collection route '{route}' ('{out_path}') collides with existing output '{prev}'"
            ),
        ));
        false
    } else {
        used_lower.insert(lower, out_path);
        true
    }
}

/// Plan and expand all routed collection list, item-detail, taxonomy, and feed
/// outputs (`#106`, `#107`, `#108`, `#110`).
pub(crate) fn plan_collections_bundle(doc: &SiteDocument) -> PlannedCollectionsBundle {
    let mut planned = Vec::new();
    let mut extra_files = BTreeMap::new();
    let mut diags = Vec::new();
    let mut all_products = Vec::new();

    // Seed collision table with static pages and reserved outputs.
    let mut used_lower: BTreeMap<String, String> = BTreeMap::new();
    for reserved in [
        "styles.css",
        "robots.txt",
        "sitemap.xml",
        "_headers",
        "_redirects",
        "404.html",
        "js/forms.js",
    ] {
        used_lower.insert(reserved.to_ascii_lowercase(), reserved.to_string());
    }
    for page in &doc.pages {
        if let Some(out) = output_path_for_page(page) {
            used_lower.insert(out.to_ascii_lowercase(), out);
        }
    }

    for (c_idx, col) in doc.collections.iter().enumerate() {
        let Some(routing) = &col.routing else {
            continue;
        };
        if col.kind == sws_ir::CollectionKind::Blog {
            let (blog_pages, blog_feeds) = {
                let mut reg = |route: &str, diag_path: &str| {
                    register_collection_route(&mut used_lower, &mut diags, route, diag_path)
                };
                crate::blog::plan_blog_collection(doc, c_idx, col, routing, &mut reg)
            };
            planned.extend(blog_pages);
            for (feed_path, feed_xml) in blog_feeds {
                let lower = feed_path.to_ascii_lowercase();
                if let Some(prev) = used_lower.get(&lower) {
                    diags.push(CompilerDiagnostic::error(
                        "collection_route_collision",
                        format!("collections[{c_idx}].blog"),
                        format!(
                            "blog feed '{feed_path}' collides with existing output '{prev}'"
                        ),
                    ));
                } else {
                    used_lower.insert(lower, feed_path.clone());
                    extra_files.insert(feed_path, feed_xml);
                }
            }
            continue;
        }
        if col.kind == sws_ir::CollectionKind::Gallery {
            let mut reg = |route: &str, diag_path: &str| {
                register_collection_route(&mut used_lower, &mut diags, route, diag_path)
            };
            planned.extend(crate::gallery::plan_gallery_collection(
                doc, c_idx, col, routing, &mut reg,
            ));
            continue;
        }
        if col.kind == sws_ir::CollectionKind::Products {
            let mut reg = |route: &str, diag_path: &str| {
                register_collection_route(&mut used_lower, &mut diags, route, diag_path)
            };
            let (prod_pages, prods) =
                crate::commerce::plan_product_collection(doc, c_idx, col, routing, &mut reg);
            planned.extend(prod_pages);
            all_products.extend(prods);
            continue;
        }
        let published: Vec<&CollectionItem> = col.items.iter().filter(|it| !it.draft).collect();
        let page_size = usize::try_from(routing.page_size.max(1)).unwrap_or(10);
        let total_pages = published.len().div_ceil(page_size).max(1);

        // 1. Paginated list pages
        for page_num in 1..=total_pages {
            let route = paginated_route(&routing.list_path, page_num);
            let diag_path = format!("collections[{c_idx}].routing.list_path");
            if !register_collection_route(&mut used_lower, &mut diags, &route, &diag_path) {
                continue;
            }
            let start = (page_num - 1) * page_size;
            let end = (start + page_size).min(published.len());
            let page_items = if start < published.len() {
                &published[start..end]
            } else {
                &[][..]
            };

            let title = if page_num > 1 {
                format!("{} — Page {page_num}", col.name)
            } else {
                col.name.clone()
            };
            let body = if let Some(comp_name) = &routing.list_component
                && let Some(comp) = doc.components.get(comp_name)
            {
                comp.template.clone()
            } else {
                build_default_list_nodes(
                    doc,
                    col,
                    &routing.list_path,
                    &routing.detail_pattern,
                    page_items,
                    page_num,
                    total_pages,
                )
            };

            let scope = BTreeMap::from([
                (
                    "collection".to_string(),
                    json!({
                        "id": col.id,
                        "name": col.name,
                        "description": col.description,
                        "list_path": normalize_route(&routing.list_path),
                    }),
                ),
                (
                    "items".to_string(),
                    Value::Array(
                        page_items
                            .iter()
                            .map(|it| item_scope_value(it, &routing.detail_pattern))
                            .collect(),
                    ),
                ),
                (
                    "pagination".to_string(),
                    json!({
                        "page": page_num,
                        "total_pages": total_pages,
                        "prev_url": (page_num > 1).then(|| paginated_route(&routing.list_path, page_num - 1)),
                        "next_url": (page_num < total_pages).then(|| paginated_route(&routing.list_path, page_num + 1)),
                    }),
                ),
            ]);
            let expanded = expand_page_body_with_scope(doc, &route, &body, scope);
            let json_ld = crate::events::event_list_json_ld_blocks(
                doc,
                col,
                page_items,
                &routing.detail_pattern,
            );
            let page = Page {
                id: format!("collection-{}-page-{page_num}", col.id),
                route: RoutePattern::Static { path: route },
                title,
                description: col.description.clone(),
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

        // 2. Item detail pages
        for (i_idx, item) in col.items.iter().enumerate() {
            if item.draft {
                continue;
            }
            let route = detail_route(&routing.detail_pattern, &item.slug);
            let diag_path = format!("collections[{c_idx}].items[{i_idx}]");
            if !register_collection_route(&mut used_lower, &mut diags, &route, &diag_path) {
                continue;
            }

            let body = if let Some(comp_name) = &routing.detail_component
                && let Some(comp) = doc.components.get(comp_name)
            {
                comp.template.clone()
            } else {
                build_default_detail_nodes(doc, col, &routing.list_path, item)
            };

            let scope = BTreeMap::from([
                (
                    "collection".to_string(),
                    json!({
                        "id": col.id,
                        "name": col.name,
                        "description": col.description,
                        "list_path": normalize_route(&routing.list_path),
                    }),
                ),
                (
                    "item".to_string(),
                    item_scope_value(item, &routing.detail_pattern),
                ),
            ]);
            let expanded = expand_page_body_with_scope(doc, &route, &body, scope);
            let json_ld =
                crate::events::event_detail_json_ld_blocks(doc, col, item, &route);
            let page = Page {
                id: format!("collection-{}-{}", col.id, item.slug),
                route: RoutePattern::Static { path: route },
                title: item.title.clone(),
                description: item.summary.clone().or_else(|| col.description.clone()),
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
    }

    if !all_products.is_empty() || doc.commerce.as_ref().is_some_and(|c| c.enabled) {
        let catalog_path = "commerce-catalog.json".to_string();
        if !used_lower.contains_key(&catalog_path) {
            used_lower.insert(catalog_path.clone(), catalog_path.clone());
            extra_files.insert(
                catalog_path,
                crate::commerce::build_catalog_json(doc, &all_products),
            );
        }
        let cart_js_path = "js/cart.js".to_string();
        if !used_lower.contains_key(&cart_js_path) {
            used_lower.insert(cart_js_path.clone(), cart_js_path.clone());
            extra_files.insert(cart_js_path, crate::commerce::DEFAULT_CART_JS.to_string());
        }
        if !all_products.is_empty() {
            let gm = "feeds/google-merchant.xml".to_string();
            if !used_lower.contains_key(&gm) {
                used_lower.insert(gm.clone(), gm.clone());
                extra_files.insert(gm, crate::commerce::build_google_merchant_feed_xml(doc, &all_products));
            }
            let mc = "feeds/meta-catalog.csv".to_string();
            if !used_lower.contains_key(&mc) {
                used_lower.insert(mc.clone(), mc.clone());
                extra_files.insert(mc, crate::commerce::build_meta_catalog_csv(doc, &all_products));
            }
        }
    }
    {
        let mut reg = |route: &str, diag_path: &str| {
            register_collection_route(&mut used_lower, &mut diags, route, diag_path)
        };
        if let Some(cart_page) = crate::commerce::plan_cart_page(doc, &mut reg) {
            planned.push(cart_page);
        }
        if let Some(signin_page) = crate::commerce::plan_visitor_sign_in_page(doc, &mut reg) {
            planned.push(signin_page);
        }
    }

    PlannedCollectionsBundle {
        pages: planned,
        extra_files,
        diagnostics: diags,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompileOptions, compile_site};
    use sws_ir::{
        CollectionFieldSchema, CollectionRouting, ComponentDef, ContrastPair, DesignTokens,
        FontTokens,
    };

    fn sample_collection_doc() -> SiteDocument {
        let mut doc = SiteDocument {
            schema_version: 1,
            slug: "collection-demo".to_string(),
            name: "Collection Demo".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://collection.example".to_string(),
            tokens: DesignTokens {
                colors: BTreeMap::from([
                    ("bg".to_string(), "#FFFFFF".to_string()),
                    ("text".to_string(), "#111111".to_string()),
                ]),
                fonts: FontTokens::default(),
                spacing: BTreeMap::new(),
                radii: BTreeMap::new(),
                contrast_pairs: vec![ContrastPair {
                    foreground: "text".to_string(),
                    background: "bg".to_string(),
                    min_ratio: 4.5,
                    usage: Some("body".to_string()),
                }],
            },
            pages: vec![Page {
                id: "home".to_string(),
                route: RoutePattern::Static {
                    path: "/".to_string(),
                },
                title: "Home".to_string(),
                description: Some("Home page for collection demo.".to_string()),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body: vec![
                    elem(
                        "a",
                        BTreeMap::from([("href".to_string(), "#main".to_string())]),
                        vec!["skip-link"],
                        vec![text("Skip to main content")],
                    ),
                    elem(
                        "header",
                        BTreeMap::new(),
                        Vec::new(),
                        vec![elem(
                            "nav",
                            BTreeMap::from([("aria-label".to_string(), "Primary".to_string())]),
                            Vec::new(),
                            vec![elem(
                                "a",
                                BTreeMap::from([("href".to_string(), "/blog".to_string())]),
                                Vec::new(),
                                vec![text("Blog")],
                            )],
                        )],
                    ),
                    elem(
                        "main",
                        BTreeMap::from([
                            ("id".to_string(), "main".to_string()),
                            ("tabindex".to_string(), "-1".to_string()),
                        ]),
                        Vec::new(),
                        vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text("Welcome")])],
                    ),
                    elem(
                        "footer",
                        BTreeMap::new(),
                        Vec::new(),
                        vec![elem("p", BTreeMap::new(), Vec::new(), vec![text("Demo")])],
                    ),
                ],
                translations: BTreeMap::new(),
            }],
            ..SiteDocument::default()
        };

        doc.collections.push(CollectionDef {
            uid: Some("col.blog".to_string()),
            id: "blog".to_string(),
            name: "Journal".to_string(),
            kind: sws_ir::CollectionKind::Generic,
            description: Some("Updates and notes.".to_string()),
            fields: vec![CollectionFieldSchema {
                name: "author".to_string(),
                label: "Author".to_string(),
                kind: CollectionFieldKind::Text,
                required: true,
                default_value: None,
                description: None,
            }],
            routing: Some(CollectionRouting {
                list_path: "/blog".to_string(),
                detail_pattern: "/blog/{slug}".to_string(),
                page_size: 2,
                list_component: None,
                detail_component: None,
            }),
            blog: None,
            items: vec![
                CollectionItem {
                    uid: Some("col.blog.1".to_string()),
                    slug: "post-one".to_string(),
                    title: "Post One".to_string(),
                    summary: Some("Summary one".to_string()),
                    draft: false,
                    fields: BTreeMap::from([("author".to_string(), json!("Alex Mercer"))]),
                },
                CollectionItem {
                    uid: Some("col.blog.2".to_string()),
                    slug: "post-two".to_string(),
                    title: "Post Two".to_string(),
                    summary: Some("Summary two".to_string()),
                    draft: false,
                    fields: BTreeMap::from([("author".to_string(), json!("Sam Rivera"))]),
                },
                CollectionItem {
                    uid: Some("col.blog.3".to_string()),
                    slug: "post-three".to_string(),
                    title: "Post Three".to_string(),
                    summary: Some("Summary three".to_string()),
                    draft: false,
                    fields: BTreeMap::from([("author".to_string(), json!("Jordan Lee"))]),
                },
                CollectionItem {
                    uid: Some("col.blog.draft".to_string()),
                    slug: "draft-post".to_string(),
                    title: "Draft Post".to_string(),
                    summary: None,
                    draft: true,
                    fields: BTreeMap::from([("author".to_string(), json!("Taylor Kim"))]),
                },
            ],
        });
        doc
    }

    #[test]
    fn compiles_paginated_list_and_detail_pages_without_drafts_or_broken_links() {
        let doc = sample_collection_doc();
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile ok");

        assert!(compiled.files.contains_key("blog/index.html"));
        assert!(compiled.files.contains_key("blog/page/2/index.html"));
        assert!(compiled.files.contains_key("blog/post-one/index.html"));
        assert!(compiled.files.contains_key("blog/post-two/index.html"));
        assert!(compiled.files.contains_key("blog/post-three/index.html"));
        assert!(!compiled.files.contains_key("blog/draft-post/index.html"));

        let page1 = &compiled.files["blog/index.html"];
        assert!(page1.contains("Post One"));
        assert!(page1.contains("Post Two"));
        assert!(!page1.contains("Post Three"));
        assert!(page1.contains("href=\"/blog/page/2\""));
        assert!(page1.contains("aria-current=\"page\""));

        let page2 = &compiled.files["blog/page/2/index.html"];
        assert!(page2.contains("Post Three"));
        assert!(page2.contains("href=\"/blog\""));

        let detail = &compiled.files["blog/post-one/index.html"];
        assert!(detail.contains("<h1>Post One</h1>"));
        assert!(detail.contains("Alex Mercer"));
        assert!(detail.contains("href=\"/blog\""));

        let sitemap = &compiled.files["sitemap.xml"];
        assert!(sitemap.contains("/blog/post-one"));
        assert!(sitemap.contains("/blog/page/2"));

        assert!(
            !compiled
                .diagnostics
                .iter()
                .any(|d| d.code == "broken_internal_link"),
            "collection links must resolve cleanly: {:?}",
            compiled.diagnostics
        );
    }

    #[test]
    fn detects_collection_route_and_case_collisions() {
        let mut doc = sample_collection_doc();
        doc.pages.push(Page {
            id: "collision".to_string(),
            route: RoutePattern::Static {
                path: "/Blog/Post-One".to_string(),
            },
            title: "Collision".to_string(),
            description: None,
            canonical: None,
            noindex: false,
            is_not_found: false,
            open_graph: None,
            json_ld: Vec::new(),
            scripts: Vec::new(),
            body: vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text("Col")])],
            translations: BTreeMap::new(),
        });
        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "collection_route_collision"),
            "expected collection_route_collision, got {:?}",
            err.diagnostics
        );
    }

    #[test]
    fn supports_custom_list_and_detail_components() {
        let mut doc = sample_collection_doc();
        doc.components.insert(
            "blog-list".to_string(),
            ComponentDef {
                name: "blog-list".to_string(),
                props: BTreeMap::new(),
                slots: Vec::new(),
                template: vec![
                    elem(
                        "a",
                        BTreeMap::from([("href".to_string(), "#main".to_string())]),
                        vec!["skip-link"],
                        vec![text("Skip to main content")],
                    ),
                    elem(
                        "header",
                        BTreeMap::new(),
                        Vec::new(),
                        vec![elem("p", BTreeMap::new(), Vec::new(), vec![text("Header")])],
                    ),
                    elem(
                        "main",
                        BTreeMap::from([
                            ("id".to_string(), "main".to_string()),
                            ("tabindex".to_string(), "-1".to_string()),
                        ]),
                        Vec::new(),
                        vec![
                            elem(
                                "h1",
                                BTreeMap::new(),
                                Vec::new(),
                                vec![text("Custom {{collection.name}}")],
                            ),
                            Node::Loop {
                                uid: None,
                                item_var: "entry".to_string(),
                                collection_expr: "items".to_string(),
                                body: vec![elem(
                                    "p",
                                    BTreeMap::new(),
                                    Vec::new(),
                                    vec![text("Entry: {{entry.title}}")],
                                )],
                            },
                        ],
                    ),
                    elem(
                        "footer",
                        BTreeMap::new(),
                        Vec::new(),
                        vec![elem("p", BTreeMap::new(), Vec::new(), vec![text("Footer")])],
                    ),
                ],
            },
        );
        doc.collections[0].routing.as_mut().unwrap().list_component = Some("blog-list".to_string());
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile ok");
        let page1 = &compiled.files["blog/index.html"];
        assert!(page1.contains("<h1>Custom Journal</h1>"));
        assert!(page1.contains("Entry: Post One"));
    }
}
