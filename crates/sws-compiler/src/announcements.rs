//! Accessible announcement bars and opt-in pop-ups (`#125`).
//!
//! By default (`doc.announcement` is `None` and `doc.popup` is `None`), compiled
//! sites emit ZERO announcement/pop-up HTML, ZERO extra CSS, ZERO
//! `/js/announcements.js`, and ZERO cookies.
//!
//! When configured:
//! - Announcement bars render as `<aside class="sws-announcement" role="region" aria-label="Announcement">`
//!   in normal document flow (`position: static`, never overlapping focused
//!   elements per WCAG 2.2 `2.4.11`), with native `<details open>`/`<summary>`
//!   for zero-JS dismissal plus progressive-enhancement `sessionStorage`
//!   dismissal when JS is enabled.
//! - Opt-in pop-ups render a `<button type="button" data-sws-popup-open>`
//!   trigger + `<dialog class="sws-popup" aria-labelledby="...">` (no focus
//!   trap, Escape closes and restores focus, `sessionStorage` dismiss state with
//!   zero cookies) and a `<noscript><details>` inline disclosure fallback when
//!   JavaScript is disabled.

use std::fmt::Write as _;

use sws_ir::types::{AnnouncementBarConfig, AnnouncementPosition, PopupConfig};

use crate::escape::esc_html;

/// Embedded progressive-enhancement script for announcement bars and opt-in pop-ups.
pub const ANNOUNCEMENTS_JS: &str = include_str!("announcements.js");

/// Public path where [`ANNOUNCEMENTS_JS`] is emitted when announcements or pop-ups are active.
pub const ANNOUNCEMENTS_JS_SRC: &str = "/js/announcements.js";

/// Accessible, flow-layout CSS for announcement bars and opt-in pop-ups.
pub const ANNOUNCEMENTS_CSS: &str = r#"
html {
  scroll-padding-top: 4rem;
}
.sws-announcement {
  position: static;
  width: 100%;
  box-sizing: border-box;
  padding: 0.75rem 1rem;
  background: #f4f4f5;
  color: #18181b;
  border-bottom: 2px solid #27272a;
  font-family: system-ui, -apple-system, sans-serif;
  line-height: 1.5;
}
.sws-announcement--bottom {
  border-bottom: 0;
  border-top: 2px solid #27272a;
}
.sws-announcement[hidden] {
  display: none;
}
.sws-announcement-inner {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 0.75rem;
  max-width: 72rem;
  margin: 0 auto;
}
.sws-announcement-details {
  max-width: 72rem;
  margin: 0 auto;
}
.sws-announcement-summary {
  display: inline-flex;
  align-items: center;
  min-width: 24px;
  min-height: 24px;
  padding: 0.25rem 0.5rem;
  font-size: 0.875rem;
  font-weight: 700;
  color: #18181b;
  cursor: pointer;
}
.sws-announcement-content {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 0.75rem;
  padding-top: 0.375rem;
}
.sws-announcement-text {
  margin: 0;
  font-size: 0.9375rem;
  color: #18181b;
}
.sws-announcement-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.625rem;
}
.sws-announcement-link {
  display: inline-flex;
  align-items: center;
  min-width: 24px;
  min-height: 24px;
  padding: 0.25rem 0.5rem;
  font-size: 0.9375rem;
  font-weight: 600;
  color: #18181b;
  text-decoration: underline;
  text-underline-offset: 2px;
}
.sws-announcement-dismiss,
.sws-popup-trigger,
.sws-popup-close,
.sws-popup-cta {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 44px;
  min-height: 44px;
  padding: 0.5rem 0.875rem;
  font-size: 0.9375rem;
  font-weight: 600;
  line-height: 1.2;
  color: #18181b;
  background: #ffffff;
  border: 2px solid #18181b;
  border-radius: 0.375rem;
  text-decoration: none;
  cursor: pointer;
}
.sws-announcement-dismiss[hidden],
.sws-popup-trigger[hidden] {
  display: none;
}
.sws-announcement-dismiss:hover,
.sws-popup-trigger:hover,
.sws-popup-close:hover,
.sws-popup-cta:hover {
  background: #e4e4e7;
}
.sws-announcement-summary:focus-visible,
.sws-announcement-link:focus-visible,
.sws-announcement-dismiss:focus-visible,
.sws-popup-trigger:focus-visible,
.sws-popup-close:focus-visible,
.sws-popup-cta:focus-visible {
  outline: 3px solid #005fcc;
  outline-offset: 2px;
}
.sws-popup-wrap {
  margin: 1rem auto;
  max-width: 72rem;
  padding: 0 1rem;
}
.sws-popup {
  max-width: 32rem;
  width: calc(100% - 2rem);
  padding: 1.5rem;
  background: #ffffff;
  color: #18181b;
  border: 2px solid #27272a;
  border-radius: 0.5rem;
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.22);
  font-family: system-ui, -apple-system, sans-serif;
  line-height: 1.5;
}
.sws-popup::backdrop {
  background: rgba(24, 24, 27, 0.55);
}
.sws-popup-title {
  margin: 0 0 0.5rem;
  font-size: 1.25rem;
  font-weight: 700;
  color: #18181b;
}
.sws-popup-body {
  margin: 0 0 1rem;
  font-size: 0.9375rem;
  color: #27272a;
}
.sws-popup-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 0.75rem;
}
.sws-popup-noscript {
  margin: 0.75rem 0;
  padding: 0.75rem 1rem;
  background: #ffffff;
  color: #18181b;
  border: 2px solid #27272a;
  border-radius: 0.5rem;
}
.sws-popup-fallback {
  margin-top: 0.75rem;
}
@media (prefers-reduced-motion: reduce) {
  html {
    scroll-behavior: auto;
  }
  .sws-announcement,
  .sws-announcement *,
  .sws-popup,
  .sws-popup::backdrop {
    transition: none;
    animation: none;
  }
}
"#;

const DEFAULT_TRIGGER_LABEL: &str = "Show announcement";
const DEFAULT_DISMISS_LABEL: &str = "Close";

/// Validate an announcement or pop-up identifier (`^[a-z0-9][a-z0-9_-]{0,63}$`).
#[must_use]
pub fn is_valid_component_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9')
        && bytes[1..]
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// Validate that an optional link/CTA href uses a safe scheme or relative path.
#[must_use]
pub fn is_safe_href(href: &str) -> bool {
    let trimmed = href.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    if trimmed.starts_with("//") {
        return false;
    }
    trimmed.starts_with('/')
        || trimmed.starts_with('#')
        || trimmed.starts_with("https://")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("tel:")
}

/// Return `true` iff `cfg` has a valid identifier and non-empty text.
#[must_use]
pub fn is_valid_announcement(cfg: &AnnouncementBarConfig) -> bool {
    is_valid_component_id(&cfg.id) && !cfg.text.trim().is_empty()
}

/// Return `true` iff `cfg` has a valid identifier, non-empty title, and non-empty body.
#[must_use]
pub fn is_valid_popup(cfg: &PopupConfig) -> bool {
    is_valid_component_id(&cfg.id) && !cfg.title.trim().is_empty() && !cfg.body.trim().is_empty()
}

/// Return `true` iff at least one valid announcement bar or opt-in pop-up is configured.
#[must_use]
pub fn is_announcements_active(
    announcement: Option<&AnnouncementBarConfig>,
    popup: Option<&PopupConfig>,
) -> bool {
    announcement.is_some_and(is_valid_announcement) || popup.is_some_and(is_valid_popup)
}

fn non_empty_trimmed(opt: Option<&str>) -> Option<&str> {
    opt.map(str::trim).filter(|s| !s.is_empty())
}

fn non_empty_or<'a>(raw: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}

/// Render the accessible announcement bar `<aside>` when configured and valid.
/// Returns `None` when `announcement` is `None` or invalid.
#[must_use]
pub fn render_announcement_bar_html(announcement: Option<&AnnouncementBarConfig>) -> Option<String> {
    let cfg = announcement?;
    if !is_valid_announcement(cfg) {
        return None;
    }

    let id = esc_html(&cfg.id);
    let text = esc_html(cfg.text.trim());
    let pos_class = match cfg.position {
        AnnouncementPosition::Top => "sws-announcement--top",
        AnnouncementPosition::Bottom => "sws-announcement--bottom",
    };
    let link_html = match (
        non_empty_trimmed(cfg.link_label.as_deref()),
        non_empty_trimmed(cfg.link_href.as_deref()).filter(|h| is_safe_href(h)),
    ) {
        (Some(label), Some(href)) => format!(
            "<a class=\"sws-announcement-link\" href=\"{}\">{}</a>",
            esc_html(href),
            esc_html(label)
        ),
        _ => String::new(),
    };

    let mut out = String::new();
    let _ = writeln!(
        out,
        "<aside id=\"sws-announcement-{id}\" class=\"sws-announcement {pos_class}\" role=\"region\" aria-label=\"Announcement\" data-sws-announcement=\"{id}\">"
    );

    if cfg.dismissible {
        let _ = writeln!(out, "  <details open class=\"sws-announcement-details\">");
        let _ = writeln!(
            out,
            "    <summary class=\"sws-announcement-summary\">Announcement</summary>"
        );
        let _ = writeln!(out, "    <div class=\"sws-announcement-content\">");
        let _ = writeln!(out, "      <p class=\"sws-announcement-text\">{text}</p>");
        let _ = writeln!(out, "      <div class=\"sws-announcement-actions\">");
        if !link_html.is_empty() {
            let _ = writeln!(out, "        {link_html}");
        }
        let _ = writeln!(
            out,
            "        <button type=\"button\" class=\"sws-announcement-dismiss\" data-sws-announcement-dismiss aria-label=\"Dismiss announcement\" hidden>Dismiss</button>"
        );
        let _ = writeln!(out, "      </div>");
        let _ = writeln!(out, "    </div>");
        let _ = writeln!(out, "  </details>");
    } else {
        let _ = writeln!(out, "  <div class=\"sws-announcement-inner\">");
        let _ = writeln!(out, "    <p class=\"sws-announcement-text\">{text}</p>");
        if !link_html.is_empty() {
            let _ = writeln!(out, "    <div class=\"sws-announcement-actions\">");
            let _ = writeln!(out, "      {link_html}");
            let _ = writeln!(out, "    </div>");
        }
        let _ = writeln!(out, "  </div>");
    }

    let _ = writeln!(out, "</aside>");
    Some(out)
}

/// Render the opt-in pop-up trigger `<button>`, `<dialog>`, and `<noscript>`
/// graceful-degradation disclosure when configured and valid.
/// Returns `None` when `popup` is `None` or invalid.
#[must_use]
pub fn render_popup_html(popup: Option<&PopupConfig>) -> Option<String> {
    let cfg = popup?;
    if !is_valid_popup(cfg) {
        return None;
    }

    let id = esc_html(&cfg.id);
    let title = esc_html(cfg.title.trim());
    let body = esc_html(cfg.body.trim());
    let trigger_label = esc_html(non_empty_or(&cfg.trigger_label, DEFAULT_TRIGGER_LABEL));
    let dismiss_label = esc_html(non_empty_or(&cfg.dismiss_label, DEFAULT_DISMISS_LABEL));

    let cta_html = match (
        non_empty_trimmed(cfg.cta_label.as_deref()),
        non_empty_trimmed(cfg.cta_href.as_deref()).filter(|h| is_safe_href(h)),
    ) {
        (Some(label), Some(href)) => format!(
            "<a class=\"sws-popup-cta\" href=\"{}\">{}</a>",
            esc_html(href),
            esc_html(label)
        ),
        _ => String::new(),
    };

    let dialog_id = format!("sws-popup-{id}");
    let title_id = format!("sws-popup-title-{id}");
    let desc_id = format!("sws-popup-desc-{id}");
    let noscript_title_id = format!("sws-popup-noscript-title-{id}");

    let mut out = String::new();
    let _ = writeln!(out, "<div class=\"sws-popup-wrap\">");
    let _ = writeln!(
        out,
        "  <button type=\"button\" class=\"sws-popup-trigger\" data-sws-popup-open=\"{dialog_id}\" aria-haspopup=\"dialog\" aria-controls=\"{dialog_id}\" hidden>{trigger_label}</button>"
    );
    let _ = writeln!(
        out,
        "  <dialog id=\"{dialog_id}\" class=\"sws-popup\" aria-labelledby=\"{title_id}\" aria-describedby=\"{desc_id}\" data-sws-popup-id=\"{id}\">"
    );
    let _ = writeln!(out, "    <h2 id=\"{title_id}\" class=\"sws-popup-title\">{title}</h2>");
    let _ = writeln!(out, "    <p id=\"{desc_id}\" class=\"sws-popup-body\">{body}</p>");
    let _ = writeln!(out, "    <div class=\"sws-popup-actions\">");
    if !cta_html.is_empty() {
        let _ = writeln!(out, "      {cta_html}");
    }
    let _ = writeln!(
        out,
        "      <button type=\"button\" class=\"sws-popup-close\" data-sws-popup-close>{dismiss_label}</button>"
    );
    let _ = writeln!(out, "    </div>");
    let _ = writeln!(out, "  </dialog>");
    let _ = writeln!(out, "  <noscript>");
    let _ = writeln!(out, "    <details class=\"sws-popup-noscript\">");
    let _ = writeln!(
        out,
        "      <summary class=\"sws-announcement-summary\">{trigger_label}</summary>"
    );
    let _ = writeln!(
        out,
        "      <section class=\"sws-popup-fallback\" aria-labelledby=\"{noscript_title_id}\">"
    );
    let _ = writeln!(
        out,
        "        <h2 id=\"{noscript_title_id}\" class=\"sws-popup-title\">{title}</h2>"
    );
    let _ = writeln!(out, "        <p class=\"sws-popup-body\">{body}</p>");
    if !cta_html.is_empty() {
        let _ = writeln!(out, "        <div class=\"sws-popup-actions\">{cta_html}</div>");
    }
    let _ = writeln!(out, "      </section>");
    let _ = writeln!(out, "    </details>");
    let _ = writeln!(out, "  </noscript>");
    let _ = writeln!(out, "</div>");
    Some(out)
}

/// Render the deferred `/js/announcements.js` `<script>` tag when either an
/// announcement bar or an opt-in pop-up is active.
#[must_use]
pub fn render_announcements_script_tag(
    announcement: Option<&AnnouncementBarConfig>,
    popup: Option<&PopupConfig>,
) -> Option<String> {
    if !is_announcements_active(announcement, popup) {
        return None;
    }
    Some(format!(
        "<script src=\"{ANNOUNCEMENTS_JS_SRC}\" defer></script>\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_announcement() -> AnnouncementBarConfig {
        AnnouncementBarConfig {
            id: "spring-patio".to_string(),
            text: "Patio seating is now open Thursday through Sunday.".to_string(),
            link_label: Some("Reserve a table".to_string()),
            link_href: Some("/reservations".to_string()),
            dismissible: true,
            position: AnnouncementPosition::Top,
        }
    }

    fn sample_popup() -> PopupConfig {
        PopupConfig {
            id: "holiday-hours".to_string(),
            title: "Holiday Hours".to_string(),
            body: "Join us for special weekend hours.".to_string(),
            cta_label: Some("View menu".to_string()),
            cta_href: Some("/menu".to_string()),
            trigger_label: "Holiday hours info".to_string(),
            dismiss_label: "Close".to_string(),
        }
    }

    #[test]
    fn default_none_emits_no_html_or_script() {
        assert!(!is_announcements_active(None, None));
        assert_eq!(render_announcement_bar_html(None), None);
        assert_eq!(render_popup_html(None), None);
        assert_eq!(render_announcements_script_tag(None, None), None);
    }

    #[test]
    fn invalid_id_or_empty_text_fails_closed() {
        let mut bad_id = sample_announcement();
        bad_id.id = "../evil".to_string();
        assert_eq!(render_announcement_bar_html(Some(&bad_id)), None);

        let mut empty_text = sample_announcement();
        empty_text.text = "   ".to_string();
        assert_eq!(render_announcement_bar_html(Some(&empty_text)), None);

        let mut bad_popup = sample_popup();
        bad_popup.id = "Bad ID!".to_string();
        assert_eq!(render_popup_html(Some(&bad_popup)), None);

        let mut empty_popup_body = sample_popup();
        empty_popup_body.body = "\n\t ".to_string();
        assert_eq!(render_popup_html(Some(&empty_popup_body)), None);
    }

    #[test]
    fn unsafe_href_is_omitted_while_safe_href_renders() {
        for bad in [
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "//evil.example/phish",
            "https://example.com/with space",
        ] {
            let mut ann = sample_announcement();
            ann.link_href = Some(bad.to_string());
            let html = render_announcement_bar_html(Some(&ann)).expect("bar should render");
            assert!(!html.contains("sws-announcement-link"), "bad={bad}");

            let mut pop = sample_popup();
            pop.cta_href = Some(bad.to_string());
            let phtml = render_popup_html(Some(&pop)).expect("popup should render");
            assert!(!phtml.contains("sws-popup-cta"), "bad={bad}");
        }

        for good in [
            "/menu",
            "#hours",
            "https://shirlington-hearth.example/menu",
            "mailto:hello@shirlington-hearth.example",
            "tel:+15550101234",
        ] {
            assert!(is_safe_href(good), "expected safe href: {good}");
        }
    }

    #[test]
    fn dismissible_announcement_uses_native_details_and_js_dismiss_button() {
        let ann = sample_announcement();
        let html = render_announcement_bar_html(Some(&ann)).expect("bar HTML");
        assert!(html.contains("role=\"region\""));
        assert!(html.contains("aria-label=\"Announcement\""));
        assert!(html.contains("sws-announcement--top"));
        assert!(html.contains("<details open class=\"sws-announcement-details\">"));
        assert!(html.contains("<summary class=\"sws-announcement-summary\">"));
        assert!(html.contains("data-sws-announcement-dismiss"));
        assert!(html.contains("href=\"/reservations\""));
    }

    #[test]
    fn non_dismissible_announcement_omits_details_and_dismiss_button() {
        let mut ann = sample_announcement();
        ann.dismissible = false;
        ann.position = AnnouncementPosition::Bottom;
        let html = render_announcement_bar_html(Some(&ann)).expect("bar HTML");
        assert!(html.contains("sws-announcement--bottom"));
        assert!(!html.contains("<details"));
        assert!(!html.contains("data-sws-announcement-dismiss"));
    }

    #[test]
    fn popup_renders_opt_in_trigger_dialog_and_noscript_fallback() {
        let pop = sample_popup();
        let html = render_popup_html(Some(&pop)).expect("popup HTML");
        assert!(html.contains("data-sws-popup-open=\"sws-popup-holiday-hours\""));
        assert!(html.contains("<dialog id=\"sws-popup-holiday-hours\" class=\"sws-popup\""));
        assert!(html.contains("aria-labelledby=\"sws-popup-title-holiday-hours\""));
        assert!(html.contains("data-sws-popup-close"));
        assert!(html.contains("<noscript>"));
        assert!(html.contains("<details class=\"sws-popup-noscript\">"));
        assert!(html.contains("href=\"/menu\""));

        let script = render_announcements_script_tag(None, Some(&pop)).expect("script tag");
        assert_eq!(script, "<script src=\"/js/announcements.js\" defer></script>\n");
    }

    #[test]
    fn css_includes_focus_visible_target_sizes_and_reduced_motion() {
        assert!(ANNOUNCEMENTS_CSS.contains("position: static;"));
        assert!(ANNOUNCEMENTS_CSS.contains("scroll-padding-top: 4rem;"));
        assert!(ANNOUNCEMENTS_CSS.contains(":focus-visible"));
        assert!(ANNOUNCEMENTS_CSS.contains("min-width: 24px;"));
        assert!(ANNOUNCEMENTS_CSS.contains("min-height: 44px;"));
        assert!(ANNOUNCEMENTS_CSS.contains("@media (prefers-reduced-motion: reduce)"));
    }

    #[test]
    fn html_escapes_untrusted_text_and_attributes() {
        let mut ann = sample_announcement();
        ann.text = "<script>alert(1)</script> & \"quotes\"".to_string();
        let html = render_announcement_bar_html(Some(&ann)).expect("bar HTML");
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; &quot;quotes&quot;"));
    }
}
