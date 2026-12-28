//! Tenant-agnostic core booking page rendering, `booking-config.json` marker
//! generation, and progressive-enhancement client script (`#146`, `#147`).

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use sws_ir::{
    BookingDepositConfig, BookingReminderConfig, BookingResourceDef, BookingServiceDef,
    BookingWindow, IrStyleRule, Node, Page, RoutePattern, ScriptRef, SiteBookingsConfig,
    SiteDocument,
};

use crate::collections::{build_footer, build_nav_header, elem, text};

pub const TURNSTILE_SCRIPT_SRC: &str = "https://challenges.cloudflare.com/turnstile/v0/api.js";
pub const BOOKING_CLIENT_JS_SRC: &str = "/js/booking-client.js";
pub const BOOKING_CLIENT_JS: &str = include_str!("booking-client.js");

const WEEKDAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

type StyleSpec = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

const BOOKING_STYLES: &[StyleSpec] = &[
    ("booking-label", ".booking-form label", &[("display", "block"), ("margin-top", "1rem")]),
    (
        "booking-input",
        ".booking-form input[type=\"date\"], .booking-form textarea",
        &[
            ("display", "block"),
            ("width", "100%"),
            ("max-width", "26rem"),
            ("min-height", "44px"),
            ("padding", ".5rem .75rem"),
            ("font", "inherit"),
            ("color", "var(--text)"),
            ("background", "var(--surface)"),
            ("border", "2px solid var(--footer-text)"),
            ("border-radius", ".25rem"),
        ],
    ),
    ("booking-button", ".booking-form button", &[("margin-top", ".75rem")]),
    (
        "booking-fieldset",
        ".booking-form fieldset",
        &[("min-width", "0"), ("margin", "1rem 0"), ("border", "1px solid var(--muted)")],
    ),
    (
        "booking-options-label",
        "#booking-options label",
        &[
            ("display", "flex"),
            ("align-items", "center"),
            ("gap", ".5rem"),
            ("min-height", "44px"),
            ("margin", "0"),
        ],
    ),
    (
        "booking-options-input",
        "#booking-options input",
        &[("flex", "none"), ("width", "24px"), ("height", "24px"), ("accent-color", "var(--accent)")],
    ),
    (
        "booking-inline-error",
        ".booking-inline-error",
        &[("margin", ".25rem 0 .5rem"), ("font-weight", "700")],
    ),
    ("booking-turnstile", ".booking-form .cf-turnstile", &[("margin-top", "1rem")]),
];

fn el(tag: &str, classes: &[&str], attrs: &[(&str, &str)], children: Vec<Node>) -> Node {
    let mut map = BTreeMap::new();
    for (k, v) in attrs {
        map.insert((*k).to_string(), (*v).to_string());
    }
    elem(tag, map, classes.to_vec(), children)
}

#[must_use]
pub fn windows_to_working_hours(windows: &[BookingWindow]) -> BTreeMap<String, [String; 2]> {
    let mut map = BTreeMap::new();
    for w in windows {
        if let Some(day) = WEEKDAY_NAMES.get(usize::from(w.weekday)) {
            map.insert((*day).to_string(), [w.start_time.clone(), w.end_time.clone()]);
        }
    }
    map
}

#[must_use]
pub fn working_hours_to_windows(hours: &BTreeMap<String, [String; 2]>) -> Vec<BookingWindow> {
    let mut out = Vec::new();
    for (k, [start, end]) in hours {
        let lower = k.to_ascii_lowercase();
        if let Some(idx) = WEEKDAY_NAMES.iter().position(|d| *d == lower) {
            out.push(BookingWindow {
                weekday: idx as u8,
                start_time: start.clone(),
                end_time: end.clone(),
            });
        }
    }
    out
}

#[derive(Serialize)]
struct BookingMarker<'a> {
    auto_zoom: bool,
    buffer_minutes: u16,
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    lookahead_days: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deposit: Option<&'a BookingDepositConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reminders: Option<&'a BookingReminderConfig>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    resources: &'a Vec<BookingResourceDef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    services: &'a Vec<BookingServiceDef>,
    slot_duration_minutes: u16,
    tenant: &'a str,
    timezone: &'a str,
    working_hours: BTreeMap<String, [String; 2]>,
}

#[must_use]
pub fn bookings_extra_files(
    slug: &str,
    config: &SiteBookingsConfig,
) -> Option<BTreeMap<String, String>> {
    if !config.enabled {
        return None;
    }
    let marker = BookingMarker {
        auto_zoom: config.auto_zoom,
        buffer_minutes: config.buffer_minutes,
        enabled: true,
        lookahead_days: (config.lookahead_days != 60).then_some(config.lookahead_days),
        deposit: config.deposit.as_ref().filter(|d| d.enabled),
        reminders: config.reminders.as_ref().filter(|r| r.enabled),
        resources: &config.resources,
        services: &config.services,
        slot_duration_minutes: config.slot_duration_minutes,
        tenant: slug,
        timezone: config.timezone.trim(),
        working_hours: windows_to_working_hours(&config.windows),
    };
    let mut cfg_line = serde_json::to_string(&marker).ok()?;
    cfg_line.push('\n');
    let mut files = BTreeMap::new();
    files.insert("booking-config.json".to_string(), cfg_line);
    files.insert("js/booking-client.js".to_string(), BOOKING_CLIENT_JS.to_string());
    Some(files)
}

#[must_use]
pub fn booking_scripts() -> Vec<ScriptRef> {
    vec![
        ScriptRef {
            src: BOOKING_CLIENT_JS_SRC.to_string(),
            async_load: false,
            defer: true,
        },
        ScriptRef {
            src: TURNSTILE_SCRIPT_SRC.to_string(),
            async_load: true,
            defer: true,
        },
    ]
}

#[must_use]
pub fn booking_style_rules() -> Vec<IrStyleRule> {
    BOOKING_STYLES
        .iter()
        .map(|(id, selector, decls)| IrStyleRule {
            id: (*id).to_string(),
            selector: (*selector).to_string(),
            breakpoint: None,
            pseudo: None,
            declarations: decls
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct BookingCopy<'a> {
    pub heading: &'a str,
    pub intro: String,
    pub confirmation_heading: &'a str,
    pub confirmation_note: &'a str,
    pub submit_label: &'a str,
    pub noscript_prefix: &'a str,
    pub fallback_href: Option<&'a str>,
    pub fallback_label: Option<&'a str>,
    pub resource_label: &'a str,
    pub service_label: &'a str,
    pub party_size_label: &'a str,
}

impl<'a> BookingCopy<'a> {
    #[must_use]
    pub fn generic(heading: &'a str, timezone: &str) -> Self {
        let mut intro = String::from("Choose a date and time (");
        intro.push_str(timezone);
        intro.push_str("). We’ll send a confirmation to the email you provide.");
        Self {
            heading,
            intro,
            confirmation_heading: "Your booking is confirmed",
            confirmation_note: "Check your email for the calendar invitation.",
            submit_label: "Book this time",
            noscript_prefix: "Online scheduling requires JavaScript.",
            fallback_href: None,
            fallback_label: None,
            resource_label: "Staff or resource",
            service_label: "Service",
            party_size_label: "Party size",
        }
    }
}

fn select_node(out: &mut Vec<Node>, id: &str, name: &str, label: &str, opts: Vec<(String, String)>) {
    out.push(el("label", &[], &[("for", id)], vec![text(label)]));
    let children = opts
        .into_iter()
        .map(|(v, l)| el("option", &[], &[("value", &v)], vec![text(l)]))
        .collect();
    out.push(el("select", &[], &[("id", id), ("name", name)], children));
}

fn push_err_field(out: &mut Vec<Node>, label: &str, for_id: &str, err_id: &str, input_attrs: &[(&str, &str)]) {
    out.push(el("label", &[], &[("for", for_id)], vec![text(label)]));
    out.push(el("input", &[], input_attrs, Vec::new()));
    out.push(el("p", &["booking-inline-error"], &[("id", err_id), ("hidden", "")], Vec::new()));
}

fn party_size_bounds(services: &[BookingServiceDef], resources: &[BookingResourceDef]) -> Option<(u16, u16)> {
    let max_p = services
        .iter()
        .filter_map(|s| s.max_party_size)
        .max()
        .or_else(|| resources.iter().filter(|r| r.active).filter_map(|r| r.capacity).max())?;
    if max_p <= 1 {
        return None;
    }
    let min_p = services.iter().filter_map(|s| s.min_party_size).min().unwrap_or(1).min(max_p);
    Some((min_p.max(1), max_p))
}

#[must_use]
pub fn build_booking_main_children(
    config: &SiteBookingsConfig,
    turnstile_site_key: &str,
    copy: &BookingCopy<'_>,
) -> Vec<Node> {
    let timezone = config.timezone.trim();
    let mut main_children = vec![
        el("h1", &[], &[], vec![text(copy.heading)]),
        el("p", &[], &[], vec![text(&copy.intro)]),
        el(
            "div",
            &["card"],
            &[("id", "booking-errors"), ("tabindex", "-1"), ("aria-labelledby", "booking-errors-title"), ("hidden", "")],
            vec![
                el("h2", &[], &[("id", "booking-errors-title")], vec![text("Check your booking")]),
                el("ul", &[], &[], Vec::new()),
            ],
        ),
        el(
            "section",
            &["card"],
            &[("id", "booking-confirmation"), ("tabindex", "-1"), ("aria-labelledby", "booking-confirmation-title"), ("hidden", "")],
            vec![
                el("h2", &[], &[("id", "booking-confirmation-title")], vec![text(copy.confirmation_heading)]),
                el("p", &[], &[], vec![el("time", &[], &[], Vec::new())]),
                el("p", &[], &[], vec![text(copy.confirmation_note)]),
            ],
        ),
    ];

    let mut form_children = Vec::new();
    if config.services.len() > 1 {
        let opts = config.services.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
        select_node(&mut form_children, "booking-service", "service_id", copy.service_label, opts);
    }
    let active_res: Vec<&BookingResourceDef> = config.resources.iter().filter(|r| r.active).collect();
    if active_res.len() > 1 {
        let opts = active_res.iter().map(|r| (r.id.clone(), r.name.clone())).collect();
        select_node(&mut form_children, "booking-resource", "resource_id", copy.resource_label, opts);
    }
    if let Some((min_p, max_p)) = party_size_bounds(&config.services, &config.resources) {
        let opts = (min_p..=max_p).map(|n| (n.to_string(), n.to_string())).collect();
        select_node(&mut form_children, "booking-party-size", "party_size", copy.party_size_label, opts);
    }

    push_err_field(
        &mut form_children,
        "Date (required)",
        "booking-date",
        "booking-date-error",
        &[("id", "booking-date"), ("type", "date"), ("required", ""), ("aria-describedby", "booking-date-error")],
    );
    form_children.push(el("button", &[], &[("type", "button"), ("id", "booking-find")], vec![text("Find times")]));
    form_children.push(el("p", &[], &[("id", "booking-status"), ("role", "status"), ("aria-live", "polite")], Vec::new()));
    form_children.push(el(
        "fieldset",
        &[],
        &[("id", "booking-times"), ("aria-describedby", "booking-time-error"), ("hidden", "")],
        vec![
            el("legend", &[], &[], vec![text("Available times (required)")]),
            el("div", &[], &[("id", "booking-options")], Vec::new()),
            el("p", &["booking-inline-error"], &[("id", "booking-time-error"), ("hidden", "")], Vec::new()),
        ],
    ));
    push_err_field(
        &mut form_children,
        "Name (required)",
        "booking-name",
        "booking-name-error",
        &[
            ("id", "booking-name"),
            ("name", "guest_name"),
            ("type", "text"),
            ("autocomplete", "name"),
            ("maxlength", "100"),
            ("required", ""),
            ("aria-describedby", "booking-name-error"),
        ],
    );
    push_err_field(
        &mut form_children,
        "Email (required)",
        "booking-email",
        "booking-email-error",
        &[
            ("id", "booking-email"),
            ("name", "guest_email"),
            ("type", "email"),
            ("autocomplete", "email"),
            ("maxlength", "254"),
            ("required", ""),
            ("aria-describedby", "booking-email-error"),
        ],
    );
    form_children.push(el("label", &[], &[("for", "booking-notes")], vec![text("Notes (optional)")]));
    form_children.push(el(
        "textarea",
        &[],
        &[("id", "booking-notes"), ("name", "guest_notes"), ("maxlength", "4000"), ("rows", "3")],
        Vec::new(),
    ));
    let noscript_children = match (copy.fallback_href, copy.fallback_label) {
        (Some(href), Some(label)) => vec![
            text(copy.noscript_prefix),
            el("a", &[], &[("href", href)], vec![text(label)]),
            text("."),
        ],
        _ => vec![text(copy.noscript_prefix)],
    };
    form_children.push(el("noscript", &[], &[], vec![el("p", &[], &[], noscript_children)]));
    form_children.push(el("div", &["cf-turnstile"], &[("data-sitekey", turnstile_site_key), ("data-action", "booking")], Vec::new()));
    form_children.push(el("button", &[], &[("id", "booking-submit"), ("type", "submit"), ("disabled", "")], vec![text(copy.submit_label)]));

    let lookahead_str;
    let mut form_attrs = vec![
        ("id", "booking-form"),
        ("action", "/api/bookings"),
        ("method", "post"),
        ("data-timezone", timezone),
        ("hidden", ""),
    ];
    if config.lookahead_days != 60 {
        lookahead_str = config.lookahead_days.to_string();
        form_attrs.push(("data-lookahead-days", &lookahead_str));
    }
    main_children.push(el("form", &["card", "booking-form"], &form_attrs, form_children));
    main_children
}

#[must_use]
pub fn build_static_bookings_page(doc: &SiteDocument, config: &SiteBookingsConfig) -> Page {
    let route_path = config.path.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("/book");
    let heading = config.title.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Book a time");
    let desc = config.description.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Choose an available date and time.");
    let turnstile_key = doc.data.get("turnstile_site_key").and_then(Value::as_str).unwrap_or("");
    let copy = BookingCopy::generic(heading, &config.timezone);
    let main_children = build_booking_main_children(config, turnstile_key, &copy);

    let base = doc.base_url.trim_end_matches('/');
    let mut canonical = String::from(base);
    canonical.push_str(if route_path == "/" { "/" } else { route_path });
    let mut title = String::from(heading);
    title.push_str(" — ");
    title.push_str(&doc.name);

    Page {
        id: "bookings".to_string(),
        route: RoutePattern::Static { path: route_path.to_string() },
        title,
        description: Some(desc.to_string()),
        canonical: Some(canonical),
        noindex: false,
        is_not_found: false,
        open_graph: None,
        json_ld: Vec::new(),
        scripts: booking_scripts(),
        body: vec![
            el("a", &["skip-link"], &[("href", "#main")], vec![text("Skip to main content")]),
            build_nav_header(doc),
            el("main", &[], &[("id", "main"), ("tabindex", "-1")], main_children),
            build_footer(doc),
        ],
        translations: BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sws_ir::{BookingResourceKind, BookingServiceDef};

    #[test]
    fn client_script_preserves_contract_and_handles_payment_redirect() {
        assert!(BOOKING_CLIENT_JS.contains("/api/bookings/slots"));
        assert!(BOOKING_CLIENT_JS.contains("cf-turnstile-response"));
        assert!(BOOKING_CLIENT_JS.contains("dataset.timezone"));
        assert!(BOOKING_CLIENT_JS.contains("byId('confirmation')"));
        assert!(BOOKING_CLIENT_JS.contains("checkout.stripe.com"));
        assert!(BOOKING_CLIENT_JS.contains("payment_required"));
        assert!(!BOOKING_CLIENT_JS.contains("http://"));
        assert!(BOOKING_CLIENT_JS.starts_with("const byId"));
    }

    #[test]
    fn config_marker_omits_optional_defaults_for_backwards_compat() {
        let cfg = SiteBookingsConfig {
            enabled: true,
            path: None,
            title: None,
            description: None,
            timezone: "America/New_York".into(),
            slot_duration_minutes: 30,
            buffer_minutes: 15,
            lookahead_days: 60,
            windows: vec![BookingWindow {
                weekday: 1,
                start_time: "09:00".into(),
                end_time: "17:00".into(),
            }],
            auto_zoom: true,
            services: Vec::new(),
            resources: Vec::new(),
            deposit: None,
            reminders: None,
        };
        let files = bookings_extra_files("demo-site", &cfg).expect("files");
        let parsed: Value = serde_json::from_str(&files["booking-config.json"]).unwrap();
        assert_eq!(parsed["enabled"], Value::Bool(true));
        assert_eq!(parsed["tenant"], Value::String("demo-site".into()));
        assert_eq!(parsed["working_hours"]["mon"], serde_json::json!(["09:00", "17:00"]));
        assert!(parsed.get("services").is_none());
        assert!(parsed.get("resources").is_none());
        assert!(files.contains_key("js/booking-client.js"));
    }

    #[test]
    fn multi_resource_and_party_size_render_accessible_selects() {
        let cfg = SiteBookingsConfig {
            enabled: true,
            path: Some("/book".into()),
            title: Some("Book".into()),
            description: None,
            timezone: "UTC".into(),
            slot_duration_minutes: 30,
            buffer_minutes: 10,
            lookahead_days: 30,
            windows: Vec::new(),
            auto_zoom: false,
            services: vec![
                BookingServiceDef {
                    id: "intro".into(),
                    name: "Intro".into(),
                    description: None,
                    duration_minutes: 30,
                    buffer_minutes: 10,
                    min_party_size: Some(1),
                    max_party_size: Some(4),
                    resource_ids: Vec::new(),
                    auto_video: false,
                    deposit: None,
                },
                BookingServiceDef {
                    id: "deep".into(),
                    name: "Deep dive".into(),
                    description: None,
                    duration_minutes: 60,
                    buffer_minutes: 15,
                    min_party_size: Some(1),
                    max_party_size: Some(4),
                    resource_ids: Vec::new(),
                    auto_video: false,
                    deposit: None,
                },
            ],
            resources: vec![
                BookingResourceDef {
                    id: "a".into(),
                    name: "Room A".into(),
                    kind: BookingResourceKind::Room,
                    capacity: Some(4),
                    timezone: None,
                    windows: Vec::new(),
                    calendar_id: None,
                    active: true,
                },
                BookingResourceDef {
                    id: "b".into(),
                    name: "Room B".into(),
                    kind: BookingResourceKind::Room,
                    capacity: Some(4),
                    timezone: None,
                    windows: Vec::new(),
                    calendar_id: None,
                    active: true,
                },
            ],
            deposit: None,
            reminders: None,
        };
        let nodes = build_booking_main_children(&cfg, "1x000AA", &BookingCopy::generic("Book", "UTC"));
        let json_repr = serde_json::to_string(&nodes).unwrap();
        assert!(json_repr.contains("booking-service"));
        assert!(json_repr.contains("booking-resource"));
        assert!(json_repr.contains("booking-party-size"));
    }
}
