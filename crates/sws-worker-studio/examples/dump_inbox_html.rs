//! Prints the server-rendered Studio Form-Submission Inbox HTML (`#117`) for
//! Playwright axe-core WCAG 2.2 AA testing (`tests/inbox-a11y.spec.mjs`).

use sws_worker_studio::inbox::html::{InboxPageParams, render_inbox_page};
use sws_worker_studio::inbox::logic::SubmissionRow;

fn main() {
    let empty = std::env::args().any(|a| a == "--empty");
    let rows = if empty {
        Vec::new()
    } else {
        vec![
            SubmissionRow {
                id: "sub-1".into(),
                kind: "inquiry".into(),
                form_id: "private-dining".into(),
                source_route: "/private-dining".into(),
                submitter_email: Some("guest@hearthstone.example".into()),
                submitter_name: Some("Jordan Lee".into()),
                summary: "Party of 12 on Friday evening".into(),
                status: "new".into(),
                created_at: "2026-12-01T18:30:00Z".into(),
                expires_at: "2027-03-01T18:30:00Z".into(),
                updated_at: "2026-12-01T18:30:00Z".into(),
            },
            SubmissionRow {
                id: "sub-2".into(),
                kind: "newsletter".into(),
                form_id: "newsletter-footer".into(),
                source_route: "/".into(),
                submitter_email: Some("reader@hearthstone.example".into()),
                submitter_name: None,
                summary: "Newsletter opt-in".into(),
                status: "read".into(),
                created_at: "2026-11-30T14:00:00Z".into(),
                expires_at: "2027-02-28T14:00:00Z".into(),
                updated_at: "2026-11-30T15:00:00Z".into(),
            },
        ]
    };

    let html = render_inbox_page(&InboxPageParams {
        workspace_id: "ws-demo",
        site_id: "shirlington-hearth-demo",
        status_filter: None,
        query: "",
        page: 1,
        has_next: !empty,
        retention_days: 90,
        rows: &rows,
    });
    print!("{html}");
}
