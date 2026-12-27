//! Server-rendered Studio Conversion Analytics UI (`#121`).
//!
//! WCAG 2.2 Level AA semantic HTML5 only: single `<h1>`, landmarks, `<nav aria-label>`,
//! accessible SVG bar chart paired with semantic `<table>`s (`<caption>`, `<th scope="col">`),
//! zero inline `<script>` or `<style>`, zero JS required, and all dynamic values
//! escaped with [`crate::auth::html::escape`].

use crate::auth::html::escape;

use super::logic::{ConversionSummary, DailyConversionPoint};

pub struct ConversionsPageParams<'a> {
    pub workspace_id: &'a str,
    pub site_id: &'a str,
    pub summary: &'a ConversionSummary,
}

fn render_svg_chart(daily: &[DailyConversionPoint], days: u32) -> String {
    if daily.is_empty() {
        return String::new();
    }
    let max_count = daily.iter().map(|r| r.count).max().unwrap_or(1).max(1);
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
    for (idx, row) in daily.iter().rev().enumerate() {
        let x = pad_x + (idx as u32) * step;
        let bar_h = ((row.count as f64 / max_count as f64) * f64::from(plot_h)).round() as u32;
        let bar_h = bar_h.max(2);
        let y = pad_y + plot_h - bar_h;
        let day = escape(&row.day_utc);
        let count = row.count;
        bars.push_str(&format!(
            "<rect x=\"{x}\" y=\"{y}\" width=\"{bar_w}\" height=\"{bar_h}\" fill=\"currentColor\"><title>{day}: {count} conversions</title></rect>"
        ));
    }

    format!(
        "<svg role=\"img\" aria-labelledby=\"conversions-chart-title\" viewBox=\"0 0 {width} {height}\" width=\"{width}\" height=\"{height}\">\
<title id=\"conversions-chart-title\">Daily conversions for the last {days} days</title>\
{bars}\
</svg>"
    )
}

/// Render the WCAG 2.2 AA semantic HTML5 Conversion Analytics page.
#[must_use]
pub fn render_conversions_page(p: &ConversionsPageParams<'_>) -> String {
    let ws = escape(p.workspace_id);
    let site = escape(p.site_id);
    let base = format!("/api/sites/{ws}/{site}/conversions/ui");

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

    let mut by_type_rows = String::new();
    if p.summary.by_type.is_empty() {
        by_type_rows.push_str(
            "<tr><td colspan=\"2\">No conversion events recorded yet for this window.</td></tr>\n",
        );
    } else {
        for t in &p.summary.by_type {
            by_type_rows.push_str(&format!(
                "<tr><td><code>{}</code></td><td>{}</td></tr>\n",
                escape(&t.event_type),
                t.count
            ));
        }
    }

    let mut daily_rows = String::new();
    if p.summary.daily.is_empty() {
        daily_rows.push_str(
            "<tr><td colspan=\"2\">No daily conversion counts recorded yet for this window.</td></tr>\n",
        );
    } else {
        for r in &p.summary.daily {
            daily_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td></tr>\n",
                escape(&r.day_utc),
                r.count
            ));
        }
    }

    let mut route_rows = String::new();
    if p.summary.top_routes.is_empty() {
        route_rows.push_str(
            "<tr><td colspan=\"3\">No route conversion breakdown available yet.</td></tr>\n",
        );
    } else {
        for rr in &p.summary.top_routes {
            route_rows.push_str(&format!(
                "<tr><td><code>{}</code></td><td><code>{}</code></td><td>{}</td></tr>\n",
                escape(&rr.source_route),
                escape(&rr.event_type),
                rr.count
            ));
        }
    }

    let chart_html = render_svg_chart(&p.summary.daily, p.summary.days);
    let days = p.summary.days;
    let total = p.summary.total_conversions;
    let since = escape(&p.summary.since_day_utc);

    format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
  <meta charset=\"utf-8\">\n\
  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
  <title>Conversion Analytics — {site} — Solo Studio</title>\n\
</head>\n\
<body>\n\
  <a href=\"#main\">Skip to main content</a>\n\
  <header>\n\
    <h1>Conversion Analytics</h1>\n\
    <p>Workspace <code>{ws}</code> · Site <code>{site}</code></p>\n\
  </header>\n\
  <nav aria-label=\"Conversion range\">\n\
    <ul>{range_links}</ul>\n\
  </nav>\n\
  <main id=\"main\" tabindex=\"-1\">\n\
    <section aria-labelledby=\"overview-heading\">\n\
      <h2 id=\"overview-heading\">Summary (Last {days} Days)</h2>\n\
      <dl>\n\
        <dt>Total conversions</dt><dd>{total}</dd>\n\
        <dt>Window start (UTC)</dt><dd>{since}</dd>\n\
      </dl>\n\
      {chart_html}\n\
    </section>\n\
    <section aria-labelledby=\"by-type-heading\">\n\
      <h2 id=\"by-type-heading\">Conversions by Event Type</h2>\n\
      <table>\n\
        <caption>Aggregated conversions by event type</caption>\n\
        <thead>\n\
          <tr>\n\
            <th scope=\"col\">Event Type</th>\n\
            <th scope=\"col\">Conversions</th>\n\
          </tr>\n\
        </thead>\n\
        <tbody>\n\
          {by_type_rows}\
        </tbody>\n\
      </table>\n\
    </section>\n\
    <section aria-labelledby=\"daily-heading\">\n\
      <h2 id=\"daily-heading\">Daily Conversion Series (UTC)</h2>\n\
      <table>\n\
        <caption>Daily aggregated conversion counts (UTC)</caption>\n\
        <thead>\n\
          <tr>\n\
            <th scope=\"col\">Date (UTC)</th>\n\
            <th scope=\"col\">Conversions</th>\n\
          </tr>\n\
        </thead>\n\
        <tbody>\n\
          {daily_rows}\
        </tbody>\n\
      </table>\n\
    </section>\n\
    <section aria-labelledby=\"routes-heading\">\n\
      <h2 id=\"routes-heading\">Top Converting Routes</h2>\n\
      <table>\n\
        <caption>Top routes by conversion count (query strings stripped)</caption>\n\
        <thead>\n\
          <tr>\n\
            <th scope=\"col\">Route</th>\n\
            <th scope=\"col\">Event Type</th>\n\
            <th scope=\"col\">Conversions</th>\n\
          </tr>\n\
        </thead>\n\
        <tbody>\n\
          {route_rows}\
        </tbody>\n\
      </table>\n\
    </section>\n\
  </main>\n\
  <footer>\n\
    <p>Solo Studio · Aggregated conversion counts only · Zero visitor PII or cookies stored.</p>\n\
  </footer>\n\
</body>\n\
</html>\n"
    )
}
