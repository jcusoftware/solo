//! Conditional cookie/tool consent banner and gated script loader (`#122`).
//!
//! By default (`doc.consent` is `None` or `tools` is empty), compiled sites emit
//! ZERO consent banner HTML, ZERO `/js/consent.js`, ZERO third-party scripts,
//! and ZERO cookies. Cookieless Cloudflare Web Analytics (`analytics.rs`) does
//! NOT trigger this banner.
//!
//! When at least one consent-requiring tool is configured, this module emits:
//! - `<aside id="sws-consent-banner" role="region" aria-label="Cookie consent" hidden>`
//!   with equal-weight Accept and Reject buttons (`>= 24x24` px, `:focus-visible`)
//!   and no focus trap.
//! - A persistent `<button type="button" data-consent-manage>` trigger to reopen
//!   or change the choice at any time.
//! - `<script type="application/json" id="sws-consent-config">` containing the
//!   configured tools (never pre-loaded as `<script src="...">`).
//! - `<script src="/js/consent.js" defer></script>`.

use std::fmt::Write as _;

use serde_json::json;
use sws_ir::types::{ConsentCategory, ConsentConfig, ConsentTool};

use crate::escape::{esc_html, esc_json_ld};

/// Embedded progressive-enhancement consent manager script.
pub const CONSENT_JS: &str = include_str!("consent.js");

/// Public path where [`CONSENT_JS`] is emitted when consent is active.
pub const CONSENT_JS_SRC: &str = "/js/consent.js";

/// Accessible, equal-weight CSS for the conditional consent banner and manage trigger.
pub const CONSENT_CSS: &str = r#"
.sws-consent-banner {
  position: fixed;
  left: 1rem;
  right: 1rem;
  bottom: 1rem;
  z-index: 1000;
  max-width: 42rem;
  margin: 0 auto;
  padding: 1rem 1.25rem;
  background: #ffffff;
  color: #18181b;
  border: 2px solid #27272a;
  border-radius: 0.5rem;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.18);
  font-family: system-ui, -apple-system, sans-serif;
  line-height: 1.5;
}
.sws-consent-banner[hidden] {
  display: none;
}
.sws-consent-title {
  margin: 0 0 0.375rem;
  font-size: 1rem;
  font-weight: 700;
  color: #18181b;
}
.sws-consent-body {
  margin: 0 0 0.875rem;
  font-size: 0.9375rem;
  color: #27272a;
}
.sws-consent-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 0.75rem;
}
.sws-consent-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 44px;
  min-height: 44px;
  padding: 0.625rem 1rem;
  font-size: 0.9375rem;
  font-weight: 600;
  line-height: 1.2;
  color: #18181b;
  background: #ffffff;
  border: 2px solid #18181b;
  border-radius: 0.375rem;
  cursor: pointer;
}
.sws-consent-btn:hover {
  background: #f4f4f5;
}
.sws-consent-btn:focus-visible,
.sws-consent-manage:focus-visible {
  outline: 3px solid #005fcc;
  outline-offset: 2px;
}
.sws-consent-manage {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 44px;
  min-height: 44px;
  margin: 0.75rem 1rem;
  padding: 0.5rem 0.875rem;
  font-size: 0.875rem;
  font-weight: 600;
  color: #18181b;
  background: #ffffff;
  border: 1px solid #52525b;
  border-radius: 0.375rem;
  cursor: pointer;
}
"#;

const DEFAULT_TITLE: &str = "Cookie & privacy preferences";
const DEFAULT_BODY: &str =
    "We use optional third-party tools for analytics or embedded features. Choose whether to allow them.";
const DEFAULT_ACCEPT_LABEL: &str = "Accept optional tools";
const DEFAULT_REJECT_LABEL: &str = "Reject optional tools";
const DEFAULT_MANAGE_LABEL: &str = "Privacy settings";

const BANNED_OVERLAY_SUBSTRINGS: &[&str] = &[
    "accessibe",
    "acsbapp",
    "userway",
    "audioeye",
    "equalweb",
    "maxaccess",
    "purpose-ui",
    "purposeui",
    "accessibilityassistant",
];

/// Validate a consent tool identifier (`^[a-z0-9][a-z0-9_-]{0,63}$`).
#[must_use]
pub fn is_valid_tool_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9')
        && bytes[1..]
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// Validate that a consent-gated script URL is `https://`, has no whitespace,
/// and does not point to a banned accessibility overlay widget.
#[must_use]
pub fn is_safe_consent_script_src(src: &str) -> bool {
    if !src.starts_with("https://") || src.len() <= "https://".len() {
        return false;
    }
    if src.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = src.to_ascii_lowercase();
    !BANNED_OVERLAY_SUBSTRINGS
        .iter()
        .any(|banned| lower.contains(banned))
}

fn valid_tools(cfg: &ConsentConfig) -> Vec<&ConsentTool> {
    cfg.tools
        .iter()
        .filter(|t| is_valid_tool_id(&t.id) && is_safe_consent_script_src(&t.script_src))
        .collect()
}

/// Return `true` iff consent-requiring tools are configured and valid.
#[must_use]
pub fn is_consent_active(consent: Option<&ConsentConfig>) -> bool {
    consent.is_some_and(|cfg| !valid_tools(cfg).is_empty())
}

fn category_str(cat: &ConsentCategory) -> &'static str {
    match cat {
        ConsentCategory::Analytics => "analytics",
        ConsentCategory::Marketing => "marketing",
        ConsentCategory::Functional => "functional",
    }
}

fn non_empty_or<'a>(opt: Option<&'a str>, fallback: &'a str) -> &'a str {
    opt.map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

/// Render the conditional consent banner, persistent manage button, JSON config,
/// and `/js/consent.js` loader. Returns `None` when no valid consent-requiring
/// tools are enabled.
#[must_use]
pub fn render_consent_banner_html(consent: Option<&ConsentConfig>) -> Option<String> {
    let cfg = consent?;
    let tools = valid_tools(cfg);
    if tools.is_empty() {
        return None;
    }

    let title = esc_html(non_empty_or(cfg.banner_title.as_deref(), DEFAULT_TITLE));
    let body = esc_html(non_empty_or(cfg.banner_body.as_deref(), DEFAULT_BODY));
    let accept_label = esc_html(non_empty_or(
        cfg.accept_label.as_deref(),
        DEFAULT_ACCEPT_LABEL,
    ));
    let reject_label = esc_html(non_empty_or(
        cfg.reject_label.as_deref(),
        DEFAULT_REJECT_LABEL,
    ));
    let manage_label = esc_html(non_empty_or(
        cfg.manage_label.as_deref(),
        DEFAULT_MANAGE_LABEL,
    ));

    let tools_json: Vec<_> = tools
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "label": t.label,
                "script_src": t.script_src,
                "async_load": t.async_load,
                "defer": t.defer,
                "category": category_str(&t.category),
            })
        })
        .collect();
    let config_json = esc_json_ld(&json!({ "tools": tools_json }));

    let mut out = String::new();
    let _ = writeln!(
        out,
        "<aside id=\"sws-consent-banner\" class=\"sws-consent-banner\" role=\"region\" aria-label=\"Cookie consent\" hidden>"
    );
    let _ = writeln!(out, "  <div class=\"sws-consent-inner\">");
    let _ = writeln!(
        out,
        "    <p class=\"sws-consent-title\" id=\"sws-consent-title\">{title}</p>"
    );
    let _ = writeln!(
        out,
        "    <p class=\"sws-consent-body\" id=\"sws-consent-desc\">{body}</p>"
    );
    let _ = writeln!(out, "    <div class=\"sws-consent-actions\">");
    let _ = writeln!(
        out,
        "      <button type=\"button\" class=\"sws-consent-btn\" data-consent-accept>{accept_label}</button>"
    );
    let _ = writeln!(
        out,
        "      <button type=\"button\" class=\"sws-consent-btn\" data-consent-reject>{reject_label}</button>"
    );
    let _ = writeln!(out, "    </div>");
    let _ = writeln!(out, "  </div>");
    let _ = writeln!(out, "</aside>");
    let _ = writeln!(
        out,
        "<button type=\"button\" class=\"sws-consent-manage\" data-consent-manage aria-controls=\"sws-consent-banner\" aria-expanded=\"false\">{manage_label}</button>"
    );
    let _ = writeln!(
        out,
        "<script type=\"application/json\" id=\"sws-consent-config\">{config_json}</script>"
    );
    let _ = writeln!(out, "<script src=\"{CONSENT_JS_SRC}\" defer></script>");

    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tool() -> ConsentTool {
        ConsentTool {
            id: "plausible_ext".to_string(),
            label: "External Analytics".to_string(),
            script_src: "https://analytics.example/script.js".to_string(),
            async_load: false,
            defer: true,
            category: ConsentCategory::Analytics,
        }
    }

    #[test]
    fn default_none_emits_no_banner_or_script() {
        assert!(!is_consent_active(None));
        assert_eq!(render_consent_banner_html(None), None);
    }

    #[test]
    fn empty_tools_emits_no_banner_or_script() {
        let cfg = ConsentConfig {
            banner_title: Some("Privacy".to_string()),
            banner_body: None,
            accept_label: None,
            reject_label: None,
            manage_label: None,
            tools: Vec::new(),
        };
        assert!(!is_consent_active(Some(&cfg)));
        assert_eq!(render_consent_banner_html(Some(&cfg)), None);
    }

    #[test]
    fn invalid_tools_fail_closed() {
        let bad_tools = [
            ConsentTool {
                id: "Bad ID".to_string(),
                ..sample_tool()
            },
            ConsentTool {
                script_src: "http://insecure.example/a.js".to_string(),
                ..sample_tool()
            },
            ConsentTool {
                script_src: "https://acsbapp.com/widget.js".to_string(),
                ..sample_tool()
            },
        ];
        for tool in bad_tools {
            let cfg = ConsentConfig {
                banner_title: None,
                banner_body: None,
                accept_label: None,
                reject_label: None,
                manage_label: None,
                tools: vec![tool],
            };
            assert!(!is_consent_active(Some(&cfg)));
            assert_eq!(render_consent_banner_html(Some(&cfg)), None);
        }
    }

    #[test]
    fn valid_tool_emits_accessible_banner_and_gated_config() {
        let cfg = ConsentConfig {
            banner_title: None,
            banner_body: None,
            accept_label: None,
            reject_label: None,
            manage_label: None,
            tools: vec![sample_tool()],
        };
        assert!(is_consent_active(Some(&cfg)));
        let html = render_consent_banner_html(Some(&cfg)).expect("expected consent banner");
        assert!(html.contains("<aside id=\"sws-consent-banner\""));
        assert!(html.contains("role=\"region\""));
        assert!(html.contains("aria-label=\"Cookie consent\""));
        assert!(html.contains(" hidden>"));
        assert!(html.contains("data-consent-accept"));
        assert!(html.contains("data-consent-reject"));
        assert!(html.contains("data-consent-manage"));
        assert!(html.contains("id=\"sws-consent-config\""));
        assert!(html.contains("<script src=\"/js/consent.js\" defer></script>"));
        // Third-party script must NOT be emitted as an active <script src="..."> tag.
        assert!(!html.contains("<script src=\"https://analytics.example/script.js\""));
        assert!(html.contains("https://analytics.example/script.js"));
    }

    #[test]
    fn escapes_html_and_script_breakout_in_labels_and_config() {
        let cfg = ConsentConfig {
            banner_title: Some("<b>Cookies</b>".to_string()),
            banner_body: Some("Body & \"more\"".to_string()),
            accept_label: Some("Yes <all>".to_string()),
            reject_label: Some("No <none>".to_string()),
            manage_label: Some("Manage & edit".to_string()),
            tools: vec![ConsentTool {
                label: "</script><script>alert(1)</script>".to_string(),
                ..sample_tool()
            }],
        };
        let html = render_consent_banner_html(Some(&cfg)).expect("expected consent banner");
        assert!(html.contains("&lt;b&gt;Cookies&lt;/b&gt;"));
        assert!(html.contains("Body &amp; &quot;more&quot;"));
        assert!(html.contains("Yes &lt;all&gt;"));
        assert!(html.contains("No &lt;none&gt;"));
        assert!(html.contains("Manage &amp; edit"));
        assert!(!html.contains("</script><script>alert(1)</script>"));
        assert!(html.contains(r"\u003c/script\u003e"));
    }
}
