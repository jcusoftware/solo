//! Compile-time bounded static site search index and accessible search UI (`#109`).

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use sws_ir::{Page, RoutePattern, ScriptRef, SearchConfig, SiteDocument};

use crate::collections::{
    PlannedCollectionPage, build_footer, build_nav_header, elem, normalize_route, text,
};
use crate::diagnostics::CompilerDiagnostic;
use crate::expand::{ExpandedBody, ExpandedNode, expand_page_body_for_route};

pub const SEARCH_JS: &str = include_str!("search.js");
pub const SEARCH_JS_SRC: &str = "/js/search.js";
pub const DEFAULT_SEARCH_INDEX_MAX_BYTES: usize = 64 * 1024;
pub const HARD_SEARCH_INDEX_MAX_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone, Serialize)]
struct SearchIndexEntry {
    url: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
    kind: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    text: String,
}

#[derive(Debug, Serialize)]
struct SearchIndexDocument {
    version: u32,
    entries: Vec<SearchIndexEntry>,
}

fn collect_plain_text(nodes: &[ExpandedNode], out: &mut String, max_chars: usize) {
    if out.chars().count() >= max_chars {
        return;
    }
    for node in nodes {
        match node {
            ExpandedNode::Text(t) => {
                let trimmed = t.trim();
                if !trimmed.is_empty() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    for ch in trimmed.chars() {
                        if out.chars().count() >= max_chars {
                            return;
                        }
                        out.push(ch);
                    }
                }
            }
            ExpandedNode::Element { tag, children, .. } => {
                // Skip header/nav/footer/script/noscript boilerplate in body snippets.
                if matches!(
                    tag.as_str(),
                    "header" | "nav" | "footer" | "script" | "style" | "noscript"
                ) {
                    continue;
                }
                collect_plain_text(children, out, max_chars);
            }
        }
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

/// Resolve the search page route and index relative path from [`SearchConfig`].
#[must_use]
pub(crate) fn search_paths(cfg: &SearchConfig) -> (String, String) {
    let page_route = cfg
        .search_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(normalize_route)
        .unwrap_or_else(|| "/search".to_string());
    let index_path = cfg
        .index_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_start_matches('/').to_string())
        .unwrap_or_else(|| "search-index.json".to_string());
    (page_route, index_path)
}

/// Build the bounded deterministic `search-index.json` and the list of
/// `(url, title)` pairs for the zero-JS directory fallback.
pub(crate) fn build_search_index(
    doc: &SiteDocument,
    cfg: &SearchConfig,
    expanded_pages: &[(&Page, &ExpandedBody)],
    planned_collections: &[PlannedCollectionPage],
) -> Result<(String, Vec<(String, String)>), CompilerDiagnostic> {
    let (search_route, _) = search_paths(cfg);
    let max_bytes = cfg
        .max_index_bytes
        .unwrap_or(DEFAULT_SEARCH_INDEX_MAX_BYTES)
        .min(HARD_SEARCH_INDEX_MAX_BYTES);

    // Collect tags by URL from collections so blog/collection entries carry tags.
    let mut tags_by_url: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for col in &doc.collections {
        let Some(routing) = &col.routing else {
            continue;
        };
        for item in &col.items {
            if item.draft {
                continue;
            }
            let url = normalize_route(&routing.detail_pattern.replace("{slug}", &item.slug));
            if let Some(arr) = item.fields.get("tags").and_then(|v| v.as_array()) {
                let tags: Vec<String> = arr
                    .iter()
                    .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
                    .collect();
                if !tags.is_empty() {
                    tags_by_url.insert(url, tags);
                }
            }
        }
    }

    let mut by_url: BTreeMap<String, SearchIndexEntry> = BTreeMap::new();
    let mut push_page = |page: &Page, expanded: &ExpandedBody, kind: &str| {
        if page.is_not_found || page.noindex {
            return;
        }
        let RoutePattern::Static { path } = &page.route else {
            return;
        };
        let url = normalize_route(path);
        if url == search_route {
            return;
        }
        let mut plain = String::new();
        collect_plain_text(&expanded.nodes, &mut plain, 280);
        let tags = tags_by_url.get(&url).cloned().unwrap_or_default();
        by_url.insert(
            url.clone(),
            SearchIndexEntry {
                url,
                title: page.title.clone(),
                summary: page
                    .description
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| truncate_chars(s, 160)),
                kind: kind.to_string(),
                tags,
                text: plain,
            },
        );
    };

    for (page, expanded) in expanded_pages {
        push_page(page, expanded, "page");
    }
    for cp in planned_collections {
        push_page(&cp.page, &cp.expanded, "collection");
    }

    let mut entries: Vec<SearchIndexEntry> = by_url.into_values().collect();
    let directory: Vec<(String, String)> = entries
        .iter()
        .map(|e| (e.url.clone(), e.title.clone()))
        .collect();

    // Enforce byte budget with progressive truncation before failing.
    for (text_cap, summary_cap) in [
        (280usize, 160usize),
        (140, 100),
        (48, 60),
        (0, 40),
        (0, 0),
    ] {
        for e in &mut entries {
            if e.text.chars().count() > text_cap {
                e.text = truncate_chars(&e.text, text_cap);
            }
            if let Some(s) = &mut e.summary {
                if summary_cap == 0 {
                    e.summary = None;
                } else if s.chars().count() > summary_cap {
                    *s = truncate_chars(s, summary_cap);
                }
            }
        }
        let payload = SearchIndexDocument {
            version: 1,
            entries: entries.clone(),
        };
        let json = serde_json::to_string(&payload).unwrap_or_default();
        if json.len() <= max_bytes {
            return Ok((json, directory));
        }
    }

    Err(CompilerDiagnostic::error(
        "search_index_budget_exceeded",
        "search",
        format!(
            "compiled search index exceeds maximum budget of {max_bytes} bytes even after truncation"
        ),
    ))
}

/// Build an accessible `/search` [`Page`] with live region and a clear no-JS
/// site directory fallback (`#109`).
#[must_use]
pub(crate) fn build_search_page(
    doc: &SiteDocument,
    cfg: &SearchConfig,
    directory: &[(String, String)],
) -> PlannedCollectionPage {
    let (search_route, index_path) = search_paths(cfg);
    let index_url = format!("/{index_path}");

    let dir_items: Vec<_> = directory
        .iter()
        .map(|(url, title)| {
            elem(
                "li",
                BTreeMap::new(),
                Vec::new(),
                vec![elem(
                    "a",
                    BTreeMap::from([("href".to_string(), url.clone())]),
                    Vec::new(),
                    vec![text(title)],
                )],
            )
        })
        .collect();

    let main_children = vec![
        elem("h1", BTreeMap::new(), Vec::new(), vec![text("Search")]),
        elem(
            "form",
            BTreeMap::from([
                ("id".to_string(), "sws-search-form".to_string()),
                ("role".to_string(), "search".to_string()),
                ("action".to_string(), search_route.clone()),
                ("method".to_string(), "get".to_string()),
                ("data-index-url".to_string(), index_url),
            ]),
            vec!["sws-search-form"],
            vec![
                elem(
                    "label",
                    BTreeMap::from([("for".to_string(), "sws-search-input".to_string())]),
                    Vec::new(),
                    vec![text("Search this site")],
                ),
                elem(
                    "input",
                    BTreeMap::from([
                        ("id".to_string(), "sws-search-input".to_string()),
                        ("name".to_string(), "q".to_string()),
                        ("type".to_string(), "search".to_string()),
                        ("autocomplete".to_string(), "off".to_string()),
                    ]),
                    Vec::new(),
                    Vec::new(),
                ),
                elem(
                    "button",
                    BTreeMap::from([("type".to_string(), "submit".to_string())]),
                    Vec::new(),
                    vec![text("Search")],
                ),
            ],
        ),
        elem(
            "p",
            BTreeMap::from([
                ("id".to_string(), "sws-search-status".to_string()),
                ("role".to_string(), "status".to_string()),
                ("aria-live".to_string(), "polite".to_string()),
                ("aria-atomic".to_string(), "true".to_string()),
            ]),
            vec!["form-status"],
            Vec::new(),
        ),
        elem(
            "ol",
            BTreeMap::from([("id".to_string(), "sws-search-results".to_string())]),
            vec!["sws-search-results"],
            Vec::new(),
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
                    "Live search requires JavaScript. Use the site directory below to browse all pages.",
                )],
            )],
        ),
        elem(
            "section",
            BTreeMap::from([(
                "aria-labelledby".to_string(),
                "sws-directory-heading".to_string(),
            )]),
            vec!["sws-search-directory-section"],
            vec![
                elem(
                    "h2",
                    BTreeMap::from([("id".to_string(), "sws-directory-heading".to_string())]),
                    Vec::new(),
                    vec![text("Site directory")],
                ),
                elem("ul", BTreeMap::new(), vec!["sws-search-directory"], dir_items),
            ],
        ),
    ];

    let body = vec![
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
    ];
    let expanded = expand_page_body_for_route(doc, &search_route, &body);
    let page = Page {
        id: "search".to_string(),
        route: RoutePattern::Static { path: search_route },
        title: format!("Search — {}", doc.name),
        description: Some(format!("Search pages on {}.", doc.name)),
        canonical: None,
        noindex: false,
        is_not_found: false,
        open_graph: None,
        json_ld: Vec::new(),
        scripts: vec![ScriptRef {
            src: SEARCH_JS_SRC.to_string(),
            async_load: false,
            defer: true,
        }],
        body,
        translations: BTreeMap::new(),
    };

    PlannedCollectionPage {
        page,
        expanded,
        diag_path: "search".to_string(),
    }
}

/// Check whether `doc` already defines a static page at `search_route`.
#[must_use]
pub(crate) fn has_custom_search_page(doc: &SiteDocument, search_route: &str) -> bool {
    let target = normalize_route(search_route);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for p in &doc.pages {
        if let RoutePattern::Static { path } = &p.route {
            seen.insert(normalize_route(path));
        }
    }
    seen.contains(&target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompileOptions, compile_site};
    use sws_ir::{ContrastPair, DesignTokens, FontTokens};

    fn search_doc(max_index_bytes: Option<usize>) -> SiteDocument {
        SiteDocument {
            schema_version: 1,
            slug: "search-demo".to_string(),
            name: "Hearthstone Search".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://hearthstone.example".to_string(),
            tokens: DesignTokens {
                colors: BTreeMap::from([
                    ("bg".to_string(), "#E9E2D2".to_string()),
                    ("text".to_string(), "#241207".to_string()),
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
            search: Some(SearchConfig {
                enabled: true,
                index_path: None,
                search_path: None,
                max_index_bytes,
            }),
            analytics: None,
            consent: None,
            pages: vec![
                Page {
                    id: "home".to_string(),
                    route: RoutePattern::Static {
                        path: "/".to_string(),
                    },
                    title: "Home".to_string(),
                    description: Some("Neighborhood bakery and coffee.".to_string()),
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
                                    BTreeMap::from([("href".to_string(), "/search".to_string())]),
                                    Vec::new(),
                                    vec![text("Search")],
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
                            vec![
                                elem("h1", BTreeMap::new(), Vec::new(), vec![text("Welcome")]),
                                elem(
                                    "p",
                                    BTreeMap::new(),
                                    Vec::new(),
                                    vec![text("Fresh sourdough and single-origin espresso.")],
                                ),
                            ],
                        ),
                        elem(
                            "footer",
                            BTreeMap::new(),
                            Vec::new(),
                            vec![elem("p", BTreeMap::new(), Vec::new(), vec![text("Demo")])],
                        ),
                    ],
                    translations: BTreeMap::new(),
                },
                Page {
                    id: "hidden".to_string(),
                    route: RoutePattern::Static {
                        path: "/hidden".to_string(),
                    },
                    title: "Hidden".to_string(),
                    description: None,
                    canonical: None,
                    noindex: true,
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
                        elem("header", BTreeMap::new(), Vec::new(), vec![text("H")]),
                        elem(
                            "main",
                            BTreeMap::from([
                                ("id".to_string(), "main".to_string()),
                                ("tabindex".to_string(), "-1".to_string()),
                            ]),
                            Vec::new(),
                            vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text("Hidden")])],
                        ),
                        elem("footer", BTreeMap::new(), Vec::new(), vec![text("F")]),
                    ],
                    translations: BTreeMap::new(),
                },
            ],
            ..SiteDocument::default()
        }
    }

    #[test]
    fn generates_bounded_search_index_and_accessible_search_page() {
        let doc = search_doc(None);
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile ok");

        assert!(compiled.files.contains_key("search-index.json"));
        assert!(compiled.files.contains_key("js/search.js"));
        assert!(compiled.files.contains_key("search/index.html"));

        let index: serde_json::Value = serde_json::from_str(&compiled.files["search-index.json"]).unwrap();
        let entries = index["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["url"], "/");
        assert!(entries[0]["text"].as_str().unwrap().contains("sourdough"));
        assert!(!compiled.files["search-index.json"].contains("Hidden"));

        let html = &compiled.files["search/index.html"];
        assert!(html.contains("role=\"search\""));
        assert!(html.contains("aria-live=\"polite\""));
        assert!(html.contains("Site directory"));
        assert!(html.contains("/js/search.js"));
    }

    #[test]
    fn rejects_search_index_over_tight_budget() {
        let mut doc = search_doc(Some(1024));
        for i in 0..50 {
            doc.pages.push(Page {
                id: format!("p{i}"),
                route: RoutePattern::Static {
                    path: format!("/page-{i}"),
                },
                title: format!("Long Page Title Number {i} With Extra Words"),
                description: None,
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
                    elem("header", BTreeMap::new(), Vec::new(), vec![text("H")]),
                    elem(
                        "main",
                        BTreeMap::from([
                            ("id".to_string(), "main".to_string()),
                            ("tabindex".to_string(), "-1".to_string()),
                        ]),
                        Vec::new(),
                        vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text("P")])],
                    ),
                    elem("footer", BTreeMap::new(), Vec::new(), vec![text("F")]),
                ],
                translations: BTreeMap::new(),
            });
        }
        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "search_index_budget_exceeded"),
            "{:?}",
            err.diagnostics
        );
    }
}
