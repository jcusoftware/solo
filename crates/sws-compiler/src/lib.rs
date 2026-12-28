//! Deterministic, `wasm32`-clean HTML/CSS/SEO/security compiler with built-in
//! WCAG 2.2 AA diagnostics for Solo Website System (SWS).

pub mod analytics;
pub mod announcements;
pub mod blog;
pub mod bookings;
pub mod collections;
pub mod commerce;
pub mod consent;
pub mod diagnostics;
pub mod embeds;
pub mod escape;
pub mod events;
mod expand;
pub mod fonts;
pub mod forms;
pub mod gallery;
pub mod i18n;
pub mod jsonld;
pub mod media;
pub mod preview;
pub mod search;
pub mod social;
pub mod starters;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sws_ir::{Page, RoutePattern, ScriptRef, SiteDocument};
use sws_plugin::PluginRegistry;

pub use diagnostics::{
    CompilerDiagnostic, ContrastCheckResult, DiagnosticLevel, check_token_diagnostics,
    evaluate_contrast_pairs,
};
pub use escape::{esc_html, esc_json_ld};

/// Default progressive-enhancement client script embedded in the compiler crate.
pub const DEFAULT_FORMS_JS: &str = include_str!("forms.js");

/// Cookieless, PII-free conversion batcher script embedded in the compiler crate (`#121`).
pub const DEFAULT_CONVERSIONS_JS: &str = include_str!("conversions.js");

/// Compilation options for [`compile_site`] and [`compile_from_json`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompileOptions {
    pub html_css_budget_bytes: usize,
    pub forms_js_source: Option<String>,
    pub include_headers_file: bool,
    /// Extra deterministic static files to emit verbatim (e.g. a pack's client
    /// script or runtime config marker). Paths follow the same collision rules
    /// as reserved files; inserted after reserved files.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_files: BTreeMap<String, String>,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            html_css_budget_bytes: 50 * 1024,
            forms_js_source: None,
            include_headers_file: true,
            extra_files: BTreeMap::new(),
        }
    }
}

/// Deterministic output bundle produced by [`compile_site`] or [`compile_from_json`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledSite {
    pub files: BTreeMap<String, String>,
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub index_html_bytes: usize,
    pub styles_css_bytes: usize,
}

/// Fatal compilation error returned when error-level diagnostics or invalid CSS/JSON occur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompileError {
    pub message: String,
    pub diagnostics: Vec<CompilerDiagnostic>,
}

impl CompileError {
    #[must_use]
    pub fn new(message: impl Into<String>, diagnostics: Vec<CompilerDiagnostic>) -> Self {
        Self {
            message: message.into(),
            diagnostics,
        }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for CompileError {}

/// Run all compile-time WCAG 2.2 AA, security, IR, contrast, and plugin diagnostics.
#[must_use]
pub fn check_site_diagnostics(
    doc: &SiteDocument,
    raw_input: Option<&Value>,
    registry: Option<&PluginRegistry>,
    _options: &CompileOptions,
) -> Vec<CompilerDiagnostic> {
    diagnostics::run_diagnostics(doc, raw_input, registry)
}

/// Compile a validated [`SiteDocument`] into deterministic static site files.
pub fn compile_site(
    doc: &SiteDocument,
    registry: Option<&PluginRegistry>,
    options: &CompileOptions,
) -> Result<CompiledSite, CompileError> {
    compile_site_internal(doc, None, registry, options)
}

/// Compile a pre-parsed [`SiteDocument`] along with the original raw JSON value for plugin lint.
pub fn compile_site_with_raw(
    doc: &SiteDocument,
    raw_input: Option<&Value>,
    registry: Option<&PluginRegistry>,
    options: &CompileOptions,
) -> Result<CompiledSite, CompileError> {
    compile_site_internal(doc, raw_input, registry, options)
}

/// Parse raw JSON (either an IR [`SiteDocument`] or plugin-specific manifest),
/// apply registered plugins, and compile to static files.
pub fn compile_from_json(
    input_json: &str,
    registry: &PluginRegistry,
    options: &CompileOptions,
) -> Result<CompiledSite, CompileError> {
    let val: Value = serde_json::from_str(input_json).map_err(|e| {
        CompileError::new(format!("invalid JSON input: {e}"), Vec::new())
    })?;

    let is_ir_doc = val.is_object()
        && val.get("pages").and_then(Value::as_array).is_some()
        && val.get("slug").is_some();
    if is_ir_doc {
        // Deserialize straight from the input string instead of deep-cloning
        // the parsed `Value` (issue #13); the `Value` stays alive unchanged as
        // the plugin-lint `raw_input`.
        let mut doc: SiteDocument = serde_json::from_str(input_json).map_err(|e| {
            CompileError::new(format!("invalid SiteDocument JSON: {e}"), Vec::new())
        })?;
        // Apply plugin contributions and IR transforms before expansion and
        // rendering so contributed components are renderable (issue #18).
        registry
            .apply_to_document(&mut doc)
            .map_err(|e| CompileError::new(e.to_string(), Vec::new()))?;
        return compile_site_internal(&doc, Some(&val), Some(registry), options);
    }

    let mut doc = registry
        .transform_input_with(None, &val)
        .map_err(|e| CompileError::new(e.to_string(), Vec::new()))?;
    registry
        .apply_to_document(&mut doc)
        .map_err(|e| CompileError::new(e.to_string(), Vec::new()))?;

    compile_site_internal(&doc, Some(&val), Some(registry), options)
}

fn compile_site_internal(
    doc: &SiteDocument,
    raw_input: Option<&Value>,
    registry: Option<&PluginRegistry>,
    options: &CompileOptions,
) -> Result<CompiledSite, CompileError> {
    // Expand each page body exactly once; the single `ExpandedBody` per page
    // feeds both the diagnostics pass and the HTML renderer (issue #13).
    let expanded_bodies: Vec<expand::ExpandedBody> = doc
        .pages
        .iter()
        .map(|page| {
            let page_route = match &page.route {
                RoutePattern::Static { path } => path.as_str(),
                RoutePattern::Dynamic { pattern, .. } => pattern.as_str(),
            };
            expand::expand_page_body_for_route(doc, page_route, &page.body)
        })
        .collect();
    let mut diagnostics = diagnostics::run_diagnostics_with_expanded(
        doc,
        raw_input,
        registry,
        &expanded_bodies,
    );
    let mut col_bundle = collections::plan_collections_bundle(doc);
    let mut planned_collections = col_bundle.pages;
    diagnostics.append(&mut col_bundle.diagnostics);
    diagnostics.append(&mut i18n::missing_translation_diagnostics(doc));
    let localized_pages = i18n::plan_localized_pages(doc);

    if let Some(bk_cfg) = doc.bookings.as_ref().filter(|b| b.enabled) {
        let bk_route = bk_cfg
            .path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("/book");
        let already_defined = doc.pages.iter().any(|p| match &p.route {
            RoutePattern::Static { path } => {
                collections::normalize_route(path) == collections::normalize_route(bk_route)
            }
            RoutePattern::Dynamic { .. } => false,
        }) || planned_collections.iter().any(|cp| match &cp.page.route {
            RoutePattern::Static { path } => {
                collections::normalize_route(path) == collections::normalize_route(bk_route)
            }
            RoutePattern::Dynamic { .. } => false,
        });
        if !already_defined {
            let bk_page = bookings::build_static_bookings_page(doc, bk_cfg);
            let bk_expanded = expand::expand_page_body_for_route(doc, bk_route, &bk_page.body);
            planned_collections.push(collections::PlannedCollectionPage {
                page: bk_page,
                expanded: bk_expanded,
                diag_path: "bookings".to_string(),
            });
        }
    }
    if let Some(ev_cfg) = doc.events.as_ref().filter(|e| e.enabled) {
        let ev_route = ev_cfg
            .path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("/events");
        let already_defined = doc.pages.iter().any(|p| match &p.route {
            RoutePattern::Static { path } => {
                collections::normalize_route(path) == collections::normalize_route(ev_route)
            }
            RoutePattern::Dynamic { .. } => false,
        }) || planned_collections.iter().any(|cp| match &cp.page.route {
            RoutePattern::Static { path } => {
                collections::normalize_route(path) == collections::normalize_route(ev_route)
            }
            RoutePattern::Dynamic { .. } => false,
        });
        if !already_defined {
            let ev_page = events::build_static_events_page(doc, ev_cfg);
            let ev_expanded = expand::expand_page_body_for_route(doc, ev_route, &ev_page.body);
            planned_collections.push(collections::PlannedCollectionPage {
                page: ev_page,
                expanded: ev_expanded,
                diag_path: "events".to_string(),
            });
        }
    }
    let mut search_index_json: Option<(String, String)> = None;
    if let Some(search_cfg) = doc.search.as_ref().filter(|s| s.enabled) {
        let (search_route, index_path) = search::search_paths(search_cfg);
        let page_refs: Vec<(&Page, &expand::ExpandedBody)> = doc
            .pages
            .iter()
            .zip(expanded_bodies.iter())
            .collect();
        match search::build_search_index(doc, search_cfg, &page_refs, &planned_collections) {
            Ok((json_str, directory)) => {
                search_index_json = Some((index_path, json_str));
                if !search::has_custom_search_page(doc, &search_route) {
                    planned_collections.push(search::build_search_page(
                        doc,
                        search_cfg,
                        &directory,
                    ));
                }
            }
            Err(diag) => diagnostics.push(diag),
        }
    }
    for cp in &planned_collections {
        diagnostics::check_synthesized_page_diagnostics(
            doc,
            &cp.page,
            &cp.diag_path,
            &cp.expanded,
            &mut diagnostics,
        );
    }
    if let Some(first_err) = diagnostics
        .iter()
        .find(|d| d.level == DiagnosticLevel::Error)
    {
        return Err(CompileError::new(
            format!("compilation failed: [{}] {}", first_err.code, first_err.message),
            diagnostics,
        ));
    }

    let mut styles_css = emit_stylesheet(doc).map_err(|err_msg| {
        let diag = CompilerDiagnostic {
            level: DiagnosticLevel::Error,
            code: "invalid_css".to_string(),
            path: "styles".to_string(),
            message: err_msg.clone(),
        };
        diagnostics.push(diag);
        CompileError::new(err_msg, diagnostics.clone())
    })?;
    if !doc.locales.is_empty() || !localized_pages.is_empty() {
        styles_css.push_str(i18n::LOCALE_SWITCHER_CSS);
    }
    if consent::is_consent_active(doc.consent.as_ref()) {
        styles_css.push_str(consent::CONSENT_CSS);
    }
    if announcements::is_announcements_active(doc.announcement.as_ref(), doc.popup.as_ref()) {
        styles_css.push_str(announcements::ANNOUNCEMENTS_CSS);
    }
    if social::render_social_links(&doc.social_links).is_some() {
        styles_css.push_str(social::SOCIAL_CSS);
    }
    if commerce::has_commerce(doc) {
        styles_css.push_str(commerce::COMMERCE_CSS);
    }
    if doc.bookings.as_ref().is_some_and(|b| b.enabled) {
        // Ensure booking styles are appended when using synthesized booking page.
        let bk_doc = SiteDocument {
            styles: bookings::booking_style_rules(),
            ..SiteDocument::default()
        };
        if let Ok(bk_css) = emit_stylesheet(&bk_doc) {
            styles_css.push('\n');
            styles_css.push_str(&bk_css);
        }
    }

    let mut files = BTreeMap::new();
    // Tracks lowercased output paths so case-insensitive filesystems
    // (macOS APFS, Windows NTFS) cannot silently overwrite one page with
    // another (e.g. `About/index.html` vs `about/index.html`).
    let mut lowercased_paths: BTreeMap<String, String> = BTreeMap::new();
    let mut needs_forms_js = doc.scripts.iter().any(|s| s.src == "/js/forms.js");
    let mut needs_embeds_js = doc.scripts.iter().any(|s| s.src == embeds::EMBEDS_JS_SRC);
    let mut needs_gallery_js = doc
        .scripts
        .iter()
        .any(|s| s.src == gallery::GALLERY_LIGHTBOX_JS_SRC);
    let mut needs_search_js = doc.scripts.iter().any(|s| s.src == search::SEARCH_JS_SRC);
    let mut needs_comments_js = doc.scripts.iter().any(|s| s.src == blog::COMMENTS_JS_SRC);

    for (p_idx, page) in doc.pages.iter().enumerate() {
        let Some(out_path) = output_path_for_page(page) else {
            continue;
        };
        if page.scripts.iter().any(|s| s.src == "/js/forms.js")
            || expanded_bodies[p_idx].has_generated_form
        {
            needs_forms_js = true;
        }
        if page.scripts.iter().any(|s| s.src == embeds::EMBEDS_JS_SRC)
            || expanded_bodies[p_idx].has_embed
        {
            needs_embeds_js = true;
        }
        if page
            .scripts
            .iter()
            .any(|s| s.src == gallery::GALLERY_LIGHTBOX_JS_SRC)
        {
            needs_gallery_js = true;
        }
        if page.scripts.iter().any(|s| s.src == search::SEARCH_JS_SRC) {
            needs_search_js = true;
        }
        if files.contains_key(&out_path) {
            let msg = format!("duplicate compiled output path '{out_path}' for page '{}'", page.id);
            diagnostics.push(CompilerDiagnostic::error(
                "output_path_collision",
                out_path,
                msg.clone(),
            ));
            return Err(CompileError::new(msg, diagnostics));
        }
        let lowercased = out_path.to_ascii_lowercase();
        if let Some(previous) = lowercased_paths.get(&lowercased) {
            let msg = format!(
                "output paths '{previous}' and '{out_path}' differ only by case and collide on case-insensitive filesystems; rename one route or use a single casing"
            );
            diagnostics.push(CompilerDiagnostic::error(
                "output_path_collision",
                out_path.clone(),
                msg.clone(),
            ));
            return Err(CompileError::new(msg, diagnostics));
        }
        lowercased_paths.insert(lowercased, out_path.clone());
        let html = render_page_html(doc, page, &expanded_bodies[p_idx]);
        files.insert(out_path, html);
    }

    for lp in &localized_pages {
        let Some(out_path) = output_path_for_page(&lp.page) else {
            continue;
        };
        if lp.page.scripts.iter().any(|s| s.src == "/js/forms.js")
            || lp.expanded.has_generated_form
        {
            needs_forms_js = true;
        }
        if lp.page.scripts.iter().any(|s| s.src == embeds::EMBEDS_JS_SRC)
            || lp.expanded.has_embed
        {
            needs_embeds_js = true;
        }
        if lp
            .page
            .scripts
            .iter()
            .any(|s| s.src == gallery::GALLERY_LIGHTBOX_JS_SRC)
        {
            needs_gallery_js = true;
        }
        if lp.page.scripts.iter().any(|s| s.src == search::SEARCH_JS_SRC) {
            needs_search_js = true;
        }
        if files.contains_key(&out_path) {
            let msg = format!(
                "duplicate compiled output path '{out_path}' for localized page '{}'",
                lp.page.id
            );
            diagnostics.push(CompilerDiagnostic::error(
                "output_path_collision",
                out_path,
                msg.clone(),
            ));
            return Err(CompileError::new(msg, diagnostics));
        }
        let lowercased = out_path.to_ascii_lowercase();
        if let Some(previous) = lowercased_paths.get(&lowercased) {
            let msg = format!(
                "output paths '{previous}' and '{out_path}' differ only by case and collide on case-insensitive filesystems; rename one route or use a single casing"
            );
            diagnostics.push(CompilerDiagnostic::error(
                "output_path_collision",
                out_path.clone(),
                msg.clone(),
            ));
            return Err(CompileError::new(msg, diagnostics));
        }
        lowercased_paths.insert(lowercased, out_path.clone());
        let default_route = lp
            .alternates
            .first()
            .and_then(|(_, abs)| abs.strip_prefix(doc.base_url.trim_end_matches('/')))
            .unwrap_or("/");
        let html = render_page_html_with_locale(
            doc,
            &lp.page,
            &lp.expanded,
            Some(LocaleRenderContext {
                active_locale: &lp.locale,
                alternates: &lp.alternates,
                default_route,
            }),
        );
        files.insert(out_path, html);
    }

    for cp in &planned_collections {
        let Some(out_path) = output_path_for_page(&cp.page) else {
            continue;
        };
        if cp.page.scripts.iter().any(|s| s.src == "/js/forms.js")
            || cp.expanded.has_generated_form
        {
            needs_forms_js = true;
        }
        if cp.page.scripts.iter().any(|s| s.src == embeds::EMBEDS_JS_SRC)
            || cp.expanded.has_embed
        {
            needs_embeds_js = true;
        }
        if cp
            .page
            .scripts
            .iter()
            .any(|s| s.src == gallery::GALLERY_LIGHTBOX_JS_SRC)
        {
            needs_gallery_js = true;
        }
        if cp.page.scripts.iter().any(|s| s.src == search::SEARCH_JS_SRC) {
            needs_search_js = true;
        }
        if cp.page.scripts.iter().any(|s| s.src == blog::COMMENTS_JS_SRC) {
            needs_comments_js = true;
        }
        lowercased_paths.insert(out_path.to_ascii_lowercase(), out_path.clone());
        let html = render_page_html(doc, &cp.page, &cp.expanded);
        files.insert(out_path, html);
        if cp.page.open_graph.as_ref().is_some_and(|og| {
            og.generate_card
                && og
                    .image
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(str::is_empty)
        }) {
            let og_path = social::og_card_rel_path(&cp.page.id);
            files.entry(og_path).or_insert_with(|| {
                let og_ref = cp.page.open_graph.as_ref();
                let og_title = og_ref
                    .and_then(|o| o.title.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&cp.page.title);
                let og_desc = og_ref
                    .and_then(|o| o.description.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        cp.page
                            .description
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                    });
                let accent = doc.tokens.colors.get("accent").map(String::as_str);
                social::render_og_card_svg(&doc.name, og_title, og_desc, accent)
            });
        }
    }

    let index_html_bytes = files.get("index.html").map_or(0, String::len);
    let styles_css_bytes = styles_css.len();

    for (rel_path, html) in &files {
        if !rel_path.ends_with(".html") {
            continue;
        }
        let page_total = html.len() + styles_css_bytes;
        if page_total > options.html_css_budget_bytes {
            let msg = format!(
                "{rel_path} ({} B) + styles.css ({styles_css_bytes} B) = {page_total} B exceeds {} B budget",
                html.len(),
                options.html_css_budget_bytes
            );
            diagnostics.push(CompilerDiagnostic {
                level: DiagnosticLevel::Error,
                code: "budget_exceeded".to_string(),
                path: rel_path.clone(),
                message: msg.clone(),
            });
            return Err(CompileError::new(msg, diagnostics));
        }
    }

    let mut reserved_files: Vec<(&str, String)> = vec![
        ("styles.css", styles_css),
        ("robots.txt", render_robots_txt(doc)),
        ("sitemap.xml", render_sitemap_xml(doc)),
    ];
    if let Some(redirects_txt) = render_redirects_file(doc) {
        reserved_files.push(("_redirects", redirects_txt));
    }
    if needs_forms_js {
        let js = options
            .forms_js_source
            .as_deref()
            .unwrap_or(DEFAULT_FORMS_JS)
            .to_string();
        reserved_files.push(("js/forms.js", js));
    }
    if needs_embeds_js {
        reserved_files.push(("js/embeds.js", embeds::EMBEDS_JS.to_string()));
    }
    if needs_gallery_js {
        reserved_files.push((
            "js/gallery-lightbox.js",
            gallery::GALLERY_LIGHTBOX_JS.to_string(),
        ));
    }
    if needs_search_js {
        reserved_files.push(("js/search.js", search::SEARCH_JS.to_string()));
    }
    if needs_comments_js {
        reserved_files.push(("js/comments.js", blog::COMMENTS_JS.to_string()));
    }
    if consent::is_consent_active(doc.consent.as_ref()) {
        reserved_files.push(("js/consent.js", consent::CONSENT_JS.to_string()));
    }
    if announcements::is_announcements_active(doc.announcement.as_ref(), doc.popup.as_ref()) {
        reserved_files.push((
            "js/announcements.js",
            announcements::ANNOUNCEMENTS_JS.to_string(),
        ));
    }
    if doc.analytics.as_ref().is_some_and(|a| a.track_conversions) {
        reserved_files.push(("js/conversions.js", DEFAULT_CONVERSIONS_JS.to_string()));
    }
    if options.include_headers_file {
        reserved_files.push(("_headers", sws_security::headers::render_headers_file()));
    }

    for (reserved_path, content) in &reserved_files {
        if files.contains_key(*reserved_path) {
            let msg = format!("page output collides with reserved file '{reserved_path}'");
            diagnostics.push(CompilerDiagnostic::error(
                "output_path_collision",
                (*reserved_path).to_string(),
                msg.clone(),
            ));
            return Err(CompileError::new(msg, diagnostics));
        }
        files.insert((*reserved_path).to_string(), content.clone());
    }

    // Pack/build-provided extra files (e.g. `events-config.json`,
    // `js/events-client.js`) follow the same collision rules as reserved
    // files so page output can never be shadowed silently.
    for (path, content) in &options.extra_files {
        if files.contains_key(path) || reserved_files.iter().any(|(p, _)| *p == path.as_str()) {
            let msg = format!("extra file collides with generated output '{path}'");
            diagnostics.push(CompilerDiagnostic::error(
                "output_path_collision",
                path.clone(),
                msg.clone(),
            ));
            return Err(CompileError::new(msg, diagnostics));
        }
        files.insert(path.clone(), content.clone());
    }

    for (path, content) in col_bundle.extra_files {
        files.insert(path, content);
    }
    if let Some((index_path, json_str)) = search_index_json {
        files.insert(index_path, json_str);
    }

    if let Some(ev_cfg) = doc.events.as_ref().filter(|e| e.enabled)
        && let Some(ev_files) = events::events_extra_files(&doc.slug, ev_cfg)
    {
        for (path, content) in ev_files {
            files.entry(path).or_insert(content);
        }
    }
    if let Some(bk_cfg) = doc.bookings.as_ref().filter(|b| b.enabled)
        && let Some(bk_files) = bookings::bookings_extra_files(&doc.slug, bk_cfg)
    {
        for (path, content) in bk_files {
            files.entry(path).or_insert(content);
        }
    }

    // Ensure no emitted file path is also a directory prefix of another emitted path
    // (e.g. `_headers` vs `_headers/index.html` or `index.html` vs `index.html/index.html`).
    let all_paths: Vec<String> = files.keys().cloned().collect();
    for path in &all_paths {
        let prefix = format!("{path}/");
        if let Some(conflict) = all_paths.iter().find(|other| other.starts_with(&prefix)) {
            let msg = format!(
                "output path '{conflict}' collides with file path '{path}' (file/directory conflict)"
            );
            diagnostics.push(CompilerDiagnostic::error(
                "output_path_collision",
                conflict.clone(),
                msg.clone(),
            ));
            return Err(CompileError::new(msg, diagnostics));
        }
    }

    Ok(CompiledSite {
        files,
        diagnostics,
        index_html_bytes,
        styles_css_bytes,
    })
}

fn emit_stylesheet(doc: &SiteDocument) -> Result<String, String> {
    let mut sheet = sws_css::Stylesheet::new();
    preview::populate_base_rules(&mut sheet, doc);
    fonts::populate_font_faces(&mut sheet, &doc.tokens.fonts);
    preview::populate_token_vars(&mut sheet, &doc.tokens);
    sheet.emit().map_err(|e| format!("CSS emit error: {e}"))
}

fn output_path_for_page(page: &Page) -> Option<String> {
    if page.is_not_found {
        return Some("404.html".to_string());
    }
    match &page.route {
        RoutePattern::Static { path } => {
            if !sws_ir::is_valid_static_route(path) {
                return None;
            }
            let trimmed = path.trim_matches('/');
            if trimmed.is_empty() {
                Some("index.html".to_string())
            } else if trimmed == "404" || trimmed == "404.html" {
                Some("404.html".to_string())
            } else {
                Some(format!("{trimmed}/index.html"))
            }
        }
        RoutePattern::Dynamic { .. } => None,
    }
}

struct LocaleRenderContext<'a> {
    active_locale: &'a str,
    alternates: &'a [(String, String)],
    default_route: &'a str,
}

fn render_page_html(doc: &SiteDocument, page: &Page, expanded: &expand::ExpandedBody) -> String {
    let alternates = i18n::hreflang_links_for_page(doc, page);
    if alternates.is_empty() {
        render_page_html_with_locale(doc, page, expanded, None)
    } else {
        let default_code = i18n::default_locale_code(doc);
        let default_route = match &page.route {
            RoutePattern::Static { path } => path.as_str(),
            RoutePattern::Dynamic { pattern, .. } => pattern.as_str(),
        };
        render_page_html_with_locale(
            doc,
            page,
            expanded,
            Some(LocaleRenderContext {
                active_locale: &default_code,
                alternates: &alternates,
                default_route,
            }),
        )
    }
}

fn render_page_html_with_locale(
    doc: &SiteDocument,
    page: &Page,
    expanded: &expand::ExpandedBody,
    locale_ctx: Option<LocaleRenderContext<'_>>,
) -> String {
    let default_lang = doc
        .locale
        .split('-')
        .next()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("en");
    let lang = locale_ctx.as_ref().map(|c| c.active_locale).unwrap_or(default_lang);

    let effective_title = match &doc.seo.title_template {
        Some(tmpl) if !page.is_not_found && tmpl.contains("%s") => {
            tmpl.replace("%s", &page.title)
        }
        _ => page.title.clone(),
    };

    let description = page
        .description
        .as_deref()
        .or(doc.seo.default_description.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let theme_color = doc
        .tokens
        .colors
        .get("background")
        .or_else(|| doc.tokens.colors.get("bg"))
        .map(String::as_str);

    let mut merged_scripts: Vec<ScriptRef> = Vec::new();
    let mut seen_srcs: BTreeSet<String> = BTreeSet::new();
    for s in doc.scripts.iter().chain(page.scripts.iter()) {
        if seen_srcs.insert(s.src.clone()) {
            merged_scripts.push(s.clone());
        }
    }
    if expanded.has_generated_form {
        if seen_srcs.insert(forms::FORMS_JS_SRC.to_string()) {
            merged_scripts.push(ScriptRef {
                src: forms::FORMS_JS_SRC.to_string(),
                async_load: false,
                defer: true,
            });
        }
        if seen_srcs.insert(forms::TURNSTILE_SCRIPT_SRC.to_string()) {
            merged_scripts.push(ScriptRef {
                src: forms::TURNSTILE_SCRIPT_SRC.to_string(),
                async_load: true,
                defer: true,
            });
        }
    }
    if expanded.has_embed && seen_srcs.insert(embeds::EMBEDS_JS_SRC.to_string()) {
        merged_scripts.push(ScriptRef {
            src: embeds::EMBEDS_JS_SRC.to_string(),
            async_load: false,
            defer: true,
        });
    }

    let mut out = String::new();
    let _ = writeln!(out, "<!doctype html>");
    let _ = writeln!(out, "<html lang=\"{}\">", esc_html(lang));
    let _ = writeln!(out, "<head>");
    let _ = writeln!(out, "<meta charset=\"utf-8\">");
    let _ = writeln!(
        out,
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
    );
    let _ = writeln!(out, "<title>{}</title>", esc_html(&effective_title));

    if let Some(desc) = description {
        let _ = writeln!(
            out,
            "<meta name=\"description\" content=\"{}\">",
            esc_html(desc)
        );
    }
    if page.noindex || page.is_not_found {
        let _ = writeln!(out, "<meta name=\"robots\" content=\"noindex\">");
    }
    if let Some(tc) = theme_color {
        let _ = writeln!(
            out,
            "<meta name=\"theme-color\" content=\"{}\">",
            esc_html(tc)
        );
    }
    if let Some(canonical) = &page.canonical
        && !canonical.trim().is_empty()
        && sws_ir::is_valid_https_url(canonical)
    {
        let _ = writeln!(
            out,
            "<link rel=\"canonical\" href=\"{}\">",
            esc_html(canonical)
        );
    }

    // Open Graph & Twitter Card metadata (#101)
    if !page.is_not_found || page.open_graph.is_some() {
        let og = page.open_graph.as_ref();
        let og_title = og
            .and_then(|o| o.title.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&effective_title);
        let og_desc = og
            .and_then(|o| o.description.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(description);
        let og_type = og
            .and_then(|o| o.og_type.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("website");
        let base_trimmed = doc.base_url.trim_end_matches('/');
        let fallback_url = match &page.route {
            RoutePattern::Static { path } => format!("{base_trimmed}{path}"),
            RoutePattern::Dynamic { pattern, .. } => format!("{base_trimmed}{pattern}"),
        };
        let og_url = page
            .canonical
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && sws_ir::is_valid_https_url(s))
            .unwrap_or(&fallback_url);
        let og_image_raw = og
            .and_then(|o| o.image.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let resolved_og_image = og_image_raw
            .and_then(|raw| {
                if let Some(media_id) = raw.strip_prefix("media:") {
                    doc.media.get(media_id).map(|asset| {
                        if matches!(asset.content_type.as_str(), "image/gif" | "image/avif") {
                            // GIF/AVIF pass through untouched: no -Nw variant files are ever
                            // written (sws-cli skips variant generation for them), so og:image
                            // must point at the original src, mirroring the guard in expand.rs.
                            format!(
                                "{base_trimmed}/{}",
                                asset.src.trim().trim_start_matches('/')
                            )
                        } else {
                            let (eff_w, _) = media::effective_dimensions(asset);
                            let widths = media::planned_variant_widths(eff_w);
                            let default_w = widths.last().copied().unwrap_or(eff_w);
                            format!("{base_trimmed}{}", media::variant_path(asset, default_w))
                        }
                    })
                } else if raw.starts_with('/') {
                    Some(format!("{base_trimmed}{raw}"))
                } else if sws_ir::is_valid_https_url(raw) {
                    Some(raw.to_string())
                } else {
                    None
                }
            })
            .or_else(|| {
                if og.is_some_and(|o| o.generate_card) {
                    Some(social::og_card_url(&doc.base_url, &page.id))
                } else {
                    None
                }
            });
        let og_image_alt = og
            .and_then(|o| o.image_alt.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                og_image_raw
                    .and_then(|r| r.strip_prefix("media:"))
                    .and_then(|id| doc.media.get(id))
                    .map(|a| a.alt.trim())
                    .filter(|s| !s.is_empty())
            });
        let twitter_card = og
            .and_then(|o| o.twitter_card.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(if resolved_og_image.is_some() {
                "summary_large_image"
            } else {
                "summary"
            });

        let _ = writeln!(
            out,
            "<meta property=\"og:title\" content=\"{}\">",
            esc_html(og_title)
        );
        if let Some(od) = og_desc {
            let _ = writeln!(
                out,
                "<meta property=\"og:description\" content=\"{}\">",
                esc_html(od)
            );
        }
        let _ = writeln!(
            out,
            "<meta property=\"og:type\" content=\"{}\">",
            esc_html(og_type)
        );
        let _ = writeln!(
            out,
            "<meta property=\"og:url\" content=\"{}\">",
            esc_html(og_url)
        );
        let _ = writeln!(
            out,
            "<meta property=\"og:site_name\" content=\"{}\">",
            esc_html(&doc.name)
        );
        for (feed_title, feed_href, feed_mime) in blog::blog_feed_links_for_doc(doc) {
            let _ = writeln!(
                out,
                "<link rel=\"alternate\" type=\"{}\" title=\"{}\" href=\"{}\">",
                esc_html(feed_mime),
                esc_html(&feed_title),
                esc_html(&feed_href)
            );
        }
        let _ = writeln!(
            out,
            "<meta name=\"twitter:card\" content=\"{}\">",
            esc_html(twitter_card)
        );
        if let Some(img_url) = &resolved_og_image {
            let _ = writeln!(
                out,
                "<meta property=\"og:image\" content=\"{}\">",
                esc_html(img_url)
            );
            if let Some(alt) = og_image_alt {
                let _ = writeln!(
                    out,
                    "<meta property=\"og:image:alt\" content=\"{}\">",
                    esc_html(alt)
                );
            }
            let _ = writeln!(
                out,
                "<meta name=\"twitter:image\" content=\"{}\">",
                esc_html(img_url)
            );
        }
    }
    let _ = writeln!(out, "<link rel=\"icon\" href=\"data:,\">");
    if let Some(ctx) = &locale_ctx {
        for (hreflang, href) in ctx.alternates {
            let _ = writeln!(
                out,
                "<link rel=\"alternate\" hreflang=\"{}\" href=\"{}\">",
                esc_html(hreflang),
                esc_html(href)
            );
        }
    }
    for (_, face) in fonts::resolve_used_font_faces(&doc.tokens.fonts) {
        let _ = writeln!(
            out,
            "<link rel=\"preload\" href=\"{}\" as=\"font\" type=\"font/woff2\" crossorigin>",
            esc_html(face.path)
        );
    }
    let _ = writeln!(out, "<link rel=\"stylesheet\" href=\"/styles.css\">");

    for ld in &page.json_ld {
        let _ = writeln!(
            out,
            "<script type=\"application/ld+json\">{}</script>",
            esc_json_ld(&ld.data)
        );
    }
    if let Some(faq_items) = doc.faqs.get(&page.id)
        && let Some(faq_ld) = jsonld::build_faq_json_ld(faq_items)
    {
        let _ = writeln!(
            out,
            "<script type=\"application/ld+json\">{}</script>",
            esc_json_ld(&faq_ld.data)
        );
    }

    for s in &merged_scripts {
        if !expand::is_safe_script_src(&s.src) {
            continue;
        }
        let async_attr = if s.async_load { " async" } else { "" };
        let defer_attr = if s.defer { " defer" } else { "" };
        let _ = writeln!(
            out,
            "<script src=\"{}\"{async_attr}{defer_attr}></script>",
            esc_html(&s.src)
        );
    }

    if let Some(beacon_tag) = analytics::render_analytics_script(doc.analytics.as_ref()) {
        let _ = writeln!(out, "{beacon_tag}");
    }
    if doc.analytics.as_ref().is_some_and(|a| a.track_conversions) {
        let _ = writeln!(out, "<script src=\"/js/conversions.js\" defer></script>");
    }
    if let Some(ann_script) =
        announcements::render_announcements_script_tag(doc.announcement.as_ref(), doc.popup.as_ref())
    {
        out.push_str(&ann_script);
    }

    let _ = writeln!(out, "</head>");
    let _ = writeln!(out, "<body>");
    if doc
        .announcement
        .as_ref()
        .is_some_and(|a| a.position == sws_ir::AnnouncementPosition::Top)
        && let Some(ann_html) = announcements::render_announcement_bar_html(doc.announcement.as_ref())
    {
        out.push_str(&ann_html);
    }
    if let Some(ctx) = &locale_ctx {
        out.push_str(&i18n::render_locale_switcher_html(
            doc,
            page,
            ctx.default_route,
            ctx.active_locale,
        ));
    }

    // The page body was expanded once in `compile_site_internal` and shared
    // with the diagnostics pass; render it without re-expanding (issue #13).
    let mut body_html = expand::render_expanded_html(&expanded.nodes);
    if let Some(faq_items) = doc.faqs.get(&page.id)
        && !faq_items.is_empty()
    {
        let faq_html = jsonld::render_faq_section_html(faq_items);
        if let Some(main_end) = body_html.rfind("</main>") {
            body_html.insert_str(main_end, &faq_html);
        } else {
            body_html.push_str(&faq_html);
        }
    }
    out.push_str(&body_html);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    if let Some(social_html) = social::render_social_links(&doc.social_links) {
        if let Some(footer_end) = out.rfind("</footer>") {
            out.insert_str(footer_end, &social_html);
        } else {
            out.push_str(&social_html);
        }
    }
    if let Some(popup_html) = announcements::render_popup_html(doc.popup.as_ref()) {
        out.push_str(&popup_html);
    }
    if doc
        .announcement
        .as_ref()
        .is_some_and(|a| a.position == sws_ir::AnnouncementPosition::Bottom)
        && let Some(ann_html) = announcements::render_announcement_bar_html(doc.announcement.as_ref())
    {
        out.push_str(&ann_html);
    }
    if let Some(consent_html) = consent::render_consent_banner_html(doc.consent.as_ref()) {
        out.push_str(&consent_html);
    }

    let _ = writeln!(out, "</body>");
    let _ = writeln!(out, "</html>");
    out
}

fn render_robots_txt(doc: &SiteDocument) -> String {
    let base = doc.base_url.trim_end_matches('/');
    let mut out = String::from("User-agent: *\n");
    if doc.seo.robots_allow.is_empty() {
        out.push_str("Allow: /\n");
    } else {
        for allow in &doc.seo.robots_allow {
            let _ = writeln!(out, "Allow: {allow}");
        }
    }
    for disallow in &doc.seo.robots_disallow {
        let _ = writeln!(out, "Disallow: {disallow}");
    }
    let _ = writeln!(out, "\nSitemap: {base}/sitemap.xml");
    out
}

fn normalize_sitemap_route(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn render_sitemap_xml(doc: &SiteDocument) -> String {
    let base = doc.base_url.trim_end_matches('/');
    let mut excluded: BTreeSet<String> = ["/404", "/404.html"]
        .into_iter()
        .map(str::to_string)
        .collect();
    for page in &doc.pages {
        if (page.noindex || page.is_not_found)
            && let RoutePattern::Static { path } = &page.route
        {
            excluded.insert(normalize_sitemap_route(path));
        }
    }

    let raw_routes: Vec<String> = if !doc.seo.sitemap_routes.is_empty() {
        doc.seo.sitemap_routes.clone()
    } else {
        let mut r: Vec<String> = doc
            .pages
            .iter()
            .filter(|p| !p.is_not_found && !p.noindex)
            .filter_map(|p| match &p.route {
                RoutePattern::Static { path } => Some(path.clone()),
                RoutePattern::Dynamic { .. } => None,
            })
            .collect();
        for page in &doc.pages {
            if !page.is_not_found && !page.noindex {
                for variant in page.translations.values() {
                    r.push(variant.path.clone());
                }
            }
        }
        r.extend(collections::planned_collection_routes(doc));
        if let Some(bk_cfg) = doc.bookings.as_ref().filter(|b| b.enabled) {
            let bk_route = bk_cfg
                .path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("/book");
            r.push(bk_route.to_string());
        }
        if let Some(ev_cfg) = doc.events.as_ref().filter(|e| e.enabled) {
            let ev_route = ev_cfg
                .path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("/events");
            r.push(collections::normalize_route(ev_route));
        }
        if let Some(search_cfg) = doc.search.as_ref().filter(|s| s.enabled) {
            let (search_route, _) = search::search_paths(search_cfg);
            r.push(search_route);
        }
        r
    };

    let mut seen = BTreeSet::new();
    let mut routes = Vec::new();
    for route in raw_routes {
        let norm = normalize_sitemap_route(&route);
        if excluded.contains(&norm) || !seen.insert(norm) {
            continue;
        }
        routes.push(route);
    }

    let alternates_by_route = i18n::sitemap_alternates_by_route(doc);
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    if alternates_by_route.is_empty() {
        out.push_str("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    } else {
        out.push_str("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">\n");
    }
    for route in routes {
        let full_url = format!("{base}{route}");
        let norm = normalize_sitemap_route(&route);
        if let Some(alts) = alternates_by_route.get(&norm) {
            let _ = writeln!(out, "  <url>");
            let _ = writeln!(out, "    <loc>{}</loc>", esc_html(&full_url));
            for (hreflang, href) in alts {
                let _ = writeln!(
                    out,
                    "    <xhtml:link rel=\"alternate\" hreflang=\"{}\" href=\"{}\"/>",
                    esc_html(hreflang),
                    esc_html(href)
                );
            }
            let _ = writeln!(out, "  </url>");
        } else {
            let _ = writeln!(out, "  <url><loc>{}</loc></url>", esc_html(&full_url));
        }
    }
    out.push_str("</urlset>\n");
    out
}

fn render_redirects_file(doc: &SiteDocument) -> Option<String> {
    if doc.seo.redirects.is_empty() {
        return None;
    }
    let mut out = String::from("# Managed by Solo Website System (sws-compiler)\n");
    for rule in &doc.seo.redirects {
        let _ = writeln!(out, "{} {} {}", rule.from, rule.to, rule.status);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use sws_ir::{
        ComponentDef, ContrastPair, DesignTokens, FormFieldKind, FormFieldSchema, FormSchema,
        FontTokens, IrStyleRule, JsonLdBlock, MediaAsset, Node, PropKind, PropSpec, SeoMeta,
    };
    use sws_plugin::{
        DiagnosticSeverity, PluginComponent, PluginDiagnostic, PluginError, PluginFormSchema,
        SwsPlugin,
    };

    use super::*;

    fn elem(tag: &str, attrs: BTreeMap<String, String>, children: Vec<Node>) -> Node {
        Node::Element {
            uid: None,
            id: None,
            tag: tag.to_string(),
            attrs,
            classes: Vec::new(),
            style_refs: Vec::new(),
            children,
        }
    }

    fn text(val: &str) -> Node {
        Node::Text {
            uid: None,
            value: val.to_string(),
        }
    }

    fn valid_page(id: &str, path: &str, is_not_found: bool, main_children: Vec<Node>) -> Page {
        Page {
            id: id.to_string(),
            route: RoutePattern::Static {
                path: path.to_string(),
            },
            title: id.to_string(),
            description: Some("Sample page".to_string()),
            canonical: (!is_not_found).then(|| format!("https://acme.example{path}")),
            noindex: is_not_found,
            is_not_found,
            open_graph: None,
            json_ld: Vec::new(),
            scripts: Vec::new(),
            body: vec![
                Node::Element {
                    uid: None,
                    id: None,
                    tag: "a".to_string(),
                    attrs: BTreeMap::from([("href".to_string(), "#main".to_string())]),
                    classes: vec!["skip-link".to_string()],
                    style_refs: Vec::new(),
                    children: vec![text("Skip to main content")],
                },
                elem("header", BTreeMap::new(), vec![text("Header")]),
                elem(
                    "main",
                    BTreeMap::from([
                        ("id".to_string(), "main".to_string()),
                        ("tabindex".to_string(), "-1".to_string()),
                    ]),
                    main_children,
                ),
                elem("footer", BTreeMap::new(), vec![text("Footer")]),
            ],
            translations: BTreeMap::new(),
        }
    }

    fn base_doc() -> SiteDocument {
        let mut colors = BTreeMap::new();
        colors.insert("bg".to_string(), "#F7F5F0".to_string());
        colors.insert("text".to_string(), "#1A1A1A".to_string());

        SiteDocument {
            schema_version: 1,
            slug: "acme-demo".to_string(),
            name: "Acme Demo".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://acme.example".to_string(),
            tokens: DesignTokens {
                colors,
                fonts: FontTokens {
                    body: "system-ui, sans-serif".to_string(),
                    heading: Some("Georgia, serif".to_string()),
                    mono: None,
                },
                spacing: BTreeMap::from([("md".to_string(), "1rem".to_string())]),
                radii: BTreeMap::from([("card".to_string(), "0.5rem".to_string())]),
                contrast_pairs: vec![ContrastPair {
                    foreground: "text".to_string(),
                    background: "bg".to_string(),
                    min_ratio: 4.5,
                    usage: Some("body".to_string()),
                }],
            },
            breakpoints: Vec::new(),
            styles: vec![IrStyleRule {
                id: "body".to_string(),
                selector: "body".to_string(),
                breakpoint: None,
                pseudo: None,
                declarations: BTreeMap::from([
                    ("background".to_string(), "var(--bg)".to_string()),
                    ("color".to_string(), "var(--text)".to_string()),
                ]),
            }],
            components: BTreeMap::new(),
            forms: BTreeMap::new(),
            collections: Vec::new(),
            commerce: None,
            events: None,
            bookings: None,
            search: None,
            analytics: None,
            consent: None,
            announcement: None,
            popup: None,
            social_links: Vec::new(),
            locales: Vec::new(),
            faqs: BTreeMap::new(),
            pages: vec![valid_page(
                "home",
                "/",
                false,
                vec![elem("h1", BTreeMap::new(), vec![text("Acme Demo")])],
            )],
            seo: SeoMeta {
                title_template: None,
                default_description: Some("Default description".to_string()),
                robots_allow: vec!["/".to_string()],
                robots_disallow: vec!["/api/".to_string()],
                sitemap_routes: vec!["/".to_string()],
                redirects: Vec::new(),
            },
            media: BTreeMap::new(),
            scripts: Vec::new(),
            data: BTreeMap::new(),
            metadata: BTreeMap::new(),
        }
    }

    #[test]
    fn compiles_deterministic_bundle_with_components_loops_conditionals_and_routes() {
        let mut doc = base_doc();
        doc.data.insert("show_extra".to_string(), json!(true));
        doc.data
            .insert("items".to_string(), json!(["Alpha", "Beta"]));
        doc.components.insert(
            "card".to_string(),
            ComponentDef {
                name: "card".to_string(),
                props: BTreeMap::from([(
                    "heading".to_string(),
                    PropSpec {
                        kind: PropKind::String,
                        required: true,
                        default: Some(json!("Card")),
                        description: None,
                    },
                )]),
                slots: vec!["default".to_string()],
                template: vec![elem(
                    "section",
                    BTreeMap::new(),
                    vec![
                        elem("h2", BTreeMap::new(), vec![text("{{heading}}")]),
                        Node::SlotRef {
                            uid: None,
                            name: "default".to_string(),
                            fallback: vec![text("Fallback")],
                        },
                    ],
                )],
            },
        );
        doc.pages[0].scripts.push(ScriptRef {
            src: "/js/forms.js".to_string(),
            async_load: false,
            defer: true,
        });
        doc.pages[0].json_ld.push(JsonLdBlock {
            id: None,
            data: json!({"@context": "https://schema.org", "name": "</script>"}),
        });
        doc.pages[0].body = vec![
            Node::Element {
                uid: None,
                id: None,
                tag: "a".to_string(),
                attrs: BTreeMap::from([("href".to_string(), "#main".to_string())]),
                classes: vec!["skip-link".to_string()],
                style_refs: Vec::new(),
                children: vec![text("Skip")],
            },
            elem("header", BTreeMap::new(), vec![text("Hdr")]),
            elem(
                "main",
                BTreeMap::from([
                    ("id".to_string(), "main".to_string()),
                    ("tabindex".to_string(), "-1".to_string()),
                ]),
                vec![
                    elem("h1", BTreeMap::new(), vec![text("Acme")]),
                    Node::ComponentInstance {
                        uid: None,
                        component: "card".to_string(),
                        props: BTreeMap::from([("heading".to_string(), json!("Services"))]),
                        slots: BTreeMap::from([(
                            "default".to_string(),
                            vec![Node::Conditional {
                                uid: None,
                                expr: "show_extra".to_string(),
                                then_nodes: vec![elem(
                                    "ul",
                                    BTreeMap::new(),
                                    vec![Node::Loop {
                                        uid: None,
                                        item_var: "it".to_string(),
                                        collection_expr: "items".to_string(),
                                        body: vec![elem(
                                            "li",
                                            BTreeMap::new(),
                                            vec![text("{{it}}")],
                                        )],
                                    }],
                                )],
                                else_nodes: Vec::new(),
                            }],
                        )]),
                    },
                ],
            ),
            elem("footer", BTreeMap::new(), vec![text("Ftr")]),
        ];
        doc.pages.push(valid_page(
            "about",
            "/about",
            false,
            vec![elem("h1", BTreeMap::new(), vec![text("About")])],
        ));
        doc.pages.push(valid_page(
            "not-found",
            "/404",
            true,
            vec![elem("h1", BTreeMap::new(), vec![text("Not Found")])],
        ));
        doc.pages.push(Page {
            id: "dynamic-item".to_string(),
            route: RoutePattern::Dynamic {
                pattern: "/items/{slug}".to_string(),
                params: vec!["slug".to_string()],
            },
            title: "Item".to_string(),
            description: None,
            canonical: None,
            noindex: false,
            is_not_found: false,
            open_graph: None,
            json_ld: Vec::new(),
            scripts: Vec::new(),
            body: Vec::new(),
            translations: BTreeMap::new(),
        });

        let opts = CompileOptions::default();
        let compiled_a = compile_site(&doc, None, &opts).unwrap();
        let compiled_b = compile_site(&doc, None, &opts).unwrap();
        assert_eq!(compiled_a, compiled_b);

        assert!(compiled_a.files.contains_key("index.html"));
        assert!(compiled_a.files.contains_key("about/index.html"));
        assert!(compiled_a.files.contains_key("404.html"));
        assert!(compiled_a.files.contains_key("styles.css"));
        assert!(compiled_a.files.contains_key("robots.txt"));
        assert!(compiled_a.files.contains_key("sitemap.xml"));
        assert!(compiled_a.files.contains_key("js/forms.js"));
        assert!(compiled_a.files.contains_key("_headers"));

        let index = &compiled_a.files["index.html"];
        assert!(index.contains("<h2>Services</h2>"));
        assert!(index.contains("<li>Alpha</li><li>Beta</li>"));
        assert!(index.contains(r"\u003c/script\u003e"));
        assert!(index.contains(r#"<html lang="en">"#));
        assert!(compiled_a.files["404.html"].contains(r#"<meta name="robots" content="noindex">"#));
        assert!(compiled_a.files["styles.css"].contains("--space-md: 1rem;"));
        assert!(compiled_a.files["styles.css"].contains("--radius-card: 0.5rem;"));
    }

    #[test]
    fn catches_wcag_and_security_errors() {
        let mut doc = base_doc();
        // Skipped heading h1 -> h3, missing footer, unlabeled input, banned overlay, low contrast
        doc.tokens.colors.insert("text".to_string(), "#999999".to_string());
        doc.tokens.fonts.body = "Arial; url(https://evil.example)".to_string();
        doc.pages[0].scripts.push(ScriptRef {
            src: "https://cdn.userway.org/widget.js".to_string(),
            async_load: true,
            defer: false,
        });
        doc.pages[0].body = vec![
            elem(
                "main",
                BTreeMap::from([("id".to_string(), "main".to_string())]), // missing tabindex="-1"
                vec![
                    elem("h1", BTreeMap::new(), vec![text("Title")]),
                    elem("h3", BTreeMap::new(), vec![text("Jump")]),
                    elem(
                        "input",
                        BTreeMap::from([("type".to_string(), "email".to_string())]),
                        Vec::new(),
                    ),
                    elem(
                        "div",
                        BTreeMap::from([("aria-hidden".to_string(), "true".to_string())]),
                        vec![elem(
                            "input",
                            BTreeMap::from([("type".to_string(), "text".to_string())]),
                            Vec::new(),
                        )],
                    ),
                ],
            ),
        ];

        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        let codes: Vec<&str> = err.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert!(codes.contains(&"unsafe_font_stack"), "{codes:?}");
        assert!(codes.contains(&"contrast_ratio_too_low"), "{codes:?}");
        assert!(codes.contains(&"banned_accessibility_overlay"), "{codes:?}");
        assert!(codes.contains(&"skipped_heading_level"), "{codes:?}");
        assert!(codes.contains(&"missing_header_landmark"), "{codes:?}");
        assert!(codes.contains(&"invalid_main_landmark"), "{codes:?}");
        assert!(codes.contains(&"missing_footer_landmark"), "{codes:?}");
        assert!(codes.contains(&"missing_skip_link"), "{codes:?}");
        assert_eq!(
            codes
                .iter()
                .filter(|&&c| c == "unlabeled_form_control")
                .count(),
            1,
            "aria-hidden input should be ignored; visible unlabeled input flagged"
        );
    }

    #[test]
    fn enforces_html_css_byte_budget() {
        let doc = base_doc();
        let err = compile_site(
            &doc,
            None,
            &CompileOptions {
                html_css_budget_bytes: 64,
                ..CompileOptions::default()
            },
        )
        .unwrap_err();
        assert!(err.diagnostics.iter().any(|d| d.code == "budget_exceeded"));
    }

    #[test]
    fn enforces_html_css_budget_on_secondary_pages() {
        let mut doc = base_doc();
        let mut about = doc.pages[0].clone();
        about.id = "about".to_string();
        about.route = RoutePattern::Static {
            path: "/about".to_string(),
        };
        about.title = "About".to_string();
        if let Some(Node::Element { children, .. }) = about
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.push(elem("p", BTreeMap::new(), vec![text(&"x".repeat(4096))]));
        }
        doc.pages.push(about);

        let err = compile_site(
            &doc,
            None,
            &CompileOptions {
                html_css_budget_bytes: 2048,
                ..CompileOptions::default()
            },
        )
        .unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "budget_exceeded" && d.path == "about/index.html"),
            "expected budget_exceeded on about/index.html: {:?}",
            err.diagnostics
        );
    }

    #[test]
    fn compile_from_json_accepts_minimal_ir_with_defaulted_tokens() {
        let reg = PluginRegistry::new();
        let minimal_json = serde_json::json!({
            "slug": "minimal-ir-site",
            "name": "Minimal IR Site",
            "base_url": "https://minimal.example",
            "pages": [
                {
                    "id": "home",
                    "route": { "kind": "static", "path": "/" },
                    "title": "Home",
                    "body": [
                        {
                            "type": "element",
                            "tag": "a",
                            "classes": ["skip-link"],
                            "attrs": { "href": "#main" },
                            "children": [{ "type": "text", "value": "Skip to main content" }]
                        },
                        {
                            "type": "element",
                            "tag": "header",
                            "children": [{ "type": "text", "value": "Header" }]
                        },
                        {
                            "type": "element",
                            "tag": "main",
                            "attrs": { "id": "main", "tabindex": "-1" },
                            "children": [
                                {
                                    "type": "element",
                                    "tag": "h1",
                                    "children": [{ "type": "text", "value": "Hello" }]
                                }
                            ]
                        },
                        {
                            "type": "element",
                            "tag": "footer",
                            "children": [{ "type": "text", "value": "Footer" }]
                        }
                    ]
                }
            ]
        })
        .to_string();

        let compiled = compile_from_json(&minimal_json, &reg, &CompileOptions::default())
            .expect("minimal IR with omitted tokens should compile");
        assert!(compiled.files.contains_key("index.html"));
    }

    struct DummyPlugin;
    impl SwsPlugin for DummyPlugin {
        fn id(&self) -> &'static str {
            "dummy"
        }
        fn name(&self) -> &'static str {
            "Dummy"
        }
        fn version(&self) -> &'static str {
            "0.1.0"
        }
        fn can_transform_input(&self, input: &Value) -> bool {
            input.get("kind").and_then(Value::as_str) == Some("dummy")
        }
        fn transform_input(&self, _input: &Value) -> Result<SiteDocument, PluginError> {
            Ok(base_doc())
        }
        fn lint(&self, _doc: &SiteDocument, _raw: Option<&Value>) -> Vec<PluginDiagnostic> {
            vec![PluginDiagnostic {
                plugin_id: "dummy".to_string(),
                rule: "advisory-note".to_string(),
                severity: DiagnosticSeverity::Advisory,
                path: "$".to_string(),
                message: "Advisory check".to_string(),
                citation: None,
                quick_fixes: Vec::new(),
            }]
        }
    }

    #[test]
    fn compile_from_json_supports_plugins_and_advisory_diagnostics() {
        let mut reg = PluginRegistry::new();
        reg.register(Box::new(DummyPlugin))
            .expect("DummyPlugin uses the current plugin ABI");

        let compiled = compile_from_json(r#"{"kind":"dummy"}"#, &reg, &CompileOptions::default())
            .expect("advisory lint should not fail compilation");
        assert!(compiled
            .diagnostics
            .iter()
            .any(|d| d.level == DiagnosticLevel::Warning && d.code == "plugin:dummy:advisory-note"));
        assert!(compiled.files.contains_key("index.html"));
    }

    /// Reusable `ComponentDef` for the contribution tests (issue #18).
    fn contributed_card_def() -> ComponentDef {
        ComponentDef {
            name: "contributed-card".to_string(),
            props: BTreeMap::from([(
                "title".to_string(),
                PropSpec {
                    kind: PropKind::String,
                    required: true,
                    default: None,
                    description: None,
                },
            )]),
            slots: Vec::new(),
            template: vec![Node::Element {
                uid: None,
                id: None,
                tag: "p".to_string(),
                attrs: BTreeMap::new(),
                classes: vec!["contributed-card".to_string()],
                style_refs: Vec::new(),
                children: vec![Node::Text {
                    uid: None,
                    value: "{{title}}".to_string(),
                }],
            }],
        }
    }

    /// Reusable `FormSchema` for the contribution tests (issue #18).
    fn contributed_form_schema() -> FormSchema {
        FormSchema {
            id: "contributed-contact".to_string(),
            action: "/api/inquire".to_string(),
            method: "POST".to_string(),
            turnstile_action: "inquire".to_string(),
            fields: vec![FormFieldSchema {
                name: "email".to_string(),
                label: "Email".to_string(),
                kind: FormFieldKind::Email,
                required: true,
                placeholder: None,
                help_text: None,
                default_value: None,
                options: Vec::new(),
                max_chars: Some(254),
                min: None,
                max: None,
                autocomplete: Some("email".to_string()),
            }],
        }
    }

    /// Test plugin contributing a component and a form schema through the
    /// pack-independent `PluginRegistry` path (issue #18).
    struct ContributingPlugin;

    impl SwsPlugin for ContributingPlugin {
        fn id(&self) -> &'static str {
            "contributor"
        }
        fn name(&self) -> &'static str {
            "Contributing Plugin"
        }
        fn version(&self) -> &'static str {
            "0.1.0"
        }
        fn can_transform_input(&self, input: &Value) -> bool {
            input.get("kind").and_then(Value::as_str) == Some("contributor")
        }
        fn transform_input(&self, _input: &Value) -> Result<SiteDocument, PluginError> {
            let mut doc = base_doc();
            // Reference the contributed component from the page body. Without
            // the registry merge this instance renders nothing and IR
            // validation rejects the unknown component.
            if let Some(Node::Element { children, .. }) = doc.pages[0]
                .body
                .iter_mut()
                .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
            {
                children.push(Node::ComponentInstance {
                    uid: None,
                    component: "contributed-card".to_string(),
                    props: BTreeMap::from([("title".to_string(), json!("From Plugin"))]),
                    slots: BTreeMap::new(),
                });
            }
            Ok(doc)
        }
        fn components(&self) -> Vec<PluginComponent> {
            vec![PluginComponent {
                name: "contributed-card".to_string(),
                description: "Card contributed by the test plugin".to_string(),
                definition: contributed_card_def(),
            }]
        }
        fn form_schemas(&self) -> Vec<PluginFormSchema> {
            vec![PluginFormSchema {
                id: "contributed-contact".to_string(),
                schema: contributed_form_schema(),
            }]
        }
        fn lint(&self, doc: &SiteDocument, _raw: Option<&Value>) -> Vec<PluginDiagnostic> {
            // Observation channel: `lint` runs on the post-merge document
            // inside the compiler, so these diagnostics prove the
            // contributions reached the compile pipeline unmerged-by-hand.
            let mut out = Vec::new();
            if doc.components.contains_key("contributed-card") {
                out.push(PluginDiagnostic {
                    plugin_id: self.id().to_string(),
                    rule: "contributed-component-present".to_string(),
                    severity: DiagnosticSeverity::Advisory,
                    path: "components.contributed-card".to_string(),
                    message: "contributed component reached the compiler".to_string(),
                    citation: None,
                    quick_fixes: Vec::new(),
                });
            }
            if doc.forms.contains_key("contributed-contact") {
                out.push(PluginDiagnostic {
                    plugin_id: self.id().to_string(),
                    rule: "contributed-form-schema-present".to_string(),
                    severity: DiagnosticSeverity::Advisory,
                    path: "forms.contributed-contact".to_string(),
                    message: "contributed form schema reached the compiler".to_string(),
                    citation: None,
                    quick_fixes: Vec::new(),
                });
            }
            out
        }
    }

    #[test]
    fn compile_from_json_plugin_contributions_reach_compiled_output() {
        let mut reg = PluginRegistry::new();
        reg.register(Box::new(ContributingPlugin))
            .expect("test plugin uses the current plugin ABI");

        let compiled =
            compile_from_json(r#"{"kind":"contributor"}"#, &reg, &CompileOptions::default())
                .expect("plugin contributions must merge before compilation");

        // The contributed component rendered into the compiled HTML.
        let html = compiled
            .files
            .get("index.html")
            .expect("compiled index.html");
        assert!(
            html.contains("contributed-card") && html.contains("From Plugin"),
            "contributed component markup missing from HTML: {html}"
        );

        // The contributed form schema reached the compiled document.
        assert!(compiled
            .diagnostics
            .iter()
            .any(|d| d.code == "plugin:contributor:contributed-component-present"));
        assert!(compiled
            .diagnostics
            .iter()
            .any(|d| d.code == "plugin:contributor:contributed-form-schema-present"));
    }

    #[test]
    fn compile_from_json_ir_input_merges_plugin_contributions() {
        let mut reg = PluginRegistry::new();
        reg.register(Box::new(ContributingPlugin))
            .expect("test plugin uses the current plugin ABI");

        // Plain SiteDocument IR referencing the contributed component.
        let ir = json!({
            "slug": "acme-demo",
            "name": "Acme Demo",
            "base_url": "https://acme.example",
            "pages": [
                {
                    "id": "home",
                    "route": { "kind": "static", "path": "/" },
                    "title": "Home",
                    "body": [
                        {
                            "type": "element",
                            "tag": "a",
                            "classes": ["skip-link"],
                            "attrs": { "href": "#main" },
                            "children": [{ "type": "text", "value": "Skip to main content" }]
                        },
                        { "type": "element", "tag": "header", "children": [{ "type": "text", "value": "Header" }] },
                        {
                            "type": "element",
                            "tag": "main",
                            "attrs": { "id": "main", "tabindex": "-1" },
                            "children": [
                                { "type": "element", "tag": "h1", "children": [{ "type": "text", "value": "Hello" }] },
                                {
                                    "type": "component_instance",
                                    "component": "contributed-card",
                                    "props": { "title": "From IR Input" }
                                }
                            ]
                        },
                        { "type": "element", "tag": "footer", "children": [{ "type": "text", "value": "Footer" }] }
                    ]
                }
            ]
        })
        .to_string();

        let compiled = compile_from_json(&ir, &reg, &CompileOptions::default())
            .expect("IR input must also merge plugin contributions before compilation");
        let html = compiled
            .files
            .get("index.html")
            .expect("compiled index.html");
        assert!(
            html.contains("contributed-card") && html.contains("From IR Input"),
            "contributed component markup missing from HTML: {html}"
        );
    }

    /// Plugin whose `transform_input` already inserts a component under the
    /// same name it contributes, forcing a merge collision (issue #18).
    struct CollidingPlugin;

    impl SwsPlugin for CollidingPlugin {
        fn id(&self) -> &'static str {
            "collider"
        }
        fn name(&self) -> &'static str {
            "Colliding Plugin"
        }
        fn version(&self) -> &'static str {
            "0.1.0"
        }
        fn can_transform_input(&self, input: &Value) -> bool {
            input.get("kind").and_then(Value::as_str) == Some("collider")
        }
        fn transform_input(&self, _input: &Value) -> Result<SiteDocument, PluginError> {
            let mut doc = base_doc();
            doc.components
                .insert("contributed-card".to_string(), contributed_card_def());
            Ok(doc)
        }
        fn components(&self) -> Vec<PluginComponent> {
            vec![PluginComponent {
                name: "contributed-card".to_string(),
                description: "Colliding contribution".to_string(),
                definition: contributed_card_def(),
            }]
        }
    }

    #[test]
    fn compile_from_json_rejects_colliding_plugin_contribution() {
        let mut reg = PluginRegistry::new();
        reg.register(Box::new(CollidingPlugin))
            .expect("test plugin uses the current plugin ABI");

        let err = compile_from_json(r#"{"kind":"collider"}"#, &reg, &CompileOptions::default())
            .expect_err("a name collision must be a hard error, not a silent overwrite");
        assert!(
            err.message.contains("contributed-card")
                && err.message.contains("collides with an existing component"),
            "unexpected error message: {}",
            err.message
        );
    }

    #[test]
    fn rejects_xss_elements_event_handlers_unsafe_urls_and_script_srcs() {
        let mut doc = base_doc();
        doc.scripts.push(ScriptRef {
            src: "javascript:alert(1)".to_string(),
            async_load: false,
            defer: true,
        });
        doc.pages[0].scripts.push(ScriptRef {
            src: "http://insecure.example/app.js".to_string(),
            async_load: false,
            defer: true,
        });
        if let Some(Node::Element { children, .. }) = doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.push(elem("script", BTreeMap::new(), vec![text("alert(1)")]));
            children.push(elem(
                "a",
                BTreeMap::from([
                    ("href".to_string(), "javascript:alert(1)".to_string()),
                    ("onclick".to_string(), "alert(2)".to_string()),
                    ("style".to_string(), "color:red".to_string()),
                ]),
                vec![text("Click")],
            ));
            children.push(elem(
                "iframe",
                BTreeMap::from([("srcdoc".to_string(), "<script>alert(3)</script>".to_string())]),
                Vec::new(),
            ));
        }

        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        let codes: Vec<&str> = err.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert!(codes.contains(&"unsafe_script_src"), "{codes:?}");
        assert!(codes.contains(&"unsafe_html_element"), "{codes:?}");
        assert!(codes.contains(&"unsafe_html_attribute"), "{codes:?}");
        assert!(codes.contains(&"unsafe_url_attribute"), "{codes:?}");

        // Defense-in-depth: even rendering expanded nodes strips forbidden tags/attrs/urls.
        let expanded = expand::expand_page_body(&doc, &doc.pages[0].body);
        let rendered = expand::render_expanded_html(&expanded.nodes);
        assert!(!rendered.contains("<script"), "{rendered}");
        assert!(!rendered.contains("<iframe"), "{rendered}");
        assert!(!rendered.contains("onclick"), "{rendered}");
        assert!(!rendered.contains("style="), "{rendered}");
        assert!(!rendered.contains("javascript:"), "{rendered}");
    }

    #[test]
    fn rejects_case_insensitive_output_path_collision() {
        // /about and /About produce distinct routes but collide on
        // case-insensitive filesystems; the compile must fail cleanly.
        let mut doc = base_doc();
        doc.pages.push(valid_page(
            "about",
            "/about",
            false,
            vec![elem("h1", BTreeMap::new(), vec![text("About Lower")])],
        ));
        doc.pages.push(valid_page(
            "about-upper",
            "/About",
            false,
            vec![elem("h1", BTreeMap::new(), vec![text("About Upper")])],
        ));
        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        let collision = err
            .diagnostics
            .iter()
            .find(|d| d.code == "output_path_collision")
            .expect("expected case-insensitive output_path_collision");
        assert!(
            collision.message.contains("about/index.html")
                && collision.message.contains("About/index.html"),
            "diagnostic must name both colliding paths: {}",
            collision.message
        );
    }

    #[test]
    fn still_rejects_exact_duplicate_output_paths() {
        // /404 and /404.html are distinct routes but both emit 404.html.
        let mut doc = base_doc();
        doc.pages.push(valid_page(
            "nf-route",
            "/404",
            false,
            vec![elem("h1", BTreeMap::new(), vec![text("NF Route")])],
        ));
        doc.pages.push(valid_page(
            "alt-404",
            "/404.html",
            false,
            vec![elem("h1", BTreeMap::new(), vec![text("Alt 404")])],
        ));
        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "output_path_collision"
                    && d.message.contains("duplicate compiled output path '404.html'")),
            "{:?}",
            err.diagnostics
        );
    }

    #[test]
    fn warns_on_unresolved_template_expression_and_drops_token() {
        let mut doc = base_doc();
        if let Some(Node::Element { children, .. }) = doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
            && let Some(Node::Element { children, .. }) = children
                .iter_mut()
                .find(|n| matches!(n, Node::Element { tag, .. } if tag == "h1"))
        {
            children.push(text("Acme {{heelings}}"));
        }

        let compiled = compile_site(&doc, None, &CompileOptions::default())
            .expect("unresolved expression is a warning, not an error");
        let warning = compiled
            .diagnostics
            .iter()
            .find(|d| d.level == DiagnosticLevel::Warning && d.code == "unresolved_expression")
            .expect("expected unresolved_expression warning");
        assert!(warning.message.contains("heelings"), "{:?}", warning.message);
        assert!(warning.path.starts_with("pages["), "{:?}", warning.path);
        assert!(
            !compiled.files["index.html"].contains("heelings"),
            "unresolved token must still be dropped from output"
        );
        assert!(compiled.files["index.html"].contains("Acme"));
    }

    #[test]
    fn warns_on_unresolvable_loop_collection() {
        let mut doc = base_doc();
        doc.data.remove("items");
        if let Some(Node::Element { children, .. }) = doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.push(Node::Loop {
                uid: None,
                item_var: "it".to_string(),
                collection_expr: "missing_items".to_string(),
                body: vec![elem("li", BTreeMap::new(), vec![text("{{it}}")])],
            });
        }

        let compiled = compile_site(&doc, None, &CompileOptions::default())
            .expect("unresolvable loop is a warning, not an error");
        let warning = compiled
            .diagnostics
            .iter()
            .find(
                |d| d.level == DiagnosticLevel::Warning && d.code == "unresolvable_loop_collection",
            )
            .expect("expected unresolvable_loop_collection warning");
        assert!(
            warning.message.contains("missing_items"),
            "{:?}",
            warning.message
        );
        assert!(
            !compiled.files["index.html"].contains("<li>"),
            "loop with unresolvable collection renders nothing"
        );
    }

    #[test]
    fn warns_on_non_array_loop_collection() {
        let mut doc = base_doc();
        doc.data
            .insert("not_an_array".to_string(), json!("just a string"));
        if let Some(Node::Element { children, .. }) = doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.push(Node::Loop {
                uid: None,
                item_var: "it".to_string(),
                collection_expr: "not_an_array".to_string(),
                body: vec![elem("li", BTreeMap::new(), vec![text("{{it}}")])],
            });
        }

        let compiled = compile_site(&doc, None, &CompileOptions::default()).unwrap();
        assert!(
            compiled
                .diagnostics
                .iter()
                .any(|d| d.code == "unresolvable_loop_collection"
                    && d.message.contains("non-array")),
            "{:?}",
            compiled.diagnostics
        );
    }

    #[test]
    fn requires_contrast_pair_coverage_for_text_and_background_tokens() {
        // 1. text/bg tokens with no covering pair -> compile error.
        let mut doc = base_doc();
        doc.tokens.contrast_pairs.clear();
        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "contrast_pair_uncovered"),
            "{:?}",
            err.diagnostics
        );

        // 2. Restoring a covering pair compiles cleanly.
        doc.tokens.contrast_pairs.push(ContrastPair {
            foreground: "text".to_string(),
            background: "bg".to_string(),
            min_ratio: 4.5,
            usage: Some("body text".to_string()),
        });
        assert!(compile_site(&doc, None, &CompileOptions::default()).is_ok());

        // 3. Coverage is also required for the `foreground`/`background` spelling.
        let mut fg_bg_doc = base_doc();
        fg_bg_doc.tokens.colors.remove("bg");
        fg_bg_doc.tokens.colors.remove("text");
        fg_bg_doc
            .tokens
            .colors
            .insert("background".to_string(), "#FFFFFF".to_string());
        fg_bg_doc
            .tokens
            .colors
            .insert("foreground".to_string(), "#333333".to_string());
        fg_bg_doc.styles = Vec::new();
        let err = compile_site(&fg_bg_doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "contrast_pair_uncovered"
                    && d.message.contains("'foreground'/'background'")),
            "{:?}",
            err.diagnostics
        );
    }

    #[test]
    fn stops_exponential_component_expansion_dos() {
        let mut doc = base_doc();
        // Build a 20-level binary DAG: c0 -> 2*c1 -> 4*c2 -> ... -> 2^20 (>1M) nodes.
        for i in 0..20 {
            let name = format!("c{i}");
            let template = if i == 19 {
                vec![elem("span", BTreeMap::new(), vec![text("leaf")])]
            } else {
                let next = format!("c{}", i + 1);
                vec![
                    Node::ComponentInstance {
                        uid: None,
                        component: next.clone(),
                        props: BTreeMap::new(),
                        slots: BTreeMap::new(),
                    },
                    Node::ComponentInstance {
                        uid: None,
                        component: next,
                        props: BTreeMap::new(),
                        slots: BTreeMap::new(),
                    },
                ]
            };
            doc.components.insert(
                name.clone(),
                ComponentDef {
                    name,
                    props: BTreeMap::new(),
                    slots: Vec::new(),
                    template,
                },
            );
        }
        if let Some(Node::Element { children, .. }) = doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.push(Node::ComponentInstance {
                uid: None,
                component: "c0".to_string(),
                props: BTreeMap::new(),
                slots: BTreeMap::new(),
            });
        }

        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "expansion_limit_exceeded"),
            "expected expansion_limit_exceeded, got: {:?}",
            err.diagnostics
        );
    }

    #[test]
    fn rejects_traversal_static_route() {
        let mut doc = base_doc();
        doc.pages.push(valid_page(
            "evil",
            "/../../pwn",
            false,
            vec![elem("h1", BTreeMap::new(), vec![text("Evil")])],
        ));
        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics.iter().any(|d| d.code == "ir_invalid"),
            "{:?}",
            err.diagnostics
        );
        assert_eq!(output_path_for_page(&doc.pages[1]), None);
    }

    #[test]
    fn stops_slot_cloning_and_interpolation_billion_laughs_bombs() {
        // 1. Slot-cloning exponential bomb: 25 nested `dup` components doubling a slot -> 2^25 nodes.
        let mut slot_doc = base_doc();
        slot_doc.components.insert(
            "dup".to_string(),
            ComponentDef {
                name: "dup".to_string(),
                props: BTreeMap::new(),
                slots: vec!["default".to_string()],
                template: vec![
                    Node::SlotRef {
                        uid: None,
                        name: "default".to_string(),
                        fallback: Vec::new(),
                    },
                    Node::SlotRef {
                        uid: None,
                        name: "default".to_string(),
                        fallback: Vec::new(),
                    },
                ],
            },
        );
        let mut nested = vec![text("leaf")];
        for _ in 0..25 {
            nested = vec![Node::ComponentInstance {
                uid: None,
                component: "dup".to_string(),
                props: BTreeMap::new(),
                slots: BTreeMap::from([("default".to_string(), nested)]),
            }];
        }
        if let Some(Node::Element { children, .. }) = slot_doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.extend(nested);
        }
        let err = compile_site(&slot_doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "expansion_limit_exceeded"),
            "expected slot-cloning bomb to trigger expansion_limit_exceeded, got: {:?}",
            err.diagnostics
        );

        // 2. String-interpolation Billion-Laughs bomb: 26-step prop doubling -> >500 MB string.
        let mut str_doc = base_doc();
        str_doc
            .data
            .insert("x".to_string(), json!("AAAAAAAAAAAAAAAA"));
        for i in 0..26 {
            let name = format!("s{i}");
            let template = if i == 25 {
                vec![text("{{x}}")]
            } else {
                vec![Node::ComponentInstance {
                    uid: None,
                    component: format!("s{}", i + 1),
                    props: BTreeMap::from([("x".to_string(), json!("{{x}}{{x}}"))]),
                    slots: BTreeMap::new(),
                }]
            };
            str_doc.components.insert(
                name.clone(),
                ComponentDef {
                    name,
                    props: BTreeMap::new(),
                    slots: Vec::new(),
                    template,
                },
            );
        }
        if let Some(Node::Element { children, .. }) = str_doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.push(Node::ComponentInstance {
                uid: None,
                component: "s0".to_string(),
                props: BTreeMap::new(),
                slots: BTreeMap::new(),
            });
        }
        let err = compile_site(&str_doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "expansion_limit_exceeded"),
            "expected string-interpolation bomb to trigger expansion_limit_exceeded, got: {:?}",
            err.diagnostics
        );

        // 3. Empty-body huge loop terminates at MAX_EXPANDED_NODES.
        let mut loop_doc = base_doc();
        loop_doc
            .data
            .insert("many".to_string(), Value::Array(vec![json!(1); 60_000]));
        if let Some(Node::Element { children, .. }) = loop_doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.push(Node::Loop {
                uid: None,
                item_var: "it".to_string(),
                collection_expr: "many".to_string(),
                body: Vec::new(),
            });
        }
        let err = compile_site(&loop_doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.code == "expansion_limit_exceeded"),
            "expected huge empty loop to trigger expansion_limit_exceeded, got: {:?}",
            err.diagnostics
        );
    }

    #[test]
    fn rejects_svg_smil_srcset_invalid_names_and_reserved_route_collisions() {
        let mut doc = base_doc();
        if let Some(Node::Element { children, .. }) = doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.push(elem(
                "animate",
                BTreeMap::from([
                    ("attributeName".to_string(), "href".to_string()),
                    ("to".to_string(), "javascript:alert(1)".to_string()),
                ]),
                Vec::new(),
            ));
            children.push(elem(
                "img",
                BTreeMap::from([
                    ("src".to_string(), "/ok.png".to_string()),
                    ("alt".to_string(), "ok".to_string()),
                    (
                        "srcset".to_string(),
                        "/ok.png 1x, javascript:alert(1) 2x".to_string(),
                    ),
                ]),
                Vec::new(),
            ));
            children.push(elem("div><script>", BTreeMap::new(), Vec::new()));
            children.push(elem(
                "a",
                BTreeMap::from([
                    ("href".to_string(), "\u{0090}https://example.test".to_string()),
                    ("bad attr".to_string(), "1".to_string()),
                ]),
                vec![text("Bad")],
            ));
        }
        let err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        let codes: Vec<&str> = err.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert!(codes.contains(&"unsafe_html_element"), "{codes:?}");
        assert!(codes.contains(&"unsafe_html_attribute"), "{codes:?}");
        assert!(codes.contains(&"unsafe_url_attribute"), "{codes:?}");

        let expanded = expand::expand_page_body(&doc, &doc.pages[0].body);
        let rendered = expand::render_expanded_html(&expanded.nodes);
        assert!(!rendered.contains("<animate"), "{rendered}");
        assert!(!rendered.contains("srcset="), "{rendered}");
        assert!(!rendered.contains("javascript:"), "{rendered}");

        // Reserved output path collision: `/_headers` -> `_headers/index.html` vs `_headers`
        let mut col_doc = base_doc();
        col_doc.pages.push(valid_page(
            "hdr",
            "/_headers",
            false,
            vec![elem("h1", BTreeMap::new(), vec![text("Hdr")])],
        ));
        let col_err = compile_site(&col_doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            col_err
                .diagnostics
                .iter()
                .any(|d| d.code == "output_path_collision"),
            "{:?}",
            col_err.diagnostics
        );
    }

    #[test]
    fn enforces_wcag_large_or_ui_contrast_and_img_alt_diagnostics() {
        // 1. UI contrast pair (~3.26:1 on #F7F5F0) passes with usage="UI border", fails with usage="body text".
        let mut doc = base_doc();
        doc.tokens.colors.insert("ui_mid".to_string(), "#888888".to_string());
        doc.tokens.contrast_pairs.push(ContrastPair {
            foreground: "ui_mid".to_string(),
            background: "bg".to_string(),
            min_ratio: 3.0,
            usage: Some("UI border".to_string()),
        });
        assert!(
            compile_site(&doc, None, &CompileOptions::default()).is_ok(),
            "3.26:1 UI border contrast pair must pass with min_ratio 3.0"
        );

        doc.tokens.contrast_pairs.last_mut().unwrap().usage = Some("body text".to_string());
        let body_err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            body_err.diagnostics.iter().any(|d| d.code == "contrast_ratio_too_low"),
            "{:?}",
            body_err.diagnostics
        );

        doc.tokens.contrast_pairs.pop();

        // 2. Visible <img> missing alt fails; alt="" and aria-hidden="true" pass.
        if let Some(Node::Element { children, .. }) = doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.push(elem(
                "img",
                BTreeMap::from([("src".to_string(), "/photo.webp".to_string())]),
                Vec::new(),
            ));
        }
        let img_err = compile_site(&doc, None, &CompileOptions::default()).unwrap_err();
        assert!(
            img_err.diagnostics.iter().any(|d| d.code == "img_missing_alt"),
            "{:?}",
            img_err.diagnostics
        );

        if let Some(Node::Element { children, .. }) = doc.pages[0]
            .body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
            && let Some(Node::Element { attrs, .. }) = children.last_mut()
        {
            attrs.insert("alt".to_string(), String::new());
        }
        assert!(
            compile_site(&doc, None, &CompileOptions::default()).is_ok(),
            "img with alt=\"\" must pass"
        );
    }

    #[test]
    fn uid_is_never_rendered_so_upgraded_documents_compile_identically() {
        let legacy: SiteDocument = serde_json::from_value(json!({
            "slug": "uid-render", "name": "Uid Render", "base_url": "https://uid.example",
            "tokens": { "colors": { "ink": "#111111", "paper": "#FFFFFF" } },
            "components": { "card": { "name": "card", "slots": ["default"], "template": [
                { "type": "element", "tag": "section", "classes": ["card"], "children": [
                    { "type": "slot_ref", "name": "default",
                      "fallback": [{ "type": "text", "value": "fallback" }] } ] } ] } },
            "pages": [{
                "id": "home", "route": { "kind": "static", "path": "/" }, "title": "Home",
                "body": [
                    { "type": "element", "tag": "a", "classes": ["skip-link"],
                      "attrs": { "href": "#main" }, "children": [{ "type": "text", "value": "Skip" }] },
                    { "type": "element", "tag": "header", "children": [
                        { "type": "element", "tag": "h1", "children": [{ "type": "text", "value": "Hi" }] } ] },
                    { "type": "element", "tag": "main", "attrs": { "id": "main", "tabindex": "-1" }, "children": [
                        { "type": "component_instance", "component": "card",
                          "slots": { "default": [{ "type": "text", "value": "in card" }] } },
                        { "type": "conditional", "expr": "true",
                          "then_nodes": [{ "type": "text", "value": "yes" }], "else_nodes": [] }
                    ] },
                    { "type": "element", "tag": "footer", "children": [{ "type": "text", "value": "(c)" }] }
                ]
            }]
        }))
        .expect("fixture");
        let (upgraded, report) = sws_ir::edit::assign_stable_ids(&legacy).expect("upgrade");
        assert!(!report.assigned.is_empty());
        let options = CompileOptions::default();
        let before = compile_site(&legacy, None, &options).expect("legacy compiles");
        let after = compile_site(&upgraded, None, &options).expect("upgraded compiles");
        assert_eq!(before.files, after.files, "uid must not change any output byte");
        for text in after.files.values() {
            for assigned in &report.assigned {
                assert!(!text.contains(&assigned.uid), "uid {} leaked", assigned.uid);
            }
        }
    }

    #[test]
    fn emits_open_graph_filters_noindex_sitemap_emits_redirects_and_checks_links() {
        let mut doc = base_doc();
        doc.pages[0].title = "Acme Cafe Homepage".to_string();
        doc.pages[0].description = Some("A neighborhood cafe serving seasonal espresso and pastries daily.".to_string());
        doc.pages[0].open_graph = Some(sws_ir::PageOpenGraph {
            title: Some("Acme Cafe OG".to_string()),
            description: Some("Open Graph social summary.".to_string()),
            image: Some("/assets/social.png".to_string()),
            image_alt: Some("Acme Cafe patio".to_string()),
            og_type: Some("website".to_string()),
            twitter_card: Some("summary_large_image".to_string()),
            generate_card: false,
        });
        doc.pages[0].json_ld = vec![JsonLdBlock {
            id: Some("org".to_string()),
            data: json!({"@context": "https://schema.org", "@type": "Organization", "name": "Acme Cafe"}),
        }];

        let mut draft = valid_page(
            "draft",
            "/draft",
            false,
            vec![
                elem("h1", BTreeMap::new(), vec![text("Draft Page")]),
                elem(
                    "a",
                    BTreeMap::from([("href".to_string(), "/does-not-exist".to_string())]),
                    vec![text("Broken route")],
                ),
                elem(
                    "a",
                    BTreeMap::from([("href".to_string(), "#missing-anchor".to_string())]),
                    vec![text("Broken fragment")],
                ),
            ],
        );
        draft.title = "Draft Page".to_string();
        draft.noindex = true;
        doc.pages.push(draft);

        doc.seo.sitemap_routes = vec!["/".to_string(), "/draft".to_string()];
        doc.seo.redirects = vec![sws_ir::RedirectRule {
            from: "/coffee".to_string(),
            to: "/#menu".to_string(),
            status: 301,
        }];

        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compiles cleanly");
        let index_html = compiled.files.get("index.html").expect("index.html");
        assert!(index_html.contains("<meta property=\"og:title\" content=\"Acme Cafe OG\">"), "{index_html}");
        assert!(index_html.contains("<meta property=\"og:description\" content=\"Open Graph social summary.\">"));
        assert!(index_html.contains("<meta property=\"og:image\" content=\"https://acme.example/assets/social.png\">"));
        assert!(index_html.contains("<meta property=\"og:image:alt\" content=\"Acme Cafe patio\">"));
        assert!(index_html.contains("<meta name=\"twitter:card\" content=\"summary_large_image\">"));
        assert!(index_html.contains("<meta name=\"twitter:image\" content=\"https://acme.example/assets/social.png\">"));
        assert!(index_html.contains("<script type=\"application/ld+json\">{\"@context\":\"https://schema.org\""));

        let sitemap = compiled.files.get("sitemap.xml").expect("sitemap.xml");
        assert!(sitemap.contains("https://acme.example/</loc>"), "{sitemap}");
        assert!(!sitemap.contains("/draft"), "noindex page leaked into sitemap: {sitemap}");

        let redirects = compiled.files.get("_redirects").expect("_redirects");
        assert!(redirects.contains("/coffee /#menu 301\n"), "{redirects}");

        let diags = compiled.diagnostics;
        assert!(diags.iter().any(|d| d.code == "broken_internal_link"), "{diags:?}");
        assert!(diags.iter().any(|d| d.code == "broken_fragment_link"), "{diags:?}");

        // Blank title is a compiler error; short description emits warning guidance.
        let mut short_doc = doc.clone();
        short_doc.pages[0].description = Some("Too short".to_string());
        short_doc.seo.default_description = None;
        let short_compiled = compile_site(&short_doc, None, &CompileOptions::default()).unwrap();
        assert!(short_compiled.diagnostics.iter().any(|d| d.code == "seo_description_length"));

        short_doc.pages[0].title = "   ".to_string();
        let err = compile_site(&short_doc, None, &CompileOptions::default()).unwrap_err();
        assert!(err.diagnostics.iter().any(|d| d.code == "seo_missing_title"));
    }

    #[test]
    fn og_image_media_gif_and_avif_point_at_original_src_not_variants() {
        let mut doc = base_doc();
        doc.media.insert(
            "logo".to_string(),
            MediaAsset {
                id: "logo".to_string(),
                src: "/assets/logo.gif".to_string(),
                content_type: "image/gif".to_string(),
                bytes: 4_096,
                width: 600,
                height: 600,
                alt: "Acme mark".to_string(),
                decorative: false,
                focal_point: None,
                crop: None,
                sizes: None,
            },
        );
        doc.media.insert(
            "badge".to_string(),
            MediaAsset {
                id: "badge".to_string(),
                src: "/assets/badge.avif".to_string(),
                content_type: "image/avif".to_string(),
                bytes: 8_192,
                width: 320,
                height: 320,
                alt: "Acme badge".to_string(),
                decorative: false,
                focal_point: None,
                crop: None,
                sizes: None,
            },
        );

        // GIF/AVIF never get -Nw variant files (sws-cli skips variant generation for
        // them), so og:image must resolve to the original src URL under base_url.
        doc.pages[0].open_graph = Some(sws_ir::PageOpenGraph {
            image: Some("media:logo".to_string()),
            ..Default::default()
        });
        let compiled =
            compile_site(&doc, None, &CompileOptions::default()).expect("compiles cleanly");
        let index_html = compiled.files.get("index.html").expect("index.html");
        assert!(
            index_html.contains(
                "<meta property=\"og:image\" content=\"https://acme.example/assets/logo.gif\">"
            ),
            "{index_html}"
        );
        assert!(index_html.contains("<meta property=\"og:image:alt\" content=\"Acme mark\">"));
        assert!(!index_html.contains("logo-"), "{index_html}");

        doc.pages[0].open_graph = Some(sws_ir::PageOpenGraph {
            image: Some("media:badge".to_string()),
            ..Default::default()
        });
        let compiled =
            compile_site(&doc, None, &CompileOptions::default()).expect("compiles cleanly");
        let index_html = compiled.files.get("index.html").expect("index.html");
        assert!(
            index_html.contains(
                "<meta property=\"og:image\" content=\"https://acme.example/assets/badge.avif\">"
            ),
            "{index_html}"
        );
        assert!(!index_html.contains("badge-"), "{index_html}");
    }

    #[test]
    fn generated_form_blocks_render_accessible_native_inputs_and_newsletter_consent() {
        let mut doc = base_doc();
        doc.pages[0].title = "Acme Studio Forms".to_string();
        doc.pages[0].description = Some(
            "Accessible native contact and newsletter forms rendered with Turnstile verification."
                .to_string(),
        );
        doc.forms.insert(
            "quote".to_string(),
            FormSchema {
                id: "quote".to_string(),
                action: "/api/forms/quote".to_string(),
                method: "POST".to_string(),
                turnstile_action: "quote".to_string(),
                fields: vec![
                    FormFieldSchema {
                        name: "full_name".to_string(),
                        label: "Full name".to_string(),
                        kind: FormFieldKind::Text,
                        required: true,
                        placeholder: Some("Alex Rivera".to_string()),
                        help_text: Some("Enter your preferred contact name.".to_string()),
                        default_value: None,
                        options: Vec::new(),
                        max_chars: Some(100),
                        min: None,
                        max: None,
                        autocomplete: Some("name".to_string()),
                    },
                    FormFieldSchema {
                        name: "email".to_string(),
                        label: "Email".to_string(),
                        kind: FormFieldKind::Email,
                        required: true,
                        placeholder: None,
                        help_text: None,
                        default_value: None,
                        options: Vec::new(),
                        max_chars: Some(254),
                        min: None,
                        max: None,
                        autocomplete: Some("email".to_string()),
                    },
                    FormFieldSchema {
                        name: "phone".to_string(),
                        label: "Phone".to_string(),
                        kind: FormFieldKind::Phone,
                        required: false,
                        placeholder: None,
                        help_text: None,
                        default_value: None,
                        options: Vec::new(),
                        max_chars: Some(32),
                        min: None,
                        max: None,
                        autocomplete: Some("tel".to_string()),
                    },
                    FormFieldSchema {
                        name: "event_date".to_string(),
                        label: "Preferred date".to_string(),
                        kind: FormFieldKind::Date,
                        required: false,
                        placeholder: None,
                        help_text: None,
                        default_value: None,
                        options: Vec::new(),
                        max_chars: None,
                        min: None,
                        max: None,
                        autocomplete: None,
                    },
                    FormFieldSchema {
                        name: "guests".to_string(),
                        label: "Party size".to_string(),
                        kind: FormFieldKind::Integer,
                        required: true,
                        placeholder: None,
                        help_text: None,
                        default_value: Some("10".to_string()),
                        options: Vec::new(),
                        max_chars: None,
                        min: Some(1),
                        max: Some(100),
                        autocomplete: None,
                    },
                    FormFieldSchema {
                        name: "service".to_string(),
                        label: "Service".to_string(),
                        kind: FormFieldKind::Select,
                        required: true,
                        placeholder: None,
                        help_text: None,
                        default_value: Some("design".to_string()),
                        options: vec![
                            sws_ir::FormFieldOption {
                                value: "design".to_string(),
                                label: "Design".to_string(),
                            },
                            sws_ir::FormFieldOption {
                                value: "audit".to_string(),
                                label: "Audit".to_string(),
                            },
                        ],
                        max_chars: None,
                        min: None,
                        max: None,
                        autocomplete: None,
                    },
                    FormFieldSchema {
                        name: "notes".to_string(),
                        label: "Project notes".to_string(),
                        kind: FormFieldKind::Textarea,
                        required: true,
                        placeholder: Some("Share key goals".to_string()),
                        help_text: None,
                        default_value: None,
                        options: Vec::new(),
                        max_chars: Some(1000),
                        min: None,
                        max: None,
                        autocomplete: None,
                    },
                    FormFieldSchema {
                        name: "terms".to_string(),
                        label: "Accept project terms".to_string(),
                        kind: FormFieldKind::Checkbox,
                        required: false,
                        placeholder: None,
                        help_text: None,
                        default_value: None,
                        options: Vec::new(),
                        max_chars: None,
                        min: None,
                        max: None,
                        autocomplete: None,
                    },
                    FormFieldSchema {
                        name: "campaign".to_string(),
                        label: "".to_string(),
                        kind: FormFieldKind::Hidden,
                        required: false,
                        placeholder: None,
                        help_text: None,
                        default_value: Some("spring".to_string()),
                        options: Vec::new(),
                        max_chars: None,
                        min: None,
                        max: None,
                        autocomplete: None,
                    },
                    FormFieldSchema {
                        name: "source_route".to_string(),
                        label: "".to_string(),
                        kind: FormFieldKind::Route,
                        required: true,
                        placeholder: None,
                        help_text: None,
                        default_value: Some("/".to_string()),
                        options: Vec::new(),
                        max_chars: None,
                        min: None,
                        max: None,
                        autocomplete: None,
                    },
                ],
            },
        );
        doc.forms.insert(
            "newsletter".to_string(),
            FormSchema {
                id: "newsletter".to_string(),
                action: "/api/newsletter".to_string(),
                method: "POST".to_string(),
                turnstile_action: "newsletter".to_string(),
                fields: vec![
                    FormFieldSchema {
                        name: "email".to_string(),
                        label: "Newsletter email".to_string(),
                        kind: FormFieldKind::Email,
                        required: true,
                        placeholder: Some("you@example.test".to_string()),
                        help_text: None,
                        default_value: None,
                        options: Vec::new(),
                        max_chars: Some(254),
                        min: None,
                        max: None,
                        autocomplete: Some("email".to_string()),
                    },
                    FormFieldSchema {
                        name: "consent".to_string(),
                        label: "I agree to receive email updates.".to_string(),
                        kind: FormFieldKind::Checkbox,
                        required: true,
                        placeholder: None,
                        help_text: None,
                        default_value: None,
                        options: Vec::new(),
                        max_chars: None,
                        min: None,
                        max: None,
                        autocomplete: None,
                    },
                ],
            },
        );

        let quote_form_node = Node::Element {
            uid: None,
            id: Some("quote-form".to_string()),
            tag: "form".to_string(),
            attrs: BTreeMap::from([("data-form-id".to_string(), "quote".to_string())]),
            classes: Vec::new(),
            style_refs: Vec::new(),
            children: Vec::new(),
        };
        let nl_form_node = Node::Element {
            uid: None,
            id: Some("newsletter-form".to_string()),
            tag: "form".to_string(),
            attrs: BTreeMap::from([("data-form-id".to_string(), "newsletter".to_string())]),
            classes: Vec::new(),
            style_refs: Vec::new(),
            children: Vec::new(),
        };
        if let Node::Element { children, .. } = &mut doc.pages[0].body[2] {
            children.push(elem("h2", BTreeMap::new(), vec![text("Contact & Updates")]));
            children.push(quote_form_node);
            children.push(nl_form_node);
        }

        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compiles");
        assert!(compiled.diagnostics.is_empty(), "{:?}", compiled.diagnostics);
        assert!(compiled.files.contains_key("js/forms.js"));
        let html = compiled.files.get("index.html").expect("index.html");
        assert!(!html.contains("data-sws-"), "preview hook leaked: {html}");
        assert!(html.contains("<script src=\"/js/forms.js\" defer></script>"));
        assert!(html.contains("<script src=\"https://challenges.cloudflare.com/turnstile/v0/api.js\" async defer></script>"));
        assert!(html.contains("<label for=\"form-quote-full_name\">Full name</label>"));
        assert!(html.contains("aria-describedby=\"form-quote-full_name-help\""));
        assert!(html.contains("id=\"form-quote-full_name-help\""));
        assert!(html.contains("<select id=\"form-quote-service\" name=\"service\" required>"));
        assert!(html.contains("type=\"number\""));
        assert!(html.contains("type=\"date\""));
        assert!(html.contains("type=\"tel\""));
        assert!(html.contains("class=\"cf-turnstile\""));
        assert!(html.contains("<noscript><p>This form requires JavaScript"));
        assert!(html.contains("role=\"status\""));
        assert!(html.contains("aria-live=\"polite\""));

        // Newsletter consent checkbox must be required and NEVER pre-checked.
        let consent_start = html.find("id=\"form-newsletter-consent\"").expect("consent input");
        let consent_tag_end = html[consent_start..].find('>').unwrap() + consent_start;
        let consent_tag = &html[consent_start..consent_tag_end];
        assert!(consent_tag.contains("required"), "{consent_tag}");
        assert!(!consent_tag.contains("checked"), "CAN-SPAM violation: {consent_tag}");
        assert!(html.contains("name=\"consent_text\""));
    }

    #[test]
    fn form_diagnostics_detect_missing_turnstile_status_and_newsletter_consent() {
        let mut doc = base_doc();
        doc.pages[0].title = "Form Diagnostics Fixture".to_string();
        doc.pages[0].description = Some(
            "Fixture verifying compiler diagnostics for Turnstile, live status, and consent."
                .to_string(),
        );
        let bad_contact = elem(
            "form",
            BTreeMap::from([("action".to_string(), "/api/forms/contact".to_string())]),
            vec![],
        );
        let bad_newsletter = elem(
            "form",
            BTreeMap::from([("action".to_string(), "/api/newsletter".to_string())]),
            vec![elem(
                "input",
                BTreeMap::from([
                    ("id".to_string(), "bad-consent".to_string()),
                    ("type".to_string(), "checkbox".to_string()),
                    ("name".to_string(), "consent".to_string()),
                    ("checked".to_string(), "checked".to_string()),
                    ("aria-label".to_string(), "Subscribe".to_string()),
                ]),
                vec![],
            )],
        );
        if let Node::Element { children, .. } = &mut doc.pages[0].body[2] {
            children.push(elem("h1", BTreeMap::new(), vec![text("Forms")]));
            children.push(bad_contact);
            children.push(bad_newsletter);
        }

        let diags = check_site_diagnostics(&doc, None, None, &CompileOptions::default());
        let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
        assert!(codes.contains(&"form_missing_turnstile"), "{codes:?}");
        assert!(codes.contains(&"form_missing_live_status"), "{codes:?}");
        assert!(codes.contains(&"newsletter_missing_consent"), "{codes:?}");
        assert!(codes.contains(&"newsletter_consent_prechecked"), "{codes:?}");
    }
}
