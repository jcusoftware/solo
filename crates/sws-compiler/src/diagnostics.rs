//! Compile-time WCAG 2.2 AA, security, and IR diagnostics.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sws_ir::{DesignTokens, RoutePattern, SiteDocument, validate_ir};
use sws_plugin::{DiagnosticSeverity, PluginRegistry};

use crate::expand::{
    ExpandedBody, ExpandedNode, EvalWarning, expand_page_body_for_route, is_forbidden_attr,
    is_forbidden_body_tag, is_safe_script_src, is_safe_tag_name, is_safe_url_attr_value,
    is_safe_url_list_attr_value, is_url_attr, is_url_list_attr,
};

const BANNED_OVERLAY_PATTERNS: &[&str] = &[
    "accessibe",
    "acsbapp",
    "userway",
    "audioeye",
    "equalweb",
    "maxaccess",
    "purpose-ui",
    "purposeui",
    "accessibilityassistant",
];

/// Severity of a compile-time diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticLevel {
    Error,
    Warning,
}

/// Structured compile-time diagnostic emitted by `sws-compiler`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilerDiagnostic {
    pub level: DiagnosticLevel,
    pub code: String,
    pub path: String,
    pub message: String,
}

/// Evaluated WCAG 2.2 AA contrast ratio for one declared `contrast_pairs` entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContrastCheckResult {
    pub foreground: String,
    pub background: String,
    pub foreground_hex: Option<String>,
    pub background_hex: Option<String>,
    pub ratio: Option<f64>,
    pub required_ratio: f64,
    pub passes: bool,
    pub usage: Option<String>,
}

impl CompilerDiagnostic {
    pub(crate) fn error(
        code: impl Into<String>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            level: DiagnosticLevel::Error,
            code: code.into(),
            path: path.into(),
            message: message.into(),
        }
    }

    fn warning(
        code: impl Into<String>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            level: DiagnosticLevel::Warning,
            code: code.into(),
            path: path.into(),
            message: message.into(),
        }
    }
}

pub(crate) fn contains_banned_overlay(value: &str) -> Option<&'static str> {
    let lower = value.to_ascii_lowercase();
    BANNED_OVERLAY_PATTERNS
        .iter()
        .copied()
        .find(|pattern| lower.contains(pattern))
}

struct ControlRecord {
    tag: String,
    id: Option<String>,
    in_label: bool,
    has_aria_label: bool,
    has_aria_labelledby: bool,
    path: String,
}

struct FormRecord {
    path: String,
    action: String,
    form_id: Option<String>,
    is_js_api_form: bool,
    has_turnstile: bool,
    has_live_status: bool,
    has_required_consent: bool,
    consent_prechecked: bool,
}

#[derive(Default)]
struct PageDomStats {
    headings: Vec<(u8, String)>,
    header_count: usize,
    footer_count: usize,
    main_count: usize,
    valid_main_count: usize,
    has_skip_link: bool,
    label_for_ids: BTreeSet<String>,
    id_attrs: BTreeSet<String>,
    links: Vec<(String, String)>,
    controls: Vec<ControlRecord>,
    forms: Vec<FormRecord>,
    images_missing_alt: Vec<String>,
    overlay_hits: Vec<(String, &'static str)>,
    unsafe_elements: Vec<(String, String)>,
    unsafe_attributes: Vec<(String, String, &'static str)>,
}

fn norm_route_path(raw: &str) -> String {
    let base = raw.split(['#', '?']).next().unwrap_or(raw);
    let trimmed = base.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn is_non_page_asset_route(path: &str) -> bool {
    path == "/api"
        || path.starts_with("/api/")
        || path.starts_with("/assets/")
        || path.starts_with("/fonts/")
        || path.starts_with("/js/")
        || matches!(
            path,
            "/styles.css" | "/robots.txt" | "/sitemap.xml" | "/favicon.ico"
        )
}

fn is_large_or_ui_usage(usage: Option<&str>) -> bool {
    let Some(raw) = usage else {
        return false;
    };
    let lower = raw.to_ascii_lowercase();
    ["large", "ui", "icon", "border", "focus", "graphic", "control", "component"]
        .iter()
        .any(|kw| lower.contains(kw))
}

fn heading_level(tag: &str) -> Option<u8> {
    match tag.to_ascii_lowercase().as_str() {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

fn collect_dom_stats(
    nodes: &[ExpandedNode],
    base_path: &str,
    in_aria_hidden: bool,
    in_label: bool,
    active_form: Option<usize>,
    stats: &mut PageDomStats,
) {
    for (idx, node) in nodes.iter().enumerate() {
        let path = format!("{base_path}[{idx}]");
        let ExpandedNode::Element {
            tag,
            attrs,
            classes,
            children,
            ..
        } = node
        else {
            continue;
        };

        let tag_lower = tag.to_ascii_lowercase();
        let self_aria_hidden = attrs
            .get("aria-hidden")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let hidden = in_aria_hidden || self_aria_hidden;
        let next_in_label = in_label || tag_lower == "label";
        let mut next_active_form = active_form;

        if tag_lower == "form" {
            let action = attrs.get("action").map(|s| s.trim().to_string()).unwrap_or_default();
            let form_id = attrs
                .get("data-form-id")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let is_js_api_form = classes.iter().any(|c| c == "js-api-form");
            let form_idx = stats.forms.len();
            stats.forms.push(FormRecord {
                path: path.clone(),
                action,
                form_id,
                is_js_api_form,
                has_turnstile: false,
                has_live_status: false,
                has_required_consent: false,
                consent_prechecked: false,
            });
            next_active_form = Some(form_idx);
        }

        if let Some(form_idx) = next_active_form {
            let form = &mut stats.forms[form_idx];
            if classes.iter().any(|c| c == "cf-turnstile") {
                form.has_turnstile = true;
            }
            let has_status_role = attrs
                .get("role")
                .is_some_and(|r| r.eq_ignore_ascii_case("status"));
            let has_aria_live = attrs
                .get("aria-live")
                .is_some_and(|l| matches!(l.trim().to_ascii_lowercase().as_str(), "polite" | "assertive"));
            if has_status_role || has_aria_live {
                form.has_live_status = true;
            }
            if tag_lower == "input"
                && attrs
                    .get("type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("checkbox"))
                && attrs.get("name").is_some_and(|n| n == "consent")
            {
                let req = attrs
                    .get("required")
                    .is_some_and(|v| !v.eq_ignore_ascii_case("false"));
                let prechecked = attrs
                    .get("checked")
                    .is_some_and(|v| !v.eq_ignore_ascii_case("false"));
                if req {
                    form.has_required_consent = true;
                }
                if prechecked {
                    form.consent_prechecked = true;
                }
            }
        }

        if !is_safe_tag_name(tag) || is_forbidden_body_tag(&tag_lower) {
            stats.unsafe_elements.push((path.clone(), tag_lower.clone()));
        }

        for (attr_k, attr_v) in attrs {
            if let Some(pat) = contains_banned_overlay(attr_v) {
                stats.overlay_hits.push((format!("{path}@{attr_k}"), pat));
            }
            if !is_safe_tag_name(attr_k) || is_forbidden_attr(attr_k) {
                stats.unsafe_attributes.push((
                    format!("{path}@{attr_k}"),
                    attr_k.clone(),
                    "unsafe_html_attribute",
                ));
            } else if (is_url_attr(attr_k) && !is_safe_url_attr_value(attr_k, attr_v))
                || (is_url_list_attr(attr_k) && !is_safe_url_list_attr_value(attr_k, attr_v))
            {
                stats.unsafe_attributes.push((
                    format!("{path}@{attr_k}"),
                    attr_k.clone(),
                    "unsafe_url_attribute",
                ));
            }
        }
        for cls in classes {
            if let Some(pat) = contains_banned_overlay(cls) {
                stats.overlay_hits.push((format!("{path}.class"), pat));
            }
        }
        if tag_lower == "script" {
            for child in children {
                if let ExpandedNode::Text(script_text) = child
                    && let Some(pat) = contains_banned_overlay(script_text)
                {
                    stats.overlay_hits.push((path.clone(), pat));
                }
            }
        }

        if let Some(level) = heading_level(&tag_lower) {
            stats.headings.push((level, path.clone()));
        }

        if let Some(id_val) = attrs.get("id")
            && !id_val.trim().is_empty()
        {
            stats.id_attrs.insert(id_val.clone());
        }

        match tag_lower.as_str() {
            "header" => stats.header_count += 1,
            "footer" => stats.footer_count += 1,
            "main" => {
                stats.main_count += 1;
                let has_id = attrs.get("id").is_some_and(|v| v == "main");
                let has_tabindex = attrs.get("tabindex").is_some_and(|v| v == "-1");
                if has_id && has_tabindex {
                    stats.valid_main_count += 1;
                }
            }
            "a" => {
                let is_skip_class = classes.iter().any(|c| c == "skip-link");
                if let Some(href) = attrs.get("href") {
                    if is_skip_class && href == "#main" {
                        stats.has_skip_link = true;
                    }
                    stats.links.push((path.clone(), href.clone()));
                }
            }
            "label" => {
                if let Some(for_id) = attrs.get("for")
                    && !for_id.trim().is_empty()
                {
                    stats.label_for_ids.insert(for_id.clone());
                }
            }
            "input" | "select" | "textarea" if !hidden => {
                let skip_input = tag_lower == "input"
                    && attrs.get("type").is_some_and(|t| {
                        let tl = t.to_ascii_lowercase();
                        tl == "hidden" || tl == "submit" || tl == "button"
                    });
                if !skip_input {
                    let has_aria_label = attrs
                        .get("aria-label")
                        .is_some_and(|v| !v.trim().is_empty());
                    let has_aria_labelledby = attrs
                        .get("aria-labelledby")
                        .is_some_and(|v| !v.trim().is_empty());
                    let id = attrs
                        .get("id")
                        .filter(|v| !v.trim().is_empty())
                        .cloned();
                    stats.controls.push(ControlRecord {
                        tag: tag_lower.clone(),
                        id,
                        in_label: next_in_label,
                        has_aria_label,
                        has_aria_labelledby,
                        path: path.clone(),
                    });
                }
            }
            "img" if !hidden => {
                let is_decorative_role = attrs
                    .get("role")
                    .is_some_and(|r| matches!(r.trim().to_ascii_lowercase().as_str(), "presentation" | "none"));
                if !is_decorative_role && !attrs.contains_key("alt") {
                    stats.images_missing_alt.push(path.clone());
                }
            }
            _ => {}
        }

        collect_dom_stats(children, &path, hidden, next_in_label, next_active_form, stats);
    }
}

/// Run IR, contrast, font-safety, WCAG 2.2 AA, security, and plugin lint checks
/// on a [`SiteDocument`].
#[must_use]
pub fn run_diagnostics(
    doc: &SiteDocument,
    raw_input: Option<&Value>,
    registry: Option<&PluginRegistry>,
) -> Vec<CompilerDiagnostic> {
    // Expand every page body exactly once up front; the shared expansions feed
    // both the checks here and the HTML renderer during compilation (issue #13).
    let expanded_bodies: Vec<ExpandedBody> = doc
        .pages
        .iter()
        .map(|page| {
            let page_route = match &page.route {
                RoutePattern::Static { path } => path.as_str(),
                RoutePattern::Dynamic { pattern, .. } => pattern.as_str(),
            };
            expand_page_body_for_route(doc, page_route, &page.body)
        })
        .collect();
    run_diagnostics_with_expanded(doc, raw_input, registry, &expanded_bodies)
}

/// Evaluate all declared `tokens.contrast_pairs` against `tokens.colors`.
#[must_use]
pub fn evaluate_contrast_pairs(tokens: &DesignTokens) -> Vec<ContrastCheckResult> {
    tokens
        .contrast_pairs
        .iter()
        .map(|pair| {
            let floor = if is_large_or_ui_usage(pair.usage.as_deref()) {
                3.0
            } else {
                4.5
            };
            let required_ratio = if pair.min_ratio.is_finite() {
                pair.min_ratio.max(floor)
            } else {
                floor
            };
            let foreground_hex = tokens.colors.get(&pair.foreground).cloned();
            let background_hex = tokens.colors.get(&pair.background).cloned();
            let ratio = match (foreground_hex.as_deref(), background_hex.as_deref()) {
                (Some(fg), Some(bg)) => sws_css::contrast_ratio(fg, bg),
                _ => None,
            };
            let passes = pair.min_ratio.is_finite()
                && pair.min_ratio >= 3.0
                && ratio.is_some_and(|r| r >= required_ratio);
            ContrastCheckResult {
                foreground: pair.foreground.clone(),
                background: pair.background.clone(),
                foreground_hex,
                background_hex,
                ratio,
                required_ratio,
                passes,
                usage: pair.usage.clone(),
            }
        })
        .collect()
}

/// Run token-only font-stack, hex-color, contrast-pair, and contrast-coverage
/// diagnostics without expanding or compiling any HTML.
#[must_use]
pub fn check_token_diagnostics(tokens: &DesignTokens) -> Vec<CompilerDiagnostic> {
    let mut diags = Vec::new();

    // Font stack safety
    if !sws_css::is_safe_font_stack(&tokens.fonts.body) {
        diags.push(CompilerDiagnostic::error(
            "unsafe_font_stack",
            "tokens.fonts.body",
            "body font stack is empty or contains unsafe CSS tokens",
        ));
    }
    if let Some(heading) = &tokens.fonts.heading
        && !sws_css::is_safe_font_stack(heading)
    {
        diags.push(CompilerDiagnostic::error(
            "unsafe_font_stack",
            "tokens.fonts.heading",
            "heading font stack is empty or contains unsafe CSS tokens",
        ));
    }
    if let Some(mono) = &tokens.fonts.mono
        && !sws_css::is_safe_font_stack(mono)
    {
        diags.push(CompilerDiagnostic::error(
            "unsafe_font_stack",
            "tokens.fonts.mono",
            "mono font stack is empty or contains unsafe CSS tokens",
        ));
    }

    // Color hex + WCAG AA contrast ratio (>= 4.5:1)
    for (key, hex) in &tokens.colors {
        if !sws_css::is_valid_hex_color(hex) {
            diags.push(CompilerDiagnostic::error(
                "invalid_hex_color",
                format!("tokens.colors.{key}"),
                format!("color '{hex}' must be a #RRGGBB hex literal"),
            ));
        }
    }

    for (idx, pair) in tokens.contrast_pairs.iter().enumerate() {
        if !pair.min_ratio.is_finite() || pair.min_ratio < 3.0 {
            diags.push(CompilerDiagnostic::error(
                "contrast_ratio_too_low",
                format!("tokens.contrast_pairs[{idx}]"),
                format!(
                    "declared min_ratio {:.2}:1 for {}/{} must be at least 3.00:1",
                    pair.min_ratio, pair.foreground, pair.background
                ),
            ));
            continue;
        }
        let Some(fg_hex) = tokens.colors.get(&pair.foreground) else {
            continue;
        };
        let Some(bg_hex) = tokens.colors.get(&pair.background) else {
            continue;
        };
        if let Some(ratio) = sws_css::contrast_ratio(fg_hex, bg_hex) {
            let floor = if is_large_or_ui_usage(pair.usage.as_deref()) {
                3.0
            } else {
                4.5
            };
            let required = pair.min_ratio.max(floor);
            if ratio < required {
                diags.push(CompilerDiagnostic::error(
                    "contrast_ratio_too_low",
                    format!("tokens.contrast_pairs[{idx}]"),
                    format!(
                        "contrast ratio {ratio:.2}:1 for {}/{} is below required {required:.2}:1",
                        pair.foreground, pair.background
                    ),
                ));
            }
        }
    }

    // Contrast coverage: AGENTS.md §6 requires compiler-enforced WCAG contrast.
    // Zero declared `contrast_pairs` must not mean zero verification — the
    // canonical body text/background tokens (the names this crate already
    // treats as canonical: `theme_color` resolves `background`/`bg`, and the
    // hospitality pack maps its palette to `text`/`bg`) must be covered by at
    // least one declared pair.
    const TEXT_ROLE_TOKENS: [&str; 2] = ["text", "foreground"];
    const BG_ROLE_TOKENS: [&str; 2] = ["bg", "background"];
    for text_token in TEXT_ROLE_TOKENS {
        for bg_token in BG_ROLE_TOKENS {
            if !tokens.colors.contains_key(text_token) || !tokens.colors.contains_key(bg_token) {
                continue;
            }
            let covered = tokens
                .contrast_pairs
                .iter()
                .any(|pair| pair.foreground == text_token && pair.background == bg_token);
            if !covered {
                diags.push(CompilerDiagnostic::error(
                    "contrast_pair_uncovered",
                    "tokens.contrast_pairs",
                    format!(
                        "color tokens '{text_token}'/'{bg_token}' provide the body text and background but no contrast_pairs entry covers them; \
                         declare a ContrastPair so the WCAG AA ratio is verified"
                    ),
                ));
            }
        }
    }

    diags
}

/// Like [`run_diagnostics`], but reuses per-page expansions produced by the
/// caller so each page body is expanded only once per compile.
pub(crate) fn run_diagnostics_with_expanded(
    doc: &SiteDocument,
    raw_input: Option<&Value>,
    registry: Option<&PluginRegistry>,
    expanded_bodies: &[ExpandedBody],
) -> Vec<CompilerDiagnostic> {
    let mut diags = Vec::new();

    // 1. Structural IR validation
    for err in validate_ir(doc) {
        diags.push(CompilerDiagnostic::error(
            "ir_invalid",
            err.path,
            err.message,
        ));
    }

    // 2 & 3. Token-level font safety, hex colors, and WCAG AA contrast checks
    diags.extend(check_token_diagnostics(&doc.tokens));

    // 4. Global script overlay & URL safety check
    for (idx, script) in doc.scripts.iter().enumerate() {
        if let Some(pat) = contains_banned_overlay(&script.src) {
            diags.push(CompilerDiagnostic::error(
                "banned_accessibility_overlay",
                format!("scripts[{idx}].src"),
                format!("banned accessibility overlay reference '{pat}' in script src"),
            ));
        }
        if !is_safe_script_src(&script.src) {
            diags.push(CompilerDiagnostic::error(
                "unsafe_script_src",
                format!("scripts[{idx}].src"),
                format!("script src '{}' must be a relative '/...' path or valid https:// URL", script.src),
            ));
        }
    }

    // Known static page routes, redirect sources, and dynamic route prefixes for link checking (#100).
    let mut known_static_routes = BTreeSet::new();
    let mut dynamic_prefixes = Vec::new();
    for page in &doc.pages {
        match &page.route {
            RoutePattern::Static { path } => {
                known_static_routes.insert(norm_route_path(path));
            }
            RoutePattern::Dynamic { pattern, .. } => {
                if let Some(prefix) = pattern.split('{').next() {
                    dynamic_prefixes.push(norm_route_path(prefix));
                }
            }
        }
    }
    for rule in &doc.seo.redirects {
        known_static_routes.insert(norm_route_path(&rule.from));
    }
    for col_route in crate::collections::planned_collection_routes(doc) {
        known_static_routes.insert(norm_route_path(&col_route));
    }
    for (_, feed_href, _) in crate::blog::blog_feed_links_for_doc(doc) {
        known_static_routes.insert(norm_route_path(&feed_href));
    }
    if let Some(ev_cfg) = doc.events.as_ref().filter(|e| e.enabled) {
        let ev_route = ev_cfg
            .path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("/events");
        known_static_routes.insert(norm_route_path(ev_route));
    }
    if let Some(search_cfg) = doc.search.as_ref().filter(|s| s.enabled) {
        let (search_route, _) = crate::search::search_paths(search_cfg);
        known_static_routes.insert(norm_route_path(&search_route));
    }

    // 5. Per-page semantic HTML, WCAG 2.2 AA, links, SEO, and overlay checks
    for (p_idx, page) in doc.pages.iter().enumerate() {
        let page_path = format!("pages[{p_idx}]");

        // SEO diagnostics (#101): error on blank title; length guidance on indexable pages.
        if page.title.trim().is_empty() {
            diags.push(CompilerDiagnostic::error(
                "seo_missing_title",
                format!("{page_path}.title"),
                format!("page '{}' must have a non-empty <title>", page.id),
            ));
        } else if !page.is_not_found && !page.noindex {
            let effective_title = match &doc.seo.title_template {
                Some(tmpl) if tmpl.contains("%s") => tmpl.replace("%s", &page.title),
                _ => page.title.clone(),
            };
            let t_len = effective_title.trim().chars().count();
            if !(5..=70).contains(&t_len) {
                diags.push(CompilerDiagnostic::warning(
                    "seo_title_length",
                    format!("{page_path}.title"),
                    format!(
                        "rendered <title> for '{}' is {t_len} characters (recommended 5–70)",
                        page.id
                    ),
                ));
            }
            let effective_desc = page
                .description
                .as_deref()
                .or(doc.seo.default_description.as_deref())
                .map(str::trim)
                .unwrap_or("");
            if effective_desc.is_empty() {
                diags.push(CompilerDiagnostic::warning(
                    "seo_missing_description",
                    format!("{page_path}.description"),
                    format!("page '{}' has no meta description", page.id),
                ));
            } else {
                let d_len = effective_desc.chars().count();
                if !(20..=160).contains(&d_len) {
                    diags.push(CompilerDiagnostic::warning(
                        "seo_description_length",
                        format!("{page_path}.description"),
                        format!(
                            "meta description for '{}' is {d_len} characters (recommended 20–160)",
                            page.id
                        ),
                    ));
                }
            }
            if let Some(og) = &page.open_graph
                && og.image.as_deref().is_some_and(|img| !img.trim().is_empty())
                && og
                    .image_alt
                    .as_deref()
                    .is_none_or(|alt| alt.trim().is_empty())
            {
                diags.push(CompilerDiagnostic::warning(
                    "seo_og_image_missing_alt",
                    format!("{page_path}.open_graph.image_alt"),
                    format!("Open Graph image on page '{}' should include descriptive og:image:alt text", page.id),
                ));
            }
        }

        for (s_idx, script) in page.scripts.iter().enumerate() {
            if let Some(pat) = contains_banned_overlay(&script.src) {
                diags.push(CompilerDiagnostic::error(
                    "banned_accessibility_overlay",
                    format!("{page_path}.scripts[{s_idx}].src"),
                    format!("banned accessibility overlay reference '{pat}' in script src"),
                ));
            }
            if !is_safe_script_src(&script.src) {
                diags.push(CompilerDiagnostic::error(
                    "unsafe_script_src",
                    format!("{page_path}.scripts[{s_idx}].src"),
                    format!(
                        "script src '{}' must be a relative '/...' path or valid https:// URL",
                        script.src
                    ),
                ));
            }
        }

        let expanded = &expanded_bodies[p_idx];
        check_expanded_page_body(
            doc,
            page,
            &page_path,
            expanded,
            &known_static_routes,
            &dynamic_prefixes,
            &mut diags,
        );
    }

    // Site-wide sitemap diagnostics (#123)
    let has_indexable_pages = doc.pages.iter().any(|p| !p.is_not_found && !p.noindex);
    if doc.seo.sitemap_routes.is_empty() && has_indexable_pages {
        diags.push(CompilerDiagnostic::warning(
            "seo_sitemap_empty",
            "seo.sitemap_routes",
            "seo.sitemap_routes is empty while indexable pages exist; add routes to control sitemap.xml",
        ));
    } else {
        for raw_route in &doc.seo.sitemap_routes {
            let trimmed = raw_route.trim();
            if trimmed.is_empty() {
                continue;
            }
            let norm = norm_route_path(trimmed);
            let matches_static = known_static_routes.contains(&norm);
            let matches_dynamic = dynamic_prefixes
                .iter()
                .any(|p| p != "/" && (norm == *p || norm.starts_with(&format!("{p}/"))));
            if !matches_static && !matches_dynamic {
                diags.push(CompilerDiagnostic::warning(
                    "seo_sitemap_unknown_route",
                    "seo.sitemap_routes",
                    format!(
                        "sitemap route '{trimmed}' does not match any page route or redirect"
                    ),
                ));
            }
        }
    }

    // 6. Plugin lint diagnostics
    if let Some(reg) = registry {
        for pd in reg.collect_diagnostics(doc, raw_input) {
            let code = format!("plugin:{}:{}", pd.plugin_id, pd.rule);
            let msg = match pd.citation {
                Some(cit) if !cit.is_empty() => format!("{} ({cit})", pd.message),
                _ => pd.message,
            };
            let diag = match pd.severity {
                DiagnosticSeverity::Error => CompilerDiagnostic::error(code, pd.path, msg),
                DiagnosticSeverity::Warning | DiagnosticSeverity::Advisory => {
                    CompilerDiagnostic::warning(code, pd.path, msg)
                }
            };
            diags.push(diag);
        }
    }

    diags
}

/// Run the same WCAG 2.2 AA, security, form, and internal-link checks on a
/// synthesized collection page (`#106`).
pub(crate) fn check_synthesized_page_diagnostics(
    doc: &SiteDocument,
    page: &sws_ir::Page,
    page_path: &str,
    expanded: &ExpandedBody,
    diags: &mut Vec<CompilerDiagnostic>,
) {
    let mut known_static_routes = BTreeSet::new();
    let mut dynamic_prefixes = Vec::new();
    for p in &doc.pages {
        match &p.route {
            RoutePattern::Static { path } => {
                known_static_routes.insert(norm_route_path(path));
            }
            RoutePattern::Dynamic { pattern, .. } => {
                if let Some(prefix) = pattern.split('{').next() {
                    dynamic_prefixes.push(norm_route_path(prefix));
                }
            }
        }
    }
    for rule in &doc.seo.redirects {
        known_static_routes.insert(norm_route_path(&rule.from));
    }
    for col_route in crate::collections::planned_collection_routes(doc) {
        known_static_routes.insert(norm_route_path(&col_route));
    }
    for (_, feed_href, _) in crate::blog::blog_feed_links_for_doc(doc) {
        known_static_routes.insert(norm_route_path(&feed_href));
    }
    if let Some(ev_cfg) = doc.events.as_ref().filter(|e| e.enabled) {
        let ev_route = ev_cfg
            .path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("/events");
        known_static_routes.insert(norm_route_path(ev_route));
    }
    if let Some(search_cfg) = doc.search.as_ref().filter(|s| s.enabled) {
        let (search_route, _) = crate::search::search_paths(search_cfg);
        known_static_routes.insert(norm_route_path(&search_route));
    }
    check_expanded_page_body(
        doc,
        page,
        page_path,
        expanded,
        &known_static_routes,
        &dynamic_prefixes,
        diags,
    );
}

fn check_expanded_page_body(
    doc: &SiteDocument,
    page: &sws_ir::Page,
    page_path: &str,
    expanded: &ExpandedBody,
    known_static_routes: &BTreeSet<String>,
    dynamic_prefixes: &[String],
    diags: &mut Vec<CompilerDiagnostic>,
) {
        if expanded.limit_exceeded {
            diags.push(CompilerDiagnostic::error(
                "expansion_limit_exceeded",
                format!("{page_path}.body"),
                format!(
                    "page '{}' exceeded template expansion depth or node count limit",
                    page.id
                ),
            ));
        }
        // Expansion warnings (unresolved expressions, unresolvable loop
        // collections) are recorded in deterministic traversal order.
        for EvalWarning { code, message } in &expanded.warnings {
            diags.push(CompilerDiagnostic::warning(
                *code,
                format!("{page_path}.body"),
                message.clone(),
            ));
        }
        let mut stats = PageDomStats::default();
        collect_dom_stats(
            &expanded.nodes,
            &format!("{page_path}.body"),
            false,
            false,
            None,
            &mut stats,
        );

        for (hit_path, pat) in stats.overlay_hits {
            diags.push(CompilerDiagnostic::error(
                "banned_accessibility_overlay",
                hit_path,
                format!("banned accessibility overlay pattern '{pat}' detected"),
            ));
        }
        for (elem_path, tag) in stats.unsafe_elements {
            diags.push(CompilerDiagnostic::error(
                "unsafe_html_element",
                elem_path,
                format!("disallowed HTML element <{tag}> in page body"),
            ));
        }
        for (attr_path, attr_name, code) in stats.unsafe_attributes {
            let msg = if code == "unsafe_url_attribute" {
                format!("unsafe URL scheme or characters in attribute '{attr_name}'")
            } else {
                format!("disallowed HTML attribute '{attr_name}' (inline handlers/styles/srcdoc are forbidden)")
            };
            diags.push(CompilerDiagnostic::error(code, attr_path, msg));
        }

        // Dynamic pages with an empty body act as route metadata and have no rendered HTML.
        let check_page_semantics = matches!(page.route, RoutePattern::Static { .. })
            || !page.body.is_empty();
        if !check_page_semantics {
            return;
        }

        // Headings: exactly one <h1>, starts with h1, no skipped levels
        let h1_count = stats.headings.iter().filter(|(lvl, _)| *lvl == 1).count();
        if h1_count == 0 {
            diags.push(CompilerDiagnostic::error(
                "missing_h1",
                page_path,
                format!("page '{}' must contain exactly one <h1>", page.id),
            ));
        } else if h1_count > 1 {
            diags.push(CompilerDiagnostic::error(
                "multiple_h1",
                page_path,
                format!(
                    "page '{}' contains {h1_count} <h1> elements; expected exactly 1",
                    page.id
                ),
            ));
        }

        if let Some((first_lvl, first_path)) = stats.headings.first()
            && *first_lvl != 1
        {
            diags.push(CompilerDiagnostic::error(
                "first_heading_not_h1",
                first_path.clone(),
                format!("first heading on page '{}' must be <h1>, found <h{first_lvl}>", page.id),
            ));
        }

        for pair in stats.headings.windows(2) {
            let (prev_lvl, _) = &pair[0];
            let (next_lvl, next_path) = &pair[1];
            if *next_lvl > *prev_lvl && (*next_lvl - *prev_lvl) > 1 {
                diags.push(CompilerDiagnostic::error(
                    "skipped_heading_level",
                    next_path.clone(),
                    format!("heading level jumped from <h{prev_lvl}> to <h{next_lvl}>"),
                ));
            }
        }

        // Landmarks
        if stats.header_count == 0 {
            diags.push(CompilerDiagnostic::error(
                "missing_header_landmark",
                page_path,
                format!("page '{}' is missing a <header> landmark", page.id),
            ));
        }
        if stats.main_count == 0 {
            diags.push(CompilerDiagnostic::error(
                "missing_main_landmark",
                page_path,
                format!("page '{}' is missing <main id=\"main\" tabindex=\"-1\">", page.id),
            ));
        } else if stats.main_count > 1 {
            diags.push(CompilerDiagnostic::error(
                "multiple_main_landmarks",
                page_path,
                format!("page '{}' has multiple <main> landmarks", page.id),
            ));
        } else if stats.valid_main_count == 0 {
            diags.push(CompilerDiagnostic::error(
                "invalid_main_landmark",
                page_path,
                format!(
                    "<main> on page '{}' must have id=\"main\" and tabindex=\"-1\"",
                    page.id
                ),
            ));
        }
        if stats.footer_count == 0 {
            diags.push(CompilerDiagnostic::error(
                "missing_footer_landmark",
                page_path,
                format!("page '{}' is missing a <footer> landmark", page.id),
            ));
        }
        if !stats.has_skip_link {
            diags.push(CompilerDiagnostic::error(
                "missing_skip_link",
                page_path,
                format!(
                    "page '{}' is missing <a class=\"skip-link\" href=\"#main\">",
                    page.id
                ),
            ));
        }

        // Form controls outside aria-hidden="true" must have an accessible label
        for ctrl in stats.controls {
            let has_for = ctrl
                .id
                .as_deref()
                .is_some_and(|id| stats.label_for_ids.contains(id));
            if !(ctrl.in_label || ctrl.has_aria_label || ctrl.has_aria_labelledby || has_for) {
                diags.push(CompilerDiagnostic::error(
                    "unlabeled_form_control",
                    ctrl.path,
                    format!("<{}> control is missing an accessible label", ctrl.tag),
                ));
            }
        }

        // Public forms must include Turnstile, aria-live status region, and unchecked CAN-SPAM consent (#103).
        // Cart mutation forms (`/api/cart/*`) are exempted so add/update/remove work with zero JS (#132);
        // checkout (`POST /api/commerce/checkout`) still requires `.cf-turnstile`.
        for form in stats.forms {
            let is_nojs_cart = form.action.starts_with("/api/cart/");
            let is_public_api = (form.action.starts_with("/api/")
                || form.is_js_api_form
                || form.form_id.is_some())
                && !is_nojs_cart;
            if is_public_api && !form.has_turnstile {
                diags.push(CompilerDiagnostic::error(
                    "form_missing_turnstile",
                    form.path.clone(),
                    "public form is missing a mandatory .cf-turnstile verification container",
                ));
            }
            let needs_live_status = form.is_js_api_form
                || form.form_id.is_some()
                || form.action.starts_with("/api/forms/")
                || form.action == "/api/inquire"
                || form.action == "/api/newsletter";
            if needs_live_status && !form.has_live_status {
                diags.push(CompilerDiagnostic::error(
                    "form_missing_live_status",
                    form.path.clone(),
                    "form is missing an aria-live / role=\"status\" feedback region",
                ));
            }
            let is_newsletter = form.action == "/api/newsletter"
                || form
                    .form_id
                    .as_deref()
                    .and_then(|fid| doc.forms.get(fid))
                    .is_some_and(sws_ir::is_newsletter_form);
            if is_newsletter {
                if !form.has_required_consent {
                    diags.push(CompilerDiagnostic::error(
                        "newsletter_missing_consent",
                        form.path.clone(),
                        "newsletter form must include a required CAN-SPAM consent checkbox",
                    ));
                }
                if form.consent_prechecked {
                    diags.push(CompilerDiagnostic::error(
                        "newsletter_consent_prechecked",
                        form.path.clone(),
                        "CAN-SPAM requires the newsletter consent checkbox to remain unchecked by default",
                    ));
                }
            }
        }

        // Visible <img> elements must include alt (empty alt="" is allowed for decorative images).
        for img_path in stats.images_missing_alt {
            diags.push(CompilerDiagnostic::error(
                "img_missing_alt",
                img_path,
                "visible <img> must include an alt attribute (use alt=\"\" for decorative images)",
            ));
        }

        // Broken internal routes & same-page fragment links (#100).
        for (link_path, href) in stats.links {
            let trimmed = href.trim();
            if let Some(fragment) = trimmed.strip_prefix('#') {
                if !fragment.is_empty() && !stats.id_attrs.contains(fragment) {
                    diags.push(CompilerDiagnostic::warning(
                        "broken_fragment_link",
                        link_path,
                        format!("link '#{fragment}' does not match any element id on page '{}'", page.id),
                    ));
                }
                continue;
            }
            if trimmed.starts_with('/') && !trimmed.starts_with("//") {
                let norm = norm_route_path(trimmed);
                if is_non_page_asset_route(&norm) {
                    continue;
                }
                let matches_static = known_static_routes.contains(&norm);
                let matches_dynamic = dynamic_prefixes
                    .iter()
                    .any(|p| p != "/" && (norm == *p || norm.starts_with(&format!("{p}/"))));
                if !matches_static && !matches_dynamic {
                    diags.push(CompilerDiagnostic::warning(
                        "broken_internal_link",
                        link_path,
                        format!("internal link '{trimmed}' does not match any page route or redirect"),
                    ));
                }
            }
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompileOptions, compile_site};
    use serde_json::json;

    fn minimal_doc(sitemap_routes: Vec<&str>) -> SiteDocument {
        serde_json::from_value(json!({
            "schema_version": 1,
            "slug": "test-site",
            "name": "Test Site",
            "locale": "en-US",
            "base_url": "https://test-site.example",
            "tokens": {
                "colors": { "bg": "#FFFFFF", "text": "#111111" },
                "fonts": { "body": "system-ui, sans-serif" },
                "contrast_pairs": [
                    { "foreground": "text", "background": "bg", "min_ratio": 4.5, "usage": "body" }
                ]
            },
            "pages": [
                {
                    "id": "home",
                    "route": { "kind": "static", "path": "/" },
                    "title": "Test Home Page",
                    "description": "A valid meta description that is long enough for SEO checks.",
                    "body": [
                        {
                            "type": "element",
                            "tag": "a",
                            "attrs": { "href": "#main" },
                            "classes": ["skip-link"],
                            "children": [{ "type": "text", "value": "Skip to content" }]
                        },
                        {
                            "type": "element",
                            "tag": "header",
                            "children": [{ "type": "text", "value": "Site header" }]
                        },
                        {
                            "type": "element",
                            "tag": "main",
                            "attrs": { "id": "main", "tabindex": "-1" },
                            "children": [
                                {
                                    "type": "element",
                                    "tag": "h1",
                                    "children": [{ "type": "text", "value": "Welcome" }]
                                }
                            ]
                        },
                        {
                            "type": "element",
                            "tag": "footer",
                            "children": [{ "type": "text", "value": "Site footer" }]
                        }
                    ]
                }
            ],
            "seo": {
                "sitemap_routes": sitemap_routes
            }
        }))
        .expect("valid minimal SiteDocument")
    }

    #[test]
    fn emits_seo_sitemap_empty_when_indexable_pages_exist_and_sitemap_routes_empty() {
        let doc = minimal_doc(vec![]);
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compiles");
        assert!(
            compiled.diagnostics.iter().any(|d| d.code == "seo_sitemap_empty"
                && d.level == DiagnosticLevel::Warning
                && d.path == "seo.sitemap_routes"),
            "expected seo_sitemap_empty warning, got: {:?}",
            compiled.diagnostics
        );
    }

    #[test]
    fn does_not_emit_seo_sitemap_empty_when_all_pages_noindex() {
        let mut doc = minimal_doc(vec![]);
        doc.pages[0].noindex = true;
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compiles");
        assert!(
            !compiled
                .diagnostics
                .iter()
                .any(|d| d.code == "seo_sitemap_empty"),
            "did not expect seo_sitemap_empty when all pages are noindex: {:?}",
            compiled.diagnostics
        );
    }

    #[test]
    fn emits_seo_sitemap_unknown_route_for_unmatched_route_and_allows_known_or_redirect() {
        let mut doc = minimal_doc(vec!["/", "/old", "/missing"]);
        doc.seo.redirects.push(sws_ir::RedirectRule {
            from: "/old".to_string(),
            to: "/".to_string(),
            status: 301,
        });
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compiles");
        let unknown: Vec<_> = compiled
            .diagnostics
            .iter()
            .filter(|d| d.code == "seo_sitemap_unknown_route")
            .collect();
        assert_eq!(
            unknown.len(),
            1,
            "expected 1 unknown route, got: {:?}",
            compiled.diagnostics
        );
        assert_eq!(unknown[0].level, DiagnosticLevel::Warning);
        assert_eq!(unknown[0].path, "seo.sitemap_routes");
        assert!(unknown[0].message.contains("/missing"));
    }
}
