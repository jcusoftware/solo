//! Extended schema.org JSON-LD (`Article`, `Event`, `FAQPage`) and
//! structural schema.org validation (`#115`).

use std::fmt::Write as _;

use serde_json::{Value, json};
use sws_ir::{FaqItem, JsonLdBlock};

use crate::escape::esc_html;

/// Build a schema.org `FAQPage` JSON-LD block from [`FaqItem`] entries (`#115`).
/// Returns `None` when `items` is empty.
#[must_use]
pub fn build_faq_json_ld(items: &[FaqItem]) -> Option<JsonLdBlock> {
    if items.is_empty() {
        return None;
    }
    let main_entity: Vec<Value> = items
        .iter()
        .map(|item| {
            json!({
                "@type": "Question",
                "name": item.question,
                "acceptedAnswer": {
                    "@type": "Answer",
                    "text": item.answer,
                },
            })
        })
        .collect();
    Some(JsonLdBlock {
        id: Some("faq-page".to_string()),
        data: json!({
            "@context": "https://schema.org",
            "@type": "FAQPage",
            "mainEntity": main_entity,
        }),
    })
}

/// Render an accessible, semantic `<section class="sws-faq">` for `FaqItem`s.
#[must_use]
pub fn render_faq_section_html(items: &[FaqItem]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "<section class=\"sws-faq\" aria-labelledby=\"sws-faq-heading\">\n  <h2 id=\"sws-faq-heading\">Frequently Asked Questions</h2>\n  <dl class=\"sws-faq-list\">\n",
    );
    for item in items {
        let _ = writeln!(out, "    <dt>{}</dt>", esc_html(&item.question));
        let _ = writeln!(out, "    <dd>{}</dd>", esc_html(&item.answer));
    }
    out.push_str("  </dl>\n</section>\n");
    out
}

/// Validate a generated JSON-LD [`Value`] against schema.org structural
/// expectations for `Article`, `Event`, `FAQPage`, `Menu`, or `@graph`.
pub fn validate_schema_org_json_ld(value: &Value) -> Result<(), String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "JSON-LD root must be an object".to_string())?;
    let ctx = obj
        .get("@context")
        .and_then(Value::as_str)
        .ok_or_else(|| "JSON-LD missing @context".to_string())?;
    if !ctx.starts_with("https://schema.org") {
        return Err(format!("unexpected @context: {ctx}"));
    }

    if let Some(graph) = obj.get("@graph").and_then(Value::as_array) {
        if graph.is_empty() {
            return Err("@graph must not be empty".to_string());
        }
        for entry in graph {
            validate_typed_entity(entry)?;
        }
        return Ok(());
    }
    validate_typed_entity(value)
}

fn require_non_empty_str<'a>(
    obj: &'a serde_json::Map<String, Value>,
    field: &str,
    entity: &str,
) -> Result<&'a str, String> {
    obj.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{entity} missing non-empty '{field}'"))
}

fn validate_typed_entity(value: &Value) -> Result<(), String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "JSON-LD entity must be an object".to_string())?;
    let kind = obj
        .get("@type")
        .and_then(Value::as_str)
        .ok_or_else(|| "JSON-LD entity missing @type".to_string())?;

    match kind {
        "Article" => {
            require_non_empty_str(obj, "headline", "Article")?;
            require_non_empty_str(obj, "url", "Article")?;
            require_non_empty_str(obj, "mainEntityOfPage", "Article")?;
            let pub_obj = obj
                .get("publisher")
                .and_then(Value::as_object)
                .ok_or_else(|| "Article missing publisher".to_string())?;
            require_non_empty_str(pub_obj, "@type", "Article.publisher")?;
            require_non_empty_str(pub_obj, "name", "Article.publisher")?;
            if let Some(author) = obj.get("author").and_then(Value::as_object) {
                require_non_empty_str(author, "@type", "Article.author")?;
                require_non_empty_str(author, "name", "Article.author")?;
            }
            Ok(())
        }
        "Event" => {
            require_non_empty_str(obj, "name", "Event")?;
            require_non_empty_str(obj, "startDate", "Event")?;
            if let Some(org) = obj.get("organizer").and_then(Value::as_object) {
                require_non_empty_str(org, "@type", "Event.organizer")?;
                require_non_empty_str(org, "name", "Event.organizer")?;
            }
            Ok(())
        }
        "FAQPage" => {
            let entities = obj
                .get("mainEntity")
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty())
                .ok_or_else(|| "FAQPage missing non-empty mainEntity".to_string())?;
            for (idx, q) in entities.iter().enumerate() {
                let q_obj = q
                    .as_object()
                    .ok_or_else(|| format!("FAQPage.mainEntity[{idx}] must be an object"))?;
                if q_obj.get("@type").and_then(Value::as_str) != Some("Question") {
                    return Err(format!("FAQPage.mainEntity[{idx}] @type must be Question"));
                }
                require_non_empty_str(q_obj, "name", "Question")?;
                let ans = q_obj
                    .get("acceptedAnswer")
                    .and_then(Value::as_object)
                    .ok_or_else(|| format!("Question[{idx}] missing acceptedAnswer"))?;
                if ans.get("@type").and_then(Value::as_str) != Some("Answer") {
                    return Err(format!("Question[{idx}].acceptedAnswer @type must be Answer"));
                }
                require_non_empty_str(ans, "text", "Answer")?;
            }
            Ok(())
        }
        "Menu" => {
            require_non_empty_str(obj, "name", "Menu")?;
            let sections = obj
                .get("hasMenuSection")
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty())
                .ok_or_else(|| "Menu missing hasMenuSection".to_string())?;
            for sec in sections {
                let s_obj = sec
                    .as_object()
                    .ok_or_else(|| "MenuSection must be an object".to_string())?;
                if s_obj.get("@type").and_then(Value::as_str) != Some("MenuSection") {
                    return Err("MenuSection @type mismatch".to_string());
                }
                require_non_empty_str(s_obj, "name", "MenuSection")?;
            }
            Ok(())
        }
        "Product" => {
            require_non_empty_str(obj, "name", "Product")?;
            let offers = obj
                .get("offers")
                .and_then(Value::as_object)
                .ok_or_else(|| "Product missing offers".to_string())?;
            let offer_type = require_non_empty_str(offers, "@type", "Product.offers")?;
            match offer_type {
                "Offer" => {
                    require_non_empty_str(offers, "priceCurrency", "Offer")?;
                    require_non_empty_str(offers, "availability", "Offer")?;
                }
                "AggregateOffer" => {
                    require_non_empty_str(offers, "priceCurrency", "AggregateOffer")?;
                    require_non_empty_str(offers, "lowPrice", "AggregateOffer")?;
                    require_non_empty_str(offers, "highPrice", "AggregateOffer")?;
                }
                other => {
                    return Err(format!("Product.offers @type must be Offer or AggregateOffer, got {other}"));
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;
    use sws_ir::{
        BlogAuthor, BlogConfig, CollectionDef, CollectionFieldKind, CollectionFieldSchema,
        CollectionItem, CollectionKind, CollectionRouting, ContrastPair, DesignTokens, FaqItem,
        FontTokens, Node, Page, RoutePattern, SeoMeta, SiteDocument,
    };

    use super::*;
    use crate::{CompileOptions, compile_site};

    fn extract_json_ld_blocks(html: &str) -> Vec<Value> {
        let mut out = Vec::new();
        let needle = "<script type=\"application/ld+json\">";
        let mut rest = html;
        while let Some(start) = rest.find(needle) {
            let after = &rest[start + needle.len()..];
            let Some(end) = after.find("</script>") else {
                break;
            };
            let raw = &after[..end];
            let parsed: Value = serde_json::from_str(raw).expect("valid JSON-LD");
            out.push(parsed);
            rest = &after[end + "</script>".len()..];
        }
        out
    }

    #[test]
    fn validates_article_event_and_faq_json_ld() {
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

        let mut doc = SiteDocument {
            schema_version: 1,
            slug: "jsonld-demo".to_string(),
            name: "Hearthstone Demo".to_string(),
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
            pages: vec![Page {
                id: "home".to_string(),
                route: RoutePattern::Static {
                    path: "/".to_string(),
                },
                title: "Home Page".to_string(),
                description: Some("Home page with FAQ block.".to_string()),
                canonical: Some("https://hearthstone.example/".to_string()),
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body: vec![
                    el("a", BTreeMap::from([("href".to_string(), "#main".to_string())]), vec!["skip-link".to_string()], vec![txt("Skip to main content")]),
                    el("header", BTreeMap::new(), Vec::new(), vec![el("p", BTreeMap::new(), Vec::new(), vec![txt("Hearthstone")])]),
                    el("main", BTreeMap::from([("id".to_string(), "main".to_string()), ("tabindex".to_string(), "-1".to_string())]), Vec::new(), vec![
                        el("h1", BTreeMap::new(), Vec::new(), vec![txt("Hearthstone Demo")]),
                    ]),
                    el("footer", BTreeMap::new(), Vec::new(), vec![el("p", BTreeMap::new(), Vec::new(), vec![txt("Footer")])]),
                ],
                translations: BTreeMap::new(),
            }],
            faqs: BTreeMap::from([(
                "home".to_string(),
                vec![FaqItem {
                    uid: None,
                    question: "Do you offer gluten-free bread?".to_string(),
                    answer: "Yes, every Friday and Saturday morning.".to_string(),
                }],
            )]),
            collections: vec![
                CollectionDef {
                    uid: None,
                    id: "blog".to_string(),
                    name: "Journal".to_string(),
                    kind: CollectionKind::Blog,
                    description: Some("Bakery notes".to_string()),
                    fields: vec![
                        CollectionFieldSchema {
                            name: "published_at".to_string(),
                            label: "Published".to_string(),
                            kind: CollectionFieldKind::Date,
                            required: false,
                            default_value: None,
                            description: None,
                        },
                        CollectionFieldSchema {
                            name: "author".to_string(),
                            label: "Author".to_string(),
                            kind: CollectionFieldKind::Text,
                            required: false,
                            default_value: None,
                            description: None,
                        },
                    ],
                    routing: Some(CollectionRouting {
                        list_path: "/blog".to_string(),
                        detail_pattern: "/blog/{slug}".to_string(),
                        page_size: 10,
                        list_component: None,
                        detail_component: None,
                    }),
                    blog: Some(BlogConfig {
                        authors: BTreeMap::from([(
                            "alex-mercer".to_string(),
                            BlogAuthor {
                                name: "Alex Mercer".to_string(),
                                bio: Some("Head baker".to_string()),
                                url: None,
                            },
                        )]),
                        ..BlogConfig::default()
                    }),
                    items: vec![CollectionItem {
                        uid: None,
                        slug: "autumn-roast".to_string(),
                        title: "Autumn Roast".to_string(),
                        summary: Some("Seasonal coffee notes.".to_string()),
                        draft: false,
                        fields: BTreeMap::from([
                            ("published_at".to_string(), json!("2026-10-15T09:00:00Z")),
                            ("author".to_string(), json!("alex-mercer")),
                        ]),
                    }],
                },
                CollectionDef {
                    uid: None,
                    id: "events".to_string(),
                    name: "Events".to_string(),
                    kind: CollectionKind::Events,
                    description: Some("Upcoming events".to_string()),
                    fields: vec![
                        CollectionFieldSchema {
                            name: "start_date".to_string(),
                            label: "Start date".to_string(),
                            kind: CollectionFieldKind::Date,
                            required: false,
                            default_value: None,
                            description: None,
                        },
                        CollectionFieldSchema {
                            name: "location".to_string(),
                            label: "Location".to_string(),
                            kind: CollectionFieldKind::Text,
                            required: false,
                            default_value: None,
                            description: None,
                        },
                    ],
                    routing: Some(CollectionRouting {
                        list_path: "/events".to_string(),
                        detail_pattern: "/events/{slug}".to_string(),
                        page_size: 10,
                        list_component: None,
                        detail_component: None,
                    }),
                    blog: None,
                    items: vec![CollectionItem {
                        uid: None,
                        slug: "cupping-night".to_string(),
                        title: "Friday Cupping".to_string(),
                        summary: Some("Guided tasting.".to_string()),
                        draft: false,
                        fields: BTreeMap::from([
                            ("start_date".to_string(), json!("2026-11-01T18:00:00Z")),
                            ("location".to_string(), json!("100 Hearthstone Lane")),
                        ]),
                    }],
                },
            ],
            seo: SeoMeta::default(),
            ..SiteDocument::default()
        };

        let (upgraded, _) = sws_ir::edit::assign_stable_ids(&doc).expect("assign_stable_ids");
        assert!(upgraded.faqs["home"][0].uid.is_some());
        doc = upgraded;

        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile");

        let home_blocks = extract_json_ld_blocks(&compiled.files["index.html"]);
        assert_eq!(home_blocks.len(), 1);
        assert_eq!(home_blocks[0]["@type"], "FAQPage");
        validate_schema_org_json_ld(&home_blocks[0]).expect("valid FAQPage");
        assert!(compiled.files["index.html"].contains("Do you offer gluten-free bread?"));

        let post_blocks = extract_json_ld_blocks(&compiled.files["blog/autumn-roast/index.html"]);
        assert_eq!(post_blocks.len(), 1);
        assert_eq!(post_blocks[0]["@type"], "Article");
        validate_schema_org_json_ld(&post_blocks[0]).expect("valid Article");

        let event_blocks = extract_json_ld_blocks(&compiled.files["events/cupping-night/index.html"]);
        assert_eq!(event_blocks.len(), 1);
        assert_eq!(event_blocks[0]["@type"], "Event");
        validate_schema_org_json_ld(&event_blocks[0]).expect("valid Event");
    }
}
