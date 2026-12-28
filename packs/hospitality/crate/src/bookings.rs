//! Call booking delegation for the hospitality pack (`#44`, promoted to core in `#146`).
//!
//! Maps `scheduling.bookings` onto core [`sws_ir::SiteBookingsConfig`] and
//! delegates `booking-config.json` and `js/booking-client.js` generation to
//! [`sws_compiler::bookings`].

use std::collections::BTreeMap;

use sws_ir::SiteBookingsConfig;

use crate::venue::VenueManifest;

/// Progressive-enhancement client script re-exported from core `sws-compiler`.
pub const BOOKING_CLIENT_JS: &str = sws_compiler::bookings::BOOKING_CLIENT_JS;

/// Map hospitality `scheduling.bookings` onto core [`SiteBookingsConfig`].
#[must_use]
pub fn to_core_bookings_config(v: &VenueManifest) -> Option<SiteBookingsConfig> {
    let events = v.scheduling.as_ref()?.events.as_ref()?;
    let bookings = v.scheduling.as_ref()?.bookings.as_ref()?;
    if !bookings.enabled {
        return None;
    }
    Some(SiteBookingsConfig {
        enabled: true,
        path: Some("/book-a-call".to_string()),
        title: Some("Book a call".to_string()),
        description: Some("Choose a time for a call with the venue.".to_string()),
        timezone: events.timezone.trim().to_string(),
        slot_duration_minutes: bookings.slot_duration_minutes,
        buffer_minutes: bookings.buffer_minutes,
        lookahead_days: 60,
        windows: sws_compiler::bookings::working_hours_to_windows(&bookings.working_hours),
        auto_zoom: bookings.auto_zoom,
        services: Vec::new(),
        resources: Vec::new(),
        deposit: None,
        reminders: None,
    })
}

/// The extra static files to emit when booking is enabled, keyed by output
/// path. `None` when booking is disabled (no marker, no script, no routes).
#[must_use]
pub fn bookings_extra_files(v: &VenueManifest) -> Option<BTreeMap<String, String>> {
    let core_cfg = to_core_bookings_config(v)?;
    sws_compiler::bookings::bookings_extra_files(&v.slug, &core_cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn client_script_is_stable_and_self_contained() {
        assert!(BOOKING_CLIENT_JS.contains("/api/bookings/slots"));
        assert!(BOOKING_CLIENT_JS.contains("cf-turnstile-response"));
        assert!(BOOKING_CLIENT_JS.contains("dataset.timezone"));
        assert!(BOOKING_CLIENT_JS.contains("byId('confirmation')"));
        assert!(!BOOKING_CLIENT_JS.contains("http://"));
        assert!(BOOKING_CLIENT_JS.starts_with("const byId"));
    }

    #[test]
    fn config_marker_fictional_and_deterministic() {
        let mut v: VenueManifest =
            serde_json::from_str(include_str!("../../demo/venue.json")).unwrap();
        let mut bookings = v.scheduling.as_ref().unwrap().bookings.clone().unwrap();
        bookings.enabled = true;
        bookings.working_hours.remove("mon");
        bookings
            .working_hours
            .insert("sat".into(), ["10:00".into(), "16:00".into()]);
        v.scheduling.as_mut().unwrap().bookings = Some(bookings);
        let files = bookings_extra_files(&v).expect("booking assets");
        let config = files.get("booking-config.json").unwrap();
        let value: serde_json::Value = serde_json::from_str(config).unwrap();
        assert_eq!(value["enabled"], json!(true));
        assert_eq!(value["tenant"], json!("shirlington-hearth-demo"));
        assert_eq!(value["timezone"], json!("America/New_York"));
        assert_eq!(value["slot_duration_minutes"], json!(30));
        assert_eq!(value["working_hours"]["sat"], json!(["10:00", "16:00"]));
        assert!(value.get("google_workspace_calendar_id").is_none());
        assert!(files.contains_key("js/booking-client.js"));

        v.scheduling
            .as_mut()
            .unwrap()
            .bookings
            .as_mut()
            .unwrap()
            .enabled = false;
        assert!(bookings_extra_files(&v).is_none());
    }
}
