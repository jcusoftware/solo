//! Gallery collection rendering with zero-JS detail pages and progressive
//! enhancement accessible `<dialog>` lightbox (`#108`).

use std::collections::BTreeMap;

use serde_json::Value;
use sws_ir::{
    CollectionDef, CollectionItem, CollectionRouting, Node, Page, RoutePattern, ScriptRef,
    SiteDocument,
};

use crate::collections::{
    PlannedCollectionPage, build_footer, build_nav_header, build_pagination_nav, detail_route,
    elem, normalize_route, paginated_route, text,
};
use crate::expand::expand_page_body_with_scope;

/// Progressive-enhancement accessible lightbox script.
pub const GALLERY_LIGHTBOX_JS: &str = include_str!("gallery-lightbox.js");
pub const GALLERY_LIGHTBOX_JS_SRC: &str = "/js/gallery-lightbox.js";

fn field_str<'a>(item: &'a CollectionItem, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(s) = item.fields.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn resolve_gallery_image(doc: &SiteDocument, item: &CollectionItem) -> (String, String) {
    if let Some(media_id) = field_str(item, &["media", "media_id", "image_ref"])
        && let Some(asset) = doc.media.get(media_id)
    {
        let alt = field_str(item, &["alt", "image_alt"])
            .unwrap_or(asset.alt.as_str())
            .to_string();
        return (asset.src.clone(), alt);
    }
    let src = field_str(item, &["image", "src", "url"])
        .unwrap_or("")
        .to_string();
    let alt = field_str(item, &["alt", "image_alt"])
        .unwrap_or(&item.title)
        .to_string();
    (src, alt)
}

fn build_gallery_list_nodes(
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
            vec![text("No gallery items published yet.")],
        ));
    } else {
        let grid_items = page_items
            .iter()
            .map(|item| {
                let href = detail_route(detail_pattern, &item.slug);
                let (src, alt) = resolve_gallery_image(doc, item);
                let caption = field_str(item, &["caption"])
                    .or(item.summary.as_deref())
                    .unwrap_or(&item.title);
                let mut link_attrs = BTreeMap::from([("href".to_string(), href)]);
                if !src.is_empty() {
                    link_attrs.insert("data-lightbox-src".to_string(), src.clone());
                    link_attrs.insert("data-lightbox-alt".to_string(), alt.clone());
                    link_attrs.insert("data-lightbox-caption".to_string(), caption.to_string());
                }
                let mut figure_children = Vec::new();
                if !src.is_empty() {
                    figure_children.push(elem(
                        "a",
                        link_attrs,
                        vec!["sws-gallery-link"],
                        vec![elem(
                            "img",
                            BTreeMap::from([
                                ("src".to_string(), src),
                                ("alt".to_string(), alt),
                                ("loading".to_string(), "lazy".to_string()),
                                ("decoding".to_string(), "async".to_string()),
                            ]),
                            Vec::new(),
                            Vec::new(),
                        )],
                    ));
                } else {
                    figure_children.push(elem(
                        "a",
                        link_attrs,
                        vec!["sws-gallery-link"],
                        vec![text(&item.title)],
                    ));
                }
                figure_children.push(elem(
                    "figcaption",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![text(caption)],
                ));
                elem(
                    "li",
                    BTreeMap::new(),
                    Vec::new(),
                    vec![elem("figure", BTreeMap::new(), Vec::new(), figure_children)],
                )
            })
            .collect();
        main_children.push(elem("ul", BTreeMap::new(), vec!["sws-gallery-grid"], grid_items));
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

fn build_gallery_detail_nodes(
    doc: &SiteDocument,
    col: &CollectionDef,
    list_path: &str,
    detail_pattern: &str,
    published: &[&CollectionItem],
    idx: usize,
) -> Vec<Node> {
    let item = published[idx];
    let (src, alt) = resolve_gallery_image(doc, item);
    let caption = field_str(item, &["caption"]).or(item.summary.as_deref());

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

    if !src.is_empty() {
        let mut fig_children = vec![elem(
            "img",
            BTreeMap::from([
                ("src".to_string(), src),
                ("alt".to_string(), alt),
                ("decoding".to_string(), "async".to_string()),
            ]),
            vec!["sws-gallery-full"],
            Vec::new(),
        )];
        if let Some(cap) = caption.map(str::trim).filter(|s| !s.is_empty()) {
            fig_children.push(elem("figcaption", BTreeMap::new(), Vec::new(), vec![text(cap)]));
        }
        article_children.push(elem("figure", BTreeMap::new(), Vec::new(), fig_children));
    } else if let Some(cap) = caption.map(str::trim).filter(|s| !s.is_empty()) {
        article_children.push(elem("p", BTreeMap::new(), Vec::new(), vec![text(cap)]));
    }

    if let Some(credit) = field_str(item, &["credit", "photographer"]) {
        article_children.push(elem(
            "p",
            BTreeMap::new(),
            vec!["sws-blog-meta"],
            vec![text(format!("Credit: {credit}"))],
        ));
    }

    if published.len() > 1 {
        let mut nav_items = Vec::new();
        if idx > 0 {
            let prev = published[idx - 1];
            nav_items.push(elem(
                "li",
                BTreeMap::new(),
                Vec::new(),
                vec![elem(
                    "a",
                    BTreeMap::from([
                        ("href".to_string(), detail_route(detail_pattern, &prev.slug)),
                        ("rel".to_string(), "prev".to_string()),
                    ]),
                    Vec::new(),
                    vec![text(format!("Previous: {}", prev.title))],
                )],
            ));
        }
        if idx + 1 < published.len() {
            let next = published[idx + 1];
            nav_items.push(elem(
                "li",
                BTreeMap::new(),
                Vec::new(),
                vec![elem(
                    "a",
                    BTreeMap::from([
                        ("href".to_string(), detail_route(detail_pattern, &next.slug)),
                        ("rel".to_string(), "next".to_string()),
                    ]),
                    Vec::new(),
                    vec![text(format!("Next: {}", next.title))],
                )],
            ));
        }
        if !nav_items.is_empty() {
            article_children.push(elem(
                "nav",
                BTreeMap::from([("aria-label".to_string(), "Gallery navigation".to_string())]),
                vec!["sws-pagination"],
                vec![elem("ul", BTreeMap::new(), Vec::new(), nav_items)],
            ));
        }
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

/// Plan paginated gallery grid pages (with progressive lightbox script) and
/// zero-JS detail fallback pages (`#108`).
pub(crate) fn plan_gallery_collection(
    doc: &SiteDocument,
    c_idx: usize,
    col: &CollectionDef,
    routing: &CollectionRouting,
    register_route: &mut impl FnMut(&str, &str) -> bool,
) -> Vec<PlannedCollectionPage> {
    let mut planned = Vec::new();
    let published: Vec<&CollectionItem> = col.items.iter().filter(|it| !it.draft).collect();
    let page_size = usize::try_from(routing.page_size.max(1)).unwrap_or(10);
    let total_pages = published.len().div_ceil(page_size).max(1);

    for page_num in 1..=total_pages {
        let route = paginated_route(&routing.list_path, page_num);
        let diag_path = format!("collections[{c_idx}].routing.list_path");
        if !register_route(&route, &diag_path) {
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
            build_gallery_list_nodes(
                doc,
                col,
                &routing.list_path,
                &routing.detail_pattern,
                page_items,
                page_num,
                total_pages,
            )
        };
        let expanded = expand_page_body_with_scope(doc, &route, &body, BTreeMap::new());
        planned.push(PlannedCollectionPage {
            page: Page {
                id: format!("collection-{}-page-{page_num}", col.id),
                route: RoutePattern::Static { path: route },
                title,
                description: col.description.clone(),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: vec![ScriptRef {
                    src: GALLERY_LIGHTBOX_JS_SRC.to_string(),
                    async_load: false,
                    defer: true,
                }],
                body,
                translations: BTreeMap::new(),
            },
            expanded,
            diag_path,
        });
    }

    for (idx, item) in published.iter().enumerate() {
        let route = detail_route(&routing.detail_pattern, &item.slug);
        let diag_path = format!("collections[{c_idx}].items[{idx}]");
        if !register_route(&route, &diag_path) {
            continue;
        }
        let body = if let Some(comp_name) = &routing.detail_component
            && let Some(comp) = doc.components.get(comp_name)
        {
            comp.template.clone()
        } else {
            build_gallery_detail_nodes(
                doc,
                col,
                &routing.list_path,
                &routing.detail_pattern,
                &published,
                idx,
            )
        };
        let expanded = expand_page_body_with_scope(doc, &route, &body, BTreeMap::new());
        planned.push(PlannedCollectionPage {
            page: Page {
                id: format!("collection-{}-{}", col.id, item.slug),
                route: RoutePattern::Static { path: route },
                title: item.title.clone(),
                description: item.summary.clone().or_else(|| col.description.clone()),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body,
                translations: BTreeMap::new(),
            },
            expanded,
            diag_path,
        });
    }

    planned
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompileOptions, compile_site};
    use sws_ir::{
        CollectionFieldKind, CollectionFieldSchema, CollectionKind, ContrastPair, DesignTokens,
        FontTokens,
    };

    #[test]
    fn gallery_compiles_with_nojs_detail_fallback_and_lightbox_script() {
        let mut doc = SiteDocument {
            schema_version: 1,
            slug: "gallery-demo".to_string(),
            name: "Gallery Demo".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://gallery.example".to_string(),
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
                description: Some("Home".to_string()),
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
                                BTreeMap::from([("href".to_string(), "/gallery".to_string())]),
                                Vec::new(),
                                vec![text("Gallery")],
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
                        vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text("Home")])],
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
            uid: Some("col.gallery".to_string()),
            id: "gallery".to_string(),
            name: "Photo Gallery".to_string(),
            kind: CollectionKind::Gallery,
            description: Some("Inside the cafe.".to_string()),
            fields: vec![
                CollectionFieldSchema {
                    name: "image".to_string(),
                    label: "Image".to_string(),
                    kind: CollectionFieldKind::Url,
                    required: true,
                    default_value: None,
                    description: None,
                },
                CollectionFieldSchema {
                    name: "alt".to_string(),
                    label: "Alt".to_string(),
                    kind: CollectionFieldKind::Text,
                    required: true,
                    default_value: None,
                    description: None,
                },
            ],
            routing: Some(CollectionRouting {
                list_path: "/gallery".to_string(),
                detail_pattern: "/gallery/{slug}".to_string(),
                page_size: 10,
                list_component: None,
                detail_component: None,
            }),
            blog: None,
            items: vec![
                CollectionItem {
                    uid: Some("col.gallery.1".to_string()),
                    slug: "espresso-bar".to_string(),
                    title: "Espresso Bar".to_string(),
                    summary: Some("Morning pour-over.".to_string()),
                    draft: false,
                    fields: BTreeMap::from([
                        ("image".to_string(), serde_json::json!("/assets/espresso.jpg")),
                        ("alt".to_string(), serde_json::json!("Pour-over coffee bar")),
                    ]),
                },
                CollectionItem {
                    uid: Some("col.gallery.2".to_string()),
                    slug: "hearth-oven".to_string(),
                    title: "Hearth Oven".to_string(),
                    summary: Some("Warm sourdough loaves.".to_string()),
                    draft: false,
                    fields: BTreeMap::from([
                        ("image".to_string(), serde_json::json!("/assets/oven.jpg")),
                        ("alt".to_string(), serde_json::json!("Wood-fired hearth oven")),
                    ]),
                },
            ],
        });

        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile ok");
        assert!(compiled.files.contains_key("js/gallery-lightbox.js"));
        let grid = &compiled.files["gallery/index.html"];
        assert!(grid.contains("data-lightbox-src=\"/assets/espresso.jpg\""));
        assert!(grid.contains("href=\"/gallery/espresso-bar\""));
        assert!(grid.contains("/js/gallery-lightbox.js"));

        let detail = &compiled.files["gallery/espresso-bar/index.html"];
        assert!(detail.contains("<h1>Espresso Bar</h1>"));
        assert!(detail.contains("href=\"/gallery/hearth-oven\""));
    }
}
