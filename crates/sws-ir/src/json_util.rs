//! Compact JSON conversion, byte-level pretty-printing, and nesting depth helpers.
//!
//! Designed to avoid duplicate `serde_json::value::{Serializer, Deserializer}`
//! monomorphizations and `PrettyFormatter` instantiations in Wasm bundles.
//! Never route canonical or starter JSON through [`serde_json::Value`] (doing so
//! reorders object keys); use [`pretty_print_compact_json`] directly on the
//! output of [`serde_json::to_string`] instead.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Convert `value` into a [`Value`] via compact JSON text.
///
/// Reuses the single `CompactFormatter` + `Value` deserializer instead of
/// monomorphizing `serde_json::value::Serializer` per struct.
pub fn to_value_via_str<T: Serialize>(value: &T) -> serde_json::Result<Value> {
    let json = serde_json::to_string(value)?;
    serde_json::from_str(&json)
}

/// Convert a [`Value`] into `T` via compact JSON text.
///
/// Reuses `StrRead` instead of monomorphizing `serde_json::value::Deserializer`
/// per struct.
pub fn from_value_via_str<T: DeserializeOwned>(value: &Value) -> serde_json::Result<T> {
    let json = serde_json::to_string(value)?;
    serde_json::from_str(&json)
}

/// Byte-level pretty-printer over compact `serde_json::to_string` output.
///
/// Matches `serde_json::to_string_pretty` defaults byte-for-byte: 2 ASCII
/// spaces per indent level, `": "`, `",\n"`, no trailing newline, and empty
/// `{}` / `[]` kept on a single line. Preserves exact key order and copies
/// string literal contents verbatim.
#[must_use]
pub fn pretty_print_compact_json(compact: &str) -> String {
    let bytes = compact.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 2);
    let mut in_string = false;
    let mut escaped = false;
    let mut depth = 0usize;

    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            out.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else {
            match b {
                b'"' => {
                    in_string = true;
                    out.push(b);
                }
                b'{' | b'[' => {
                    let close = if b == b'{' { b'}' } else { b']' };
                    out.push(b);
                    if bytes.get(i + 1) == Some(&close) {
                        out.push(close);
                        i += 1;
                    } else {
                        depth += 1;
                        out.push(b'\n');
                        push_indent(&mut out, depth);
                    }
                }
                b'}' | b']' => {
                    depth = depth.saturating_sub(1);
                    out.push(b'\n');
                    push_indent(&mut out, depth);
                    out.push(b);
                }
                b':' => {
                    out.extend_from_slice(b": ");
                }
                b',' => {
                    out.extend_from_slice(b",\n");
                    push_indent(&mut out, depth);
                }
                _ => out.push(b),
            }
        }
        i += 1;
    }

    String::from_utf8(out).unwrap_or_else(|_| compact.to_string())
}

fn push_indent(out: &mut Vec<u8>, depth: usize) {
    out.resize(out.len() + depth * 2, b' ');
}

/// Count maximum `{` / `[` container nesting depth in compact JSON text.
///
/// Ignores bytes inside quoted string literals (handling `\` escapes) and
/// matches the depth computed by walking a `serde_json::Value` tree.
#[must_use]
pub fn json_nesting_depth(compact: &str) -> usize {
    let mut in_string = false;
    let mut escaped = false;
    let mut cur = 0usize;
    let mut max = 0usize;

    for &b in compact.as_bytes() {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else {
            match b {
                b'"' => in_string = true,
                b'{' | b'[' => {
                    cur += 1;
                    if cur > max {
                        max = cur;
                    }
                }
                b'}' | b']' => {
                    cur = cur.saturating_sub(1);
                }
                _ => {}
            }
        }
    }

    max
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde::Serialize;
    use serde_json::json;

    use super::*;
    use crate::types::{
        AnnouncementBarConfig, AnnouncementPosition, Breakpoint, DesignTokens, FontTokens,
        IrStyleRule, Node, Page, PopupConfig, RoutePattern, SeoMeta, SiteDocument, SocialLink,
    };

    fn assert_pretty_parity<T: Serialize>(value: &T) {
        let compact = serde_json::to_string(value).unwrap();
        let expected = serde_json::to_string_pretty(value).unwrap();
        let actual = pretty_print_compact_json(&compact);
        assert_eq!(actual, expected);
    }

    fn sample_site_document() -> SiteDocument {
        SiteDocument {
            schema_version: 1,
            slug: "json-util-demo".to_string(),
            name: "Café 日本語 🚀".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://example.test".to_string(),
            tokens: DesignTokens {
                colors: BTreeMap::from([
                    ("ink".to_string(), "#111111".to_string()),
                    ("paper".to_string(), "#fafafa".to_string()),
                ]),
                fonts: FontTokens {
                    body: "Inter, sans-serif".to_string(),
                    heading: Some("Fraunces, serif".to_string()),
                    mono: None,
                },
                spacing: BTreeMap::new(),
                radii: BTreeMap::new(),
                contrast_pairs: Vec::new(),
            },
            breakpoints: vec![Breakpoint {
                id: "md".to_string(),
                media_query: "(min-width: 48rem)".to_string(),
                min_width: Some("48rem".to_string()),
            }],
            styles: vec![IrStyleRule {
                id: "base".to_string(),
                selector: "body".to_string(),
                breakpoint: None,
                pseudo: None,
                declarations: BTreeMap::from([("color".to_string(), "var(--ink)".to_string())]),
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
            announcement: Some(AnnouncementBarConfig {
                id: "spring-promo".to_string(),
                text: "Save 10% — use code \"SPRING\\2026\"\nLimited time!".to_string(),
                link_label: Some("Details".to_string()),
                link_href: Some("/promo".to_string()),
                dismissible: true,
                position: AnnouncementPosition::Top,
            }),
            popup: Some(PopupConfig {
                id: "welcome-popup".to_string(),
                title: "Welcome\tVisitor".to_string(),
                body: "Hello from café 日本語 🚀".to_string(),
                cta_label: Some("Get started".to_string()),
                cta_href: Some("/contact".to_string()),
                trigger_label: "Show announcement".to_string(),
                dismiss_label: "Close".to_string(),
            }),
            social_links: vec![
                SocialLink {
                    platform: "mastodon".to_string(),
                    label: "Mastodon".to_string(),
                    url: "https://mastodon.social/@example".to_string(),
                },
                SocialLink {
                    platform: "github".to_string(),
                    label: "GitHub".to_string(),
                    url: "https://github.com/example".to_string(),
                },
            ],
            locales: Vec::new(),
            faqs: BTreeMap::new(),
            pages: vec![Page {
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
                body: vec![Node::Element {
                    uid: Some("home.hero".to_string()),
                    id: Some("hero".to_string()),
                    tag: "h1".to_string(),
                    attrs: BTreeMap::new(),
                    classes: vec!["title".to_string()],
                    style_refs: Vec::new(),
                    children: vec![Node::Text {
                        uid: Some("home.hero.text".to_string()),
                        value: "Brackets [{}] inside: text, \"quoted\"!".to_string(),
                    }],
                }],
                translations: BTreeMap::new(),
            }],
            seo: SeoMeta::default(),
            media: BTreeMap::new(),
            scripts: Vec::new(),
            data: BTreeMap::from([("nested".to_string(), json!({"a": [], "b": {}}))]),
            metadata: BTreeMap::from([("sws.ir".to_string(), json!({"uid_scheme": 1}))]),
        }
    }

    #[test]
    fn pretty_print_matches_serde_json_for_empties_and_scalars() {
        assert_pretty_parity(&json!({}));
        assert_pretty_parity(&json!([]));
        assert_pretty_parity(&json!({"a": [], "b": {}, "c": [{}, []]}));
        assert_pretty_parity(&json!(null));
        assert_pretty_parity(&json!(true));
        assert_pretty_parity(&json!(false));
        assert_pretty_parity(&json!(0));
        assert_pretty_parity(&json!(-42.5));
        assert_pretty_parity(&json!("plain string"));
    }

    #[test]
    fn pretty_print_handles_escapes_and_unicode() {
        assert_pretty_parity(&json!({
            "quotes": "say \"hi\" and \\backslash\\",
            "escaped_quote_at_end": "foo\\\"",
            "control": "line1\nline2\tindented",
            "structural_in_string": "{a:1,b:[2,3]}",
            "unicode": "café 日本語 🚀",
            "nested": [{"emoji": "🎉", "empty": {}}, []]
        }));
    }

    #[test]
    fn pretty_print_preserves_site_document_field_order() {
        let doc = sample_site_document();
        let compact = serde_json::to_string(&doc).unwrap();
        let expected = serde_json::to_string_pretty(&doc).unwrap();
        let actual = pretty_print_compact_json(&compact);
        assert_eq!(actual, expected);

        // Verify struct field order is preserved (not sorted alphabetically like Value).
        let schema_pos = actual.find("\"schema_version\"").unwrap();
        let slug_pos = actual.find("\"slug\"").unwrap();
        let announcement_pos = actual.find("\"announcement\"").unwrap();
        let popup_pos = actual.find("\"popup\"").unwrap();
        let social_pos = actual.find("\"social_links\"").unwrap();
        assert!(schema_pos < slug_pos);
        assert!(announcement_pos < popup_pos);
        assert!(popup_pos < social_pos);
    }

    #[test]
    fn nesting_depth_matches_value_walk_semantics() {
        assert_eq!(json_nesting_depth("{}"), 1);
        assert_eq!(json_nesting_depth("[]"), 1);
        assert_eq!(json_nesting_depth("\"hello\""), 0);
        assert_eq!(json_nesting_depth("0"), 0);
        assert_eq!(json_nesting_depth("true"), 0);
        assert_eq!(json_nesting_depth("null"), 0);
        assert_eq!(json_nesting_depth(r#"{"a":[1,{"b":[]}]}"#), 4);
        assert_eq!(json_nesting_depth(r#""[{{{]""#), 0);
        assert_eq!(json_nesting_depth(r#"{"s":"[{{{]","q":"\"[{{"}"#), 1);

        let depth_127 = format!("{}{}", "[".repeat(127), "]".repeat(127));
        let depth_128 = format!("{}{}", "[".repeat(128), "]".repeat(128));
        assert_eq!(json_nesting_depth(&depth_127), 127);
        assert_eq!(json_nesting_depth(&depth_128), 128);
    }

    #[test]
    fn value_via_str_round_trips_site_document() {
        let doc = sample_site_document();
        let value = to_value_via_str(&doc).unwrap();
        assert_eq!(value["slug"], json!("json-util-demo"));
        assert_eq!(value["announcement"]["id"], json!("spring-promo"));
        assert_eq!(value["popup"]["id"], json!("welcome-popup"));
        assert_eq!(value["social_links"].as_array().unwrap().len(), 2);

        let decoded: SiteDocument = from_value_via_str(&value).unwrap();
        assert_eq!(decoded, doc);
    }
}
