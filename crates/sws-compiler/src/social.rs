//! Accessible outbound social links and deterministic compile-time OG share cards (`#126`).
//!
//! By default (`doc.social_links` is empty and `page.open_graph.generate_card` is `false`),
//! compiled sites emit ZERO social link HTML, ZERO extra CSS, ZERO `og/*.svg` files,
//! and ZERO third-party tracking scripts or network calls.

use std::fmt::Write as _;

use sws_ir::is_valid_https_url;
use sws_ir::types::SocialLink;

use crate::escape::esc_html;

/// Accessible CSS for outbound social link navigation (`>= 24x24` CSS px targets and `:focus-visible`).
pub const SOCIAL_CSS: &str = r#"
.sws-social-links {
  margin: 1rem 0;
}
.sws-social-links-list {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.75rem;
  list-style: none;
  margin: 0;
  padding: 0;
}
.sws-social-link {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 24px;
  min-height: 24px;
  width: 44px;
  height: 44px;
  padding: 0.5rem;
  box-sizing: border-box;
  border: 2px solid currentColor;
  border-radius: 0.375rem;
  color: inherit;
  text-decoration: none;
}
.sws-social-link:focus-visible {
  outline: 3px solid #005fcc;
  outline-offset: 2px;
}
.sws-social-link svg {
  width: 20px;
  height: 20px;
  fill: currentColor;
  flex-shrink: 0;
}
"#;

/// Relative output path for a generated page Open Graph SVG share card.
#[must_use]
pub fn og_card_rel_path(page_id: &str) -> String {
    let safe_id: String = page_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = safe_id.trim_matches('-');
    let slug = if trimmed.is_empty() { "page" } else { trimmed };
    format!("og/{slug}.svg")
}

/// Absolute `og:image` / `twitter:image` URL for a generated page Open Graph SVG share card.
#[must_use]
pub fn og_card_url(base_url: &str, page_id: &str) -> String {
    let base = base_url.trim_end_matches('/');
    let rel = og_card_rel_path(page_id);
    format!("{base}/{rel}")
}

fn platform_icon_path(platform: &str) -> &'static str {
    match platform.trim().to_ascii_lowercase().as_str() {
        "instagram" => "M7 2h10a5 5 0 0 1 5 5v10a5 5 0 0 1-5 5H7a5 5 0 0 1-5-5V7a5 5 0 0 1 5-5zm5 5a5 5 0 1 0 0 10 5 5 0 0 0 0-10zm6.5-.75a1.25 1.25 0 1 0 0 2.5 1.25 1.25 0 0 0 0-2.5z",
        "facebook" => "M13.5 21v-7.5h2.5l.4-3h-2.9V8.6c0-.9.3-1.5 1.5-1.5h1.6V4.4c-.3 0-1.3-.1-2.4-.1-2.4 0-4 1.4-4 4.1v2.1H7.7v3h2.5V21h3.3z",
        "mastodon" => "M21.3 13.7c-.3 1.5-2.6 3.1-5.2 3.4-1.4.2-2.7.3-4.1.2-2.3-.1-4.1-.6-4.1-.6v.8c.3 2.1 2.2 2.2 4 2.3 1.8.1 3.4-.4 3.4-.4l.1 1.6s-1.3.7-3.5.8c-1.2.1-2.8 0-4.6-.5-3.9-1-4.6-5.2-4.7-9.4V8.6c0-4.1 2.7-5.3 2.7-5.3 1.4-.6 3.8-.9 6.2-.9h.1c2.4 0 4.8.3 6.2.9 0 0 2.7 1.2 2.7 5.3 0 0 .1 3-.1 5.1z",
        "bluesky" => "M12 10.8c-1.4-2.7-5.1-6.1-7.4-7.5C2.8 2.2 2 2.8 2 4.1c0 1.3.7 5.9 1.2 7 .9 2.1 3 2.8 5.1 2.6-3.1.5-5.8 1.6-2.3 5.7 3.7 4.2 5.3-.9 6-3.4.7 2.5 1.9 7.4 6 3.4 3.5-4.1.8-5.2-2.3-5.7 2.1.2 4.2-.5 5.1-2.6.5-1.1 1.2-5.7 1.2-7 0-1.3-.8-1.9-2.6-.8-2.3 1.4-6 4.8-7.4 7.5z",
        "github" => "M12 2a10 10 0 0 0-3.2 19.5c.5.1.7-.2.7-.5v-1.7c-2.8.6-3.4-1.3-3.4-1.3-.5-1.1-1.1-1.4-1.1-1.4-.9-.6.1-.6.1-.6 1 .1 1.5 1 1.5 1 .9 1.5 2.4 1.1 3 .8.1-.6.3-1.1.6-1.3-2.2-.3-4.6-1.1-4.6-5a3.9 3.9 0 0 1 1-2.7 3.6 3.6 0 0 1 .1-2.7s.8-.3 2.8 1a9.5 9.5 0 0 1 5 0c2-1.3 2.8-1 2.8-1a3.6 3.6 0 0 1 .1 2.7 3.9 3.9 0 0 1 1 2.7c0 3.9-2.4 4.7-4.6 5 .4.3.7.9.7 1.9V21c0 .3.2.6.7.5A10 10 0 0 0 12 2z",
        "linkedin" => "M6.5 8.5a1.5 1.5 0 1 1 0-3 1.5 1.5 0 0 1 0 3zM5 10h3v9H5v-9zm5 0h2.9v1.2h.1c.4-.8 1.4-1.5 2.9-1.5 3.1 0 3.6 2 3.6 4.7V19h-3v-4c0-1 0-2.2-1.4-2.2s-1.6 1.1-1.6 2.1V19h-3v-9z",
        "youtube" => "M21.6 7.2a2.5 2.5 0 0 0-1.8-1.8C18.2 5 12 5 12 5s-6.2 0-7.8.4a2.5 2.5 0 0 0-1.8 1.8C2 8.8 2 12 2 12s0 3.2.4 4.8a2.5 2.5 0 0 0 1.8 1.8C5.8 19 12 19 12 19s6.2 0 7.8-.4a2.5 2.5 0 0 0 1.8-1.8C22 15.2 22 12 22 12s0-3.2-.4-4.8zM10 15V9l5 3-5 3z",
        _ => "M10.6 13.4a1 1 0 0 1 0-1.4l3.4-3.4a3 3 0 1 1 4.2 4.2l-2.1 2.1a3 3 0 0 1-4.2 0 1 1 0 1 1 1.4-1.4 1 1 0 0 0 1.4 0l2.1-2.1a1 1 0 1 0-1.4-1.4l-3.4 3.4a1 1 0 0 1-1.4 0zm2.8-2.8a1 1 0 0 1 0 1.4l-3.4 3.4a3 3 0 1 1-4.2-4.2l2.1-2.1a3 3 0 0 1 4.2 0 1 1 0 1 1-1.4 1.4 1 1 0 0 0-1.4 0l-2.1 2.1a1 1 0 1 0 1.4 1.4l3.4-3.4a1 1 0 0 1 1.4 0z",
    }
}

/// Render accessible `<nav aria-label="Social links">` HTML for valid outbound social links.
/// Returns `None` when no valid links are present.
#[must_use]
pub fn render_social_links(links: &[SocialLink]) -> Option<String> {
    let valid: Vec<&SocialLink> = links
        .iter()
        .filter(|l| {
            !l.platform.trim().is_empty()
                && !l.label.trim().is_empty()
                && is_valid_https_url(l.url.trim())
        })
        .collect();
    if valid.is_empty() {
        return None;
    }

    let mut out = String::new();
    let _ = writeln!(out, "<nav class=\"sws-social-links\" aria-label=\"Social links\">");
    let _ = writeln!(out, "  <ul class=\"sws-social-links-list\">");
    for link in valid {
        let href = esc_html(link.url.trim());
        let label = esc_html(link.label.trim());
        let path_d = platform_icon_path(&link.platform);
        let _ = writeln!(
            out,
            "    <li><a class=\"sws-social-link\" href=\"{href}\" aria-label=\"{label}\" rel=\"noopener noreferrer\"><svg viewBox=\"0 0 24 24\" aria-hidden=\"true\" focusable=\"false\"><path d=\"{path_d}\"/></svg></a></li>"
        );
    }
    let _ = writeln!(out, "  </ul>");
    let _ = writeln!(out, "</nav>");
    Some(out)
}

fn wrap_lines(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= max_chars {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(current);
            if lines.len() >= max_lines {
                return lines;
            }
            current = word.to_string();
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }
    lines
}

/// Render a deterministic `1200x630` XML-escaped SVG Open Graph share card with
/// zero runtime network calls or tracking embeds.
#[must_use]
pub fn render_og_card_svg(
    site_name: &str,
    title: &str,
    description: Option<&str>,
    accent_hex: Option<&str>,
) -> String {
    let accent = accent_hex
        .map(str::trim)
        .filter(|s| sws_ir::is_valid_hex_color(s))
        .unwrap_or("#6B3B1E");
    let esc_site = esc_html(site_name.trim());
    let title_lines = wrap_lines(title.trim(), 28, 3);
    let desc_lines = description
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|d| wrap_lines(d, 56, 2))
        .unwrap_or_default();

    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1200 630\" width=\"1200\" height=\"630\" role=\"img\" aria-label=\"{}\">",
        esc_html(title.trim())
    );
    let _ = writeln!(out, "  <rect width=\"1200\" height=\"630\" fill=\"#E9E2D2\"/>");
    let _ = writeln!(
        out,
        "  <rect x=\"48\" y=\"48\" width=\"1104\" height=\"534\" rx=\"16\" fill=\"#FFFFFF\" stroke=\"{accent}\" stroke-width=\"6\"/>"
    );
    let _ = writeln!(
        out,
        "  <rect x=\"48\" y=\"48\" width=\"1104\" height=\"18\" fill=\"{accent}\"/>"
    );
    let _ = writeln!(
        out,
        "  <text x=\"96\" y=\"132\" font-family=\"system-ui,-apple-system,sans-serif\" font-size=\"28\" font-weight=\"700\" fill=\"{accent}\">{esc_site}</text>"
    );

    let mut title_y = 220;
    for line in &title_lines {
        let _ = writeln!(
            out,
            "  <text x=\"96\" y=\"{title_y}\" font-family=\"system-ui,-apple-system,sans-serif\" font-size=\"56\" font-weight=\"800\" fill=\"#241207\">{}</text>",
            esc_html(line)
        );
        title_y += 72;
    }

    let mut desc_y = title_y.max(380) + 28;
    for line in &desc_lines {
        let _ = writeln!(
            out,
            "  <text x=\"96\" y=\"{desc_y}\" font-family=\"system-ui,-apple-system,sans-serif\" font-size=\"28\" fill=\"#4A3425\">{}</text>",
            esc_html(line)
        );
        desc_y += 40;
    }

    let _ = writeln!(out, "</svg>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_invalid_social_links_emit_none() {
        assert_eq!(render_social_links(&[]), None);
        let bad = vec![SocialLink {
            platform: "mastodon".into(),
            label: "Mastodon".into(),
            url: "javascript:alert(1)".into(),
        }];
        assert_eq!(render_social_links(&bad), None);
    }

    #[test]
    fn renders_accessible_social_links_with_rel_and_aria_label() {
        let links = vec![SocialLink {
            platform: "mastodon".into(),
            label: "Shirlington Hearth on Mastodon".into(),
            url: "https://social.example/@shirlington".into(),
        }];
        let html = render_social_links(&links).expect("social nav");
        assert!(html.contains("<nav class=\"sws-social-links\" aria-label=\"Social links\">"));
        assert!(html.contains("aria-label=\"Shirlington Hearth on Mastodon\""));
        assert!(html.contains("rel=\"noopener noreferrer\""));
        assert!(html.contains("aria-hidden=\"true\""));
    }

    #[test]
    fn og_card_svg_is_deterministic_1200x630_and_xml_escaped() {
        let svg = render_og_card_svg(
            "Shirlington Hearth",
            "Spring Menu & <Patio>",
            Some("Wood-fired dining & weekend specials"),
            Some("#8C2D19"),
        );
        assert!(svg.contains("viewBox=\"0 0 1200 630\""));
        assert!(svg.contains("width=\"1200\" height=\"630\""));
        assert!(svg.contains("Spring Menu &amp; &lt;Patio&gt;"));
        assert!(!svg.contains("<script"));
        assert_eq!(og_card_rel_path("Home_Page"), "og/home_page.svg");
        assert_eq!(
            og_card_url("https://shirlington-hearth.example/", "home"),
            "https://shirlington-hearth.example/og/home.svg"
        );
    }
}
