//! Privacy-enhanced click-to-load video/audio embeds (`#108`).
//!
//! Expands declarative `<div data-sws-embed="...">` blocks into semantic
//! `<figure class="sws-embed">` placeholders that load zero third-party
//! resources until the user explicitly activates the play button.

use std::collections::BTreeMap;

use crate::expand::ExpandedNode;

pub const EMBEDS_JS: &str = include_str!("embeds.js");
pub const EMBEDS_JS_SRC: &str = "/js/embeds.js";

fn is_valid_media_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn el(
    tag: &str,
    attrs: &[(&str, &str)],
    classes: &[&str],
    children: Vec<ExpandedNode>,
) -> ExpandedNode {
    let mut map = BTreeMap::new();
    for (k, v) in attrs {
        map.insert((*k).to_string(), (*v).to_string());
    }
    ExpandedNode::Element {
        uid: None,
        tag: tag.to_string(),
        attrs: map,
        classes: classes.iter().map(|s| (*s).to_string()).collect(),
        children,
    }
}

fn txt(s: impl Into<String>) -> ExpandedNode {
    ExpandedNode::Text(s.into())
}

/// Expand a declarative `<div data-sws-embed="..." ...>` into a zero-request
/// click-to-load `<figure class="sws-embed">` placeholder. Returns `None` if
/// the embed declaration is invalid or unsafe.
#[must_use]
pub(crate) fn expand_embed_element(attrs: &BTreeMap<String, String>) -> Option<ExpandedNode> {
    let kind_raw = attrs.get("data-sws-embed")?.trim();
    let title = attrs
        .get("data-embed-title")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Embedded media");
    let poster = attrs
        .get("data-embed-poster")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with('/') && !s.starts_with("//"));

    let (embed_kind, embed_src, direct_href, provider_note) = match kind_raw {
        "youtube" => {
            let id = attrs.get("data-embed-id")?.trim();
            if !is_valid_media_id(id) {
                return None;
            }
            (
                "iframe",
                format!("https://www.youtube-nocookie.com/embed/{id}?autoplay=1"),
                format!("https://www.youtube.com/watch?v={id}"),
                "External video from youtube-nocookie.com is not loaded until you click Play.",
            )
        }
        "vimeo" => {
            let id = attrs.get("data-embed-id")?.trim();
            if !is_valid_media_id(id) {
                return None;
            }
            (
                "iframe",
                format!("https://player.vimeo.com/video/{id}?dnt=1&autoplay=1"),
                format!("https://vimeo.com/{id}"),
                "External video from player.vimeo.com is not loaded until you click Play.",
            )
        }
        "video" => {
            let src = attrs.get("data-embed-src")?.trim();
            if !src.starts_with('/') || src.starts_with("//") {
                return None;
            }
            (
                "video",
                src.to_string(),
                src.to_string(),
                "Self-hosted video is not loaded until you click Play.",
            )
        }
        "audio" => {
            let src = attrs.get("data-embed-src")?.trim();
            if !src.starts_with('/') || src.starts_with("//") {
                return None;
            }
            (
                "audio",
                src.to_string(),
                src.to_string(),
                "Self-hosted audio is not loaded until you click Play.",
            )
        }
        _ => return None,
    };

    let mut placeholder_children = Vec::new();
    if let Some(poster_src) = poster {
        placeholder_children.push(el(
            "img",
            &[
                ("src", poster_src),
                ("alt", ""),
                ("loading", "lazy"),
                ("decoding", "async"),
            ],
            &["sws-embed-poster"],
            Vec::new(),
        ));
    }
    placeholder_children.push(el("p", &[], &["sws-embed-notice"], vec![txt(provider_note)]));
    placeholder_children.push(el(
        "button",
        &[
            ("type", "button"),
            ("data-embed-kind", embed_kind),
            ("data-embed-src", &embed_src),
            ("data-embed-title", title),
        ],
        &["sws-embed-trigger"],
        vec![txt(format!("Play: {title}"))],
    ));
    placeholder_children.push(el(
        "p",
        &[],
        &["sws-embed-fallback"],
        vec![el(
            "a",
            &[("href", &direct_href), ("rel", "noopener noreferrer")],
            &[],
            vec![txt(format!("Open {title} directly"))],
        )],
    ));

    Some(el(
        "figure",
        &[],
        &["sws-embed"],
        vec![
            el("div", &[], &["sws-embed-placeholder"], placeholder_children),
            el("figcaption", &[], &[], vec![txt(title)]),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_youtube_nocookie_without_iframe_or_third_party_src() {
        let attrs = BTreeMap::from([
            ("data-sws-embed".to_string(), "youtube".to_string()),
            ("data-embed-id".to_string(), "dQw4w9WgXcQ".to_string()),
            ("data-embed-title".to_string(), "Roastery Tour".to_string()),
        ]);
        let node = expand_embed_element(&attrs).expect("valid youtube embed");
        let debug = format!("{node:?}");
        assert!(debug.contains("https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ"));
        assert!(!debug.contains("tag: \"iframe\""));
        assert!(debug.contains("Play: Roastery Tour"));
    }

    #[test]
    fn rejects_untrusted_embed_ids_and_remote_video_srcs() {
        let bad_yt = BTreeMap::from([
            ("data-sws-embed".to_string(), "youtube".to_string()),
            ("data-embed-id".to_string(), "../evil?x=1".to_string()),
        ]);
        assert!(expand_embed_element(&bad_yt).is_none());

        let bad_vid = BTreeMap::from([
            ("data-sws-embed".to_string(), "video".to_string()),
            ("data-embed-src".to_string(), "https://evil.example/v.mp4".to_string()),
        ]);
        assert!(expand_embed_element(&bad_vid).is_none());
    }
}
