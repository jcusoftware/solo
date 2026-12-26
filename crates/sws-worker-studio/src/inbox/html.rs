//! Server-rendered Studio Form-Submission Inbox UI (`#117`).
//!
//! WCAG 2.2 Level AA semantic HTML5 only: single `<h1>`, landmarks, explicit
//! `<label>`, `<nav aria-label>`, `<table>` with `<caption>` and `<th scope="col">`,
//! zero inline `<script>` or `<style>`, zero JS required, and all dynamic values
//! escaped with [`crate::auth::html::escape`].

use crate::auth::html::escape;
use crate::inbox::logic::SubmissionRow;

pub struct InboxPageParams<'a> {
    pub workspace_id: &'a str,
    pub site_id: &'a str,
    pub status_filter: Option<&'a str>,
    pub query: &'a str,
    pub page: usize,
    pub has_next: bool,
    pub retention_days: u32,
    pub rows: &'a [SubmissionRow],
}

fn filter_href(base: &str, status: Option<&str>, query: &str) -> String {
    let mut qs = Vec::new();
    if let Some(st) = status {
        qs.push(format!("status={}", escape(st)));
    }
    if !query.is_empty() {
        qs.push(format!("q={}", escape(query)));
    }
    if qs.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", qs.join("&amp;"))
    }
}

fn page_href(base: &str, status: Option<&str>, query: &str, page: usize) -> String {
    let mut qs = Vec::new();
    if let Some(st) = status {
        qs.push(format!("status={}", escape(st)));
    }
    if !query.is_empty() {
        qs.push(format!("q={}", escape(query)));
    }
    qs.push(format!("page={page}"));
    format!("{base}?{}", qs.join("&amp;"))
}

/// Render the WCAG 2.2 AA semantic HTML5 inbox page.
#[must_use]
pub fn render_inbox_page(p: &InboxPageParams<'_>) -> String {
    let ws = escape(p.workspace_id);
    let site = escape(p.site_id);
    let base = format!("/api/sites/{ws}/{site}/inbox/ui");
    let export_href = format!("/api/sites/{ws}/{site}/inbox/export");

    let filters = [
        (None, "All"),
        (Some("new"), "New"),
        (Some("read"), "Read"),
        (Some("archived"), "Archived"),
        (Some("spam"), "Spam"),
    ];
    let mut filter_links = String::new();
    for (st, label) in filters {
        let active = p.status_filter == st;
        let aria = if active { " aria-current=\"page\"" } else { "" };
        filter_links.push_str(&format!(
            "<li><p><a href=\"{}\"{aria}>{label}</a></p></li>",
            filter_href(&base, st, p.query)
        ));
    }

    let status_input = match p.status_filter {
        Some(st) => format!("<input type=\"hidden\" name=\"status\" value=\"{}\">", escape(st)),
        None => String::new(),
    };

    let mut rows_html = String::new();
    if p.rows.is_empty() {
        rows_html.push_str(
            "<tr><td colspan=\"7\">No submissions match the current filter.</td></tr>\n",
        );
    } else {
        for r in p.rows {
            let email = r.submitter_email.as_deref().unwrap_or("—");
            let name = r.submitter_name.as_deref().unwrap_or("—");
            rows_html.push_str(&format!(
                "<tr>\
<td>{}</td>\
<td>{}</td>\
<td>{}</td>\
<td>{}</td>\
<td>{}</td>\
<td>{}</td>\
<td>{}</td>\
</tr>\n",
                escape(&r.created_at),
                escape(&r.kind),
                escape(&r.form_id),
                escape(name),
                escape(email),
                escape(&r.summary),
                escape(&r.status),
            ));
        }
    }

    let mut pager_links = String::new();
    if p.page > 1 {
        pager_links.push_str(&format!(
            "<a href=\"{}\">Previous page</a> ",
            page_href(&base, p.status_filter, p.query, p.page - 1)
        ));
    }
    pager_links.push_str(&format!("<span>Page {}</span>", p.page));
    if p.has_next {
        pager_links.push_str(&format!(
            " <a href=\"{}\">Next page</a>",
            page_href(&base, p.status_filter, p.query, p.page + 1)
        ));
    }

    format!(
        "<!doctype html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<meta name=\"robots\" content=\"noindex\">\n\
<title>Form Inbox — {site} | Solo Studio</title>\n\
</head>\n\
<body>\n\
<a href=\"#main\">Skip to content</a>\n\
<header>\n\
<p>Solo Studio</p>\n\
<nav aria-label=\"Inbox filters\">\n\
<ul>{filter_links}</ul>\n\
</nav>\n\
</header>\n\
<main id=\"main\">\n\
<h1>Form Inbox: {site}</h1>\n\
<p role=\"status\">Retention: {retention} days. Showing {count} submission(s) on page {page}.</p>\n\
<form method=\"get\" action=\"{base}\">\n\
{status_input}\
<label for=\"q\">Search submissions</label>\n\
<input id=\"q\" name=\"q\" type=\"search\" value=\"{q}\" maxlength=\"120\">\n\
<button type=\"submit\">Search</button>\n\
</form>\n\
<p><a href=\"{export_href}\">Export CSV</a></p>\n\
<table>\n\
<caption>Form submissions for {site}</caption>\n\
<thead>\n\
<tr>\n\
<th scope=\"col\">Received</th>\n\
<th scope=\"col\">Kind</th>\n\
<th scope=\"col\">Form</th>\n\
<th scope=\"col\">Name</th>\n\
<th scope=\"col\">Email</th>\n\
<th scope=\"col\">Summary</th>\n\
<th scope=\"col\">Status</th>\n\
</tr>\n\
</thead>\n\
<tbody>\n\
{rows_html}\
</tbody>\n\
</table>\n\
<nav aria-label=\"Pagination\">\n\
{pager_links}\n\
</nav>\n\
</main>\n\
<footer><p>Solo Website System</p></footer>\n\
</body>\n\
</html>\n",
        retention = p.retention_days,
        count = p.rows.len(),
        page = p.page,
        q = escape(p.query),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_semantic_html_and_escapes_xss() {
        let html = render_inbox_page(&InboxPageParams {
            workspace_id: "ws-a",
            site_id: "site-1",
            status_filter: Some("new"),
            query: "<script>alert(1)</script>",
            page: 1,
            has_next: true,
            retention_days: 90,
            rows: &[SubmissionRow {
                id: "sub-1".into(),
                kind: "inquiry".into(),
                form_id: "contact".into(),
                source_route: "/contact".into(),
                submitter_email: Some("a@example.com".into()),
                submitter_name: Some("<img src=x onerror=alert(1)>".into()),
                summary: "<b>Hi</b>".into(),
                status: "new".into(),
                created_at: "2026-12-01T12:00:00Z".into(),
                expires_at: "2027-03-01T12:00:00Z".into(),
                updated_at: "2026-12-01T12:00:00Z".into(),
            }],
        });

        assert_eq!(html.matches("<h1>").count(), 1);
        for needle in [
            "<html lang=\"en\">",
            "<meta charset=\"utf-8\">",
            "<meta name=\"robots\" content=\"noindex\">",
            "<a href=\"#main\">Skip to content</a>",
            "<header>",
            "<nav aria-label=\"Inbox filters\">",
            "<main id=\"main\">",
            "<form method=\"get\"",
            "<label for=\"q\">",
            "<p role=\"status\">",
            "<table>",
            "<caption>",
            "<thead>",
            "<th scope=\"col\">",
            "<nav aria-label=\"Pagination\">",
            "<footer>",
        ] {
            assert!(html.contains(needle), "missing {needle}");
        }
        assert!(!html.contains("<script>"));
        assert!(!html.contains("<style>"));
        assert!(!html.contains("<img src=x"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    }
}
