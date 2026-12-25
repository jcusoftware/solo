//! Bundled self-hosted font catalog and usage resolver (#98).
//!
//! Stores only lightweight metadata (no embedded `.woff2` bytes) so browser and
//! Worker Wasm targets stay well below their compression budgets while native
//! `solo build` / `solo export` copy only referenced faces into `fonts/`.

use std::collections::BTreeSet;

use serde::Serialize;
use sws_css::{FontFaceRule, Stylesheet};
use sws_ir::FontTokens;

/// Metadata for a single self-hosted WOFF2 font face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BundledFontFace {
    pub weight: &'static str,
    pub style: &'static str,
    pub file: &'static str,
    pub path: &'static str,
    pub bytes: usize,
}

/// Metadata for a selectable font family in the self-hosted Builder picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BundledFontFamily {
    pub id: &'static str,
    pub name: &'static str,
    pub family: &'static str,
    pub category: &'static str,
    pub css_stack: &'static str,
    pub license: &'static str,
    pub license_file: Option<&'static str>,
    pub copyright: &'static str,
    pub faces: &'static [BundledFontFace],
}

const LIBERATION_SANS_FACES: &[BundledFontFace] = &[
    BundledFontFace {
        weight: "400",
        style: "normal",
        file: "liberation-sans-regular.woff2",
        path: "/fonts/liberation-sans-regular.woff2",
        bytes: 146_848,
    },
    BundledFontFace {
        weight: "700",
        style: "normal",
        file: "liberation-sans-bold.woff2",
        path: "/fonts/liberation-sans-bold.woff2",
        bytes: 148_384,
    },
];

const LIBERATION_SERIF_FACES: &[BundledFontFace] = &[
    BundledFontFace {
        weight: "400",
        style: "normal",
        file: "liberation-serif-regular.woff2",
        path: "/fonts/liberation-serif-regular.woff2",
        bytes: 146_960,
    },
    BundledFontFace {
        weight: "700",
        style: "normal",
        file: "liberation-serif-bold.woff2",
        path: "/fonts/liberation-serif-bold.woff2",
        bytes: 140_772,
    },
];

const LIBERATION_MONO_FACES: &[BundledFontFace] = &[BundledFontFace {
    weight: "400",
    style: "normal",
    file: "liberation-mono-regular.woff2",
    path: "/fonts/liberation-mono-regular.woff2",
    bytes: 126_076,
}];

/// Canonical self-hosted + system font choices aligned with `core/fonts/manifest.json`.
pub const BUNDLED_FONTS: &[BundledFontFamily] = &[
    BundledFontFamily {
        id: "system-sans",
        name: "System Sans",
        family: "system-ui",
        category: "sans-serif",
        css_stack: "system-ui, -apple-system, BlinkMacSystemFont, \"Segoe UI\", sans-serif",
        license: "System",
        license_file: None,
        copyright: "Operating system built-in UI sans font",
        faces: &[],
    },
    BundledFontFamily {
        id: "system-serif",
        name: "System Serif",
        family: "Georgia",
        category: "serif",
        css_stack: "Georgia, Cambria, \"Times New Roman\", serif",
        license: "System",
        license_file: None,
        copyright: "Operating system built-in serif font",
        faces: &[],
    },
    BundledFontFamily {
        id: "system-mono",
        name: "System Mono",
        family: "ui-monospace",
        category: "monospace",
        css_stack: "ui-monospace, \"SFMono-Regular\", Menlo, Consolas, monospace",
        license: "System",
        license_file: None,
        copyright: "Operating system built-in monospace font",
        faces: &[],
    },
    BundledFontFamily {
        id: "liberation-sans",
        name: "Liberation Sans",
        family: "Liberation Sans",
        category: "sans-serif",
        css_stack: "\"Liberation Sans\", system-ui, sans-serif",
        license: "OFL-1.1",
        license_file: Some("OFL-1.1-Liberation.txt"),
        copyright: "Copyright (c) 2012 Red Hat, Inc. / Google Corporation",
        faces: LIBERATION_SANS_FACES,
    },
    BundledFontFamily {
        id: "liberation-serif",
        name: "Liberation Serif",
        family: "Liberation Serif",
        category: "serif",
        css_stack: "\"Liberation Serif\", Georgia, serif",
        license: "OFL-1.1",
        license_file: Some("OFL-1.1-Liberation.txt"),
        copyright: "Copyright (c) 2012 Red Hat, Inc. / Google Corporation",
        faces: LIBERATION_SERIF_FACES,
    },
    BundledFontFamily {
        id: "liberation-mono",
        name: "Liberation Mono",
        family: "Liberation Mono",
        category: "monospace",
        css_stack: "\"Liberation Mono\", ui-monospace, monospace",
        license: "OFL-1.1",
        license_file: Some("OFL-1.1-Liberation.txt"),
        copyright: "Copyright (c) 2012 Red Hat, Inc. / Google Corporation",
        faces: LIBERATION_MONO_FACES,
    },
];

fn stack_references_family(stack: &str, font: &BundledFontFamily) -> bool {
    let lower_family = font.family.to_ascii_lowercase();
    let lower_id = font.id.to_ascii_lowercase();
    stack.split(',').any(|segment| {
        let cleaned = segment.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
        cleaned == lower_family || cleaned == lower_id
    })
}

/// Resolve all deduplicated `(family_name, face)` entries referenced by `tokens`.
#[must_use]
pub fn resolve_used_font_faces(tokens: &FontTokens) -> Vec<(&'static str, &'static BundledFontFace)> {
    let mut stacks = vec![tokens.body.as_str()];
    if let Some(h) = tokens.heading.as_deref() {
        stacks.push(h);
    }
    if let Some(m) = tokens.mono.as_deref() {
        stacks.push(m);
    }

    let mut seen_paths = BTreeSet::new();
    let mut out = Vec::new();
    for font in BUNDLED_FONTS {
        if font.faces.is_empty() {
            continue;
        }
        if stacks.iter().any(|s| stack_references_family(s, font)) {
            for face in font.faces {
                if seen_paths.insert(face.path) {
                    out.push((font.family, face));
                }
            }
        }
    }
    out
}

/// Append `@font-face` rules with `font-display: swap` ONLY for referenced faces.
pub(crate) fn populate_font_faces(sheet: &mut Stylesheet, tokens: &FontTokens) {
    for (family, face) in resolve_used_font_faces(tokens) {
        sheet.add_font_face(FontFaceRule {
            family: family.to_string(),
            src_path: face.path.to_string(),
            weight: face.weight.to_string(),
            style: face.style.to_string(),
            display: "swap".to_string(),
        });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn unused_bundled_fonts_emit_zero_faces_and_used_fonts_emit_swap_and_preloads() {
        let sys_tokens = FontTokens {
            body: "system-ui, sans-serif".to_string(),
            heading: Some("Georgia, serif".to_string()),
            mono: None,
        };
        assert!(resolve_used_font_faces(&sys_tokens).is_empty());

        let bundled_tokens = FontTokens {
            body: "\"Liberation Sans\", system-ui, sans-serif".to_string(),
            heading: Some("\"Liberation Serif\", Georgia, serif".to_string()),
            mono: None,
        };
        let used = resolve_used_font_faces(&bundled_tokens);
        assert_eq!(used.len(), 4);
        assert!(used.iter().all(|(_, f)| f.path.starts_with("/fonts/")));
        assert!(used.iter().all(|(fam, _)| *fam != "Liberation Mono"));

        let mut sheet = Stylesheet::new();
        populate_font_faces(&mut sheet, &bundled_tokens);
        let css = sheet.emit().expect("emit css");
        assert!(css.contains("@font-face {"));
        assert!(css.contains("font-display: swap;"));
        assert!(css.contains("/fonts/liberation-sans-regular.woff2"));
        assert!(!css.contains("liberation-mono"));
    }

    #[test]
    fn compile_site_emits_preloads_only_for_used_bundled_fonts() {
        let mut doc = sws_ir::SiteDocument {
            schema_version: 1,
            slug: "font-demo".to_string(),
            name: "Font Demo".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://font-demo.example".to_string(),
            ..Default::default()
        };
        doc.tokens.colors.insert("text".to_string(), "#111111".to_string());
        doc.tokens.colors.insert("bg".to_string(), "#FFFFFF".to_string());
        doc.tokens.fonts.body = "\"Liberation Sans\", system-ui, sans-serif".to_string();
        doc.tokens.contrast_pairs.push(sws_ir::ContrastPair {
            foreground: "text".to_string(),
            background: "bg".to_string(),
            min_ratio: 4.5,
            usage: Some("body".to_string()),
        });
        doc.pages.push(sws_ir::Page {
            id: "home".to_string(),
            route: sws_ir::RoutePattern::Static {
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
                sws_ir::Node::Element {
                    uid: None,
                    id: None,
                    tag: "a".to_string(),
                    attrs: BTreeMap::from([("href".to_string(), "#main".to_string())]),
                    classes: vec!["skip-link".to_string()],
                    style_refs: Vec::new(),
                    children: vec![sws_ir::Node::Text {
                        uid: None,
                        value: "Skip to main content".to_string(),
                    }],
                },
                sws_ir::Node::Element {
                    uid: None,
                    id: None,
                    tag: "header".to_string(),
                    attrs: BTreeMap::new(),
                    classes: Vec::new(),
                    style_refs: Vec::new(),
                    children: vec![sws_ir::Node::Text {
                        uid: None,
                        value: "Font Demo".to_string(),
                    }],
                },
                sws_ir::Node::Element {
                    uid: None,
                    id: Some("main".to_string()),
                    tag: "main".to_string(),
                    attrs: BTreeMap::from([("tabindex".to_string(), "-1".to_string())]),
                    classes: Vec::new(),
                    style_refs: Vec::new(),
                    children: vec![sws_ir::Node::Element {
                        uid: None,
                        id: None,
                        tag: "h1".to_string(),
                        attrs: BTreeMap::new(),
                        classes: Vec::new(),
                        style_refs: Vec::new(),
                        children: vec![sws_ir::Node::Text {
                            uid: None,
                            value: "Hello Fonts".to_string(),
                        }],
                    }],
                },
                sws_ir::Node::Element {
                    uid: None,
                    id: None,
                    tag: "footer".to_string(),
                    attrs: BTreeMap::new(),
                    classes: Vec::new(),
                    style_refs: Vec::new(),
                    children: vec![sws_ir::Node::Text {
                        uid: None,
                        value: "Footer".to_string(),
                    }],
                },
            ],
            translations: BTreeMap::new(),
        });

        let compiled = crate::compile_site(&doc, None, &crate::CompileOptions::default())
            .expect("compile font demo");
        let html = compiled.files.get("index.html").expect("index.html");
        let css = compiled.files.get("styles.css").expect("styles.css");
        assert!(html.contains("<link rel=\"preload\" href=\"/fonts/liberation-sans-regular.woff2\" as=\"font\" type=\"font/woff2\" crossorigin>"));
        assert!(!html.contains("liberation-serif"));
        assert!(css.contains("@font-face {"));
        assert!(css.contains("font-display: swap;"));
    }
}
