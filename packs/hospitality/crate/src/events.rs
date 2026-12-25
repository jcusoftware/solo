//! Public events calendar assets for the hospitality pack (issue #43, #110).
//!
//! Delegates generic asset generation (`events-config.json` marker and
//! `js/events-client.js` progressive-enhancement script) to
//! [`sws_compiler::events`]. Sites without `scheduling.events.enabled` render
//! unchanged and `/api/events` routes stay inert (404).

use std::collections::BTreeMap;

use sws_ir::{EventsSource as CoreEventsSource, SiteEventsConfig};

use crate::venue::{EventsSource, VenueManifest};

pub use sws_compiler::events::EVENTS_CLIENT_JS;

/// The extra static files to emit when events are enabled, keyed by output
/// path. `None` when events are disabled (no marker, no script, no routes).
#[must_use]
pub fn events_extra_files(v: &VenueManifest) -> Option<BTreeMap<String, String>> {
    let events = v.scheduling.as_ref()?.events.as_ref()?;
    let source = match events.source {
        EventsSource::D1OrCms => CoreEventsSource::D1OrCms,
        EventsSource::GoogleCalendarSync => CoreEventsSource::GoogleCalendarSync,
    };
    let core_cfg = SiteEventsConfig {
        enabled: events.enabled,
        source,
        timezone: events.timezone.clone(),
        path: None,
        heading: None,
        description: None,
    };
    sws_compiler::events::events_extra_files(&v.slug, &core_cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_script_is_stable_and_self_contained() {
        assert!(EVENTS_CLIENT_JS.contains("fetch('/api/events')"));
        assert!(EVENTS_CLIENT_JS.contains("#event-list"));
        assert!(EVENTS_CLIENT_JS.contains("dataset.timezone"));
        assert!(!EVENTS_CLIENT_JS.contains("http://"));
        assert!(EVENTS_CLIENT_JS.starts_with("const list"));
    }
}
