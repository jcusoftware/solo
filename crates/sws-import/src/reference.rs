//! Session-only, bounded inert Original Reference HTML/CSS preview builder (#87).
//!
//! Produces a self-contained HTML document safe to render inside `<iframe sandbox="">`
//! with zero scripts, zero external network requests, zero form submissions, and
//! zero outbound link navigation.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sws_assets::validate::sniff;
use sws_ir::validate::CARDLESS_MAX_MEDIA_BYTES;

use crate::assets::{ImportedAsset, is_allowlisted_raster};
use crate::html::{HtmlDocument, HtmlElement, HtmlNode};
use crate::input::{ImportInputTree, ImportLimits, resolve_local_ref};
use crate::util::base64_encode;

/// Hardened CSP embedded in `<head>` of every inert reference preview document.
///
/// Cross-link (v0.4.1 review F-16): the golden profile
/// `crates/sws-security/profiles/import-reference.headers` documents this same
/// directive contract (plus the header-only `frame-ancestors 'none'` fail-closed
/// default) for a future HTTP-serving path. No Worker emits that profile today;
/// the enforcement point is this meta tag inside the `<iframe sandbox="">` srcdoc
/// document. Keep the two in sync if either changes.
pub const INERT_REFERENCE_CSP: &str = "default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

/// Session-only inert reference preview for one imported page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferencePreview {
    pub source_path: String,
    pub route: String,
    pub srcdoc_html: String,
    pub css_bytes_used: usize,
    pub css_truncated: bool,
    pub omitted_items: Vec<String>,
}

/// Build an inert, session-only reference preview for `source_path` from `tree`.
#[must_use]
pub fn build_reference_preview(
    tree: &ImportInputTree,
    doc: &HtmlDocument,
    source_path: &str,
    route: &str,
    imported_assets: &[ImportedAsset],
    limits: &ImportLimits,
) -> ReferencePreview {
    let mut data_uris_by_source_path: BTreeMap<String, String> = BTreeMap::new();
    for asset in imported_assets {
        let uri = format!("data:{};base64,{}", asset.content_type, base64_encode(&asset.data));
        for sp in &asset.source_paths {
            data_uris_by_source_path.insert(sp.clone(), uri.clone());
        }
    }

    let mut omitted = BTreeSet::new();
    let mut css_buf = String::new();
    let mut css_truncated = false;
    let mut seen_css_paths = BTreeSet::new();

    collect_page_css(
        tree,
        &doc.children,
        source_path,
        limits.max_css_bytes,
        &mut seen_css_paths,
        &mut css_buf,
        &mut css_truncated,
        &mut omitted,
    );

    let sanitized_css = sanitize_css(
        &css_buf,
        tree,
        source_path,
        &mut data_uris_by_source_path,
        &mut omitted,
    );

    let body_nodes = find_body_slice(&doc.children);
    let mut body_html = String::new();
    render_inert_nodes(
        body_nodes,
        tree,
        source_path,
        &mut data_uris_by_source_path,
        &mut omitted,
        &mut body_html,
    );

    let title = extract_title(&doc.children).unwrap_or_else(|| route.to_string());
    let srcdoc_html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"{INERT_REFERENCE_CSP}\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<title>{}</title>\n<style>\nbody{{margin:1rem;font-family:system-ui,sans-serif;line-height:1.5;}}\nimg{{max-width:100%;height:auto;}}\na[data-sws-inert-href]{{cursor:not-allowed;opacity:0.85;}}\n{}\n</style>\n</head>\n<body>\n{}\n</body>\n</html>\n",
        esc_html_text(&title),
        sanitized_css,
        body_html
    );

    ReferencePreview {
        source_path: source_path.to_string(),
        route: route.to_string(),
        srcdoc_html,
        css_bytes_used: css_buf.len(),
        css_truncated,
        omitted_items: omitted.into_iter().collect(),
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_page_css(
    tree: &ImportInputTree,
    nodes: &[HtmlNode],
    source_path: &str,
    max_css_bytes: usize,
    seen_css_paths: &mut BTreeSet<String>,
    css_buf: &mut String,
    css_truncated: &mut bool,
    omitted: &mut BTreeSet<String>,
) {
    for node in nodes {
        let HtmlNode::Element(el) = node else {
            continue;
        };
        if el.tag == "link"
            && el
                .attr("rel")
                .is_some_and(|r| r.to_ascii_lowercase().split_whitespace().any(|t| t == "stylesheet"))
            && let Some(href) = el.attr("href")
        {
            let trimmed = href.trim();
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//") {
                omitted.insert(format!("Remote stylesheet omitted: {trimmed}"));
            } else if let Ok((resolved, _)) = resolve_local_ref(source_path, trimmed) {
                if seen_css_paths.insert(resolved.clone()) {
                    if let Some(bytes) = tree.get(&resolved) {
                        let text = String::from_utf8_lossy(bytes);
                        append_bounded_css(css_buf, &text, max_css_bytes, css_truncated);
                    } else {
                        omitted.insert(format!("Missing local stylesheet omitted: {resolved}"));
                    }
                }
            } else {
                omitted.insert(format!("Unsafe stylesheet reference omitted: {trimmed}"));
            }
        } else if el.tag == "style" {
            let text = el.text_content();
            append_bounded_css(css_buf, &text, max_css_bytes, css_truncated);
        }
        collect_page_css(
            tree,
            &el.children,
            source_path,
            max_css_bytes,
            seen_css_paths,
            css_buf,
            css_truncated,
            omitted,
        );
    }
}

fn append_bounded_css(buf: &mut String, chunk: &str, max_bytes: usize, truncated: &mut bool) {
    if buf.len() >= max_bytes {
        *truncated = true;
        return;
    }
    let remaining = max_bytes - buf.len();
    if chunk.len() <= remaining {
        buf.push_str(chunk);
        buf.push('\n');
    } else {
        let mut end = remaining;
        while end > 0 && !chunk.is_char_boundary(end) {
            end -= 1;
        }
        buf.push_str(&chunk[..end]);
        *truncated = true;
    }
}

fn sanitize_css(
    raw: &str,
    tree: &ImportInputTree,
    base_css_path: &str,
    data_uris: &mut BTreeMap<String, String>,
    omitted: &mut BTreeSet<String>,
) -> String {
    // Prevent style tag breakout and remove @import / legacy CSS script vectors.
    let no_breakout = raw.replace('<', " ");
    let mut cleaned = strip_case_insensitive_directives(&no_breakout);
    cleaned = rewrite_css_urls(&cleaned, tree, base_css_path, data_uris, omitted);
    cleaned
}

fn strip_case_insensitive_directives(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let mut i = 0usize;
    while i < input.len() {
        let rest_lower = &lower[i..];
        if rest_lower.starts_with("@import") {
            omitted_newline_or_semi(input, &mut i);
            continue;
        }
        if rest_lower.starts_with("expression(")
            || rest_lower.starts_with("behavior:")
            || rest_lower.starts_with("-moz-binding:")
        {
            out.push_str("none /* blocked */");
            while i < input.len() && !matches!(input.as_bytes()[i], b';' | b'}') {
                i += 1;
            }
            continue;
        }
        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn omitted_newline_or_semi(input: &str, i: &mut usize) {
    while *i < input.len() {
        let b = input.as_bytes()[*i];
        *i += 1;
        if b == b';' || b == b'\n' {
            break;
        }
    }
}

fn rewrite_css_urls(
    input: &str,
    tree: &ImportInputTree,
    base_path: &str,
    data_uris: &mut BTreeMap<String, String>,
    omitted: &mut BTreeSet<String>,
) -> String {
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let mut i = 0usize;
    while i < input.len() {
        if lower[i..].starts_with("url(")
            && let Some(close_rel) = input[i + 4..].find(')')
        {
            let inner = input[i + 4..i + 4 + close_rel]
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .trim();
            if let Some(data_uri) = resolve_preview_image_data_uri(tree, base_path, inner, data_uris) {
                out.push_str("url(\"");
                out.push_str(&data_uri);
                out.push_str("\")");
            } else {
                if !inner.is_empty() {
                    omitted.insert(format!("CSS url() asset omitted in preview: {inner}"));
                }
                out.push_str("none");
            }
            i += 4 + close_rel + 1;
            continue;
        }
        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn resolve_preview_image_data_uri(
    tree: &ImportInputTree,
    base_path: &str,
    raw_ref: &str,
    data_uris: &mut BTreeMap<String, String>,
) -> Option<String> {
    let trimmed = raw_ref.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("//")
        || lower.starts_with("data:")
    {
        return None;
    }
    let (resolved, _) = resolve_local_ref(base_path, trimmed).ok()?;
    if let Some(existing) = data_uris.get(&resolved) {
        return Some(existing.clone());
    }
    let bytes = tree.get(&resolved)?;
    if bytes.is_empty() || bytes.len() as u64 > CARDLESS_MAX_MEDIA_BYTES {
        return None;
    }
    let kind = sniff(bytes).filter(|k| is_allowlisted_raster(*k))?;
    let uri = format!("data:{};base64,{}", kind.mime(), base64_encode(bytes));
    data_uris.insert(resolved, uri.clone());
    Some(uri)
}

fn find_body_slice(nodes: &[HtmlNode]) -> &[HtmlNode] {
    for node in nodes {
        if let HtmlNode::Element(el) = node {
            if el.tag == "body" {
                return &el.children;
            }
            if el.tag == "html" {
                let inner = find_body_slice(&el.children);
                if !inner.is_empty() {
                    return inner;
                }
                return &el.children;
            }
        }
    }
    nodes
}

fn extract_title(nodes: &[HtmlNode]) -> Option<String> {
    for node in nodes {
        if let HtmlNode::Element(el) = node {
            if el.tag == "title" {
                let t = el.text_content().trim().to_string();
                if !t.is_empty() {
                    return Some(t);
                }
            }
            if let Some(found) = extract_title(&el.children) {
                return Some(found);
            }
        }
    }
    None
}

fn render_inert_nodes(
    nodes: &[HtmlNode],
    tree: &ImportInputTree,
    source_path: &str,
    data_uris: &mut BTreeMap<String, String>,
    omitted: &mut BTreeSet<String>,
    out: &mut String,
) {
    for node in nodes {
        match node {
            HtmlNode::Text(t) => out.push_str(&esc_html_text(t)),
            HtmlNode::Element(el) => {
                render_inert_element(el, tree, source_path, data_uris, omitted, out)
            }
        }
    }
}

fn render_inert_element(
    el: &HtmlElement,
    tree: &ImportInputTree,
    source_path: &str,
    data_uris: &mut BTreeMap<String, String>,
    omitted: &mut BTreeSet<String>,
    out: &mut String,
) {
    let tag = el.tag.as_str();
    if matches!(
        tag,
        "script"
            | "noscript"
            | "style"
            | "link"
            | "meta"
            | "base"
            | "iframe"
            | "object"
            | "embed"
            | "applet"
            | "svg"
            | "math"
            | "portal"
            | "fencedframe"
            | "head"
            | "title"
            | "source"
    ) {
        if matches!(tag, "script" | "iframe" | "svg" | "object" | "embed") {
            omitted.insert(format!("Active or unsupported <{tag}> element stripped in inert preview"));
        }
        return;
    }

    if !is_safe_tag(tag) {
        return;
    }

    out.push('<');
    out.push_str(tag);

    let mut has_disabled = false;
    for (k, v) in &el.attrs {
        if !is_safe_tag(k) {
            continue;
        }
        if k.starts_with("on") && k.len() > 2 {
            continue;
        }
        if matches!(
            k.as_str(),
            "srcdoc"
                | "formaction"
                | "ping"
                | "srcset"
                | "imagesrcset"
                | "target"
                | "action"
                | "method"
                | "enctype"
        ) {
            continue;
        }

        if (tag == "a" || tag == "area") && k == "href" {
            out.push_str(" data-sws-inert-href=\"");
            out.push_str(&esc_html_attr(v));
            out.push_str("\" role=\"link\" aria-disabled=\"true\" tabindex=\"-1\"");
            continue;
        }

        if tag == "img" && k == "src" {
            if let Some(uri) = resolve_preview_image_data_uri(tree, source_path, v, data_uris) {
                out.push_str(" src=\"");
                out.push_str(&uri);
                out.push('"');
            } else {
                omitted.insert(format!("Image omitted in inert preview: {v}"));
                out.push_str(" data-sws-omitted-src=\"true\"");
            }
            continue;
        }

        if k == "style" {
            let safe_inline = sanitize_css(v, tree, source_path, data_uris, omitted);
            if !safe_inline.trim().is_empty() {
                out.push_str(" style=\"");
                out.push_str(&esc_html_attr(&safe_inline));
                out.push('"');
            }
            continue;
        }

        if k == "disabled" {
            has_disabled = true;
        }

        out.push(' ');
        out.push_str(k);
        if !v.is_empty() {
            out.push_str("=\"");
            out.push_str(&esc_html_attr(v));
            out.push('"');
        }
    }

    if tag == "form" {
        out.push_str(" data-sws-inert-form=\"true\"");
    }
    if matches!(tag, "input" | "select" | "textarea" | "button") && !has_disabled {
        out.push_str(" disabled");
    }

    out.push('>');

    if is_void_html(tag) {
        return;
    }

    render_inert_nodes(&el.children, tree, source_path, data_uris, omitted, out);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

fn is_safe_tag(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_void_html(tag: &str) -> bool {
    matches!(
        tag,
        "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "param" | "source" | "track" | "wbr"
    )
}

fn esc_html_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn esc_html_attr(s: &str) -> String {
    esc_html_text(s).replace('"', "&quot;")
}
