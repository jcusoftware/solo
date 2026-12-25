//! Multilingual page planning, `hreflang` alternates, missing-translation
//! diagnostics, and zero-JS accessible locale switcher (`#111`).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use sws_ir::{Page, RoutePattern, SiteDocument};

use crate::diagnostics::{CompilerDiagnostic, DiagnosticLevel};
use crate::escape::esc_html;
use crate::expand::{self, ExpandedBody};

/// A compiled page variant for a non-default locale (`#111`).
pub(crate) struct PlannedLocalePage {
    pub locale: String,
    pub page: Page,
    pub expanded: ExpandedBody,
    pub alternates: Vec<(String, String)>,
}

/// Resolve the site's default locale code from `doc.locales` (or `doc.locale`).
#[must_use]
pub fn default_locale_code(doc: &SiteDocument) -> String {
    doc.locales
        .iter()
        .find(|l| l.is_default)
        .or_else(|| doc.locales.first())
        .map(|l| l.code.clone())
        .unwrap_or_else(|| doc.locale.clone())
}

/// Resolve a human-readable label for a locale code.
#[must_use]
pub fn locale_label(doc: &SiteDocument, code: &str) -> String {
    doc.locales
        .iter()
        .find(|l| l.code.eq_ignore_ascii_case(code))
        .map(|l| l.label.clone())
        .unwrap_or_else(|| code.to_string())
}

/// Emit `CompilerDiagnostic` warnings whenever `doc.locales` declares >1 locale
/// and a non-404 static page is missing a translation for any non-default locale.
#[must_use]
pub fn missing_translation_diagnostics(doc: &SiteDocument) -> Vec<CompilerDiagnostic> {
    if doc.locales.len() <= 1 {
        return Vec::new();
    }
    let default_code = default_locale_code(doc);
    let mut diags = Vec::new();
    for (p_idx, page) in doc.pages.iter().enumerate() {
        if page.is_not_found || matches!(page.route, RoutePattern::Dynamic { .. }) {
            continue;
        }
        for loc in &doc.locales {
            if loc.code.eq_ignore_ascii_case(&default_code) {
                continue;
            }
            let has_translation = page
                .translations
                .keys()
                .any(|k| k.eq_ignore_ascii_case(&loc.code));
            if !has_translation {
                diags.push(CompilerDiagnostic {
                    level: DiagnosticLevel::Warning,
                    code: "i18n_missing_translation".to_string(),
                    path: format!("pages[{p_idx}].translations.{}", loc.code),
                    message: format!(
                        "page '{}' is missing translation for declared locale '{}'",
                        page.id, loc.code
                    ),
                });
            }
        }
    }
    diags
}

/// Compute `(hreflang, absolute_url)` pairs for a page and its `translations`.
/// Returns an empty vector when the page has no translations.
#[must_use]
pub fn hreflang_links_for_page(doc: &SiteDocument, page: &Page) -> Vec<(String, String)> {
    if page.translations.is_empty() {
        return Vec::new();
    }
    let base = doc.base_url.trim_end_matches('/');
    let default_code = default_locale_code(doc);
    let mut links = Vec::new();
    let default_path = match &page.route {
        RoutePattern::Static { path } => path.as_str(),
        RoutePattern::Dynamic { .. } => return Vec::new(),
    };
    let default_abs = format!("{base}{default_path}");
    links.push((default_code.clone(), default_abs.clone()));
    for (code, variant) in &page.translations {
        links.push((code.clone(), format!("{base}{}", variant.path)));
    }
    links.push(("x-default".to_string(), default_abs));
    links
}

/// Compute `(hreflang, absolute_url)` pairs keyed by normalized route for `sitemap.xml`.
#[must_use]
pub fn sitemap_alternates_by_route(doc: &SiteDocument) -> BTreeMap<String, Vec<(String, String)>> {
    let mut map = BTreeMap::new();
    for page in &doc.pages {
        if page.is_not_found || page.noindex {
            continue;
        }
        let links = hreflang_links_for_page(doc, page);
        if links.is_empty() {
            continue;
        }
        if let RoutePattern::Static { path } = &page.route {
            map.insert(normalize_route(path), links.clone());
        }
        for variant in page.translations.values() {
            map.insert(normalize_route(&variant.path), links.clone());
        }
    }
    map
}

fn normalize_route(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Expand all translated page variants for `doc`.
#[must_use]
pub(crate) fn plan_localized_pages(doc: &SiteDocument) -> Vec<PlannedLocalePage> {
    let mut out = Vec::new();
    let base = doc.base_url.trim_end_matches('/');
    for page in &doc.pages {
        if page.translations.is_empty() {
            continue;
        }
        let alternates = hreflang_links_for_page(doc, page);
        for (code, variant) in &page.translations {
            let localized_page = Page {
                id: format!("{}-{}", page.id, code),
                route: RoutePattern::Static {
                    path: variant.path.clone(),
                },
                title: variant.title.clone(),
                description: variant
                    .description
                    .clone()
                    .or_else(|| page.description.clone()),
                canonical: Some(format!("{base}{}", variant.path)),
                noindex: page.noindex,
                is_not_found: page.is_not_found,
                open_graph: variant
                    .open_graph
                    .clone()
                    .or_else(|| page.open_graph.clone()),
                json_ld: page.json_ld.clone(),
                scripts: page.scripts.clone(),
                body: variant.body.clone(),
                translations: page.translations.clone(),
            };
            let expanded =
                expand::expand_page_body_for_route(doc, &variant.path, &variant.body);
            out.push(PlannedLocalePage {
                locale: code.clone(),
                page: localized_page,
                expanded,
                alternates: alternates.clone(),
            });
        }
    }
    out
}

/// Render an accessible, zero-JS locale switcher `<nav>` for multilingual pages.
/// Returns an empty string when the page has no translations.
#[must_use]
pub fn render_locale_switcher_html(
    doc: &SiteDocument,
    page: &Page,
    default_route: &str,
    active_locale: &str,
) -> String {
    if page.translations.is_empty() {
        return String::new();
    }
    let default_code = default_locale_code(doc);
    let mut items: Vec<(String, String, String)> = Vec::new();
    items.push((
        default_code.clone(),
        locale_label(doc, &default_code),
        default_route.to_string(),
    ));
    for (code, variant) in &page.translations {
        items.push((
            code.clone(),
            locale_label(doc, code),
            variant.path.clone(),
        ));
    }

    let mut out = String::from(
        "<nav class=\"sws-locale-switcher\" aria-label=\"Language\">\n  <ul class=\"sws-locale-list\">\n",
    );
    for (code, label, href) in items {
        let is_current = code.eq_ignore_ascii_case(active_locale);
        let current_attr = if is_current {
            " aria-current=\"page\""
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "    <li><a href=\"{}\" hreflang=\"{}\" lang=\"{}\"{}>{}</a></li>",
            esc_html(&href),
            esc_html(&code),
            esc_html(&code),
            current_attr,
            esc_html(&label)
        );
    }
    out.push_str("  </ul>\n</nav>\n");
    out
}

/// Minimal accessible CSS for `.sws-locale-switcher` (>= 24x24px touch targets).
pub const LOCALE_SWITCHER_CSS: &str = "\n.sws-locale-switcher{margin:0.5rem 0}\n.sws-locale-list{display:flex;flex-wrap:wrap;gap:0.5rem;list-style:none;margin:0;padding:0}\n.sws-locale-list a{display:inline-flex;align-items:center;min-height:24px;min-width:24px;padding:0.25rem 0.625rem;border:1px solid currentColor;border-radius:0.25rem;text-decoration:none}\n.sws-locale-list a[aria-current=\"page\"]{font-weight:700;text-decoration:underline}\n";

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sws_ir::{
        ContrastPair, DesignTokens, FontTokens, LocaleConfig, Node, Page, PageLocaleVariant,
        RoutePattern, SeoMeta, SiteDocument,
    };

    use crate::{CompileOptions, compile_site};

    fn valid_body(h1: &str) -> Vec<Node> {
        let el = |tag: &str, attrs: BTreeMap<String, String>, classes: Vec<String>, children: Vec<Node>| Node::Element {
            uid: None,
            id: None,
            tag: tag.to_string(),
            attrs,
            classes,
            style_refs: Vec::new(),
            children,
        };
        let txt = |v: &str| Node::Text {
            uid: None,
            value: v.to_string(),
        };
        vec![
            el("a", BTreeMap::from([("href".to_string(), "#main".to_string())]), vec!["skip-link".to_string()], vec![txt("Skip to main content")]),
            el("header", BTreeMap::new(), Vec::new(), vec![el("p", BTreeMap::new(), Vec::new(), vec![txt("Acme Demo")])]),
            el("main", BTreeMap::from([("id".to_string(), "main".to_string()), ("tabindex".to_string(), "-1".to_string())]), Vec::new(), vec![
                el("h1", BTreeMap::new(), Vec::new(), vec![txt(h1)]),
            ]),
            el("footer", BTreeMap::new(), Vec::new(), vec![el("p", BTreeMap::new(), Vec::new(), vec![txt("Footer")])]),
        ]
    }

    fn sample_doc() -> SiteDocument {
        SiteDocument {
            schema_version: 1,
            slug: "acme-demo".to_string(),
            name: "Acme Demo".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://acme.example".to_string(),
            tokens: DesignTokens {
                colors: BTreeMap::from([
                    ("bg".to_string(), "#F7F5F0".to_string()),
                    ("text".to_string(), "#1A1A1A".to_string()),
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
                title: "Home Page".to_string(),
                description: Some("Home page description for testing.".to_string()),
                canonical: Some("https://acme.example/".to_string()),
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body: valid_body("Hello"),
                translations: BTreeMap::new(),
            }],
            seo: SeoMeta::default(),
            ..SiteDocument::default()
        }
    }

    fn make_multilingual_doc() -> SiteDocument {
        let mut doc = sample_doc();
        doc.locales = vec![
            LocaleConfig {
                uid: None,
                code: "en".to_string(),
                label: "English".to_string(),
                path_prefix: None,
                is_default: true,
            },
            LocaleConfig {
                uid: None,
                code: "es".to_string(),
                label: "Español".to_string(),
                path_prefix: Some("/es".to_string()),
                is_default: false,
            },
        ];
        doc.pages[0].translations.insert(
            "es".to_string(),
            PageLocaleVariant {
                uid: None,
                path: "/es".to_string(),
                title: "Inicio".to_string(),
                description: Some("Página de inicio".to_string()),
                open_graph: None,
                body: valid_body("Hola mundo"),
            },
        );
        doc
    }

    #[test]
    fn legacy_document_without_locales_remains_unchanged() {
        let doc = sample_doc();
        let json = serde_json::to_string(&doc).expect("serialize");
        assert!(!json.contains("\"locales\""));
        assert!(!json.contains("\"translations\""));
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile");
        assert!(!compiled.files["sitemap.xml"].contains("xhtml:link"));
        assert!(!compiled.files["index.html"].contains("sws-locale-switcher"));
    }

    #[test]
    fn multilingual_emits_lang_hreflang_sitemap_and_switcher() {
        let doc = make_multilingual_doc();
        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile");

        let en_html = &compiled.files["index.html"];
        let es_html = &compiled.files["es/index.html"];

        assert!(en_html.contains("<html lang=\"en\">"));
        assert!(es_html.contains("<html lang=\"es\">"));
        assert!(en_html.contains("rel=\"alternate\" hreflang=\"es\" href=\"https://acme.example/es\""));
        assert!(en_html.contains("rel=\"alternate\" hreflang=\"x-default\" href=\"https://acme.example/\""));
        assert!(es_html.contains("rel=\"alternate\" hreflang=\"en\" href=\"https://acme.example/\""));
        assert!(en_html.contains("<nav class=\"sws-locale-switcher\" aria-label=\"Language\">"));
        assert!(es_html.contains("href=\"/\" hreflang=\"en\" lang=\"en\">English</a>"));
        assert!(es_html.contains("href=\"/es\" hreflang=\"es\" lang=\"es\" aria-current=\"page\">Español</a>"));

        let sitemap = &compiled.files["sitemap.xml"];
        assert!(sitemap.contains("xmlns:xhtml=\"http://www.w3.org/1999/xhtml\""));
        assert!(sitemap.contains("<xhtml:link rel=\"alternate\" hreflang=\"es\" href=\"https://acme.example/es\"/>"));
    }

    #[test]
    fn missing_translation_emits_diagnostic_and_assigns_stable_uids() {
        let mut doc = make_multilingual_doc();
        doc.pages.push(Page {
            id: "about".to_string(),
            route: RoutePattern::Static {
                path: "/about".to_string(),
            },
            title: "About".to_string(),
            description: None,
            canonical: None,
            noindex: false,
            is_not_found: false,
            open_graph: None,
            json_ld: Vec::new(),
            scripts: Vec::new(),
            body: valid_body("About"),
            translations: BTreeMap::new(),
        });

        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile");
        assert!(
            compiled
                .diagnostics
                .iter()
                .any(|d| d.code == "i18n_missing_translation" && d.path.contains("translations.es")),
            "expected i18n_missing_translation diagnostic, got {:?}",
            compiled.diagnostics
        );

        let (upgraded, _) = sws_ir::edit::assign_stable_ids(&doc).expect("assign_stable_ids");
        sws_ir::edit::check_uids(&upgraded).expect("check_uids");
        assert!(upgraded.locales[0].uid.is_some());
        assert!(upgraded.pages[0].translations["es"].uid.is_some());
    }
}
