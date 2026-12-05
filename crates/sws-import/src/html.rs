//! Compact, deterministic pure-Rust HTML5-subset tokenizer and tree builder.
//!
//! Designed for zero external crates and minimal `wasm32` footprint while safely
//! handling malformed/unclosed tags, comments, rawtext elements, and entities.

use std::collections::BTreeMap;

pub const MAX_DOM_NODES: usize = 20_000;
pub const MAX_DOM_DEPTH: usize = 96;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlElement {
    pub tag: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<HtmlNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HtmlNode {
    Element(HtmlElement),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlDocument {
    pub children: Vec<HtmlNode>,
    pub truncated: bool,
}

impl HtmlElement {
    #[must_use]
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(&name.to_ascii_lowercase()).map(String::as_str)
    }

    #[must_use]
    pub fn text_content(&self) -> String {
        let mut out = String::new();
        collect_text(&self.children, &mut out);
        out
    }
}

/// Collect concatenated plain text inside a slice of [`HtmlNode`].
#[must_use]
pub fn nodes_text(nodes: &[HtmlNode]) -> String {
    let mut out = String::new();
    collect_text(nodes, &mut out);
    out
}

fn collect_text(nodes: &[HtmlNode], out: &mut String) {
    for node in nodes {
        match node {
            HtmlNode::Text(t) => out.push_str(t),
            HtmlNode::Element(el) => collect_text(&el.children, out),
        }
    }
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_rawtext_tag(tag: &str) -> bool {
    matches!(tag, "script" | "style" | "title" | "textarea" | "xmp")
}

fn is_p_closing_start_tag(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "details"
            | "dialog"
            | "div"
            | "dl"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "hr"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "search"
            | "section"
            | "table"
            | "ul"
    )
}

/// Parse an HTML byte slice (lossy UTF-8, stripping leading UTF-8 BOM) into a bounded [`HtmlDocument`].
#[must_use]
pub fn parse_html(raw: &[u8]) -> HtmlDocument {
    let text = String::from_utf8_lossy(raw);
    let src = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;

    let mut stack: Vec<HtmlElement> = vec![HtmlElement {
        tag: "#root".to_string(),
        attrs: BTreeMap::new(),
        children: Vec::new(),
    }];
    let mut node_count = 0usize;
    let mut truncated = false;

    while pos < len {
        if node_count >= MAX_DOM_NODES {
            truncated = true;
            break;
        }
        if bytes[pos] != b'<' {
            let start = pos;
            while pos < len && bytes[pos] != b'<' {
                pos += 1;
            }
            let decoded = decode_entities(&src[start..pos]);
            if !decoded.is_empty()
                && let Some(top) = stack.last_mut()
            {
                push_text(&mut top.children, &decoded, &mut node_count);
            }
            continue;
        }

        // Comment: <!-- ... -->
        if src[pos..].starts_with("<!--") {
            pos += 4;
            if let Some(end) = src[pos..].find("-->") {
                pos += end + 3;
            } else {
                pos = len;
            }
            continue;
        }

        // Doctype / bogus declaration / processing instruction: <!...> or <?...>
        if pos + 1 < len && matches!(bytes[pos + 1], b'!' | b'?') {
            pos += 2;
            while pos < len && bytes[pos] != b'>' {
                pos += 1;
            }
            if pos < len {
                pos += 1;
            }
            continue;
        }

        // End tag: </tag ...>
        if pos + 1 < len && bytes[pos + 1] == b'/' {
            pos += 2;
            while pos < len && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            let name_start = pos;
            while pos < len && is_tag_name_byte(bytes[pos]) {
                pos += 1;
            }
            let tag = src[name_start..pos].to_ascii_lowercase();
            while pos < len && bytes[pos] != b'>' {
                pos += 1;
            }
            if pos < len {
                pos += 1;
            }
            if !tag.is_empty() {
                close_tag(&mut stack, &tag);
            }
            continue;
        }

        // Start tag: <tag ...>
        if pos + 1 >= len || !bytes[pos + 1].is_ascii_alphabetic() {
            // Stray '<' treated as text.
            if let Some(top) = stack.last_mut() {
                push_text(&mut top.children, "<", &mut node_count);
            }
            pos += 1;
            continue;
        }

        pos += 1;
        let name_start = pos;
        while pos < len && is_tag_name_byte(bytes[pos]) {
            pos += 1;
        }
        let tag = src[name_start..pos].to_ascii_lowercase();
        let (attrs, self_closing, next_pos) = parse_attributes(src, pos);
        pos = next_pos;

        // Implicit end tags for HTML5 readability
        auto_close_for_start(&mut stack, &tag);

        let is_void = is_void_tag(&tag) || self_closing;
        if is_rawtext_tag(&tag) && !self_closing {
            let (raw_body, after_close) = consume_rawtext(src, pos, &tag);
            pos = after_close;
            let decoded = if tag == "title" || tag == "textarea" {
                decode_entities(raw_body)
            } else {
                raw_body.to_string()
            };
            let mut el = HtmlElement {
                tag,
                attrs,
                children: Vec::new(),
            };
            if !decoded.is_empty() {
                el.children.push(HtmlNode::Text(decoded));
                node_count += 1;
            }
            if let Some(top) = stack.last_mut() {
                top.children.push(HtmlNode::Element(el));
                node_count += 1;
            }
            continue;
        }

        if is_void {
            if let Some(top) = stack.last_mut() {
                top.children.push(HtmlNode::Element(HtmlElement {
                    tag,
                    attrs,
                    children: Vec::new(),
                }));
                node_count += 1;
            }
            continue;
        }

        if stack.len() >= MAX_DOM_DEPTH {
            truncated = true;
            continue;
        }

        stack.push(HtmlElement {
            tag,
            attrs,
            children: Vec::new(),
        });
        node_count += 1;
    }

    while stack.len() > 1 {
        if let Some(el) = stack.pop()
            && let Some(parent) = stack.last_mut()
        {
            parent.children.push(HtmlNode::Element(el));
        }
    }

    let root = stack.pop().unwrap_or(HtmlElement {
        tag: "#root".to_string(),
        attrs: BTreeMap::new(),
        children: Vec::new(),
    });
    HtmlDocument {
        children: root.children,
        truncated,
    }
}

fn push_text(children: &mut Vec<HtmlNode>, text: &str, node_count: &mut usize) {
    if text.is_empty() {
        return;
    }
    if let Some(HtmlNode::Text(prev)) = children.last_mut() {
        prev.push_str(text);
    } else {
        children.push(HtmlNode::Text(text.to_string()));
        *node_count += 1;
    }
}

fn is_tag_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':')
}

fn is_attr_name_byte(b: u8) -> bool {
    !b.is_ascii_whitespace() && !matches!(b, b'=' | b'>' | b'/' | b'<' | b'"' | b'\'')
}

fn parse_attributes(src: &str, mut pos: usize) -> (BTreeMap<String, String>, bool, usize) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut attrs = BTreeMap::new();
    let mut self_closing = false;

    loop {
        while pos < len && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= len {
            break;
        }
        if bytes[pos] == b'>' {
            pos += 1;
            break;
        }
        if bytes[pos] == b'/' {
            pos += 1;
            if pos < len && bytes[pos] == b'>' {
                self_closing = true;
                pos += 1;
                break;
            }
            continue;
        }

        let attr_start = pos;
        while pos < len && is_attr_name_byte(bytes[pos]) {
            pos += 1;
        }
        if pos == attr_start {
            pos += 1;
            continue;
        }
        let name = src[attr_start..pos].to_ascii_lowercase();

        while pos < len && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let value = if pos < len && bytes[pos] == b'=' {
            pos += 1;
            while pos < len && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if pos >= len {
                String::new()
            } else if bytes[pos] == b'"' || bytes[pos] == b'\'' {
                let quote = bytes[pos];
                pos += 1;
                let v_start = pos;
                while pos < len && bytes[pos] != quote {
                    pos += 1;
                }
                let raw_val = &src[v_start..pos];
                if pos < len && bytes[pos] == quote {
                    pos += 1;
                }
                decode_entities(raw_val)
            } else {
                let v_start = pos;
                while pos < len && !bytes[pos].is_ascii_whitespace() && bytes[pos] != b'>' {
                    pos += 1;
                }
                decode_entities(&src[v_start..pos])
            }
        } else {
            String::new()
        };

        attrs.entry(name).or_insert(value);
    }

    (attrs, self_closing, pos)
}

fn consume_rawtext<'a>(src: &'a str, start: usize, tag: &str) -> (&'a str, usize) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = start;
    let tag_bytes = tag.as_bytes();
    while i + 2 + tag_bytes.len() < len {
        if bytes[i] == b'<' && bytes[i + 1] == b'/' {
            let after_slash = i + 2;
            let after_tag = after_slash + tag_bytes.len();
            if after_tag <= len
                && bytes[after_slash..after_tag].eq_ignore_ascii_case(tag_bytes)
                && (after_tag == len
                    || bytes[after_tag].is_ascii_whitespace()
                    || matches!(bytes[after_tag], b'>' | b'/'))
            {
                let mut end = after_tag;
                while end < len && bytes[end] != b'>' {
                    end += 1;
                }
                if end < len {
                    end += 1;
                }
                return (&src[start..i], end);
            }
        }
        i += 1;
    }
    (&src[start..], len)
}

fn auto_close_for_start(stack: &mut Vec<HtmlElement>, incoming: &str) {
    if is_p_closing_start_tag(incoming) && stack.last().is_some_and(|e| e.tag == "p") {
        close_top(stack);
    }
    if incoming == "li" {
        pop_if_open_without_crossing(stack, "li", &["ul", "ol", "menu"]);
    } else if matches!(incoming, "dt" | "dd") {
        pop_if_open_without_crossing(stack, "dt", &["dl"]);
        pop_if_open_without_crossing(stack, "dd", &["dl"]);
    } else if matches!(incoming, "td" | "th") {
        pop_if_open_without_crossing(stack, "td", &["tr", "table"]);
        pop_if_open_without_crossing(stack, "th", &["tr", "table"]);
    } else if incoming == "tr" {
        pop_if_open_without_crossing(stack, "td", &["table"]);
        pop_if_open_without_crossing(stack, "th", &["table"]);
        pop_if_open_without_crossing(stack, "tr", &["table", "thead", "tbody", "tfoot"]);
    }
}

fn pop_if_open_without_crossing(stack: &mut Vec<HtmlElement>, target: &str, barriers: &[&str]) {
    for idx in (1..stack.len()).rev() {
        let tag = stack[idx].tag.as_str();
        if tag == target {
            while stack.len() > idx {
                close_top(stack);
            }
            return;
        }
        if barriers.contains(&tag) {
            return;
        }
    }
}

fn close_tag(stack: &mut Vec<HtmlElement>, target: &str) {
    if let Some(pos) = stack.iter().rposition(|el| el.tag == target)
        && pos > 0
    {
        while stack.len() > pos {
            close_top(stack);
        }
    }
}

fn close_top(stack: &mut Vec<HtmlElement>) {
    if stack.len() <= 1 {
        return;
    }
    if let Some(el) = stack.pop()
        && let Some(parent) = stack.last_mut()
    {
        parent.children.push(HtmlNode::Element(el));
    }
}

/// Decode standard HTML named and numeric character references (`&amp;`, `&#123;`, `&#x7B;`).
#[must_use]
pub fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < len {
        if bytes[i] != b'&' {
            let start = i;
            i += 1;
            while i < len && bytes[i] != b'&' {
                i += 1;
            }
            out.push_str(&input[start..i]);
            continue;
        }
        if let Some(semi_rel) = input[i + 1..].find(';')
            && semi_rel > 0
            && semi_rel <= 12
        {
            let entity = &input[i + 1..i + 1 + semi_rel];
            if let Some(ch) = resolve_entity(entity) {
                out.push_str(ch);
                i += 1 + semi_rel + 1;
                continue;
            }
            if let Some(ch) = resolve_numeric_entity(entity) {
                out.push(ch);
                i += 1 + semi_rel + 1;
                continue;
            }
        }
        out.push('&');
        i += 1;
    }
    out
}

fn resolve_entity(name: &str) -> Option<&'static str> {
    match name {
        "amp" => Some("&"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "quot" => Some("\""),
        "apos" | "#39" => Some("'"),
        "nbsp" => Some("\u{00A0}"),
        "ndash" => Some("\u{2013}"),
        "mdash" => Some("\u{2014}"),
        "lsquo" => Some("\u{2018}"),
        "rsquo" => Some("\u{2019}"),
        "ldquo" => Some("\u{201C}"),
        "rdquo" => Some("\u{201D}"),
        "hellip" => Some("\u{2026}"),
        "bull" => Some("\u{2022}"),
        "middot" => Some("\u{00B7}"),
        "copy" => Some("\u{00A9}"),
        "reg" => Some("\u{00AE}"),
        "trade" => Some("\u{2122}"),
        "times" => Some("\u{00D7}"),
        "divide" => Some("\u{00F7}"),
        "laquo" => Some("\u{00AB}"),
        "raquo" => Some("\u{00BB}"),
        "euro" => Some("\u{20AC}"),
        "pound" => Some("\u{00A3}"),
        "yen" => Some("\u{00A5}"),
        "cent" => Some("\u{00A2}"),
        "deg" => Some("\u{00B0}"),
        "sect" => Some("\u{00A7}"),
        "para" => Some("\u{00B6}"),
        _ => None,
    }
}

fn resolve_numeric_entity(entity: &str) -> Option<char> {
    let rest = entity.strip_prefix('#')?;
    let code = if let Some(hex) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        rest.parse::<u32>().ok()?
    };
    if code == 0 {
        return Some('\u{FFFD}');
    }
    char::from_u32(code).or(Some('\u{FFFD}'))
}
