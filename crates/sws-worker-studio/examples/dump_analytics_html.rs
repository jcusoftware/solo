//! Prints the server-rendered Studio Cloudflare Web Analytics HTML (`#120`) for
//! Playwright axe-core WCAG 2.2 AA testing (`tests/analytics-a11y.spec.mjs`).

use sws_worker_studio::analytics::html::{AnalyticsPageParams, render_analytics_page};
use sws_worker_studio::analytics::logic::{
    AnalyticsSettings, DailyTrafficRow, TopPathCount, TrafficSummary,
};

fn main() {
    let empty = std::env::args().any(|a| a == "--empty");
    let settings = if empty {
        AnalyticsSettings::default()
    } else {
        AnalyticsSettings {
            cf_account_id: Some("0123456789abcdef0123456789abcdef".into()),
            cf_site_tag: Some("fedcba9876543210fedcba9876543210".into()),
            cf_beacon_token: Some("abcdef0123456789abcdef0123456789".into()),
            enabled: true,
            updated_at: Some("2026-12-01T12:00:00Z".into()),
        }
    };

    let summary = if empty {
        TrafficSummary {
            days: 30,
            since_day_utc: "2026-11-02".into(),
            total_pageviews: 0,
            total_visits: 0,
            last_synced_at: None,
            daily: Vec::new(),
            top_paths: Vec::new(),
        }
    } else {
        TrafficSummary {
            days: 30,
            since_day_utc: "2026-11-02".into(),
            total_pageviews: 420,
            total_visits: 295,
            last_synced_at: Some("2026-12-02T12:00:00Z".into()),
            daily: vec![
                DailyTrafficRow {
                    day_utc: "2026-12-02".into(),
                    pageviews: 240,
                    visits: 170,
                    top_paths: vec![
                        TopPathCount {
                            path: "/".into(),
                            pageviews: 140,
                        },
                        TopPathCount {
                            path: "/menu".into(),
                            pageviews: 100,
                        },
                    ],
                    synced_at: "2026-12-02T12:00:00Z".into(),
                },
                DailyTrafficRow {
                    day_utc: "2026-12-01".into(),
                    pageviews: 180,
                    visits: 125,
                    top_paths: vec![TopPathCount {
                        path: "/".into(),
                        pageviews: 180,
                    }],
                    synced_at: "2026-12-02T12:00:00Z".into(),
                },
            ],
            top_paths: vec![
                TopPathCount {
                    path: "/".into(),
                    pageviews: 320,
                },
                TopPathCount {
                    path: "/menu".into(),
                    pageviews: 100,
                },
            ],
        }
    };

    let html = render_analytics_page(&AnalyticsPageParams {
        workspace_id: "ws-demo",
        site_id: "shirlington-hearth-demo",
        settings: &settings,
        summary: &summary,
    });
    print!("{html}");
}
