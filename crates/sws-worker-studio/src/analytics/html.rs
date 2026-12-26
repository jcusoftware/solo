//! Server-rendered Studio Cloudflare Web Analytics UI (`#120`).
//!
//! WCAG 2.2 Level AA semantic HTML5 only: single `<h1>`, landmarks, `<nav aria-label>`,
//! accessible SVG chart paired with semantic `<table>` (`<caption>`, `<th scope="col">`),
//! zero inline `<script>` or `<style>`, zero JS required, and all dynamic values
//! escaped with [`crate::auth::html::escape`].

use crate::auth::html::escape;

use super::logic::{AnalyticsSettings, DailyTrafficRow, TrafficSummary};

pub struct AnalyticsPageParams<'a> {
    pub workspace_id: &'a str,
    pub site_id: &'a str,
    pub settings: &'a AnalyticsSettings,
    pub summary: &'a TrafficSummary,
}

fn mask_token(tok: Option<&str>) -> String {
    match tok {
        Some(t) if t.len() >= 8 => format!("{}…{}", &t[..4], &t[t.len() - 4..]),
        Some(_) => "configured".to_string(),
        None => "not configured".to_string(),
    }
}

fn render_svg_chart(daily: &[DailyTrafficRow], days: u32) -> String {
    if daily.is_empty() {
        return String::new();
    }
    let max_pv = daily.iter().map(|r| r.pageviews).max().unwrap_or(1).max(1);
    let width = 640u32;
    let height = 160u32;
    let pad_x = 16u32;
    let pad_y = 16u32;
    let plot_w = width - pad_x * 2;
    let plot_h = height - pad_y * 2;
    let n = daily.len().max(1) as u32;
    let step = plot_w / n;
    let bar_w = step.saturating_sub(4).max(4);

    let mut bars = String::new();
    // Render chronologically left-to-right (daily is sorted DESC).
    for (idx, row) in daily.iter().rev().enumerate() {
        let x = pad_x + (idx as u32) * step;
        let bar_h = ((row.pageviews as f64 / max_pv as f64) * f64::from(plot_h)).round() as u32;
        let bar_h = bar_h.max(2);
        let y = pad_y + plot_h - bar_h;
        let day = escape(&row.day_utc);
        let pv = row.pageviews;
        bars.push_str(&format!(
            "<rect x=\"{x}\" y=\"{y}\" width=\"{bar_w}\" height=\"{bar_h}\" fill=\"currentColor\"><title>{day}: {pv} pageviews</title></rect>"
        ));
    }

    format!(
        "<svg role=\"img\" aria-labelledby=\"traffic-chart-title\" viewBox=\"0 0 {width} {height}\" width=\"{width}\" height=\"{height}\">\
<title id=\"traffic-chart-title\">Daily pageviews for the last {days} days</title>\
{bars}\
</svg>"
    )
}

/// Render the WCAG 2.2 AA semantic HTML5 Analytics setup and traffic summary page.
#[must_use]
pub fn render_analytics_page(p: &AnalyticsPageParams<'_>) -> String {
    let ws = escape(p.workspace_id);
    let site = escape(p.site_id);
    let base = format!("/api/sites/{ws}/{site}/analytics/ui");

    let mut range_links = String::new();
    for d in [7u32, 30, 90] {
        let aria = if p.summary.days == d {
            " aria-current=\"page\""
        } else {
            ""
        };
        range_links.push_str(&format!(
            "<li><p><a href=\"{base}?days={d}\"{aria}>Last {d} days</a></p></li>"
        ));
    }

    let status_text = if p.settings.enabled && p.settings.cf_beacon_token.is_some() {
        "Enabled (cookieless Cloudflare Web Analytics)"
    } else {
        "Disabled (default — zero analytics scripts, zero cookies)"
    };
    let token_status = escape(&mask_token(p.settings.cf_beacon_token.as_deref()));
    let site_tag_status = escape(&mask_token(p.settings.cf_site_tag.as_deref()));
    let account_status = escape(&mask_token(p.settings.cf_account_id.as_deref()));
    let last_synced = escape(
        p.summary
            .last_synced_at
            .as_deref()
            .unwrap_or("Never synced"),
    );

    let mut daily_rows_html = String::new();
    if p.summary.daily.is_empty() {
        daily_rows_html.push_str(
            "<tr><td colspan=\"3\">No traffic summaries synced yet for this window.</td></tr>\n",
        );
    } else {
        for r in &p.summary.daily {
            daily_rows_html.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                escape(&r.day_utc),
                r.pageviews,
                r.visits
            ));
        }
    }

    let mut top_paths_html = String::new();
    if p.summary.top_paths.is_empty() {
        top_paths_html.push_str(
            "<tr><td colspan=\"2\">No path breakdown available yet.</td></tr>\n",
        );
    } else {
        for tp in &p.summary.top_paths {
            top_paths_html.push_str(&format!(
                "<tr><td><code>{}</code></td><td>{}</td></tr>\n",
                escape(&tp.path),
                tp.pageviews
            ));
        }
    }

    let chart_html = render_svg_chart(&p.summary.daily, p.summary.days);
    let days = p.summary.days;
    let total_pv = p.summary.total_pageviews;
    let total_visits = p.summary.total_visits;

    format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
  <meta charset=\"utf-8\">\n\
  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
  <title>Web Analytics — {site} — Solo Studio</title>\n\
</head>\n\
<body>\n\
  <a href=\"#main\">Skip to main content</a>\n\
  <header>\n\
    <h1>Cloudflare Web Analytics</h1>\n\
    <p>Workspace <code>{ws}</code> · Site <code>{site}</code></p>\n\
  </header>\n\
  <nav aria-label=\"Analytics range\">\n\
    <ul>{range_links}</ul>\n\
  </nav>\n\
  <main id=\"main\" tabindex=\"-1\">\n\
    <section aria-labelledby=\"setup-heading\">\n\
      <h2 id=\"setup-heading\">Cookieless Setup &amp; Configuration</h2>\n\
      <dl>\n\
        <dt>Site beacon status</dt><dd>{status_text}</dd>\n\
        <dt>Beacon token</dt><dd><code>{token_status}</code></dd>\n\
        <dt>Cloudflare site tag</dt><dd><code>{site_tag_status}</code></dd>\n\
        <dt>Cloudflare account ID</dt><dd><code>{account_status}</code></dd>\n\
      </dl>\n\
      <p>To enable cookieless analytics on your published site, create a Web Analytics site in the Cloudflare dashboard, configure your 32-character beacon token via <code>PUT /api/sites/{ws}/{site}/analytics/setup</code> (and in <code>analytics.cloudflare_beacon_token</code> in your site IR), and set the read-only <code>CF_ANALYTICS_API_TOKEN</code> Worker secret with <code>wrangler secret put CF_ANALYTICS_API_TOKEN</code> to sync daily summaries.</p>\n\
    </section>\n\
    <section aria-labelledby=\"summary-heading\">\n\
      <h2 id=\"summary-heading\">Traffic Summary (Last {days} Days)</h2>\n\
      <dl>\n\
        <dt>Total pageviews</dt><dd>{total_pv}</dd>\n\
        <dt>Total visits</dt><dd>{total_visits}</dd>\n\
        <dt>Last synced (UTC)</dt><dd>{last_synced}</dd>\n\
      </dl>\n\
      {chart_html}\n\
      <table>\n\
        <caption>Daily traffic summary (UTC)</caption>\n\
        <thead>\n\
          <tr>\n\
            <th scope=\"col\">Date (UTC)</th>\n\
            <th scope=\"col\">Pageviews</th>\n\
            <th scope=\"col\">Visits</th>\n\
          </tr>\n\
        </thead>\n\
        <tbody>\n\
          {daily_rows_html}\
        </tbody>\n\
      </table>\n\
      <table>\n\
        <caption>Top paths (query strings stripped)</caption>\n\
        <thead>\n\
          <tr>\n\
            <th scope=\"col\">Path</th>\n\
            <th scope=\"col\">Pageviews</th>\n\
          </tr>\n\
        </thead>\n\
        <tbody>\n\
          {top_paths_html}\
        </tbody>\n\
      </table>\n\
    </section>\n\
  </main>\n\
  <footer>\n\
    <p>Solo Studio · Cookieless Cloudflare Web Analytics · Zero visitor PII or cookies stored.</p>\n\
  </footer>\n\
</body>\n\
</html>\n"
    )
}
