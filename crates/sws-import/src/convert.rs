//! Deterministic HTML-to-Solo-IR converter with WCAG 2.2 AA heading/landmark repair (#85).

use std::collections::{BTreeMap, BTreeSet};

use sws_ir::{
    ContrastPair, DesignTokens, FontTokens, IrStyleRule, MediaAsset, Node, Page, RoutePattern,
    SeoMeta, SiteDocument, edit::assign_stable_ids, validate_ir,
};

use crate::assets::{AssetCollector, ImportedAsset};
use crate::html::{HtmlDocument, HtmlElement, HtmlNode, nodes_text};
use crate::input::{ImportDiagnostic, ImportInputTree};
use crate::routes::{DiscoveredPage, RouteTable, rewrite_anchor_href};
use crate::util::sanitize_slug_segment;

/// Maximum imported page title length in Unicode scalar values (ingest cap, v0.4.1 review F-07).
const MAX_TITLE_CHARS: usize = 256;
/// Maximum imported page description length in UTF-8 bytes (2 KiB, ingest cap, v0.4.1 review F-07).
const MAX_DESCRIPTION_BYTES: usize = 2 * 1024;

struct ConvertCtx<'a> {
    tree: &'a ImportInputTree,
    table: &'a RouteTable,
    page: &'a DiscoveredPage,
    assets: &'a mut AssetCollector,
    media: &'a mut BTreeMap<String, MediaAsset>,
    referenced_source_assets: &'a mut BTreeSet<String>,
    url_rewrites: &'a mut Vec<crate::routes::UrlRewrite>,
    diagnostics: &'a mut Vec<ImportDiagnostic>,
    used_dom_ids: BTreeSet<String>,
    source_css_noted: bool,
    script_noted: bool,
    form_noted: bool,
}

impl<'a> ConvertCtx<'a> {
    fn diag_warning(&mut self, code: &str, message: impl Into<String>) {
        self.diagnostics.push(ImportDiagnostic::warning(
            code,
            &self.page.source_path,
            Some(self.page.route.clone()),
            message,
        ));
    }

    fn diag_info(&mut self, code: &str, message: impl Into<String>) {
        self.diagnostics.push(ImportDiagnostic::info(
            code,
            &self.page.source_path,
            Some(self.page.route.clone()),
            message,
        ));
    }

    fn take_safe_id(&mut self, raw: Option<&str>) -> Option<String> {
        let candidate = raw?.trim();
        if candidate.is_empty()
            || candidate.eq_ignore_ascii_case("main")
            || candidate.len() > 64
            || !candidate
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return None;
        }
        if self.used_dom_ids.insert(candidate.to_string()) {
            Some(candidate.to_string())
        } else {
            None
        }
    }
}

pub(crate) struct ConvertedSite {
    pub document: SiteDocument,
    pub imported_assets: Vec<ImportedAsset>,
    pub asset_manifest: crate::assets::AssetManifest,
    pub referenced_source_assets: BTreeSet<String>,
    pub page_titles: BTreeMap<String, String>,
}

/// Convert a discovered [`RouteTable`] into a deterministic, editable [`SiteDocument`].
pub(crate) fn convert_site(
    tree: &ImportInputTree,
    table: &RouteTable,
    url_rewrites: &mut Vec<crate::routes::UrlRewrite>,
    diagnostics: &mut Vec<ImportDiagnostic>,
) -> ConvertedSite {
    let mut collector = AssetCollector::new();
    let mut media: BTreeMap<String, MediaAsset> = BTreeMap::new();
    let mut referenced_source_assets = BTreeSet::new();
    let mut pages = Vec::with_capacity(table.pages.len());
    let mut page_titles = BTreeMap::new();
    let mut sitemap_routes = Vec::new();

    let mut site_locale = "en-US".to_string();
    let mut site_name = sanitize_display_name(&tree.source_name);

    for (idx, dpage) in table.pages.iter().enumerate() {
        let meta = extract_page_meta(&dpage.doc, &dpage.source_path);
        if idx == 0 {
            if let Some(lang) = &meta.lang {
                site_locale = lang.clone();
            }
            if !meta.title.is_empty() {
                site_name = meta.title.clone();
            }
        }
        if meta.has_external_css {
            diagnostics.push(ImportDiagnostic::info(
                "source_css_omitted",
                &dpage.source_path,
                Some(dpage.route.clone()),
                "linked source stylesheets were omitted from Solo IR (Solo applies a clean theme instead)",
            ));
        }

        let mut ctx = ConvertCtx {
            tree,
            table,
            page: dpage,
            assets: &mut collector,
            media: &mut media,
            referenced_source_assets: &mut referenced_source_assets,
            url_rewrites,
            diagnostics,
            used_dom_ids: BTreeSet::from(["main".to_string()]),
            source_css_noted: meta.has_external_css,
            script_noted: false,
            form_noted: false,
        };

        let body_roots = find_body_roots(&dpage.doc);
        let mut raw_nodes = Vec::new();
        for n in body_roots {
            convert_node(&mut ctx, n, &mut raw_nodes);
        }

        let title = if meta.title.is_empty() {
            default_title_for_route(&dpage.route)
        } else {
            meta.title
        };
        page_titles.insert(dpage.source_path.clone(), title.clone());

        let finalized_body = normalize_page_landmarks_and_headings(
            raw_nodes,
            &title,
            &site_name,
            dpage,
            ctx.diagnostics,
        );

        if !dpage.is_not_found && !meta.noindex {
            sitemap_routes.push(dpage.route.clone());
        }

        pages.push(Page {
            id: dpage.page_id.clone(),
            route: RoutePattern::Static {
                path: dpage.route.clone(),
            },
            title,
            description: meta.description,
            canonical: None,
            noindex: meta.noindex,
            is_not_found: dpage.is_not_found,
            open_graph: None,
            json_ld: Vec::new(),
            scripts: Vec::new(),
            body: finalized_body,
            translations: BTreeMap::new(),
        });
    }

    if pages.is_empty() {
        pages.push(placeholder_page());
    }

    let stripped_source = tree
        .source_name
        .trim_end_matches(".zip")
        .trim_end_matches(".ZIP");
    let slug_source = if !stripped_source.is_empty() {
        stripped_source
    } else {
        site_name.as_str()
    };
    let slug = sanitize_slug_segment(slug_source, 40, "imported-site");

    let mut doc = SiteDocument {
        schema_version: 1,
        slug,
        name: if site_name.trim().is_empty() {
            "Imported Site".to_string()
        } else {
            site_name
        },
        locale: site_locale,
        base_url: "https://imported-site.example".to_string(),
        tokens: default_import_tokens(),
        breakpoints: Vec::new(),
        styles: default_import_styles(),
        components: BTreeMap::new(),
        forms: BTreeMap::new(),
        collections: Vec::new(),
        commerce: None,
        locales: Vec::new(),
        faqs: BTreeMap::new(),
        events: None,
        bookings: None,
        search: None,
        analytics: None,
        consent: None,
        announcement: None,
        popup: None,
        social_links: Vec::new(),
        pages,
        seo: SeoMeta {
            title_template: None,
            default_description: None,
            robots_allow: Vec::new(),
            robots_disallow: Vec::new(),
            sitemap_routes,
            redirects: Vec::new(),
        },
        media,
        scripts: Vec::new(),
        data: BTreeMap::new(),
        metadata: BTreeMap::new(),
    };

    match assign_stable_ids(&doc) {
        Ok((upgraded, _)) => doc = upgraded,
        Err(err) => diagnostics.push(ImportDiagnostic::error(
            "ir_uid_assignment_failed",
            &tree.source_name,
            None,
            format!("failed to assign stable node IDs: {err}"),
        )),
    }

    for err in validate_ir(&doc) {
        diagnostics.push(ImportDiagnostic::error(
            "ir_validation_failed",
            err.path,
            None,
            err.message,
        ));
    }

    let (imported_assets, asset_manifest) = collector.finish();
    ConvertedSite {
        document: doc,
        imported_assets,
        asset_manifest,
        referenced_source_assets,
        page_titles,
    }
}

struct PageMeta {
    title: String,
    description: Option<String>,
    lang: Option<String>,
    noindex: bool,
    has_external_css: bool,
}

/// Truncate `text` to at most `max_chars` Unicode scalars, ending on a char boundary.
fn cap_text_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => text[..byte_idx].to_string(),
        None => text.to_string(),
    }
}

/// Truncate `text` to at most `max_bytes` UTF-8 bytes, backing off to a char boundary.
fn cap_text_bytes(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

fn extract_page_meta(doc: &HtmlDocument, _source_path: &str) -> PageMeta {
    let mut meta = PageMeta {
        title: String::new(),
        description: None,
        lang: None,
        noindex: false,
        has_external_css: false,
    };
    walk_meta(&doc.children, &mut meta);
    // Cap untrusted ingest dimensions once, here: titles and descriptions flow
    // into IR JSON, `SiteDocument.name` (derived from the first page title),
    // and the compiled `<title>`, so the caps cover all of them transitively.
    meta.title = cap_text_chars(&meta.title, MAX_TITLE_CHARS);
    if let Some(description) = meta.description.as_deref() {
        meta.description = Some(cap_text_bytes(description, MAX_DESCRIPTION_BYTES));
    }
    meta
}

fn walk_meta(nodes: &[HtmlNode], meta: &mut PageMeta) {
    for node in nodes {
        let HtmlNode::Element(el) = node else {
            continue;
        };
        if el.tag == "html"
            && meta.lang.is_none()
            && let Some(lang) = el.attr("lang")
        {
            let clean = lang.trim();
            if !clean.is_empty()
                && clean.len() <= 32
                && clean
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                meta.lang = Some(clean.to_string());
            }
        } else if el.tag == "title" && meta.title.is_empty() {
            let t = normalize_inline_ws(&el.text_content());
            if !t.is_empty() {
                meta.title = t;
            }
        } else if el.tag == "meta" {
            let name = el.attr("name").unwrap_or("").trim().to_ascii_lowercase();
            let content = el.attr("content").unwrap_or("").trim();
            if name == "description" && !content.is_empty() && meta.description.is_none() {
                meta.description = Some(normalize_inline_ws(content));
            } else if name == "robots" && content.to_ascii_lowercase().contains("noindex") {
                meta.noindex = true;
            }
        } else if el.tag == "link"
            && el
                .attr("rel")
                .is_some_and(|r| r.to_ascii_lowercase().split_whitespace().any(|tok| tok == "stylesheet"))
        {
            meta.has_external_css = true;
        }
        walk_meta(&el.children, meta);
    }
}

fn find_body_roots(doc: &HtmlDocument) -> &[HtmlNode] {
    if let Some(body) = find_tag(&doc.children, "body") {
        return &body.children;
    }
    if let Some(html) = find_tag(&doc.children, "html") {
        return &html.children;
    }
    &doc.children
}

fn find_tag<'a>(nodes: &'a [HtmlNode], target: &str) -> Option<&'a HtmlElement> {
    for node in nodes {
        if let HtmlNode::Element(el) = node {
            if el.tag == target {
                return Some(el);
            }
            if let Some(found) = find_tag(&el.children, target) {
                return Some(found);
            }
        }
    }
    None
}

fn convert_node(ctx: &mut ConvertCtx<'_>, node: &HtmlNode, out: &mut Vec<Node>) {
    match node {
        HtmlNode::Text(raw) => {
            let collapsed = collapse_text(raw);
            if !collapsed.is_empty() {
                out.push(Node::Text {
                    uid: None,
                    value: collapsed,
                });
            }
        }
        HtmlNode::Element(el) => convert_element(ctx, el, out),
    }
}

fn convert_element(ctx: &mut ConvertCtx<'_>, el: &HtmlElement, out: &mut Vec<Node>) {
    let tag = el.tag.as_str();

    // Check stripped inline style / event handlers for diagnostics.
    if el.attrs.contains_key("style") && !ctx.source_css_noted {
        ctx.source_css_noted = true;
        ctx.diag_info(
            "source_css_omitted",
            "inline style attributes were stripped (Solo emits token-driven CSS only)",
        );
    }
    for attr_k in el.attrs.keys() {
        if attr_k.len() > 2 && attr_k.starts_with("on") && attr_k.as_bytes()[2].is_ascii_alphabetic() {
            ctx.diag_warning(
                "unsafe_attribute_stripped",
                format!("event handler attribute '{attr_k}' on <{tag}> was stripped"),
            );
        }
    }

    match tag {
        // Head / metadata / document wrappers stripped from body
        "head" | "title" | "meta" | "link" | "base" => {}
        "html" | "body" => {
            for child in &el.children {
                convert_node(ctx, child, out);
            }
        }
        "script" | "noscript" | "template" => {
            if tag == "script" && !ctx.script_noted {
                ctx.script_noted = true;
                ctx.diag_warning(
                    "script_omitted",
                    "source <script> elements were omitted; interactive behaviors must be rebuilt natively",
                );
            }
        }
        "style" => {
            if !ctx.source_css_noted {
                ctx.source_css_noted = true;
                ctx.diag_info(
                    "source_css_omitted",
                    "inline <style> blocks were omitted from Solo IR (Solo applies a clean theme instead)",
                );
            }
        }
        "form" | "input" | "select" | "textarea" | "button" | "fieldset" => {
            if !ctx.form_noted {
                ctx.form_noted = true;
                ctx.diag_warning(
                    "form_omitted_rebuild_manually",
                    format!(
                        "source <{tag}> form control was omitted; rebuild forms using Solo's Turnstile Form Builder"
                    ),
                );
            }
        }
        "iframe" | "object" | "embed" | "applet" | "video" | "audio" | "canvas" | "svg"
        | "math" | "portal" | "fencedframe" | "map" | "area" | "source" | "track" => {
            ctx.diag_warning(
                "unsupported_element_omitted",
                format!("unsupported <{tag}> element was omitted during static import"),
            );
        }
        "picture" => {
            // Preserve the fallback <img> inside <picture> while diagnosing <source> elements.
            let has_source = el
                .children
                .iter()
                .any(|c| matches!(c, HtmlNode::Element(sub) if sub.tag == "source"));
            if has_source {
                ctx.diag_info(
                    "picture_source_simplified",
                    "<picture> <source> variants were simplified to the inner <img> raster asset",
                );
            }
            for child in &el.children {
                if let HtmlNode::Element(sub) = child
                    && sub.tag == "img"
                {
                    convert_element(ctx, sub, out);
                }
            }
        }
        "img" => convert_img(ctx, el, out),
        "a" => convert_anchor(ctx, el, out),
        "table" => convert_table(ctx, el, out),
        "br" | "hr" => {
            out.push(Node::Element {
                uid: None,
                id: None,
                tag: tag.to_string(),
                attrs: BTreeMap::new(),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: Vec::new(),
            });
        }
        "header" | "nav" | "main" | "section" | "article" | "aside" | "footer" | "figure"
        | "figcaption" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "blockquote" | "pre"
        | "ul" | "ol" | "li" | "dl" | "dt" | "dd" | "strong" | "b" | "em" | "i" | "code"
        | "small" | "mark" | "abbr" | "time" | "sub" | "sup" => {
            let norm_tag = match tag {
                "b" => "strong",
                "i" => "em",
                other => other,
            };
            let mut attrs = BTreeMap::new();
            if norm_tag == "nav"
                && let Some(aria) = el.attr("aria-label")
                && !aria.trim().is_empty()
            {
                attrs.insert("aria-label".to_string(), normalize_inline_ws(aria));
            }
            if norm_tag == "abbr"
                && let Some(t) = el.attr("title")
                && !t.trim().is_empty()
            {
                attrs.insert("title".to_string(), normalize_inline_ws(t));
            }
            if norm_tag == "time"
                && let Some(dt) = el.attr("datetime")
                && !dt.trim().is_empty()
            {
                attrs.insert("datetime".to_string(), normalize_inline_ws(dt));
            }

            let safe_id = ctx.take_safe_id(el.attr("id"));
            let mut children = Vec::new();
            for child in &el.children {
                convert_node(ctx, child, &mut children);
            }
            trim_boundary_whitespace(&mut children);

            if is_empty_inline_or_container(norm_tag, &children) {
                return;
            }

            out.push(Node::Element {
                uid: None,
                id: safe_id,
                tag: norm_tag.to_string(),
                attrs,
                classes: Vec::new(),
                style_refs: Vec::new(),
                children,
            });
        }
        // Unwrap generic containers (`div`, `span`, etc.) while keeping safe anchor IDs if needed.
        _ => {
            let safe_id = ctx.take_safe_id(el.attr("id"));
            let mut inner = Vec::new();
            for child in &el.children {
                convert_node(ctx, child, &mut inner);
            }
            if let Some(id_val) = safe_id
                && !inner.is_empty()
            {
                let has_block = inner.iter().any(|n| matches!(n, Node::Element { tag, .. } if is_block_tag(tag)));
                let wrapper_tag = if has_block { "section" } else { "div" };
                out.push(Node::Element {
                    uid: None,
                    id: Some(id_val),
                    tag: wrapper_tag.to_string(),
                    attrs: BTreeMap::new(),
                    classes: Vec::new(),
                    style_refs: Vec::new(),
                    children: inner,
                });
            } else {
                out.extend(inner);
            }
        }
    }
}

fn convert_img(ctx: &mut ConvertCtx<'_>, el: &HtmlElement, out: &mut Vec<Node>) {
    let raw_src = el.attr("src").unwrap_or("");
    let route = Some(ctx.page.route.clone());
    let Some(asset) = ctx.assets.resolve_image_ref(
        ctx.tree,
        &ctx.page.source_path,
        route.as_deref(),
        raw_src,
        ctx.diagnostics,
    ) else {
        return;
    };
    for p in &asset.source_paths {
        ctx.referenced_source_assets.insert(p.clone());
    }

    let role_decorative = el
        .attr("role")
        .is_some_and(|r| matches!(r.trim().to_ascii_lowercase().as_str(), "presentation" | "none"));
    let alt_opt = el.attr("alt").map(normalize_inline_ws);

    if let Some(alt_text) = alt_opt.filter(|s| !s.is_empty()).filter(|_| !role_decorative) {
        insert_media_img(ctx, &asset, alt_text, false, el.attr("id"), out);
    } else if role_decorative || el.attr("alt").is_some() {
        insert_media_img(ctx, &asset, String::new(), true, el.attr("id"), out);
    } else {
        // Never invent alt text! Copy the raster asset cleanly, link directly via `/assets/...`,
        // and surface a publish-readiness warning (`missing_image_alt`) so the user supplies alt
        // before export/publish.
        ctx.diag_warning(
            "missing_image_alt",
            format!(
                "image '{}' is missing an alt attribute; add descriptive alt text (or alt=\"\" if decorative) before publishing",
                asset.src
            ),
        );
        out.push(Node::Element {
            uid: None,
            id: ctx.take_safe_id(el.attr("id")),
            tag: "img".to_string(),
            attrs: BTreeMap::from([
                ("src".to_string(), asset.src),
                ("width".to_string(), asset.width.to_string()),
                ("height".to_string(), asset.height.to_string()),
            ]),
            classes: Vec::new(),
            style_refs: Vec::new(),
            children: Vec::new(),
        });
    }
}

fn insert_media_img(
    ctx: &mut ConvertCtx<'_>,
    asset: &ImportedAsset,
    alt: String,
    decorative: bool,
    dom_id: Option<&str>,
    out: &mut Vec<Node>,
) {
    ctx.media.entry(asset.id.clone()).or_insert_with(|| MediaAsset {
        id: asset.id.clone(),
        src: asset.src.clone(),
        content_type: asset.content_type.clone(),
        bytes: asset.bytes,
        width: asset.width,
        height: asset.height,
        alt: alt.clone(),
        decorative,
        focal_point: None,
        crop: None,
        sizes: None,
    });
    out.push(Node::Element {
        uid: None,
        id: ctx.take_safe_id(dom_id),
        tag: "img".to_string(),
        attrs: BTreeMap::from([
            ("src".to_string(), format!("media:{}", asset.id)),
            ("alt".to_string(), alt),
        ]),
        classes: Vec::new(),
        style_refs: Vec::new(),
        children: Vec::new(),
    });
}

fn convert_anchor(ctx: &mut ConvertCtx<'_>, el: &HtmlElement, out: &mut Vec<Node>) {
    // Drop source skip links — Solo emits a standardized skip link (`#main`).
    let text_preview = normalize_inline_ws(&el.text_content());
    if el.attr("href") == Some("#main") && text_preview.to_ascii_lowercase().contains("skip") {
        return;
    }

    let rewritten = rewrite_anchor_href(
        el,
        ctx.page,
        ctx.table,
        ctx.url_rewrites,
        ctx.diagnostics,
    );

    let mut children = Vec::new();
    for child in &el.children {
        convert_node(ctx, child, &mut children);
    }
    trim_boundary_whitespace(&mut children);

    let Some(href) = rewritten else {
        // Unsafe or missing href: preserve readable inner content without broken link tag.
        out.extend(children);
        return;
    };

    if children.is_empty() {
        return;
    }

    let mut attrs = BTreeMap::from([("href".to_string(), href)]);
    if let Some(aria) = el.attr("aria-label")
        && !aria.trim().is_empty()
    {
        attrs.insert("aria-label".to_string(), normalize_inline_ws(aria));
    }

    out.push(Node::Element {
        uid: None,
        id: ctx.take_safe_id(el.attr("id")),
        tag: "a".to_string(),
        attrs,
        classes: Vec::new(),
        style_refs: Vec::new(),
        children,
    });
}

fn convert_table(ctx: &mut ConvertCtx<'_>, el: &HtmlElement, out: &mut Vec<Node>) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    collect_table_rows(&el.children, &mut rows);
    if rows.is_empty() {
        return;
    }
    ctx.diag_warning(
        "table_flattened_to_text",
        "HTML <table> was flattened into a semantic list preserving readable cell text",
    );
    let items: Vec<Node> = rows
        .into_iter()
        .filter_map(|cells| {
            let line = cells.join(" — ");
            if line.is_empty() {
                None
            } else {
                Some(Node::Element {
                    uid: None,
                    id: None,
                    tag: "li".to_string(),
                    attrs: BTreeMap::new(),
                    classes: Vec::new(),
                    style_refs: Vec::new(),
                    children: vec![Node::Text {
                        uid: None,
                        value: line,
                    }],
                })
            }
        })
        .collect();
    if !items.is_empty() {
        out.push(Node::Element {
            uid: None,
            id: ctx.take_safe_id(el.attr("id")),
            tag: "ul".to_string(),
            attrs: BTreeMap::new(),
            classes: Vec::new(),
            style_refs: Vec::new(),
            children: items,
        });
    }
}

fn collect_table_rows(nodes: &[HtmlNode], rows: &mut Vec<Vec<String>>) {
    for node in nodes {
        let HtmlNode::Element(el) = node else {
            continue;
        };
        if el.tag == "tr" {
            let mut cells = Vec::new();
            for cell in &el.children {
                if let HtmlNode::Element(cel) = cell
                    && matches!(cel.tag.as_str(), "th" | "td")
                {
                    let txt = normalize_inline_ws(&nodes_text(&cel.children));
                    if !txt.is_empty() {
                        cells.push(txt);
                    }
                }
            }
            if !cells.is_empty() {
                rows.push(cells);
            }
        } else {
            collect_table_rows(&el.children, rows);
        }
    }
}

fn normalize_page_landmarks_and_headings(
    nodes: Vec<Node>,
    page_title: &str,
    site_name: &str,
    page: &DiscoveredPage,
    diagnostics: &mut Vec<ImportDiagnostic>,
) -> Vec<Node> {
    let mut header_node: Option<Node> = None;
    let mut main_node: Option<Node> = None;
    let mut footer_node: Option<Node> = None;
    let mut loose_before_main: Vec<Node> = Vec::new();
    let mut loose_after_main: Vec<Node> = Vec::new();

    for node in nodes {
        match &node {
            Node::Element { tag, .. } if tag == "header" && header_node.is_none() => {
                header_node = Some(node);
            }
            Node::Element { tag, .. } if tag == "main" && main_node.is_none() => {
                main_node = Some(normalize_main_node(node));
            }
            Node::Element { tag, .. } if tag == "main" => {
                diagnostics.push(ImportDiagnostic::info(
                    "duplicate_main_demoted",
                    &page.source_path,
                    Some(page.route.clone()),
                    "extra <main> landmark was converted to <section>",
                ));
                if let Node::Element {
                    uid,
                    id,
                    attrs,
                    classes,
                    style_refs,
                    children,
                    ..
                } = node
                {
                    let sec = Node::Element {
                        uid,
                        id,
                        tag: "section".to_string(),
                        attrs,
                        classes,
                        style_refs,
                        children,
                    };
                    loose_after_main.push(sec);
                }
            }
            Node::Element { tag, .. } if tag == "footer" && footer_node.is_none() => {
                footer_node = Some(node);
            }
            _ => {
                if main_node.is_none() {
                    loose_before_main.push(node);
                } else {
                    loose_after_main.push(node);
                }
            }
        }
    }

    if header_node.is_none() {
        // Move leading standalone <nav> into synthesized <header> if present before <main>.
        let mut header_children = Vec::new();
        let mut remaining_before = Vec::new();
        for item in loose_before_main {
            if matches!(&item, Node::Element { tag, .. } if tag == "nav") && header_children.is_empty() {
                header_children.push(item);
            } else {
                remaining_before.push(item);
            }
        }
        loose_before_main = remaining_before;
        if header_children.is_empty() {
            header_children.push(Node::Element {
                uid: None,
                id: None,
                tag: "p".to_string(),
                attrs: BTreeMap::new(),
                classes: vec!["site-title".to_string()],
                style_refs: Vec::new(),
                children: vec![Node::Text {
                    uid: None,
                    value: site_name.to_string(),
                }],
            });
        }
        header_node = Some(Node::Element {
            uid: None,
            id: None,
            tag: "header".to_string(),
            attrs: BTreeMap::new(),
            classes: Vec::new(),
            style_refs: Vec::new(),
            children: header_children,
        });
        diagnostics.push(ImportDiagnostic::info(
            "landmark_synthesized",
            &page.source_path,
            Some(page.route.clone()),
            "synthesized missing <header> landmark for WCAG 2.2 AA compliance",
        ));
    }

    let main_el = match main_node {
        Some(mut m) => {
            if let Node::Element { children, .. } = &mut m {
                if !loose_before_main.is_empty() {
                    let mut combined = loose_before_main;
                    combined.append(children);
                    *children = combined;
                }
                if !loose_after_main.is_empty() {
                    children.extend(loose_after_main);
                }
            }
            m
        }
        None => {
            diagnostics.push(ImportDiagnostic::info(
                "landmark_synthesized",
                &page.source_path,
                Some(page.route.clone()),
                "synthesized missing <main id=\"main\" tabindex=\"-1\"> landmark",
            ));
            let mut combined = loose_before_main;
            combined.extend(loose_after_main);
            Node::Element {
                uid: None,
                id: Some("main".to_string()),
                tag: "main".to_string(),
                attrs: BTreeMap::from([("tabindex".to_string(), "-1".to_string())]),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: combined,
            }
        }
    };

    if footer_node.is_none() {
        diagnostics.push(ImportDiagnostic::info(
            "landmark_synthesized",
            &page.source_path,
            Some(page.route.clone()),
            "synthesized missing <footer> landmark for WCAG 2.2 AA compliance",
        ));
        footer_node = Some(Node::Element {
            uid: None,
            id: None,
            tag: "footer".to_string(),
            attrs: BTreeMap::new(),
            classes: Vec::new(),
            style_refs: Vec::new(),
            children: vec![Node::Element {
                uid: None,
                id: None,
                tag: "p".to_string(),
                attrs: BTreeMap::new(),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: vec![Node::Text {
                    uid: None,
                    value: site_name.to_string(),
                }],
            }],
        });
    }

    let mut body = vec![
        Node::Element {
            uid: None,
            id: None,
            tag: "a".to_string(),
            attrs: BTreeMap::from([("href".to_string(), "#main".to_string())]),
            classes: vec!["skip-link".to_string()],
            style_refs: Vec::new(),
            children: vec![Node::Text {
                uid: None,
                value: "Skip to main content".to_string(),
            }],
        },
        header_node.expect("header synthesized"),
        main_el,
        footer_node.expect("footer synthesized"),
    ];

    repair_heading_hierarchy(&mut body, page_title, page, diagnostics);
    body
}

fn normalize_main_node(node: Node) -> Node {
    let Node::Element {
        uid,
        mut attrs,
        classes,
        style_refs,
        children,
        ..
    } = node
    else {
        return node;
    };
    attrs.insert("tabindex".to_string(), "-1".to_string());
    Node::Element {
        uid,
        id: Some("main".to_string()),
        tag: "main".to_string(),
        attrs,
        classes,
        style_refs,
        children,
    }
}

fn repair_heading_hierarchy(
    body: &mut [Node],
    page_title: &str,
    page: &DiscoveredPage,
    diagnostics: &mut Vec<ImportDiagnostic>,
) {
    let mut h1_seen = false;
    let mut prev_level: Option<u8> = None;
    let mut repaired = false;

    repair_walk(body, &mut h1_seen, &mut prev_level, &mut repaired);

    if !h1_seen {
        // Insert a top-level <h1> inside <main> using page_title.
        if let Some(Node::Element { children, .. }) = body
            .iter_mut()
            .find(|n| matches!(n, Node::Element { tag, .. } if tag == "main"))
        {
            children.insert(
                0,
                Node::Element {
                    uid: None,
                    id: None,
                    tag: "h1".to_string(),
                    attrs: BTreeMap::new(),
                    classes: Vec::new(),
                    style_refs: Vec::new(),
                    children: vec![Node::Text {
                        uid: None,
                        value: page_title.to_string(),
                    }],
                },
            );
            repaired = true;
        }
    }

    if repaired {
        diagnostics.push(ImportDiagnostic::info(
            "heading_repaired",
            &page.source_path,
            Some(page.route.clone()),
            "normalized heading hierarchy to one <h1> and sequential levels for WCAG 2.2 AA",
        ));
    }
}

fn repair_walk(
    nodes: &mut [Node],
    h1_seen: &mut bool,
    prev_level: &mut Option<u8>,
    repaired: &mut bool,
) {
    for node in nodes {
        let Node::Element { tag, children, .. } = node else {
            continue;
        };
        if let Some(orig) = heading_num(tag) {
            let new_lvl = if !*h1_seen {
                *h1_seen = true;
                1
            } else {
                let min_allowed = 2;
                let max_allowed = prev_level.map_or(2, |p| (p + 1).min(6));
                orig.clamp(min_allowed, max_allowed)
            };
            if new_lvl != orig {
                *tag = format!("h{new_lvl}");
                *repaired = true;
            }
            *prev_level = Some(new_lvl);
        }
        repair_walk(children, h1_seen, prev_level, repaired);
    }
}

fn heading_num(tag: &str) -> Option<u8> {
    match tag {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "header"
            | "nav"
            | "main"
            | "section"
            | "article"
            | "aside"
            | "footer"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "p"
            | "ul"
            | "ol"
            | "dl"
            | "blockquote"
            | "pre"
            | "figure"
            | "hr"
    )
}

fn is_empty_inline_or_container(tag: &str, children: &[Node]) -> bool {
    if matches!(tag, "br" | "hr" | "img") {
        return false;
    }
    children.is_empty()
}

fn trim_boundary_whitespace(nodes: &mut Vec<Node>) {
    if let Some(Node::Text { value, .. }) = nodes.first_mut() {
        let trimmed = value.trim_start().to_string();
        if trimmed.is_empty() {
            nodes.remove(0);
        } else {
            *value = trimmed;
        }
    }
    if let Some(Node::Text { value, .. }) = nodes.last_mut() {
        let trimmed = value.trim_end().to_string();
        if trimmed.is_empty() {
            nodes.pop();
        } else {
            *value = trimmed;
        }
    }
}

fn collapse_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_ws = false;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !last_ws {
                out.push(' ');
                last_ws = true;
            }
        } else {
            out.push(ch);
            last_ws = false;
        }
    }
    out
}

fn normalize_inline_ws(raw: &str) -> String {
    collapse_text(raw).trim().to_string()
}

fn default_title_for_route(route: &str) -> String {
    if route == "/" {
        return "Home".to_string();
    }
    if route == "/404" {
        return "Page Not Found".to_string();
    }
    let seg = route.trim_start_matches('/').replace(['-', '_', '/'], " ");
    if seg.is_empty() {
        "Imported Page".to_string()
    } else {
        seg.split_whitespace()
            .map(|w| {
                let mut chars = w.chars();
                match chars.next() {
                    Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn sanitize_display_name(raw: &str) -> String {
    let stripped = raw
        .trim_end_matches(".zip")
        .trim_end_matches(".ZIP")
        .replace(['_', '-'], " ");
    let clean = normalize_inline_ws(&stripped);
    if clean.is_empty() {
        "Imported Site".to_string()
    } else {
        clean
    }
}

fn placeholder_page() -> Page {
    Page {
        id: "index".to_string(),
        route: RoutePattern::Static {
            path: "/".to_string(),
        },
        title: "Imported Site".to_string(),
        description: None,
        canonical: None,
        noindex: false,
        is_not_found: false,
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
                children: vec![Node::Text {
                    uid: None,
                    value: "Skip to main content".to_string(),
                }],
            },
            Node::Element {
                uid: None,
                id: None,
                tag: "header".to_string(),
                attrs: BTreeMap::new(),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: vec![Node::Text {
                    uid: None,
                    value: "Imported Site".to_string(),
                }],
            },
            Node::Element {
                uid: None,
                id: Some("main".to_string()),
                tag: "main".to_string(),
                attrs: BTreeMap::from([("tabindex".to_string(), "-1".to_string())]),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: vec![Node::Element {
                    uid: None,
                    id: None,
                    tag: "h1".to_string(),
                    attrs: BTreeMap::new(),
                    classes: Vec::new(),
                    style_refs: Vec::new(),
                    children: vec![Node::Text {
                        uid: None,
                        value: "Imported Site".to_string(),
                    }],
                }],
            },
            Node::Element {
                uid: None,
                id: None,
                tag: "footer".to_string(),
                attrs: BTreeMap::new(),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: vec![Node::Text {
                    uid: None,
                    value: "Imported Site".to_string(),
                }],
            },
        ],
        translations: BTreeMap::new(),
    }
}

fn default_import_tokens() -> DesignTokens {
    DesignTokens {
        colors: BTreeMap::from([
            ("bg".to_string(), "#FAF8F5".to_string()),
            ("surface".to_string(), "#FFFFFF".to_string()),
            ("text".to_string(), "#1A1A1A".to_string()),
            ("muted".to_string(), "#4A4A4A".to_string()),
            ("accent".to_string(), "#0B4F9C".to_string()),
            ("on-accent".to_string(), "#FFFFFF".to_string()),
        ]),
        fonts: FontTokens {
            body: "system-ui, -apple-system, \"Segoe UI\", Roboto, sans-serif".to_string(),
            heading: Some("Georgia, \"Times New Roman\", serif".to_string()),
            mono: Some("ui-monospace, SFMono-Regular, Menlo, monospace".to_string()),
        },
        spacing: BTreeMap::from([
            ("sm".to_string(), "0.75rem".to_string()),
            ("md".to_string(), "1.5rem".to_string()),
            ("lg".to_string(), "2.5rem".to_string()),
        ]),
        radii: BTreeMap::from([("md".to_string(), "0.5rem".to_string())]),
        contrast_pairs: vec![
            ContrastPair {
                foreground: "text".to_string(),
                background: "bg".to_string(),
                min_ratio: 4.5,
                usage: Some("Body text".to_string()),
            },
            ContrastPair {
                foreground: "text".to_string(),
                background: "surface".to_string(),
                min_ratio: 4.5,
                usage: Some("Surface cards".to_string()),
            },
            ContrastPair {
                foreground: "on-accent".to_string(),
                background: "accent".to_string(),
                min_ratio: 4.5,
                usage: Some("Accent links and buttons".to_string()),
            },
        ],
    }
}

fn style_rule(id: &str, selector: &str, pseudo: Option<&str>, pairs: &[(&str, &str)]) -> IrStyleRule {
    let mut declarations = BTreeMap::new();
    for (k, v) in pairs {
        declarations.insert((*k).to_string(), (*v).to_string());
    }
    IrStyleRule {
        id: id.to_string(),
        selector: selector.to_string(),
        breakpoint: None,
        pseudo: pseudo.map(str::to_string),
        declarations,
    }
}

fn default_import_styles() -> Vec<IrStyleRule> {
    vec![
        style_rule(
            "imp-body",
            "body",
            None,
            &[
                ("margin", "0"),
                ("font-family", "var(--font-body)"),
                ("line-height", "1.6"),
                ("background", "var(--bg)"),
                ("color", "var(--text)"),
            ],
        ),
        style_rule(
            "imp-skip",
            ".skip-link",
            None,
            &[
                ("position", "absolute"),
                ("left", "-9999px"),
                ("padding", "0.75rem 1rem"),
                ("background", "var(--accent)"),
                ("color", "var(--on-accent)"),
            ],
        ),
        style_rule(
            "imp-skip-focus",
            ".skip-link",
            Some(":focus"),
            &[("left", "1rem"), ("top", "1rem"), ("z-index", "100")],
        ),
        style_rule(
            "imp-landmarks",
            "header, main, footer",
            None,
            &[
                ("max-width", "62rem"),
                ("margin", "0 auto"),
                ("padding", "1.25rem 1.5rem"),
            ],
        ),
        style_rule(
            "imp-header",
            "header",
            None,
            &[
                ("border-bottom", "1px solid var(--muted)"),
                ("display", "flex"),
                ("flex-wrap", "wrap"),
                ("gap", "1rem"),
                ("align-items", "center"),
                ("justify-content", "space-between"),
            ],
        ),
        style_rule(
            "imp-nav-list",
            "nav ul",
            None,
            &[
                ("list-style", "none"),
                ("display", "flex"),
                ("flex-wrap", "wrap"),
                ("gap", "1rem"),
                ("padding", "0"),
                ("margin", "0"),
            ],
        ),
        style_rule(
            "imp-links",
            "a",
            None,
            &[
                ("color", "var(--accent)"),
                ("display", "inline-block"),
                ("min-height", "24px"),
                ("padding", "0.15rem 0.1rem"),
            ],
        ),
        style_rule(
            "imp-focus",
            "a, button",
            Some(":focus-visible"),
            &[("outline", "3px solid var(--accent)"), ("outline-offset", "2px")],
        ),
        style_rule(
            "imp-headings",
            "h1, h2, h3",
            None,
            &[
                ("font-family", "var(--font-heading)"),
                ("line-height", "1.25"),
                ("margin-top", "1.5rem"),
            ],
        ),
        style_rule(
            "imp-img",
            "img",
            None,
            &[
                ("max-width", "100%"),
                ("height", "auto"),
                ("display", "block"),
                ("border-radius", "var(--radius-md)"),
            ],
        ),
        style_rule(
            "imp-quote",
            "blockquote",
            None,
            &[
                ("margin", "1.25rem 0"),
                ("padding", "0.75rem 1rem"),
                ("border-left", "4px solid var(--accent)"),
                ("background", "var(--surface)"),
            ],
        ),
        style_rule(
            "imp-footer",
            "footer",
            None,
            &[
                ("border-top", "1px solid var(--muted)"),
                ("margin-top", "2rem"),
                ("color", "var(--muted)"),
            ],
        ),
    ]
}
