//! HTML page discovery, route normalization, collision blocking, and internal link rewriting (#85).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::html::{HtmlDocument, HtmlElement, HtmlNode, parse_html};
use crate::input::{ImportDiagnostic, ImportInputTree, ImportLimits, resolve_local_ref};
use crate::util::sanitize_slug_segment;

/// One normalized source-HTML page entry and its resolved Solo route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportRouteEntry {
    pub source_path: String,
    pub page_id: String,
    pub route: String,
    pub is_not_found: bool,
    pub url_changed: bool,
    pub title: String,
    pub blocking_errors: usize,
    pub warnings: usize,
}

/// Recorded rewrite of an internal `<a href>` to a canonical Solo route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrlRewrite {
    pub source_page: String,
    pub original_href: String,
    pub rewritten_href: String,
    pub target_route: String,
}

/// Parsed page ready for IR conversion and reference preview.
#[derive(Debug, Clone)]
pub(crate) struct DiscoveredPage {
    pub source_path: String,
    pub page_id: String,
    pub route: String,
    pub is_not_found: bool,
    pub url_changed: bool,
    pub doc: HtmlDocument,
    pub element_ids: BTreeSet<String>,
}

/// Route table and lookup maps shared across page conversion.
#[derive(Debug, Clone)]
pub(crate) struct RouteTable {
    pub pages: Vec<DiscoveredPage>,
    pub source_to_route: BTreeMap<String, String>,
    pub route_to_ids: BTreeMap<String, BTreeSet<String>>,
}

/// True if `path` ends with `.html` or `.htm` (case-insensitive).
#[must_use]
pub fn is_html_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".html") || lower.ends_with(".htm")
}

/// Normalize a source HTML filename into a canonical Solo static route and `is_not_found` flag.
pub fn normalize_html_route(source_path: &str) -> Result<(String, bool), &'static str> {
    let lower = source_path.to_ascii_lowercase();
    let without_ext = if lower.ends_with(".html") {
        &source_path[..source_path.len() - 5]
    } else if lower.ends_with(".htm") {
        &source_path[..source_path.len() - 4]
    } else {
        return Err("not_html");
    };

    if without_ext.eq_ignore_ascii_case("index") {
        return Ok(("/".to_string(), false));
    }
    if without_ext.eq_ignore_ascii_case("404") {
        return Ok(("/404".to_string(), true));
    }

    let mut segments: Vec<&str> = without_ext.split('/').collect();
    if segments.last().is_some_and(|s| s.eq_ignore_ascii_case("index")) {
        segments.pop();
    }
    if segments.is_empty() {
        return Ok(("/".to_string(), false));
    }

    let mut clean_segments = Vec::with_capacity(segments.len());
    for seg in segments {
        let s = sanitize_slug_segment(seg, 48, "page");
        clean_segments.push(s);
    }
    let route = format!("/{}", clean_segments.join("/"));
    if is_reserved_solo_route(&route) {
        return Err("reserved_route");
    }
    Ok((route, false))
}

fn is_reserved_solo_route(route: &str) -> bool {
    route == "/api"
        || route.starts_with("/api/")
        || route == "/assets"
        || route.starts_with("/assets/")
        || route == "/fonts"
        || route.starts_with("/fonts/")
        || route == "/js"
        || route.starts_with("/js/")
        || matches!(
            route,
            "/styles.css"
                | "/robots.txt"
                | "/sitemap.xml"
                | "/favicon.ico"
                | "/_headers"
                | "/_redirects"
                | "/_routes.json"
                | "/_worker.js"
        )
        || route.starts_with("/_worker.js/")
}

fn collect_element_ids(nodes: &[HtmlNode], out: &mut BTreeSet<String>) {
    for node in nodes {
        if let HtmlNode::Element(el) = node {
            if let Some(id) = el.attr("id") {
                let trimmed = id.trim();
                if !trimmed.is_empty() {
                    out.insert(trimmed.to_string());
                }
            }
            collect_element_ids(&el.children, out);
        }
    }
}

/// Discover HTML pages, enforce bounds and reserved routes, and block route collisions.
pub(crate) fn discover_routes(
    tree: &ImportInputTree,
    limits: &ImportLimits,
    diagnostics: &mut Vec<ImportDiagnostic>,
) -> RouteTable {
    let mut html_entries: Vec<(&String, &Vec<u8>)> = tree
        .files
        .iter()
        .filter(|(p, _)| is_html_file(p))
        .collect();

    if html_entries.is_empty() {
        diagnostics.push(ImportDiagnostic::error(
            "no_html_pages",
            &tree.source_name,
            None,
            "import source contains no .html or .htm pages",
        ));
        return RouteTable {
            pages: Vec::new(),
            source_to_route: BTreeMap::new(),
            route_to_ids: BTreeMap::new(),
        };
    }

    if html_entries.len() > limits.max_pages {
        diagnostics.push(ImportDiagnostic::error(
            "page_limit_exceeded",
            &tree.source_name,
            None,
            format!(
                "source contains {} HTML pages, exceeding limit of {}",
                html_entries.len(),
                limits.max_pages
            ),
        ));
        html_entries.truncate(limits.max_pages);
    }

    let mut by_route: BTreeMap<String, Vec<DiscoveredPage>> = BTreeMap::new();

    for (source_path, bytes) in html_entries {
        if bytes.len() > limits.max_html_bytes {
            diagnostics.push(ImportDiagnostic::error(
                "html_page_too_large",
                source_path,
                None,
                format!(
                    "HTML page '{source_path}' is {} bytes, exceeding limit of {} bytes",
                    bytes.len(),
                    limits.max_html_bytes
                ),
            ));
            continue;
        }
        let (route, is_not_found) = match normalize_html_route(source_path) {
            Ok(v) => v,
            Err("reserved_route") => {
                diagnostics.push(ImportDiagnostic::error(
                    "reserved_route_collision",
                    source_path,
                    None,
                    format!(
                        "source HTML file '{source_path}' maps to a reserved Solo platform route"
                    ),
                ));
                continue;
            }
            Err(_) => continue,
        };

        let doc = parse_html(bytes);
        if doc.truncated {
            diagnostics.push(ImportDiagnostic::warning(
                "html_dom_truncated",
                source_path,
                Some(route.clone()),
                format!(
                    "HTML page '{source_path}' exceeded DOM node or depth bounds and was truncated"
                ),
            ));
        }

        let mut element_ids = BTreeSet::new();
        collect_element_ids(&doc.children, &mut element_ids);
        element_ids.insert("main".to_string());

        // Flag every public-URL change, including directory-index pages
        // (`about/index.html` -> `/about`); only the root `index.html` -> `/`
        // mapping is a no-op rename (v0.4.1 review F-19).
        let url_changed = source_path != "index.html";

        by_route.entry(route.clone()).or_default().push(DiscoveredPage {
            source_path: source_path.clone(),
            page_id: String::new(),
            route,
            is_not_found,
            url_changed,
            doc,
            element_ids,
        });
    }

    let mut pages = Vec::new();
    let mut source_to_route = BTreeMap::new();
    let mut route_to_ids = BTreeMap::new();
    let mut used_page_ids = BTreeSet::new();

    for (route, mut candidates) in by_route {
        if candidates.len() > 1 {
            let paths: Vec<String> = candidates.iter().map(|c| c.source_path.clone()).collect();
            for c in &candidates {
                diagnostics.push(ImportDiagnostic::error(
                    "route_collision",
                    &c.source_path,
                    Some(route.clone()),
                    format!(
                        "multiple source files normalize to route '{route}': {}",
                        paths.join(", ")
                    ),
                ));
            }
            // Keep first candidate ONLY for reference inspection while blocking project save.
            candidates.truncate(1);
        }

        let mut page = candidates.remove(0);
        let base_id = if page.route == "/" {
            "index".to_string()
        } else if page.is_not_found {
            "not-found".to_string()
        } else {
            sanitize_slug_segment(page.route.trim_start_matches('/'), 48, "page")
        };
        let mut page_id = base_id.clone();
        let mut n = 2usize;
        while !used_page_ids.insert(page_id.clone()) {
            page_id = format!("{base_id}-{n}");
            n += 1;
        }
        page.page_id = page_id;

        if page.url_changed {
            diagnostics.push(ImportDiagnostic::info(
                "route_normalized",
                &page.source_path,
                Some(page.route.clone()),
                format!("normalized '{}' -> route '{}'", page.source_path, page.route),
            ));
        }

        source_to_route.insert(page.source_path.clone(), page.route.clone());
        route_to_ids.insert(page.route.clone(), page.element_ids.clone());
        pages.push(page);
    }

    // Deterministic ordering: `/` first, then regular routes alphabetically, then `/404`.
    pages.sort_by(|a, b| {
        let rank = |p: &DiscoveredPage| {
            if p.route == "/" {
                0u8
            } else if p.is_not_found {
                2u8
            } else {
                1u8
            }
        };
        rank(a).cmp(&rank(b)).then_with(|| a.route.cmp(&b.route))
    });

    RouteTable {
        pages,
        source_to_route,
        route_to_ids,
    }
}

/// Rewrite one `<a href="...">` inside `page`, recording [`UrlRewrite`]s and unresolved warnings.
pub(crate) fn rewrite_anchor_href(
    el: &HtmlElement,
    page: &DiscoveredPage,
    table: &RouteTable,
    url_rewrites: &mut Vec<UrlRewrite>,
    diagnostics: &mut Vec<ImportDiagnostic>,
) -> Option<String> {
    let raw = el.attr("href")?.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.chars().any(char::is_control) || raw.contains('\\') {
        diagnostics.push(ImportDiagnostic::warning(
            "unsafe_url_stripped",
            &page.source_path,
            Some(page.route.clone()),
            "link with control characters or backslashes was stripped",
        ));
        return None;
    }

    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("vbscript:") || lower.starts_with("data:") {
        diagnostics.push(ImportDiagnostic::warning(
            "unsafe_url_stripped",
            &page.source_path,
            Some(page.route.clone()),
            format!("unsafe link scheme in '{raw}' was stripped"),
        ));
        return None;
    }

    if lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
    {
        return Some(raw.to_string());
    }

    if raw.starts_with("//") {
        diagnostics.push(ImportDiagnostic::warning(
            "unsafe_url_stripped",
            &page.source_path,
            Some(page.route.clone()),
            format!("protocol-relative URL '{raw}' was stripped"),
        ));
        return None;
    }

    if let Some(frag) = raw.strip_prefix('#') {
        if !frag.is_empty() && !page.element_ids.contains(frag) {
            diagnostics.push(ImportDiagnostic::warning(
                "unresolved_fragment_target",
                &page.source_path,
                Some(page.route.clone()),
                format!("anchor '#{frag}' does not match any element id on '{}'", page.route),
            ));
        }
        return Some(raw.to_string());
    }

    match resolve_local_ref(&page.source_path, raw) {
        Ok((resolved, frag)) => {
            if let Some(target_route) = match_route(&resolved, raw, table) {
                let rewritten = match &frag {
                    Some(f) if !f.is_empty() => {
                        if let Some(ids) = table.route_to_ids.get(&target_route)
                            && !ids.contains(f)
                        {
                            diagnostics.push(ImportDiagnostic::warning(
                                "unresolved_fragment_target",
                                &page.source_path,
                                Some(page.route.clone()),
                                format!(
                                    "link '{raw}' targets missing fragment '#{f}' on '{target_route}'"
                                ),
                            ));
                        }
                        format!("{target_route}#{f}")
                    }
                    _ => target_route.clone(),
                };
                if rewritten != raw {
                    url_rewrites.push(UrlRewrite {
                        source_page: page.source_path.clone(),
                        original_href: raw.to_string(),
                        rewritten_href: rewritten.clone(),
                        target_route: target_route.clone(),
                    });
                    diagnostics.push(ImportDiagnostic::info(
                        "internal_link_rewritten",
                        &page.source_path,
                        Some(page.route.clone()),
                        format!("rewrote internal link '{raw}' -> '{rewritten}'"),
                    ));
                }
                Some(rewritten)
            } else {
                diagnostics.push(ImportDiagnostic::warning(
                    "unresolved_link_target",
                    &page.source_path,
                    Some(page.route.clone()),
                    format!("internal link '{raw}' (resolved '{resolved}') does not match any imported page"),
                ));
                let fallback = match &frag {
                    Some(f) if !f.is_empty() => format!("/{resolved}#{f}"),
                    _ => format!("/{resolved}"),
                };
                Some(fallback)
            }
        }
        Err(reason) => {
            diagnostics.push(ImportDiagnostic::warning(
                "unsafe_link_path",
                &page.source_path,
                Some(page.route.clone()),
                format!("unsafe internal link '{raw}' ({reason}) was stripped"),
            ));
            None
        }
    }
}

fn match_route(resolved: &str, raw: &str, table: &RouteTable) -> Option<String> {
    if let Some(r) = table.source_to_route.get(resolved) {
        return Some(r.clone());
    }
    let trimmed_slash = resolved.trim_end_matches('/');
    let mut candidates = Vec::new();
    if trimmed_slash.is_empty() {
        candidates.push("index.html".to_string());
        candidates.push("index.htm".to_string());
    } else {
        candidates.push(format!("{trimmed_slash}/index.html"));
        candidates.push(format!("{trimmed_slash}/index.htm"));
        candidates.push(format!("{trimmed_slash}.html"));
        candidates.push(format!("{trimmed_slash}.htm"));
    }
    for cand in candidates {
        if let Some(r) = table.source_to_route.get(&cand) {
            return Some(r.clone());
        }
    }
    // Also match clean canonical route links (e.g. `/about` when `about.html` was imported).
    let raw_base = raw.split(['#', '?']).next().unwrap_or("");
    if raw_base.starts_with('/') {
        let norm = if raw_base == "/" {
            "/".to_string()
        } else {
            raw_base.trim_end_matches('/').to_string()
        };
        if table.route_to_ids.contains_key(&norm) {
            return Some(norm);
        }
    }
    None
}
