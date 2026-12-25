//! Build-time responsive `srcset` planning, crop/focal CSS emission, and
//! referenced-asset discovery (#99).
//!
//! Pure and `wasm32`-clean so native CLI and browser Wasm produce byte-identical
//! HTML and CSS while host `sws-cli` performs lossless image decoding/resizing.

use std::collections::{BTreeMap, BTreeSet};

use sws_css::CssRule;
use sws_ir::{MediaAsset, SiteDocument};

use crate::expand::{ExpandedBody, ExpandedNode, expand_page_body};

/// Responsive widths generated when the cropped source meets or exceeds them.
pub const RESPONSIVE_WIDTHS: &[u32] = &[400, 800, 1200];

/// Compute effective pixel `(width, height)` after applying normalized [`MediaAsset::crop`].
#[must_use]
pub fn effective_dimensions(asset: &MediaAsset) -> (u32, u32) {
    let base_w = asset.width.max(1);
    let base_h = asset.height.max(1);
    let Some(crop) = &asset.crop else {
        return (base_w, base_h);
    };
    let cw = ((f64::from(base_w) * crop.width).round() as u32).clamp(1, base_w);
    let ch = ((f64::from(base_h) * crop.height).round() as u32).clamp(1, base_h);
    (cw, ch)
}

/// Choose sorted, deduplicated responsive variant widths up to `min(effective_width, 1200)`.
#[must_use]
pub fn planned_variant_widths(effective_width: u32) -> Vec<u32> {
    let target = effective_width.max(1);
    let mut widths: Vec<u32> = RESPONSIVE_WIDTHS
        .iter()
        .copied()
        .filter(|&w| w <= target)
        .collect();
    if target <= 1200 && !widths.contains(&target) {
        widths.push(target);
    }
    if widths.is_empty() {
        widths.push(1200.min(target));
    }
    widths.sort_unstable();
    widths.dedup();
    widths
}

/// Deterministic public output path for one resized variant width (e.g. `/assets/hero-800w.png`).
#[must_use]
pub fn variant_path(asset: &MediaAsset, width: u32) -> String {
    let src = asset.src.trim();
    match src.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.contains('/') => {
            format!("{stem}-{width}w.{ext}")
        }
        _ => {
            let ext = match asset.content_type.as_str() {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/webp" => "webp",
                "image/gif" => "gif",
                "image/avif" => "avif",
                _ => "bin",
            };
            format!("{src}-{width}w.{ext}")
        }
    }
}

/// Resolve `"media:<id>"` or matching `asset.src` in `doc.media`.
#[must_use]
pub fn resolve_media_asset<'a>(doc: &'a SiteDocument, raw_src: &str) -> Option<&'a MediaAsset> {
    let trimmed = raw_src.trim();
    if let Some(id) = trimmed.strip_prefix("media:") {
        return doc.media.get(id.trim());
    }
    doc.media.values().find(|asset| asset.src == trimmed)
}

/// Scan already-expanded pages to find every referenced `MediaAsset::id`.
#[must_use]
pub(crate) fn referenced_media_ids_from_expanded(
    doc: &SiteDocument,
    expanded_bodies: &[ExpandedBody],
) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let mut stack: Vec<&ExpandedNode> = Vec::new();
    for body in expanded_bodies {
        stack.extend(body.nodes.iter());
    }
    while let Some(node) = stack.pop() {
        if let ExpandedNode::Element {
            tag,
            classes,
            children,
            ..
        } = node
        {
            if tag.eq_ignore_ascii_case("img") {
                for cls in classes {
                    if let Some(id) = cls.strip_prefix("sws-media-")
                        && doc.media.contains_key(id)
                    {
                        ids.insert(id.to_string());
                    }
                }
            }
            stack.extend(children.iter());
        }
    }
    ids
}

/// Expand `doc.pages` and collect referenced `MediaAsset::id` keys.
#[must_use]
pub fn referenced_media_ids(doc: &SiteDocument) -> BTreeSet<String> {
    if doc.media.is_empty() {
        return BTreeSet::new();
    }
    let expanded: Vec<ExpandedBody> = doc
        .pages
        .iter()
        .map(|page| expand_page_body(doc, &page.body))
        .collect();
    referenced_media_ids_from_expanded(doc, &expanded)
}

/// Collect direct `/assets/...` `<img src>` paths (for imported images lacking `alt` / `doc.media`).
#[must_use]
pub fn referenced_direct_asset_paths(doc: &SiteDocument) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    let mut stack: Vec<ExpandedNode> = Vec::new();
    for page in &doc.pages {
        let body = expand_page_body(doc, &page.body);
        stack.extend(body.nodes);
    }
    while let Some(node) = stack.pop() {
        if let ExpandedNode::Element {
            tag,
            attrs,
            classes,
            children,
            ..
        } = node
        {
            if tag.eq_ignore_ascii_case("img")
                && !classes.iter().any(|c| c.starts_with("sws-media-"))
                && let Some(src) = attrs.get("src")
            {
                let trimmed = src.trim();
                if trimmed.starts_with("/assets/")
                    && !trimmed.contains("..")
                    && !trimmed.contains('\\')
                {
                    paths.insert(trimmed.trim_start_matches('/').to_string());
                }
            }
            stack.extend(children);
        }
    }
    paths
}

/// Emit `.sws-media-<id>` layout, focal-point `object-position`, and `aspect-ratio` rules.
pub(crate) fn populate_media_css(
    sheet: &mut sws_css::Stylesheet,
    doc: &SiteDocument,
    referenced: &BTreeSet<String>,
) {
    for id in referenced {
        let Some(asset) = doc.media.get(id) else {
            continue;
        };
        let (eff_w, eff_h) = effective_dimensions(asset);
        let (fx, fy) = match &asset.focal_point {
            Some(fp) => (
                (fp.x.clamp(0.0, 1.0) * 100.0).round(),
                (fp.y.clamp(0.0, 1.0) * 100.0).round(),
            ),
            None => (50.0, 50.0),
        };
        let mut decls = BTreeMap::new();
        decls.insert("display".to_string(), "block".to_string());
        decls.insert("max-width".to_string(), "100%".to_string());
        decls.insert("height".to_string(), "auto".to_string());
        decls.insert("object-fit".to_string(), "cover".to_string());
        decls.insert("object-position".to_string(), format!("{fx:.0}% {fy:.0}%"));
        if asset.crop.is_some() {
            decls.insert("aspect-ratio".to_string(), format!("{eff_w} / {eff_h}"));
        }
        sheet.add_rule(CssRule {
            selector: format!(".sws-media-{id}"),
            breakpoint: None,
            pseudo: None,
            declarations: decls,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sws_ir::{CropRect, FocalPoint, Node, Page, RoutePattern};

    #[test]
    fn resolves_crop_widths_srcset_focal_css_and_unreferenced_exclusion() {
        let mut doc = SiteDocument {
            schema_version: 1,
            slug: "media-demo".to_string(),
            name: "Media Demo".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://media-demo.example".to_string(),
            ..Default::default()
        };
        doc.tokens.colors.insert("text".to_string(), "#111111".to_string());
        doc.tokens.colors.insert("bg".to_string(), "#FFFFFF".to_string());
        doc.tokens.contrast_pairs.push(sws_ir::ContrastPair {
            foreground: "text".to_string(),
            background: "bg".to_string(),
            min_ratio: 4.5,
            usage: Some("body".to_string()),
        });
        doc.media.insert(
            "hero".to_string(),
            MediaAsset {
                id: "hero".to_string(),
                src: "/assets/hero.png".to_string(),
                content_type: "image/png".to_string(),
                bytes: 24_000,
                width: 1600,
                height: 1000,
                alt: "Warm dining room table".to_string(),
                decorative: false,
                focal_point: Some(FocalPoint { x: 0.25, y: 0.75 }),
                crop: Some(CropRect {
                    x: 0.1,
                    y: 0.1,
                    width: 0.5,
                    height: 0.8,
                }),
                sizes: Some("(max-width: 768px) 100vw, 800px".to_string()),
            },
        );
        doc.media.insert(
            "unused".to_string(),
            MediaAsset {
                id: "unused".to_string(),
                src: "/assets/unused.png".to_string(),
                content_type: "image/png".to_string(),
                bytes: 12_000,
                width: 600,
                height: 400,
                alt: "Unused asset".to_string(),
                decorative: false,
                focal_point: None,
                crop: None,
                sizes: None,
            },
        );
        doc.pages.push(Page {
            id: "home".to_string(),
            route: RoutePattern::Static {
                path: "/".to_string(),
            },
            title: "Home".to_string(),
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
                        value: "Skip".to_string(),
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
                        value: "Header".to_string(),
                    }],
                },
                Node::Element {
                    uid: None,
                    id: Some("main".to_string()),
                    tag: "main".to_string(),
                    attrs: BTreeMap::from([("tabindex".to_string(), "-1".to_string())]),
                    classes: Vec::new(),
                    style_refs: Vec::new(),
                    children: vec![
                        Node::Element {
                            uid: None,
                            id: None,
                            tag: "h1".to_string(),
                            attrs: BTreeMap::new(),
                            classes: Vec::new(),
                            style_refs: Vec::new(),
                            children: vec![Node::Text {
                                uid: None,
                                value: "Media Demo".to_string(),
                            }],
                        },
                        Node::Element {
                            uid: None,
                            id: None,
                            tag: "img".to_string(),
                            attrs: BTreeMap::from([("src".to_string(), "media:hero".to_string())]),
                            classes: Vec::new(),
                            style_refs: Vec::new(),
                            children: Vec::new(),
                        },
                    ],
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
                        value: "Footer".to_string(),
                    }],
                },
            ],
            translations: BTreeMap::new(),
        });

        let refs = referenced_media_ids(&doc);
        assert!(refs.contains("hero"));
        assert!(!refs.contains("unused"));

        let compiled = crate::compile_site(&doc, None, &crate::CompileOptions::default())
            .expect("compile site with media");
        let html = compiled.files.get("index.html").expect("index.html");
        let css = compiled.files.get("styles.css").expect("styles.css");
        assert!(html.contains("src=\"/assets/hero-800w.png\""), "{html}");
        assert!(
            html.contains("srcset=\"/assets/hero-400w.png 400w, /assets/hero-800w.png 800w\""),
            "{html}"
        );
        assert!(html.contains("width=\"800\"") && html.contains("height=\"800\""), "{html}");
        assert!(html.contains("alt=\"Warm dining room table\""), "{html}");
        assert!(css.contains(".sws-media-hero {"));
        assert!(css.contains("object-position: 25% 75%;"));
        assert!(!css.contains(".sws-media-unused"));
    }

    #[test]
    fn gif_and_avif_pass_through_original_src_and_drop_stray_srcset() {
        let mut doc = SiteDocument {
            schema_version: 1,
            slug: "media-demo".to_string(),
            name: "Media Demo".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://media-demo.example".to_string(),
            ..Default::default()
        };
        doc.tokens.colors.insert("text".to_string(), "#111111".to_string());
        doc.tokens.colors.insert("bg".to_string(), "#FFFFFF".to_string());
        doc.tokens.contrast_pairs.push(sws_ir::ContrastPair {
            foreground: "text".to_string(),
            background: "bg".to_string(),
            min_ratio: 4.5,
            usage: Some("body".to_string()),
        });
        doc.media.insert(
            "spinner".to_string(),
            MediaAsset {
                id: "spinner".to_string(),
                src: "/assets/spinner.gif".to_string(),
                content_type: "image/gif".to_string(),
                bytes: 4_096,
                width: 480,
                height: 480,
                alt: "Loading spinner".to_string(),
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
        doc.pages.push(Page {
            id: "home".to_string(),
            route: RoutePattern::Static {
                path: "/".to_string(),
            },
            title: "Home".to_string(),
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
                        value: "Skip".to_string(),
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
                        value: "Header".to_string(),
                    }],
                },
                Node::Element {
                    uid: None,
                    id: None,
                    tag: "main".to_string(),
                    attrs: BTreeMap::from([
                        ("id".to_string(), "main".to_string()),
                        ("tabindex".to_string(), "-1".to_string()),
                    ]),
                    classes: Vec::new(),
                    style_refs: Vec::new(),
                    children: vec![
                        Node::Element {
                            uid: None,
                            id: None,
                            tag: "h1".to_string(),
                            attrs: BTreeMap::new(),
                            classes: Vec::new(),
                            style_refs: Vec::new(),
                            children: vec![Node::Text {
                                uid: None,
                                value: "Passthrough".to_string(),
                            }],
                        },
                        // GIF with author-supplied stray srcset/imagesrcset pointing at
                        // variants that are never written.
                        Node::Element {
                            uid: None,
                            id: None,
                            tag: "img".to_string(),
                            attrs: BTreeMap::from([
                                ("src".to_string(), "media:spinner".to_string()),
                                (
                                    "srcset".to_string(),
                                    "/assets/spinner-400w.gif 400w".to_string(),
                                ),
                                (
                                    "imagesrcset".to_string(),
                                    "/assets/spinner-400w.gif 400w".to_string(),
                                ),
                            ]),
                            classes: Vec::new(),
                            style_refs: Vec::new(),
                            children: Vec::new(),
                        },
                        // AVIF without stray attrs: plain passthrough coverage.
                        Node::Element {
                            uid: None,
                            id: None,
                            tag: "img".to_string(),
                            attrs: BTreeMap::from([("src".to_string(), "media:badge".to_string())]),
                            classes: Vec::new(),
                            style_refs: Vec::new(),
                            children: Vec::new(),
                        },
                    ],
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
                        value: "Footer".to_string(),
                    }],
                },
            ],
            translations: BTreeMap::new(),
        });

        let refs = referenced_media_ids(&doc);
        assert!(refs.contains("spinner"));
        assert!(refs.contains("badge"));

        let compiled = crate::compile_site(&doc, None, &crate::CompileOptions::default())
            .expect("compile site with gif/avif media");
        let html = compiled.files.get("index.html").expect("index.html");
        // Originals pass through unchanged; no -Nw variant URLs may appear anywhere.
        assert!(html.contains("src=\"/assets/spinner.gif\""), "{html}");
        assert!(html.contains("src=\"/assets/badge.avif\""), "{html}");
        assert!(html.contains("width=\"480\"") && html.contains("height=\"480\""), "{html}");
        assert!(html.contains("alt=\"Loading spinner\""), "{html}");
        assert!(!html.contains("srcset"), "{html}");
        assert!(!html.contains("sizes"), "{html}");
        assert!(!html.contains("spinner-"), "{html}");
        assert!(!html.contains("badge-"), "{html}");
        let css = compiled.files.get("styles.css").expect("styles.css");
        assert!(css.contains(".sws-media-spinner {"));
        assert!(css.contains(".sws-media-badge {"));
    }
}
