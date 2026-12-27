//! Prints the server-rendered Studio Conversion Analytics HTML (`#121`) for
//! Playwright axe-core WCAG 2.2 AA testing (`tests/conversions-a11y.spec.mjs`).

use sws_worker_studio::conversions::html::{ConversionsPageParams, render_conversions_page};
use sws_worker_studio::conversions::logic::{
    ConversionSummary, ConversionTypeTotal, DailyConversionPoint, TopRouteConversion,
};

fn main() {
    let empty = std::env::args().any(|a| a == "--empty");
    let summary = if empty {
        ConversionSummary {
            days: 30,
            since_day_utc: "2026-11-02".into(),
            total_conversions: 0,
            by_type: Vec::new(),
            daily: Vec::new(),
            top_routes: Vec::new(),
        }
    } else {
        ConversionSummary {
            days: 30,
            since_day_utc: "2026-11-02".into(),
            total_conversions: 42,
            by_type: vec![
                ConversionTypeTotal {
                    event_type: "cta_click".into(),
                    count: 25,
                },
                ConversionTypeTotal {
                    event_type: "form_submit".into(),
                    count: 11,
                },
                ConversionTypeTotal {
                    event_type: "booking_created".into(),
                    count: 6,
                },
            ],
            daily: vec![
                DailyConversionPoint {
                    day_utc: "2026-12-02".into(),
                    count: 24,
                },
                DailyConversionPoint {
                    day_utc: "2026-12-01".into(),
                    count: 18,
                },
            ],
            top_routes: vec![
                TopRouteConversion {
                    source_route: "/".into(),
                    event_type: "cta_click".into(),
                    count: 20,
                },
                TopRouteConversion {
                    source_route: "/contact".into(),
                    event_type: "form_submit".into(),
                    count: 11,
                },
                TopRouteConversion {
                    source_route: "/reservations".into(),
                    event_type: "booking_created".into(),
                    count: 6,
                },
            ],
        }
    };

    let html = render_conversions_page(&ConversionsPageParams {
        workspace_id: "ws-demo",
        site_id: "shirlington-hearth-demo",
        summary: &summary,
    });
    print!("{html}");
}
