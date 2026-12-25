//! Tenant-agnostic public events calendar rendering and `Event` JSON-LD
//! generation (`#110`).

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use sws_ir::{
    CollectionDef, CollectionItem, EventsSource, JsonLdBlock, Node, Page, RoutePattern, ScriptRef,
    SiteDocument, SiteEventsConfig,
};

use crate::collections::{build_footer, build_nav_header, elem, text};

/// Progressive-enhancement client script for the dynamic `/events` page.
/// Loads `GET /api/events` into `#event-list`, formats times in the declared
/// time zone, attaches `.ics` download links, and emits `Event` JSON-LD.
pub const EVENTS_CLIENT_JS: &str = include_str!("events-client.js");

/// Extra static files (`events-config.json` and `js/events-client.js`) emitted
/// when `config.enabled` is true. Returns `None` when disabled.
#[must_use]
pub fn events_extra_files(
    slug: &str,
    config: &SiteEventsConfig,
) -> Option<BTreeMap<String, String>> {
    if !config.enabled {
        return None;
    }
    let source = match config.source {
        EventsSource::D1OrCms => "d1_or_cms",
        EventsSource::GoogleCalendarSync => "google_calendar_sync",
    };
    let cfg = json!({
        "enabled": true,
        "source": source,
        "tenant": slug,
    });
    let mut files = BTreeMap::new();
    files.insert("events-config.json".to_string(), format!("{cfg}\n"));
    files.insert("js/events-client.js".to_string(), EVENTS_CLIENT_JS.to_string());
    Some(files)
}

/// Build the semantic main children for a dynamic `/events` page hydrated by
/// `js/events-client.js` with a zero-JS fallback link to `/api/events`.
#[must_use]
pub fn build_events_main_children(
    timezone: &str,
    heading: &str,
    intro_text: &str,
    noscript_suffix: &str,
) -> Vec<Node> {
    let tz = timezone.trim();
    vec![
        elem("h1", BTreeMap::new(), Vec::new(), vec![text(heading)]),
        elem("p", BTreeMap::new(), Vec::new(), vec![text(intro_text)]),
        elem(
            "p",
            BTreeMap::from([
                ("id".to_string(), "event-status".to_string()),
                ("role".to_string(), "status".to_string()),
            ]),
            vec!["form-status"],
            Vec::new(),
        ),
        elem(
            "noscript",
            BTreeMap::new(),
            Vec::new(),
            vec![elem(
                "p",
                BTreeMap::new(),
                Vec::new(),
                vec![
                    elem(
                        "a",
                        BTreeMap::from([("href".to_string(), "/api/events".to_string())]),
                        Vec::new(),
                        vec![text("View the event data")],
                    ),
                    text(noscript_suffix),
                ],
            )],
        ),
        elem(
            "ul",
            BTreeMap::from([
                ("id".to_string(), "event-list".to_string()),
                ("data-timezone".to_string(), tz.to_string()),
            ]),
            Vec::new(),
            Vec::new(),
        ),
    ]
}

/// Build a single schema.org `Event` JSON-LD object (without `@context` so it
/// can be used standalone or inside `@graph`).
#[must_use]
pub fn build_event_json_ld(
    name: &str,
    start_date: &str,
    end_date: Option<&str>,
    description: Option<&str>,
    location: Option<&str>,
    url: Option<&str>,
    is_free: Option<bool>,
) -> Value {
    let mut obj = Map::new();
    obj.insert("@type".to_string(), json!("Event"));
    obj.insert("name".to_string(), json!(name));
    obj.insert("startDate".to_string(), json!(start_date));
    if let Some(end) = end_date.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("endDate".to_string(), json!(end));
    }
    if let Some(desc) = description.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("description".to_string(), json!(desc));
    }
    if let Some(loc) = location.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert(
            "location".to_string(),
            json!({
                "@type": "Place",
                "name": loc,
            }),
        );
    }
    if let Some(u) = url.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("url".to_string(), json!(u));
    }
    if let Some(free) = is_free {
        obj.insert("isAccessibleForFree".to_string(), json!(free));
    }
    Value::Object(obj)
}

/// Wrap one or more `Event` objects in a `https://schema.org` `@graph` block.
#[must_use]
pub fn build_events_graph_json_ld(events: &[Value]) -> Option<Value> {
    if events.is_empty() {
        return None;
    }
    Some(json!({
        "@context": "https://schema.org",
        "@graph": events,
    }))
}

/// Build an accessible static `/events` [`Page`] for core [`SiteDocument`]s that
/// configure `doc.events` without providing a custom events page.
#[must_use]
pub fn build_static_events_page(doc: &SiteDocument, config: &SiteEventsConfig) -> Page {
    let route_path = config
        .path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("/events");
    let tz = config.timezone.trim();
    let heading = config
        .heading
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Upcoming events");
    let desc = config
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Upcoming scheduled events.");
    let intro = format!("Times are shown in local time ({tz}).");

    let main_children = build_events_main_children(
        tz,
        heading,
        &intro,
        " for upcoming dates.",
    );

    let canonical = {
        let base = doc.base_url.trim_end_matches('/');
        if route_path == "/" {
            format!("{base}/")
        } else {
            format!("{base}{route_path}")
        }
    };

    Page {
        id: "events".to_string(),
        route: RoutePattern::Static {
            path: route_path.to_string(),
        },
        title: format!("{heading} — {}", doc.name),
        description: Some(desc.to_string()),
        canonical: Some(canonical),
        noindex: false,
        is_not_found: false,
        open_graph: None,
        json_ld: Vec::new(),
        scripts: vec![ScriptRef {
            src: "/js/events-client.js".to_string(),
            async_load: false,
            defer: true,
        }],
        body: vec![
            elem(
                "a",
                BTreeMap::from([("href".to_string(), "#main".to_string())]),
                vec!["skip-link"],
                vec![text("Skip to main content")],
            ),
            build_nav_header(doc),
            elem(
                "main",
                BTreeMap::from([
                    ("id".to_string(), "main".to_string()),
                    ("tabindex".to_string(), "-1".to_string()),
                ]),
                Vec::new(),
                main_children,
            ),
            build_footer(doc),
        ],
        translations: BTreeMap::new(),
    }
}

fn field_str<'a>(item: &'a CollectionItem, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(s) = item.fields.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

/// Build `Event` JSON-LD for a static [`CollectionItem`] in a `CollectionKind::Events`
/// collection. Returns `None` if no `start_date` / `start_utc` is present.
#[must_use]
pub fn event_json_ld_for_item(
    doc: &SiteDocument,
    item: &CollectionItem,
    detail_url: &str,
) -> Option<Value> {
    let start = field_str(item, &["start_date", "start_utc", "date"])?;
    let end = field_str(item, &["end_date", "end_utc"]);
    let location = field_str(item, &["location", "venue"]);
    let is_free = item
        .fields
        .get("is_free")
        .or_else(|| item.fields.get("free"))
        .and_then(Value::as_bool);
    let abs_url = format!("{}{}", doc.base_url.trim_end_matches('/'), detail_url);
    let mut val = build_event_json_ld(
        &item.title,
        start,
        end,
        item.summary.as_deref(),
        location,
        Some(&abs_url),
        is_free,
    );
    if let Some(map) = val.as_object_mut() {
        map.entry("eventStatus".to_string())
            .or_insert_with(|| json!("https://schema.org/EventScheduled"));
        map.entry("organizer".to_string()).or_insert_with(|| {
            json!({
                "@type": "Organization",
                "name": doc.name,
                "url": doc.base_url,
            })
        });
    }
    Some(val)
}

/// Attach `Event` JSON-LD block to a collection detail page if applicable.
#[must_use]
pub fn event_detail_json_ld_blocks(
    doc: &SiteDocument,
    col: &CollectionDef,
    item: &CollectionItem,
    detail_url: &str,
) -> Vec<JsonLdBlock> {
    if col.kind != sws_ir::CollectionKind::Events {
        return Vec::new();
    }
    let Some(mut obj) = event_json_ld_for_item(doc, item, detail_url) else {
        return Vec::new();
    };
    if let Some(map) = obj.as_object_mut() {
        map.insert("@context".to_string(), json!("https://schema.org"));
    }
    vec![JsonLdBlock {
        id: Some(format!("event-{}", item.slug)),
        data: obj,
    }]
}

/// Attach `@graph` of `Event` JSON-LD blocks to an events collection list page.
#[must_use]
pub fn event_list_json_ld_blocks(
    doc: &SiteDocument,
    col: &CollectionDef,
    items: &[&CollectionItem],
    detail_pattern: &str,
) -> Vec<JsonLdBlock> {
    if col.kind != sws_ir::CollectionKind::Events {
        return Vec::new();
    }
    let events: Vec<Value> = items
        .iter()
        .filter_map(|item| {
            let url = detail_pattern.replace("{slug}", &item.slug);
            event_json_ld_for_item(doc, item, &url)
        })
        .collect();
    match build_events_graph_json_ld(&events) {
        Some(graph) => vec![JsonLdBlock {
            id: Some(format!("events-{}", col.id)),
            data: graph,
        }],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompileOptions, compile_site};
    use sws_ir::{
        CollectionFieldKind, CollectionFieldSchema, CollectionKind, CollectionRouting,
        ContrastPair, DesignTokens, FontTokens,
    };

    #[test]
    fn events_extra_files_emits_marker_and_script_when_enabled() {
        let cfg = SiteEventsConfig {
            enabled: true,
            source: EventsSource::D1OrCms,
            timezone: "America/New_York".to_string(),
            path: None,
            heading: None,
            description: None,
        };
        let files = events_extra_files("demo-site", &cfg).expect("enabled");
        assert!(files.contains_key("events-config.json"));
        assert!(files.contains_key("js/events-client.js"));
        let parsed: Value = serde_json::from_str(&files["events-config.json"]).unwrap();
        assert_eq!(parsed["enabled"], true);
        assert_eq!(parsed["source"], "d1_or_cms");
        assert_eq!(parsed["tenant"], "demo-site");

        let disabled = SiteEventsConfig {
            enabled: false,
            ..cfg
        };
        assert!(events_extra_files("demo-site", &disabled).is_none());
    }

    #[test]
    fn core_site_with_events_and_events_collection_compiles_without_hospitality() {
        let mut doc = SiteDocument {
            schema_version: 1,
            slug: "core-events-demo".to_string(),
            name: "Core Events Demo".to_string(),
            locale: "en-US".to_string(),
            base_url: "https://core-events.example".to_string(),
            tokens: DesignTokens {
                colors: BTreeMap::from([
                    ("bg".to_string(), "#FFFFFF".to_string()),
                    ("text".to_string(), "#111111".to_string()),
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
            events: Some(SiteEventsConfig {
                enabled: true,
                source: EventsSource::D1OrCms,
                timezone: "America/New_York".to_string(),
                path: Some("/calendar".to_string()),
                heading: Some("Community Calendar".to_string()),
                description: Some("Upcoming community gatherings.".to_string()),
            }),
            pages: vec![Page {
                id: "home".to_string(),
                route: RoutePattern::Static {
                    path: "/".to_string(),
                },
                title: "Home".to_string(),
                description: Some("Home".to_string()),
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body: vec![
                    elem(
                        "a",
                        BTreeMap::from([("href".to_string(), "#main".to_string())]),
                        vec!["skip-link"],
                        vec![text("Skip to main content")],
                    ),
                    elem(
                        "header",
                        BTreeMap::new(),
                        Vec::new(),
                        vec![elem(
                            "nav",
                            BTreeMap::from([("aria-label".to_string(), "Primary".to_string())]),
                            Vec::new(),
                            vec![elem(
                                "a",
                                BTreeMap::from([("href".to_string(), "/events".to_string())]),
                                Vec::new(),
                                vec![text("Events")],
                            )],
                        )],
                    ),
                    elem(
                        "main",
                        BTreeMap::from([
                            ("id".to_string(), "main".to_string()),
                            ("tabindex".to_string(), "-1".to_string()),
                        ]),
                        Vec::new(),
                        vec![elem("h1", BTreeMap::new(), Vec::new(), vec![text("Home")])],
                    ),
                    elem(
                        "footer",
                        BTreeMap::new(),
                        Vec::new(),
                        vec![elem("p", BTreeMap::new(), Vec::new(), vec![text("Demo")])],
                    ),
                ],
                translations: BTreeMap::new(),
            }],
            ..SiteDocument::default()
        };

        doc.collections.push(CollectionDef {
            uid: Some("col.events".to_string()),
            id: "events".to_string(),
            name: "Events".to_string(),
            kind: CollectionKind::Events,
            description: Some("Static event listings.".to_string()),
            fields: vec![
                CollectionFieldSchema {
                    name: "start_date".to_string(),
                    label: "Start".to_string(),
                    kind: CollectionFieldKind::Date,
                    required: true,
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
                uid: Some("col.events.1".to_string()),
                slug: "open-house".to_string(),
                title: "Spring Open House".to_string(),
                summary: Some("Tour the studio.".to_string()),
                draft: false,
                fields: BTreeMap::from([
                    ("start_date".to_string(), json!("2026-04-10T18:00:00Z")),
                    ("location".to_string(), json!("Main Hall")),
                ]),
            }],
        });

        let compiled = compile_site(&doc, None, &CompileOptions::default()).expect("compile ok");
        assert!(compiled.files.contains_key("events-config.json"));
        assert!(compiled.files.contains_key("js/events-client.js"));
        assert!(compiled.files.contains_key("calendar/index.html"));
        assert!(compiled.files.contains_key("events/index.html"));
        assert!(compiled.files.contains_key("events/open-house/index.html"));

        let detail = &compiled.files["events/open-house/index.html"];
        assert!(detail.contains("\"@type\":\"Event\"") || detail.contains("\"@type\": \"Event\""));
        assert!(detail.contains("2026-04-10T18:00:00Z"));
        assert!(detail.contains("Main Hall"));
    }
}
