//! Hospitality reservation embeds and native table booking (`#151`).
//!
//! All dining/table terminology stays strictly inside `packs/hospitality/`
//! (Zone A vertical pack) and delegates slot scheduling & form rendering to
//! core `sws_compiler::bookings` (`BookingResourceKind::Table`).

use std::collections::BTreeMap;

use sws_ir::{
    BookingResourceDef, BookingResourceKind, BookingServiceDef, Node, SiteBookingsConfig,
};

use crate::venue::{ReservationEmbedConfig, VenueManifest};

fn elem(tag: &str, attrs: &[(&str, &str)], children: Vec<Node>) -> Node {
    let mut map = BTreeMap::new();
    for (k, v) in attrs {
        map.insert((*k).to_string(), (*v).to_string());
    }
    Node::Element {
        uid: None,
        id: map.remove("id"),
        tag: tag.to_string(),
        classes: Vec::new(),
        attrs: map,
        style_refs: Vec::new(),
        children,
    }
}

fn txt(s: &str) -> Node {
    Node::Text {
        uid: None,
        value: s.to_string(),
    }
}

/// Render a zero-JS outbound reservation link (plus accessible `<details>`
/// disclosure when `mode == "click_to_load"`, never weakening default CSP).
#[must_use]
pub fn render_reservation_embed(cfg: &ReservationEmbedConfig) -> Vec<Node> {
    let label = cfg
        .button_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Reserve a table");
    let link = elem(
        "a",
        &[("href", &cfg.url), ("rel", "noopener noreferrer")],
        vec![txt(label)],
    );
    if cfg.mode == "click_to_load" {
        vec![elem(
            "details",
            &[("class", "reservation-disclosure")],
            vec![
                elem("summary", &[], vec![txt(label)]),
                elem(
                    "p",
                    &[],
                    vec![
                        txt("Continue to "),
                        link,
                        txt(" to choose your party size and time."),
                    ],
                ),
            ],
        )]
    } else {
        vec![elem("p", &[], vec![link])]
    }
}

/// Map hospitality `scheduling.table_booking` onto core [`SiteBookingsConfig`]
/// using [`BookingResourceKind::Table`].
#[must_use]
pub fn to_core_table_booking_config(v: &VenueManifest) -> Option<SiteBookingsConfig> {
    let tb = v.scheduling.as_ref()?.table_booking.as_ref()?;
    if !tb.enabled {
        return None;
    }
    let tz = v
        .scheduling
        .as_ref()
        .and_then(|s| s.events.as_ref())
        .map(|e| e.timezone.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("UTC");
    let resources: Vec<BookingResourceDef> = tb
        .tables
        .iter()
        .map(|t| BookingResourceDef {
            id: t.id.clone(),
            name: t.name.clone(),
            kind: BookingResourceKind::Table,
            capacity: Some(t.max_party_size),
            timezone: None,
            windows: sws_compiler::bookings::working_hours_to_windows(&t.working_hours),
            calendar_id: t.calendar_id.clone(),
            active: true,
        })
        .collect();
    let res_ids: Vec<String> = resources.iter().map(|r| r.id.clone()).collect();
    let first_windows = resources
        .first()
        .map(|r| r.windows.clone())
        .unwrap_or_default();
    let min_party = tb
        .tables
        .iter()
        .map(|t| t.min_party_size)
        .min()
        .unwrap_or(1)
        .min(tb.max_party_size);
    let service = BookingServiceDef {
        id: "dining".to_string(),
        name: "Table reservation".to_string(),
        description: tb.large_party_phone_note.clone(),
        duration_minutes: tb.turn_duration_minutes,
        buffer_minutes: tb.buffer_minutes,
        min_party_size: Some(min_party),
        max_party_size: Some(tb.max_party_size),
        resource_ids: res_ids,
        auto_video: false,
        deposit: None,
    };
    Some(SiteBookingsConfig {
        enabled: true,
        path: Some(
            tb.path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("/reserve")
                .to_string(),
        ),
        title: Some(
            tb.title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Reserve a table")
                .to_string(),
        ),
        description: Some("Book a table online.".to_string()),
        timezone: tz.to_string(),
        slot_duration_minutes: tb.turn_duration_minutes,
        buffer_minutes: tb.buffer_minutes,
        lookahead_days: tb.lookahead_days,
        windows: first_windows,
        auto_zoom: false,
        services: vec![service],
        resources,
        deposit: None,
        reminders: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abc::lint_json_value;
    use crate::compiler::HospitalityPlugin;
    use crate::venue::{TableBookingConfig, TableZoneDef, validate_venue};
    use sws_plugin::SwsPlugin;

    fn fictional_bistro() -> VenueManifest {
        let mut v: VenueManifest =
            serde_json::from_str(include_str!("../../demo/venue.json")).unwrap();
        v.slug = "fictional-bistro".into();
        v.name = "Fictional Bistro".into();
        v.nap.phone = "+15550199".into();
        v.nap.address.street = "100 Hearthstone Lane".into();
        v.integrations.reservation_embed = Some(ReservationEmbedConfig {
            provider: "custom".into(),
            url: "https://reservations.fictional-bistro.example/book".into(),
            mode: "click_to_load".into(),
            button_label: Some("Book on partner".into()),
        });
        v.scheduling.as_mut().unwrap().bookings = None;
        v.scheduling.as_mut().unwrap().table_booking = Some(TableBookingConfig {
            enabled: true,
            path: Some("/reserve".into()),
            title: Some("Reserve a table".into()),
            turn_duration_minutes: 90,
            buffer_minutes: 15,
            lookahead_days: 30,
            max_party_size: 6,
            large_party_phone_note: Some("Call 555-0199 for parties over 6.".into()),
            tables: vec![
                TableZoneDef {
                    id: "main-room".into(),
                    name: "Main Dining Room".into(),
                    min_party_size: 1,
                    max_party_size: 6,
                    working_hours: BTreeMap::from([("fri".into(), ["17:00".into(), "22:00".into()])]),
                    calendar_id: None,
                },
                TableZoneDef {
                    id: "patio".into(),
                    name: "Patio".into(),
                    min_party_size: 2,
                    max_party_size: 4,
                    working_hours: BTreeMap::from([("fri".into(), ["17:00".into(), "21:00".into()])]),
                    calendar_id: None,
                },
            ],
        });
        v
    }

    #[test]
    fn renders_zero_js_cta_and_click_to_load_disclosure() {
        let link_nodes = render_reservation_embed(&ReservationEmbedConfig {
            provider: "opentable".into(),
            url: "https://reserve.fictional-bistro.example".into(),
            mode: "link".into(),
            button_label: Some("Reserve".into()),
        });
        let link_json = serde_json::to_string(&link_nodes).unwrap();
        assert!(link_json.contains("noopener noreferrer"));
        assert!(!link_json.contains("details"));

        let ctl_nodes = render_reservation_embed(&ReservationEmbedConfig {
            provider: "resy".into(),
            url: "https://reserve.fictional-bistro.example".into(),
            mode: "click_to_load".into(),
            button_label: None,
        });
        let ctl_json = serde_json::to_string(&ctl_nodes).unwrap();
        assert!(ctl_json.contains("details"));
        assert!(ctl_json.contains("summary"));
        assert!(ctl_json.contains("noopener noreferrer"));
    }

    #[test]
    fn table_booking_compiles_reserve_page_and_preserves_abc_lint() {
        let v = fictional_bistro();
        assert!(validate_venue(&v).is_empty(), "{:?}", validate_venue(&v));
        let val = serde_json::to_value(&v).unwrap();
        assert!(lint_json_value(&val).is_empty());

        let core = to_core_table_booking_config(&v).expect("core table config");
        assert_eq!(core.resources.len(), 2);
        assert_eq!(core.resources[0].kind, BookingResourceKind::Table);
        assert_eq!(core.path.as_deref(), Some("/reserve"));

        let plugin = HospitalityPlugin;
        let doc = plugin.transform_input(&val).unwrap();
        assert!(doc.bookings.as_ref().is_some_and(|b| b.enabled));
        let compiled = sws_compiler::compile_site(
            &doc,
            None,
            &sws_compiler::CompileOptions::default(),
        )
        .expect("compile /reserve");
        assert!(compiled.files.contains_key("reserve/index.html"));
        assert!(compiled.files.contains_key("booking-config.json"));
        assert!(compiled.files.contains_key("js/booking-client.js"));
        let reserve_html = &compiled.files["reserve/index.html"];
        assert!(reserve_html.contains("booking-resource"));
        assert!(reserve_html.contains("booking-party-size"));
    }
}
