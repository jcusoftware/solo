//! Deterministic structural and semantic validation for [`SiteDocument`].

use std::collections::{BTreeMap, BTreeSet};

use crate::types::{
    BookingDepositConfig, BookingReminderConfig, BookingWindow, CollectionDef, CollectionFieldKind,
    CollectionKind, CommerceConfig, FormFieldKind, FormSchema, MediaAsset, Node, PageOpenGraph,
    RedirectRule, RoutePattern, SiteBookingsConfig, SiteDocument,
};

/// Default cardless per-asset byte limit (`#63`: 1 MiB) and site total (`50 MiB`).
pub const CARDLESS_MAX_MEDIA_BYTES: u64 = 1_048_576;
pub const CARDLESS_MAX_SITE_MEDIA_BYTES: u64 = 50 * 1_048_576;
pub const R2_MAX_MEDIA_BYTES: u64 = 5 * 1_048_576;
pub const R2_MAX_SITE_MEDIA_BYTES: u64 = 500 * 1_048_576;
/// Upper bound on `_redirects` rules allowed per site (`#102`).
pub const MAX_REDIRECT_RULES: usize = 200;
/// Upper bound on fields per [`FormSchema`] (`#103`).
pub const MAX_FORM_FIELDS: usize = 32;
/// Maximum HTTP request body size accepted by public form endpoints (`#103`: 16 KB).
pub const MAX_FORM_BODY_BYTES: usize = 16 * 1024;
/// Maximum `max_chars` allowed on a single form field (`#103`).
pub const MAX_FORM_FIELD_CHARS: usize = 8_000;
/// Aggregate character cap across a form's fields to stay safely within [`MAX_FORM_BODY_BYTES`]
/// once field names, URL encoding, and the 2048-byte Turnstile token are included (`#103`).
pub const MAX_FORM_AGGREGATE_CHARS: usize = 12_000;
/// Maximum selectable options on a [`FormFieldKind::Select`] field (`#103`).
pub const MAX_FORM_SELECT_OPTIONS: usize = 100;
/// Upper bound on collections per [`SiteDocument`] (`#104`).
pub const MAX_COLLECTIONS: usize = 64;
/// Upper bound on schema fields per [`CollectionDef`] (`#104`).
pub const MAX_COLLECTION_FIELDS: usize = 64;
/// Upper bound on items per [`CollectionDef`] (`#104`).
pub const MAX_COLLECTION_ITEMS: usize = 2_000;
/// Upper bound on items per paginated collection list page (`#104`, `#106`).
pub const MAX_COLLECTION_PAGE_SIZE: u32 = 100;

/// Single validation error with a JSON-pointer-like path and human-readable message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrValidationError {
    pub path: String,
    pub message: String,
}

impl IrValidationError {
    #[must_use]
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

/// Return `true` if `slug` matches `^[a-z0-9]+(?:-[a-z0-9]+)*$`.
#[must_use]
pub fn is_valid_slug(slug: &str) -> bool {
    if slug.is_empty() {
        return false;
    }
    slug.split('-')
        .all(|seg| !seg.is_empty() && seg.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9')))
}

/// Return `true` if `color` is an exact `#RRGGBB` 6-digit hex color string.
#[must_use]
pub fn is_valid_hex_color(color: &str) -> bool {
    let Some(hex) = color.strip_prefix('#') else {
        return false;
    };
    hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Return `true` if `url` is a valid `https://` URL without whitespace, control chars,
/// backslashes, or embedded credentials.
#[must_use]
pub fn is_valid_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty()
        || url
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || b == b'\\')
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let (host, port_opt) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, tail)) = after_open.split_once(']') else {
            return false;
        };
        if ipv6.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        let port = if tail.is_empty() {
            None
        } else if let Some(p) = tail.strip_prefix(':') {
            Some(p)
        } else {
            return false;
        };
        (ipv6, port)
    } else {
        match authority.split_once(':') {
            Some((h, p)) => {
                if p.contains(':') {
                    return false;
                }
                (h, Some(p))
            }
            None => (authority, None),
        }
    };

    if let Some(port) = port_opt {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        if !port.parse::<u16>().is_ok_and(|n| n > 0) {
            return false;
        }
    }

    if authority.starts_with('[') {
        return true;
    }

    if host.is_empty() || host.len() > 253 || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

fn is_safe_static_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Return `true` if `path` is a safe static route (starts with `/`, no traversal, no query/fragment).
#[must_use]
pub fn is_valid_static_route(path: &str) -> bool {
    if !path.starts_with('/')
        || path.len() > 200
        || path.contains("//")
        || path
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || matches!(b, b'\\' | b'?' | b'#'))
    {
        return false;
    }
    if path == "/" {
        return true;
    }
    let trimmed = path.strip_prefix('/').unwrap_or("");
    let trimmed = trimmed.strip_suffix('/').unwrap_or(trimmed);
    !trimmed.is_empty() && trimmed.split('/').all(is_safe_static_segment)
}

/// Return `true` if `pattern` is a safe dynamic route pattern (segments are static or `{param}`).
#[must_use]
pub fn is_valid_dynamic_route(pattern: &str) -> bool {
    if !pattern.starts_with('/')
        || pattern.len() > 200
        || pattern.contains("//")
        || pattern
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || matches!(b, b'\\' | b'?' | b'#'))
    {
        return false;
    }
    let trimmed = pattern.strip_prefix('/').unwrap_or("");
    let trimmed = trimmed.strip_suffix('/').unwrap_or(trimmed);
    !trimmed.is_empty()
        && trimmed.split('/').all(|seg| {
            if let Some(inner) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                !inner.is_empty()
                    && inner
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            } else {
                is_safe_static_segment(seg)
            }
        })
}

const MAX_IR_NODE_DEPTH: usize = 128;

fn canonical_route_key(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn is_valid_robots_path(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 200
        && !path.bytes().any(|b| b <= 0x20 || b == 0x7f)
}

/// Validate a [`SiteDocument`] and return all discovered [`IrValidationError`] items.
#[must_use]
pub fn validate_ir(doc: &SiteDocument) -> Vec<IrValidationError> {
    let mut errors = Vec::new();

    if doc.schema_version != 1 {
        errors.push(IrValidationError::new(
            "schema_version",
            format!("unsupported schema_version {}; expected 1", doc.schema_version),
        ));
    }

    if !is_valid_slug(&doc.slug) {
        errors.push(IrValidationError::new(
            "slug",
            "slug must match ^[a-z0-9]+(?:-[a-z0-9]+)*$",
        ));
    }

    if doc.name.trim().is_empty() {
        errors.push(IrValidationError::new("name", "site name must not be empty"));
    }

    if doc.locale.trim().is_empty() {
        errors.push(IrValidationError::new("locale", "locale must not be empty"));
    }

    if !is_valid_https_url(&doc.base_url) {
        errors.push(IrValidationError::new(
            "base_url",
            "base_url must be a valid https:// URL",
        ));
    }

    if let Some(analytics) = &doc.analytics
        && let Some(token) = analytics.cloudflare_beacon_token.as_deref()
        && !(token.len() == 32 && token.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
    {
        errors.push(IrValidationError::new(
            "analytics.cloudflare_beacon_token",
            "cloudflare_beacon_token must be a 32-character lowercase hex string",
        ));
    }

    if let Some(consent) = &doc.consent {
        for (idx, tool) in consent.tools.iter().enumerate() {
            if !is_valid_form_id(&tool.id) {
                errors.push(IrValidationError::new(
                    format!("consent.tools[{idx}].id"),
                    "tool id must match ^[a-z0-9][a-z0-9_-]{0,63}$",
                ));
            }
            if !is_valid_https_url(&tool.script_src) {
                errors.push(IrValidationError::new(
                    format!("consent.tools[{idx}].script_src"),
                    "tool script_src must be a valid https:// URL",
                ));
            }
        }
    }

    if let Some(ann) = &doc.announcement {
        if !is_valid_form_id(&ann.id) {
            errors.push(IrValidationError::new(
                "announcement.id",
                "announcement id must match ^[a-z0-9][a-z0-9_-]{0,63}$",
            ));
        }
        if ann.text.trim().is_empty() {
            errors.push(IrValidationError::new(
                "announcement.text",
                "announcement text must not be empty",
            ));
        }
    }

    if let Some(popup) = &doc.popup {
        if !is_valid_form_id(&popup.id) {
            errors.push(IrValidationError::new(
                "popup.id",
                "popup id must match ^[a-z0-9][a-z0-9_-]{0,63}$",
            ));
        }
        if popup.title.trim().is_empty() {
            errors.push(IrValidationError::new(
                "popup.title",
                "popup title must not be empty",
            ));
        }
        if popup.body.trim().is_empty() {
            errors.push(IrValidationError::new(
                "popup.body",
                "popup body must not be empty",
            ));
        }
    }

    for (idx, link) in doc.social_links.iter().enumerate() {
        if link.platform.trim().is_empty() {
            errors.push(IrValidationError::new(
                format!("social_links[{idx}].platform"),
                "social link platform must not be empty",
            ));
        }
        if link.label.trim().is_empty() {
            errors.push(IrValidationError::new(
                format!("social_links[{idx}].label"),
                "social link label must not be empty",
            ));
        }
        if !is_valid_https_url(&link.url) {
            errors.push(IrValidationError::new(
                format!("social_links[{idx}].url"),
                "social link url must be a valid https:// URL",
            ));
        }
    }

    for (key, hex) in &doc.tokens.colors {
        if key.trim().is_empty() {
            errors.push(IrValidationError::new(
                "tokens.colors",
                "color token key must not be empty",
            ));
        }
        if !is_valid_hex_color(hex) {
            errors.push(IrValidationError::new(
                format!("tokens.colors.{key}"),
                format!("color '{hex}' must be formatted as #RRGGBB"),
            ));
        }
    }

    if doc.tokens.fonts.body.trim().is_empty() {
        errors.push(IrValidationError::new(
            "tokens.fonts.body",
            "body font stack must not be empty",
        ));
    }

    for (idx, pair) in doc.tokens.contrast_pairs.iter().enumerate() {
        if !doc.tokens.colors.contains_key(&pair.foreground) {
            errors.push(IrValidationError::new(
                format!("tokens.contrast_pairs[{idx}].foreground"),
                format!("color token '{}' does not exist", pair.foreground),
            ));
        }
        if !doc.tokens.colors.contains_key(&pair.background) {
            errors.push(IrValidationError::new(
                format!("tokens.contrast_pairs[{idx}].background"),
                format!("color token '{}' does not exist", pair.background),
            ));
        }
        if !pair.min_ratio.is_finite() || pair.min_ratio <= 0.0 {
            errors.push(IrValidationError::new(
                format!("tokens.contrast_pairs[{idx}].min_ratio"),
                "min_ratio must be a positive finite number",
            ));
        }
    }

    if doc.pages.is_empty() {
        errors.push(IrValidationError::new(
            "pages",
            "site document must contain at least one page",
        ));
    }

    let mut seen_page_ids = BTreeSet::new();
    let mut seen_routes = BTreeSet::new();

    for (idx, page) in doc.pages.iter().enumerate() {
        if page.id.trim().is_empty() {
            errors.push(IrValidationError::new(
                format!("pages[{idx}].id"),
                "page id must not be empty",
            ));
        } else if !seen_page_ids.insert(page.id.clone()) {
            errors.push(IrValidationError::new(
                format!("pages[{idx}].id"),
                format!("duplicate page id '{}'", page.id),
            ));
        }

        match &page.route {
            RoutePattern::Static { path } => {
                if !is_valid_static_route(path) {
                    errors.push(IrValidationError::new(
                        format!("pages[{idx}].route.path"),
                        format!(
                            "static route '{path}' must start with '/' and contain only safe path segments"
                        ),
                    ));
                } else if !seen_routes.insert(canonical_route_key(path)) {
                    errors.push(IrValidationError::new(
                        format!("pages[{idx}].route.path"),
                        format!("duplicate route '{path}'"),
                    ));
                }
            }
            RoutePattern::Dynamic { pattern, params } => {
                if !is_valid_dynamic_route(pattern) {
                    errors.push(IrValidationError::new(
                        format!("pages[{idx}].route.pattern"),
                        format!(
                            "dynamic route pattern '{pattern}' must start with '/' and contain only safe segments"
                        ),
                    ));
                } else if !seen_routes.insert(canonical_route_key(pattern)) {
                    errors.push(IrValidationError::new(
                        format!("pages[{idx}].route.pattern"),
                        format!("duplicate route '{pattern}'"),
                    ));
                }

                if params.is_empty() {
                    errors.push(IrValidationError::new(
                        format!("pages[{idx}].route.params"),
                        "dynamic route params must not be empty",
                    ));
                } else {
                    for (p_idx, param) in params.iter().enumerate() {
                        if param.trim().is_empty() {
                            errors.push(IrValidationError::new(
                                format!("pages[{idx}].route.params[{p_idx}]"),
                                "dynamic route parameter name must not be empty",
                            ));
                        }
                    }
                }
            }
        }

        if let Some(canonical) = &page.canonical
            && !canonical.trim().is_empty()
            && !is_valid_https_url(canonical)
        {
            errors.push(IrValidationError::new(
                format!("pages[{idx}].canonical"),
                format!("canonical URL '{canonical}' must be a valid https:// URL"),
            ));
        }

        if let Some(og) = &page.open_graph {
            errors.extend(validate_page_open_graph(
                &format!("pages[{idx}].open_graph"),
                og,
                &doc.media,
            ));
        }

        validate_nodes(
            doc,
            &page.body,
            &format!("pages[{idx}].body"),
            0,
            &mut errors,
        );

        for (code, variant) in &page.translations {
            let v_base = format!("pages[{idx}].translations.{code}");
            if !is_valid_locale_code(code) {
                errors.push(IrValidationError::new(
                    v_base.clone(),
                    format!("translation locale code '{code}' must be a valid BCP-47 tag"),
                ));
            }
            if !is_valid_static_route(&variant.path) {
                errors.push(IrValidationError::new(
                    format!("{v_base}.path"),
                    format!("translation route '{}' must be a safe static route starting with '/'", variant.path),
                ));
            } else if !seen_routes.insert(canonical_route_key(&variant.path)) {
                errors.push(IrValidationError::new(
                    format!("{v_base}.path"),
                    format!("duplicate route '{}' in translation '{code}'", variant.path),
                ));
            }
            if variant.title.trim().is_empty() {
                errors.push(IrValidationError::new(
                    format!("{v_base}.title"),
                    "translation title must not be empty",
                ));
            }
            if let Some(og) = &variant.open_graph {
                errors.extend(validate_page_open_graph(
                    &format!("{v_base}.open_graph"),
                    og,
                    &doc.media,
                ));
            }
            validate_nodes(
                doc,
                &variant.body,
                &format!("{v_base}.body"),
                0,
                &mut errors,
            );
        }
    }

    if !doc.locales.is_empty() {
        let mut seen_locale_codes = BTreeSet::new();
        let mut default_count = 0usize;
        for (l_idx, loc) in doc.locales.iter().enumerate() {
            let l_path = format!("locales[{l_idx}]");
            if !is_valid_locale_code(&loc.code) {
                errors.push(IrValidationError::new(
                    format!("{l_path}.code"),
                    format!("locale code '{}' must be a valid BCP-47 tag", loc.code),
                ));
            } else if !seen_locale_codes.insert(loc.code.to_ascii_lowercase()) {
                errors.push(IrValidationError::new(
                    format!("{l_path}.code"),
                    format!("duplicate locale code '{}'", loc.code),
                ));
            }
            if loc.label.trim().is_empty() {
                errors.push(IrValidationError::new(
                    format!("{l_path}.label"),
                    "locale label must not be empty",
                ));
            }
            if let Some(prefix) = &loc.path_prefix
                && !prefix.is_empty()
                && !is_valid_static_route(prefix)
            {
                errors.push(IrValidationError::new(
                    format!("{l_path}.path_prefix"),
                    format!("locale path_prefix '{prefix}' must start with '/'"),
                ));
            }
            if loc.is_default {
                default_count += 1;
            }
        }
        if default_count > 1 {
            errors.push(IrValidationError::new(
                "locales",
                "at most one locale may set is_default = true",
            ));
        }
    }

    for (page_id, items) in &doc.faqs {
        for (f_idx, item) in items.iter().enumerate() {
            let f_path = format!("faqs.{page_id}[{f_idx}]");
            if item.question.trim().is_empty() {
                errors.push(IrValidationError::new(
                    format!("{f_path}.question"),
                    "FAQ question must not be empty",
                ));
            }
            if item.answer.trim().is_empty() {
                errors.push(IrValidationError::new(
                    format!("{f_path}.answer"),
                    "FAQ answer must not be empty",
                ));
            }
        }
    }

    for (idx, allow) in doc.seo.robots_allow.iter().enumerate() {
        if !is_valid_robots_path(allow) {
            errors.push(IrValidationError::new(
                format!("seo.robots_allow[{idx}]"),
                format!("robots_allow entry '{allow}' must start with '/' and contain no whitespace or control characters"),
            ));
        }
    }
    for (idx, disallow) in doc.seo.robots_disallow.iter().enumerate() {
        if !is_valid_robots_path(disallow) {
            errors.push(IrValidationError::new(
                format!("seo.robots_disallow[{idx}]"),
                format!("robots_disallow entry '{disallow}' must start with '/' and contain no whitespace or control characters"),
            ));
        }
    }
    for (idx, route) in doc.seo.sitemap_routes.iter().enumerate() {
        if !is_valid_static_route(route) {
            errors.push(IrValidationError::new(
                format!("seo.sitemap_routes[{idx}]"),
                format!("sitemap route '{route}' must be a safe static route starting with '/'"),
            ));
        }
    }
    errors.extend(validate_redirects(&doc.seo.redirects));

    for (comp_name, comp_def) in &doc.components {
        validate_nodes(
            doc,
            &comp_def.template,
            &format!("components.{comp_name}.template"),
            0,
            &mut errors,
        );
    }

    for (form_key, form) in &doc.forms {
        errors.extend(validate_form_schema(form_key, form));
    }

    if doc.collections.len() > MAX_COLLECTIONS {
        errors.push(IrValidationError::new(
            "collections",
            format!("collections count {} exceeds maximum ({MAX_COLLECTIONS})", doc.collections.len()),
        ));
    }
    let mut seen_collection_ids = BTreeSet::new();
    for (idx, collection) in doc.collections.iter().enumerate() {
        let path = format!("collections[{idx}]");
        if !is_valid_slug(&collection.id) {
            errors.push(IrValidationError::new(
                format!("{path}.id"),
                "collection id must match ^[a-z0-9]+(?:-[a-z0-9]+)*$",
            ));
        } else if !seen_collection_ids.insert(collection.id.as_str()) {
            errors.push(IrValidationError::new(
                format!("{path}.id"),
                format!("duplicate collection id '{}'", collection.id),
            ));
        }
        errors.extend(validate_collection(&path, collection, doc));
    }

    if let Some(commerce) = &doc.commerce {
        errors.extend(validate_commerce_config(commerce));
    }
    if let Some(bookings) = &doc.bookings {
        errors.extend(validate_bookings_config(bookings));
    }
    errors.extend(validate_site_product_skus(doc));

    if let Some(events) = &doc.events {
        let tz = events.timezone.trim();
        let tz_ok = !tz.is_empty()
            && tz.len() <= 64
            && !tz.starts_with('/')
            && !tz.ends_with('/')
            && !tz.contains("..")
            && tz
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'/'));
        if !tz_ok {
            errors.push(IrValidationError::new(
                "events.timezone",
                "events.timezone must be a valid IANA time zone",
            ));
        }
        if let Some(path) = &events.path
            && !is_valid_static_route(path)
        {
            errors.push(IrValidationError::new(
                "events.path",
                "events.path must be a valid static route",
            ));
        }
    }

    if let Some(search) = &doc.search {
        if let Some(path) = &search.search_path
            && !is_valid_static_route(path)
        {
            errors.push(IrValidationError::new(
                "search.search_path",
                "search.search_path must be a valid static route",
            ));
        }
        if let Some(idx_path) = &search.index_path {
            let valid = !idx_path.is_empty()
                && !idx_path.starts_with('/')
                && !idx_path.contains("..")
                && !idx_path.contains('\\')
                && idx_path.ends_with(".json")
                && !idx_path.bytes().any(|b| b <= 0x20 || b == 0x7f);
            if !valid {
                errors.push(IrValidationError::new(
                    "search.index_path",
                    "search.index_path must be a safe relative .json path",
                ));
            }
        }
        if let Some(max_bytes) = search.max_index_bytes
            && !(1024..=131_072).contains(&max_bytes)
        {
            errors.push(IrValidationError::new(
                "search.max_index_bytes",
                "search.max_index_bytes must be between 1024 and 131072 bytes",
            ));
        }
    }

    let allow_r2 = doc
        .metadata
        .get("asset_backend")
        .and_then(|v| v.as_str())
        == Some("r2");
    let mut total_media_bytes: u64 = 0;
    for (id, asset) in &doc.media {
        errors.extend(validate_media_asset(id, asset, allow_r2));
        total_media_bytes = total_media_bytes.saturating_add(asset.bytes);
    }
    let site_cap = if allow_r2 {
        R2_MAX_SITE_MEDIA_BYTES
    } else {
        CARDLESS_MAX_SITE_MEDIA_BYTES
    };
    if total_media_bytes > site_cap {
        errors.push(IrValidationError::new(
            "media",
            format!(
                "total media size {total_media_bytes} B exceeds #63 site limit ({site_cap} B)"
            ),
        ));
    }

    errors
}

/// Validate a single [`MediaAsset`] against `#63` cardless/R2 bounds, path safety,
/// normalized crop/focal bounds, and WCAG `alt` text requirements (#99).
#[must_use]
pub fn validate_media_asset(
    key: &str,
    asset: &MediaAsset,
    allow_r2: bool,
) -> Vec<IrValidationError> {
    let mut errors = Vec::new();
    let base = format!("media.{key}");
    let valid_id = !key.is_empty()
        && key.len() <= 64
        && asset.id == key
        && key.as_bytes()[0].is_ascii_lowercase()
        && key
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'));
    if !valid_id {
        errors.push(IrValidationError::new(
            format!("{base}.id"),
            "media id must match key and ^[a-z0-9][a-z0-9._-]{0,63}$",
        ));
    }
    if !asset.src.starts_with("/assets/")
        || asset.src.contains("..")
        || asset.src.contains("//")
        || asset
            .src
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || b == b'\\')
    {
        errors.push(IrValidationError::new(
            format!("{base}.src"),
            "media src must be a safe local /assets/... path (no third-party CDN URLs)",
        ));
    }
    if !matches!(
        asset.content_type.as_str(),
        "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/avif"
    ) {
        errors.push(IrValidationError::new(
            format!("{base}.content_type"),
            format!("unsupported media content_type '{}'", asset.content_type),
        ));
    }
    let cap = if allow_r2 {
        R2_MAX_MEDIA_BYTES
    } else {
        CARDLESS_MAX_MEDIA_BYTES
    };
    if asset.bytes == 0 || asset.bytes > cap {
        errors.push(IrValidationError::new(
            format!("{base}.bytes"),
            format!(
                "media size {} B must be between 1 B and {} B (#63 bound)",
                asset.bytes, cap
            ),
        ));
    }
    if asset.width == 0 || asset.height == 0 {
        errors.push(IrValidationError::new(
            format!("{base}.width"),
            "media width and height must be positive integers",
        ));
    }
    if asset.decorative {
        if !asset.alt.trim().is_empty() {
            errors.push(IrValidationError::new(
                format!("{base}.alt"),
                "decorative media assets must keep alt empty",
            ));
        }
    } else if asset.alt.trim().is_empty() {
        errors.push(IrValidationError::new(
            format!("{base}.alt"),
            "non-decorative media asset must provide descriptive alt text",
        ));
    }
    if let Some(fp) = &asset.focal_point
        && (!fp.x.is_finite() || !fp.y.is_finite() || !(0.0..=1.0).contains(&fp.x) || !(0.0..=1.0).contains(&fp.y))
    {
        errors.push(IrValidationError::new(
            format!("{base}.focal_point"),
            "focal_point x and y must be within [0.0, 1.0]",
        ));
    }
    if let Some(crop) = &asset.crop {
        let ok = crop.x.is_finite()
            && crop.y.is_finite()
            && crop.width.is_finite()
            && crop.height.is_finite()
            && crop.x >= 0.0
            && crop.y >= 0.0
            && crop.width > 0.0
            && crop.height > 0.0
            && crop.x + crop.width <= 1.0 + 1e-6
            && crop.y + crop.height <= 1.0 + 1e-6;
        if !ok {
            errors.push(IrValidationError::new(
                format!("{base}.crop"),
                "crop rectangle must stay within normalized [0.0, 1.0] bounds",
            ));
        }
    }
    errors
}

fn has_line_break_or_nul(s: &str) -> bool {
    s.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0))
}

/// Return `true` if `code` is a valid BCP-47-like language tag (e.g. `en`, `en-US`, `fr-CA`).
#[must_use]
pub fn is_valid_locale_code(code: &str) -> bool {
    let mut parts = code.split('-');
    let Some(lang) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&lang.len()) || !lang.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    for sub in parts {
        if !(2..=8).contains(&sub.len()) || !sub.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return false;
        }
    }
    true
}

/// Return `true` if `id` matches `^[a-z0-9][a-z0-9_-]{0,63}$`.
#[must_use]
pub fn is_valid_form_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9')
        && bytes[1..]
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// Return `true` if `name` is a valid non-reserved form field name
/// (`^[a-z][a-z0-9_-]{0,63}$` and not `"website"` or `"cf-turnstile-response"`).
#[must_use]
pub fn is_valid_form_field_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if matches!(name, "website" | "cf-turnstile-response") {
        return false;
    }
    bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// Return `true` when `schema` targets the CAN-SPAM newsletter pipeline (`/api/newsletter`).
#[must_use]
pub fn is_newsletter_form(schema: &FormSchema) -> bool {
    schema.action.trim() == "/api/newsletter"
        || schema.turnstile_action.trim().eq_ignore_ascii_case("newsletter")
}

fn is_checked_default(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "true" | "yes" | "on" | "1" | "checked"
    )
}

fn default_max_chars_for_kind(kind: FormFieldKind) -> usize {
    match kind {
        FormFieldKind::Text => 200,
        FormFieldKind::Textarea => 4_000,
        FormFieldKind::Email => 254,
        FormFieldKind::Phone => 32,
        FormFieldKind::Date => 10,
        FormFieldKind::Integer => 20,
        FormFieldKind::Select => 120,
        FormFieldKind::Checkbox => 10,
        FormFieldKind::Hidden => 500,
        FormFieldKind::Route => 200,
    }
}

/// Validate a [`FormSchema`] entry against native-input, WCAG label, Turnstile,
/// CAN-SPAM consent, and 16 KB body cap invariants (`#103`).
#[must_use]
pub fn validate_form_schema(key: &str, form: &FormSchema) -> Vec<IrValidationError> {
    let mut errors = Vec::new();
    let base = format!("forms.{key}");

    if !is_valid_form_id(key) {
        errors.push(IrValidationError::new(
            base.clone(),
            format!("form id '{key}' must match ^[a-z0-9][a-z0-9_-]{{0,63}}$"),
        ));
    }
    if form.id != key {
        errors.push(IrValidationError::new(
            format!("{base}.id"),
            format!("form.id '{}' must match map key '{key}'", form.id),
        ));
    }

    let action = form.action.trim();
    let action_ok = action.starts_with("/api/")
        && action.len() > "/api/".len()
        && action.len() <= 200
        && !action.contains("//")
        && !action.contains("..")
        && !action
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || matches!(b, b'\\' | b'?' | b'#'));
    if !action_ok {
        errors.push(IrValidationError::new(
            format!("{base}.action"),
            format!(
                "form action '{}' must be a safe '/api/...' endpoint",
                form.action
            ),
        ));
    }

    if !form.method.trim().eq_ignore_ascii_case("POST") {
        errors.push(IrValidationError::new(
            format!("{base}.method"),
            format!("form method '{}' must be POST", form.method),
        ));
    }

    if !is_valid_form_id(&form.turnstile_action) {
        errors.push(IrValidationError::new(
            format!("{base}.turnstile_action"),
            "form turnstile_action must be a non-empty identifier matching ^[a-z0-9][a-z0-9_-]{0,63}$",
        ));
    }

    if form.fields.is_empty() {
        errors.push(IrValidationError::new(
            format!("{base}.fields"),
            "form must define at least one field",
        ));
        return errors;
    }
    if form.fields.len() > MAX_FORM_FIELDS {
        errors.push(IrValidationError::new(
            format!("{base}.fields"),
            format!(
                "form has {} fields, exceeding maximum ({MAX_FORM_FIELDS})",
                form.fields.len()
            ),
        ));
    }

    let mut seen_names = BTreeSet::new();
    let mut visible_count = 0usize;
    let mut aggregate_chars = 0usize;

    for (idx, field) in form.fields.iter().enumerate() {
        let fpath = format!("{base}.fields[{idx}]");
        if !is_valid_form_field_name(&field.name) {
            errors.push(IrValidationError::new(
                format!("{fpath}.name"),
                format!(
                    "field name '{}' must match ^[a-z][a-z0-9_-]{{0,63}}$ and not use reserved names ('website', 'cf-turnstile-response')",
                    field.name
                ),
            ));
        } else if !seen_names.insert(field.name.clone()) {
            errors.push(IrValidationError::new(
                format!("{fpath}.name"),
                format!("duplicate field name '{}'", field.name),
            ));
        }

        let is_visible = !matches!(field.kind, FormFieldKind::Hidden | FormFieldKind::Route);
        if is_visible {
            visible_count += 1;
            let trimmed_label = field.label.trim();
            if trimmed_label.is_empty()
                || trimmed_label.chars().count() > 200
                || has_line_break_or_nul(&field.label)
            {
                errors.push(IrValidationError::new(
                    format!("{fpath}.label"),
                    format!(
                        "visible field '{}' must have a non-empty single-line label (<= 200 chars)",
                        field.name
                    ),
                ));
            }
        }

        for (attr_name, val) in [
            ("placeholder", field.placeholder.as_deref()),
            ("help_text", field.help_text.as_deref()),
            ("autocomplete", field.autocomplete.as_deref()),
        ] {
            if let Some(s) = val
                && has_line_break_or_nul(s)
            {
                errors.push(IrValidationError::new(
                    format!("{fpath}.{attr_name}"),
                    format!("field '{attr_name}' must not contain line breaks or NUL bytes"),
                ));
            }
        }

        if let Some(max_chars) = field.max_chars
            && !(1..=MAX_FORM_FIELD_CHARS).contains(&max_chars)
        {
            errors.push(IrValidationError::new(
                format!("{fpath}.max_chars"),
                format!(
                    "field '{}' max_chars ({max_chars}) must be between 1 and {MAX_FORM_FIELD_CHARS}",
                    field.name
                ),
            ));
        }

        match field.kind {
            FormFieldKind::Select => {
                if field.options.is_empty() || field.options.len() > MAX_FORM_SELECT_OPTIONS {
                    errors.push(IrValidationError::new(
                        format!("{fpath}.options"),
                        format!(
                            "select field '{}' must have between 1 and {MAX_FORM_SELECT_OPTIONS} options",
                            field.name
                        ),
                    ));
                }
                let mut seen_opt = BTreeSet::new();
                for (o_idx, opt) in field.options.iter().enumerate() {
                    if opt.value.trim().is_empty()
                        || opt.value.chars().count() > 120
                        || has_line_break_or_nul(&opt.value)
                    {
                        errors.push(IrValidationError::new(
                            format!("{fpath}.options[{o_idx}].value"),
                            "select option value must be non-empty (<= 120 chars)",
                        ));
                    } else if !seen_opt.insert(opt.value.clone()) {
                        errors.push(IrValidationError::new(
                            format!("{fpath}.options[{o_idx}].value"),
                            format!("duplicate select option value '{}'", opt.value),
                        ));
                    }
                    if opt.label.trim().is_empty()
                        || opt.label.chars().count() > 200
                        || has_line_break_or_nul(&opt.label)
                    {
                        errors.push(IrValidationError::new(
                            format!("{fpath}.options[{o_idx}].label"),
                            "select option label must be non-empty (<= 200 chars)",
                        ));
                    }
                }
            }
            FormFieldKind::Integer => {
                if let (Some(min_v), Some(max_v)) = (field.min, field.max)
                    && min_v > max_v
                {
                    errors.push(IrValidationError::new(
                        format!("{fpath}.min"),
                        format!(
                            "integer field '{}' min ({min_v}) must be <= max ({max_v})",
                            field.name
                        ),
                    ));
                }
            }
            _ => {}
        }

        let effective_chars = field
            .max_chars
            .unwrap_or_else(|| default_max_chars_for_kind(field.kind));
        aggregate_chars = aggregate_chars.saturating_add(effective_chars);
    }

    if visible_count == 0 {
        errors.push(IrValidationError::new(
            format!("{base}.fields"),
            "form must include at least one visible input field",
        ));
    }

    if aggregate_chars > MAX_FORM_AGGREGATE_CHARS {
        errors.push(IrValidationError::new(
            format!("{base}.fields"),
            format!(
                "form aggregate max_chars ({aggregate_chars}) exceeds {MAX_FORM_AGGREGATE_CHARS} character cap (16 KB body limit)"
            ),
        ));
    }

    if is_newsletter_form(form) {
        let email_ok = form
            .fields
            .iter()
            .any(|f| f.name == "email" && f.kind == FormFieldKind::Email && f.required);
        if !email_ok {
            errors.push(IrValidationError::new(
                format!("{base}.fields"),
                "newsletter form must include a required email field named 'email'",
            ));
        }
        match form.fields.iter().find(|f| f.name == "consent") {
            None => {
                errors.push(IrValidationError::new(
                    format!("{base}.fields"),
                    "newsletter form must include an unchecked required CAN-SPAM 'consent' checkbox",
                ));
            }
            Some(consent) => {
                if consent.kind != FormFieldKind::Checkbox || !consent.required {
                    errors.push(IrValidationError::new(
                        format!("{base}.fields"),
                        "newsletter 'consent' field must be a required checkbox",
                    ));
                }
                if consent
                    .default_value
                    .as_deref()
                    .is_some_and(is_checked_default)
                {
                    errors.push(IrValidationError::new(
                        format!("{base}.fields"),
                        "CAN-SPAM requires the newsletter 'consent' checkbox to remain unchecked by default",
                    ));
                }
            }
        }
    }

    errors
}

/// Validate page Open Graph & Twitter Card metadata (`#101`).
#[must_use]
pub fn validate_page_open_graph(
    base: &str,
    og: &PageOpenGraph,
    media: &BTreeMap<String, MediaAsset>,
) -> Vec<IrValidationError> {
    let mut errors = Vec::new();
    for (field, val) in [
        ("title", og.title.as_deref()),
        ("description", og.description.as_deref()),
        ("image_alt", og.image_alt.as_deref()),
    ] {
        if let Some(text) = val
            && has_line_break_or_nul(text)
        {
            errors.push(IrValidationError::new(
                format!("{base}.{field}"),
                format!("open_graph.{field} must not contain line breaks or NUL bytes"),
            ));
        }
    }
    if let Some(og_type) = &og.og_type
        && !og_type.trim().is_empty()
        && !matches!(og_type.as_str(), "website" | "article" | "profile")
    {
        errors.push(IrValidationError::new(
            format!("{base}.og_type"),
            format!("unsupported og_type '{og_type}'; expected website, article, or profile"),
        ));
    }
    if let Some(card) = &og.twitter_card
        && !card.trim().is_empty()
        && !matches!(card.as_str(), "summary" | "summary_large_image")
    {
        errors.push(IrValidationError::new(
            format!("{base}.twitter_card"),
            format!("unsupported twitter_card '{card}'; expected summary or summary_large_image"),
        ));
    }
    if let Some(image) = &og.image
        && !image.trim().is_empty()
    {
        let valid = if let Some(media_id) = image.strip_prefix("media:") {
            media.contains_key(media_id)
        } else if image.starts_with('/') {
            !image.starts_with("//")
                && !image.contains("..")
                && !image
                    .bytes()
                    .any(|b| b <= 0x20 || b == 0x7f || b == b'\\')
        } else {
            is_valid_https_url(image)
        };
        if !valid {
            errors.push(IrValidationError::new(
                format!("{base}.image"),
                format!("open_graph.image '{image}' must be an https:// URL, safe local /... path, or valid media:<id>"),
            ));
        }
    }
    errors
}

fn normalize_redirect_key(raw: &str) -> String {
    let base = raw.split(['#', '?']).next().unwrap_or(raw);
    canonical_route_key(base)
}

/// Validate compile-time `_redirects` rules for count cap, status allowlist,
/// no open redirects, no reserved/API collisions, and no redirect loops (`#102`).
#[must_use]
pub fn validate_redirects(redirects: &[RedirectRule]) -> Vec<IrValidationError> {
    let mut errors = Vec::new();
    if redirects.len() > MAX_REDIRECT_RULES {
        errors.push(IrValidationError::new(
            "seo.redirects",
            format!(
                "redirect rule count {} exceeds maximum ({MAX_REDIRECT_RULES})",
                redirects.len()
            ),
        ));
    }

    let mut seen_from = BTreeSet::new();
    let mut edges: BTreeMap<String, String> = BTreeMap::new();
    let mut rule_keys: Vec<(usize, String, String)> = Vec::new();

    for (idx, rule) in redirects.iter().enumerate() {
        if !matches!(rule.status, 301 | 302 | 303 | 307 | 308) {
            errors.push(IrValidationError::new(
                format!("seo.redirects[{idx}].status"),
                format!("redirect status {} must be one of 301, 302, 303, 307, 308", rule.status),
            ));
        }

        let from_ok = rule.from.starts_with('/')
            && rule.from.len() <= 200
            && !rule.from.contains("//")
            && !rule.from.contains("..")
            && !rule
                .from
                .bytes()
                .any(|b| b <= 0x20 || b == 0x7f || matches!(b, b'\\' | b'?' | b'#'));
        let norm_from = normalize_redirect_key(&rule.from);
        if !from_ok {
            errors.push(IrValidationError::new(
                format!("seo.redirects[{idx}].from"),
                format!("redirect source '{}' must be a safe local path starting with '/'", rule.from),
            ));
        } else if norm_from == "/api" || norm_from.starts_with("/api/") {
            errors.push(IrValidationError::new(
                format!("seo.redirects[{idx}].from"),
                "redirect source cannot shadow Worker /api/* routes",
            ));
        } else if matches!(
            norm_from.as_str(),
            "/_headers" | "/_redirects" | "/_routes.json" | "/_worker.js"
        ) || norm_from.starts_with("/_worker.js/")
        {
            errors.push(IrValidationError::new(
                format!("seo.redirects[{idx}].from"),
                format!("redirect source '{}' collides with reserved platform path", rule.from),
            ));
        } else if !seen_from.insert(norm_from.clone()) {
            errors.push(IrValidationError::new(
                format!("seo.redirects[{idx}].from"),
                format!("duplicate redirect source '{}'", rule.from),
            ));
        }

        let to_ok = rule.to.starts_with('/')
            && !rule.to.starts_with("//")
            && !rule.to.starts_with("/\\")
            && rule.to.len() <= 300
            && !rule.to.contains("..")
            && !rule
                .to
                .bytes()
                .any(|b| b <= 0x20 || b == 0x7f || b == b'\\');
        if !to_ok {
            errors.push(IrValidationError::new(
                format!("seo.redirects[{idx}].to"),
                format!("redirect target '{}' must be a relative '/...' path (no open redirects)", rule.to),
            ));
        }

        if from_ok && to_ok {
            let norm_to = normalize_redirect_key(&rule.to);
            edges.entry(norm_from.clone()).or_insert_with(|| norm_to.clone());
            rule_keys.push((idx, norm_from, norm_to));
        }
    }

    for (idx, start, first_target) in rule_keys {
        if start == first_target {
            errors.push(IrValidationError::new(
                format!("seo.redirects[{idx}].to"),
                format!("redirect '{start}' -> '{first_target}' forms a self-loop"),
            ));
            continue;
        }
        let mut visited = BTreeSet::new();
        visited.insert(start.as_str());
        let mut cur = first_target.as_str();
        while let Some(next) = edges.get(cur) {
            if !visited.insert(cur) {
                errors.push(IrValidationError::new(
                    format!("seo.redirects[{idx}].to"),
                    format!("redirect chain from '{start}' creates a loop via '{cur}'"),
                ));
                break;
            }
            cur = next.as_str();
        }
        if !errors
            .iter()
            .any(|e| e.path == format!("seo.redirects[{idx}].to"))
            && cur == start
        {
            errors.push(IrValidationError::new(
                format!("seo.redirects[{idx}].to"),
                format!("redirect chain from '{start}' loops back to '{start}'"),
            ));
        }
    }

    errors
}

/// Return `true` if `name` matches `^[a-z][a-z0-9_]{0,63}$`.
#[must_use]
pub fn is_valid_collection_field_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

fn is_valid_collection_url(url: &str) -> bool {
    (url.starts_with('/') && !url.starts_with("//") && !url.bytes().any(|b| b <= 0x20 || b == 0x7f))
        || is_valid_https_url(url)
}

/// Validate a single [`CollectionDef`] against schema, routing, and item field constraints (`#104`).
#[must_use]
pub fn validate_collection(
    base_path: &str,
    collection: &CollectionDef,
    doc: &SiteDocument,
) -> Vec<IrValidationError> {
    let mut errors = Vec::new();
    if collection.name.trim().is_empty() {
        errors.push(IrValidationError::new(
            format!("{base_path}.name"),
            "collection name must not be empty",
        ));
    }
    if collection.fields.len() > MAX_COLLECTION_FIELDS {
        errors.push(IrValidationError::new(
            format!("{base_path}.fields"),
            format!(
                "collection '{}' has {} fields (max {MAX_COLLECTION_FIELDS})",
                collection.id,
                collection.fields.len()
            ),
        ));
    }

    let mut field_map: BTreeMap<&str, CollectionFieldKind> = BTreeMap::new();
    for (f_idx, field) in collection.fields.iter().enumerate() {
        let f_path = format!("{base_path}.fields[{f_idx}]");
        if !is_valid_collection_field_name(&field.name) {
            errors.push(IrValidationError::new(
                format!("{f_path}.name"),
                format!(
                    "collection field name '{}' must match ^[a-z][a-z0-9_]{{0,63}}$",
                    field.name
                ),
            ));
        } else if field_map.insert(field.name.as_str(), field.kind).is_some() {
            errors.push(IrValidationError::new(
                format!("{f_path}.name"),
                format!("duplicate collection field '{}'", field.name),
            ));
        }
    }

    if let Some(blog) = &collection.blog {
        let b_path = format!("{base_path}.blog");
        for (field_name, maybe_prefix) in [
            ("tag_path_prefix", &blog.tag_path_prefix),
            ("category_path_prefix", &blog.category_path_prefix),
            ("author_path_prefix", &blog.author_path_prefix),
        ] {
            if let Some(prefix) = maybe_prefix
                && !is_valid_static_route(prefix)
            {
                errors.push(IrValidationError::new(
                    format!("{b_path}.{field_name}"),
                    format!("{field_name} must be a valid static route"),
                ));
            }
        }
        for (field_name, maybe_feed) in [
            ("rss_path", &blog.rss_path),
            ("atom_path", &blog.atom_path),
        ] {
            if let Some(feed_path) = maybe_feed {
                let valid_feed = !feed_path.is_empty()
                    && !feed_path.starts_with('/')
                    && !feed_path.contains("..")
                    && !feed_path.contains('\\')
                    && feed_path.ends_with(".xml")
                    && !feed_path.bytes().any(|b| b <= 0x20 || b == 0x7f);
                if !valid_feed {
                    errors.push(IrValidationError::new(
                        format!("{b_path}.{field_name}"),
                        format!("{field_name} must be a safe relative .xml path"),
                    ));
                }
            }
        }
        for (slug, author) in &blog.authors {
            if !is_valid_slug(slug) {
                errors.push(IrValidationError::new(
                    format!("{b_path}.authors.{slug}"),
                    "author key must match ^[a-z0-9]+(?:-[a-z0-9]+)*$",
                ));
            }
            if author.name.trim().is_empty() {
                errors.push(IrValidationError::new(
                    format!("{b_path}.authors.{slug}.name"),
                    "author name must not be empty",
                ));
            }
            if let Some(url) = &author.url
                && !is_valid_collection_url(url)
            {
                errors.push(IrValidationError::new(
                    format!("{b_path}.authors.{slug}.url"),
                    "author url must be a safe relative or https:// URL",
                ));
            }
        }
    }

    if let Some(routing) = &collection.routing {
        let r_path = format!("{base_path}.routing");
        let list_norm = canonical_route_key(&routing.list_path);
        if !is_valid_static_route(&routing.list_path)
            || list_norm == "/api"
            || list_norm.starts_with("/api/")
            || list_norm == "/404"
            || list_norm == "/404.html"
        {
            errors.push(IrValidationError::new(
                format!("{r_path}.list_path"),
                format!(
                    "collection list_path '{}' must be a safe non-/api, non-/404 static route",
                    routing.list_path
                ),
            ));
        }
        let detail_norm = canonical_route_key(&routing.detail_pattern);
        if !is_valid_dynamic_route(&routing.detail_pattern)
            || !routing.detail_pattern.contains("{slug}")
            || detail_norm == "/api"
            || detail_norm.starts_with("/api/")
        {
            errors.push(IrValidationError::new(
                format!("{r_path}.detail_pattern"),
                format!(
                    "collection detail_pattern '{}' must be a safe dynamic route containing {{slug}}",
                    routing.detail_pattern
                ),
            ));
        }
        if routing.page_size == 0 || routing.page_size > MAX_COLLECTION_PAGE_SIZE {
            errors.push(IrValidationError::new(
                format!("{r_path}.page_size"),
                format!("collection page_size must be between 1 and {MAX_COLLECTION_PAGE_SIZE}"),
            ));
        }
        if let Some(comp) = &routing.list_component
            && !doc.components.contains_key(comp)
        {
            errors.push(IrValidationError::new(
                format!("{r_path}.list_component"),
                format!("referenced list_component '{comp}' is not defined"),
            ));
        }
        if let Some(comp) = &routing.detail_component
            && !doc.components.contains_key(comp)
        {
            errors.push(IrValidationError::new(
                format!("{r_path}.detail_component"),
                format!("referenced detail_component '{comp}' is not defined"),
            ));
        }
    }

    if collection.items.len() > MAX_COLLECTION_ITEMS {
        errors.push(IrValidationError::new(
            format!("{base_path}.items"),
            format!(
                "collection '{}' has {} items (max {MAX_COLLECTION_ITEMS})",
                collection.id,
                collection.items.len()
            ),
        ));
    }

    let mut seen_item_slugs = BTreeSet::new();
    for (i_idx, item) in collection.items.iter().enumerate() {
        let i_path = format!("{base_path}.items[{i_idx}]");
        if !is_valid_slug(&item.slug) {
            errors.push(IrValidationError::new(
                format!("{i_path}.slug"),
                "collection item slug must match ^[a-z0-9]+(?:-[a-z0-9]+)*$",
            ));
        } else if !seen_item_slugs.insert(item.slug.as_str()) {
            errors.push(IrValidationError::new(
                format!("{i_path}.slug"),
                format!("duplicate item slug '{}' in collection '{}'", item.slug, collection.id),
            ));
        }
        if item.title.trim().is_empty() {
            errors.push(IrValidationError::new(
                format!("{i_path}.title"),
                "collection item title must not be empty",
            ));
        }

        for field in &collection.fields {
            if !field.required {
                continue;
            }
            let val = item.fields.get(&field.name);
            let missing = match val {
                None | Some(serde_json::Value::Null) => true,
                Some(serde_json::Value::String(s))
                    if matches!(
                        field.kind,
                        CollectionFieldKind::Text
                            | CollectionFieldKind::RichText
                            | CollectionFieldKind::Date
                            | CollectionFieldKind::Slug
                            | CollectionFieldKind::Url
                            | CollectionFieldKind::MediaRef
                    ) =>
                {
                    s.trim().is_empty()
                }
                _ => false,
            };
            if missing {
                errors.push(IrValidationError::new(
                    format!("{i_path}.fields.{}", field.name),
                    format!("required field '{}' is missing or empty", field.name),
                ));
            }
        }

        for (key, val) in &item.fields {
            if collection.kind == CollectionKind::Products
                && matches!(
                    key.as_str(),
                    "title" | "description" | "currency" | "images" | "options" | "variants"
                )
            {
                continue;
            }
            let val_path = format!("{i_path}.fields.{key}");
            let Some(&kind) = field_map.get(key.as_str()) else {
                errors.push(IrValidationError::new(
                    val_path,
                    format!("unknown field '{key}' not declared in collection '{}'", collection.id),
                ));
                continue;
            };
            if val.is_null() {
                continue;
            }
            let valid = match kind {
                CollectionFieldKind::Text
                | CollectionFieldKind::RichText
                | CollectionFieldKind::Date => val.is_string(),
                CollectionFieldKind::Slug => val.as_str().is_some_and(is_valid_slug),
                CollectionFieldKind::Url => val.as_str().is_some_and(is_valid_collection_url),
                CollectionFieldKind::MediaRef => val
                    .as_str()
                    .is_some_and(|id| id.is_empty() || doc.media.contains_key(id)),
                CollectionFieldKind::Number => val.as_f64().is_some_and(f64::is_finite),
                CollectionFieldKind::Boolean => val.is_boolean(),
                CollectionFieldKind::StringList => val
                    .as_array()
                    .is_some_and(|arr| arr.iter().all(|v| v.is_string())),
            };
            if !valid {
                errors.push(IrValidationError::new(
                    val_path,
                    format!("field '{key}' value does not match declared kind {kind:?}"),
                ));
            }
        }

        if collection.kind == CollectionKind::Products {
            validate_product_item(&i_path, item, doc, &mut errors);
        }
    }

    errors
}

fn is_valid_iso4217(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())
}

fn is_valid_product_sku(sku: &str) -> bool {
    let bytes = sku.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn validate_commerce_config(commerce: &CommerceConfig) -> Vec<IrValidationError> {
    let mut errors = Vec::new();
    if !is_valid_iso4217(&commerce.currency) {
        errors.push(IrValidationError::new(
            "commerce.currency",
            format!("currency '{}' must be a 3-letter uppercase ISO 4217 code", commerce.currency),
        ));
    }
    if !is_valid_static_route(&commerce.shop_path)
        || commerce.shop_path.starts_with("/api")
    {
        errors.push(IrValidationError::new(
            "commerce.shop_path",
            format!("shop_path '{}' must be a safe non-/api route", commerce.shop_path),
        ));
    }
    if !is_valid_static_route(&commerce.cart_path)
        || commerce.cart_path.starts_with("/api")
    {
        errors.push(IrValidationError::new(
            "commerce.cart_path",
            format!("cart_path '{}' must be a safe non-/api route", commerce.cart_path),
        ));
    }
    for (idx, prov) in commerce.oauth_providers.iter().enumerate() {
        if !matches!(prov.as_str(), "github" | "google" | "oidc") {
            errors.push(IrValidationError::new(
                format!("commerce.oauth_providers[{idx}]"),
                format!("unsupported OAuth provider '{prov}' (expected github, google, or oidc)"),
            ));
        }
    }
    errors
}

fn is_valid_iana_tz(tz: &str) -> bool {
    let tz = tz.trim();
    !tz.is_empty()
        && tz.len() <= 64
        && !tz.starts_with('/')
        && !tz.ends_with('/')
        && !tz.contains("..")
        && tz
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'/'))
}

fn is_valid_booking_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9')
        && bytes[1..]
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

fn parse_hhmm_minutes(s: &str) -> Option<u16> {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    let h = std::str::from_utf8(&b[0..2]).ok()?.parse::<u16>().ok()?;
    let m = std::str::from_utf8(&b[3..5]).ok()?.parse::<u16>().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    Some(h * 60 + m)
}

fn push_field_err(errors: &mut Vec<IrValidationError>, prefix: &str, field: &str, msg: &str) {
    let mut path = String::with_capacity(prefix.len() + field.len() + 1);
    path.push_str(prefix);
    if !field.is_empty() {
        path.push('.');
        path.push_str(field);
    }
    errors.push(IrValidationError::new(path, msg));
}

fn push_idx_path(prefix: &str, idx: usize) -> String {
    let mut p = String::from(prefix);
    p.push('[');
    p.push_str(&idx.to_string());
    p.push(']');
    p
}

fn validate_booking_windows(path: &str, windows: &[BookingWindow], errors: &mut Vec<IrValidationError>) {
    for (idx, w) in windows.iter().enumerate() {
        let wp = push_idx_path(path, idx);
        if w.weekday > 6 {
            push_field_err(errors, &wp, "weekday", "weekday must be in 0..=6");
        }
        let start = parse_hhmm_minutes(&w.start_time);
        let end = parse_hhmm_minutes(&w.end_time);
        if start.is_none() {
            push_field_err(errors, &wp, "start_time", "start_time must use HH:MM format");
        }
        if end.is_none() {
            push_field_err(errors, &wp, "end_time", "end_time must use HH:MM format");
        }
        if let (Some(s), Some(e)) = (start, end)
            && s >= e
        {
            push_field_err(errors, &wp, "", "window start_time must be before end_time");
        }
    }
}

fn validate_booking_deposit(path: &str, dep: &BookingDepositConfig, errors: &mut Vec<IrValidationError>) {
    if !dep.enabled {
        return;
    }
    if dep.amount_cents == 0 {
        push_field_err(errors, path, "amount_cents", "deposit amount_cents must be greater than 0");
    }
    if !is_valid_iso4217(&dep.currency) {
        push_field_err(errors, path, "currency", "currency must be 3-letter uppercase ISO 4217");
    }
    if !matches!(dep.provider.as_str(), "stripe" | "paypal") {
        push_field_err(errors, path, "provider", "deposit provider must be 'stripe' or 'paypal'");
    }
    if !(5..=60).contains(&dep.hold_minutes) {
        push_field_err(errors, path, "hold_minutes", "hold_minutes must be between 5 and 60");
    }
}

fn validate_booking_reminders(path: &str, rem: &BookingReminderConfig, errors: &mut Vec<IrValidationError>) {
    if !rem.enabled {
        return;
    }
    if rem.offsets_hours.is_empty() || rem.offsets_hours.len() > 5 {
        push_field_err(errors, path, "offsets_hours", "offsets_hours must contain 1 to 5 entries");
    }
    let op = {
        let mut s = String::from(path);
        s.push_str(".offsets_hours");
        s
    };
    for (idx, &h) in rem.offsets_hours.iter().enumerate() {
        if !(1..=168).contains(&h) {
            errors.push(IrValidationError::new(
                push_idx_path(&op, idx),
                "reminder offset must be between 1 and 168 hours",
            ));
        }
    }
}

fn validate_bookings_config(bookings: &SiteBookingsConfig) -> Vec<IrValidationError> {
    let mut errors = Vec::new();
    if !bookings.enabled {
        return errors;
    }
    if !is_valid_iana_tz(&bookings.timezone) {
        push_field_err(&mut errors, "bookings", "timezone", "must be a valid IANA time zone");
    }
    if let Some(path) = &bookings.path
        && (!is_valid_static_route(path) || path.starts_with("/api"))
    {
        push_field_err(&mut errors, "bookings", "path", "must be a safe non-/api route");
    }
    if !(5..=480).contains(&bookings.slot_duration_minutes) {
        push_field_err(&mut errors, "bookings", "slot_duration_minutes", "must be between 5 and 480");
    }
    if bookings.buffer_minutes > 1440 {
        push_field_err(&mut errors, "bookings", "buffer_minutes", "must be at most 1440");
    }
    if !(1..=365).contains(&bookings.lookahead_days) {
        push_field_err(&mut errors, "bookings", "lookahead_days", "must be between 1 and 365");
    }
    validate_booking_windows("bookings.windows", &bookings.windows, &mut errors);

    let mut resource_ids = BTreeSet::new();
    for (idx, res) in bookings.resources.iter().enumerate() {
        let rp = push_idx_path("bookings.resources", idx);
        if !is_valid_booking_id(&res.id) {
            push_field_err(&mut errors, &rp, "id", "invalid resource id");
        } else if !resource_ids.insert(res.id.as_str()) {
            push_field_err(&mut errors, &rp, "id", "duplicate resource id");
        }
        if res.name.trim().is_empty() {
            push_field_err(&mut errors, &rp, "name", "resource name must not be empty");
        }
        if let Some(cap) = res.capacity
            && !(1..=500).contains(&cap)
        {
            push_field_err(&mut errors, &rp, "capacity", "resource capacity must be between 1 and 500");
        }
        if let Some(tz) = &res.timezone
            && !is_valid_iana_tz(tz)
        {
            push_field_err(&mut errors, &rp, "timezone", "must be a valid IANA time zone");
        }
        let mut wp = rp;
        wp.push_str(".windows");
        validate_booking_windows(&wp, &res.windows, &mut errors);
    }

    let mut service_ids = BTreeSet::new();
    for (idx, svc) in bookings.services.iter().enumerate() {
        let sp = push_idx_path("bookings.services", idx);
        if !is_valid_booking_id(&svc.id) {
            push_field_err(&mut errors, &sp, "id", "invalid service id");
        } else if !service_ids.insert(svc.id.as_str()) {
            push_field_err(&mut errors, &sp, "id", "duplicate service id");
        }
        if svc.name.trim().is_empty() {
            push_field_err(&mut errors, &sp, "name", "service name must not be empty");
        }
        if !(5..=480).contains(&svc.duration_minutes) {
            push_field_err(&mut errors, &sp, "duration_minutes", "must be between 5 and 480");
        }
        if svc.buffer_minutes > 1440 {
            push_field_err(&mut errors, &sp, "buffer_minutes", "must be at most 1440");
        }
        if let (Some(min_p), Some(max_p)) = (svc.min_party_size, svc.max_party_size)
            && min_p > max_p
        {
            push_field_err(&mut errors, &sp, "", "min_party_size must be <= max_party_size");
        }
        let mut rids_path = sp.clone();
        rids_path.push_str(".resource_ids");
        for (ri, rid) in svc.resource_ids.iter().enumerate() {
            if !resource_ids.contains(rid.as_str()) {
                errors.push(IrValidationError::new(
                    push_idx_path(&rids_path, ri),
                    "unknown resource id",
                ));
            }
        }
        if let Some(dep) = &svc.deposit {
            let mut dp = sp;
            dp.push_str(".deposit");
            validate_booking_deposit(&dp, dep, &mut errors);
        }
    }

    if let Some(dep) = &bookings.deposit {
        validate_booking_deposit("bookings.deposit", dep, &mut errors);
    }
    if let Some(rem) = &bookings.reminders {
        validate_booking_reminders("bookings.reminders", rem, &mut errors);
    }
    errors
}

fn validate_product_item(
    i_path: &str,
    item: &crate::types::CollectionItem,
    doc: &SiteDocument,
    errors: &mut Vec<IrValidationError>,
) {
    if let Some(curr) = item.fields.get("currency")
        && let Some(c) = curr.as_str()
        && !is_valid_iso4217(c)
    {
        errors.push(IrValidationError::new(
            format!("{i_path}.fields.currency"),
            format!("product currency '{c}' must be a 3-letter uppercase ISO 4217 code"),
        ));
    }
    if let Some(desc) = item.fields.get("description")
        && !desc.is_null()
        && !desc.is_string()
    {
        errors.push(IrValidationError::new(
            format!("{i_path}.fields.description"),
            "product description must be a string",
        ));
    }
    if let Some(images) = item.fields.get("images") {
        if let Some(arr) = images.as_array() {
            for (idx, img) in arr.iter().enumerate() {
                let p = format!("{i_path}.fields.images[{idx}]");
                let Some(obj) = img.as_object() else {
                    errors.push(IrValidationError::new(p, "image entry must be an object"));
                    continue;
                };
                let src_ok = obj
                    .get("src")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(is_valid_collection_url);
                if !src_ok {
                    errors.push(IrValidationError::new(
                        format!("{p}.src"),
                        "product image src must be a safe relative or https:// URL",
                    ));
                }
                let alt_ok = obj
                    .get("alt")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if !alt_ok {
                    errors.push(IrValidationError::new(
                        format!("{p}.alt"),
                        "product image alt text must not be empty",
                    ));
                }
            }
        } else {
            errors.push(IrValidationError::new(
                format!("{i_path}.fields.images"),
                "product images must be an array",
            ));
        }
    }
    if let Some(opts) = item.fields.get("options") {
        if let Some(arr) = opts.as_array() {
            for (idx, opt) in arr.iter().enumerate() {
                let p = format!("{i_path}.fields.options[{idx}]");
                let Some(obj) = opt.as_object() else {
                    errors.push(IrValidationError::new(p, "option entry must be an object"));
                    continue;
                };
                if !obj
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
                {
                    errors.push(IrValidationError::new(
                        format!("{p}.name"),
                        "product option name must not be empty",
                    ));
                }
                let vals_ok = obj
                    .get("values")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|v| {
                        !v.is_empty()
                            && v.iter()
                                .all(|e| e.as_str().is_some_and(|s| !s.trim().is_empty()))
                    });
                if !vals_ok {
                    errors.push(IrValidationError::new(
                        format!("{p}.values"),
                        "product option values must be a non-empty array of strings",
                    ));
                }
            }
        } else {
            errors.push(IrValidationError::new(
                format!("{i_path}.fields.options"),
                "product options must be an array",
            ));
        }
    }

    let Some(variants) = item
        .fields
        .get("variants")
        .and_then(serde_json::Value::as_array)
        .filter(|a| !a.is_empty())
    else {
        errors.push(IrValidationError::new(
            format!("{i_path}.fields.variants"),
            "product must declare a non-empty variants array",
        ));
        return;
    };

    let _ = doc;
    for (v_idx, var) in variants.iter().enumerate() {
        let vp = format!("{i_path}.fields.variants[{v_idx}]");
        let Some(obj) = var.as_object() else {
            errors.push(IrValidationError::new(vp, "variant must be an object"));
            continue;
        };
        let sku_ok = obj
            .get("sku")
            .and_then(serde_json::Value::as_str)
            .is_some_and(is_valid_product_sku);
        if !sku_ok {
            errors.push(IrValidationError::new(
                format!("{vp}.sku"),
                "variant sku must match ^[A-Za-z0-9_-]{1,64}$",
            ));
        }
        if !obj
            .get("title")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        {
            errors.push(IrValidationError::new(
                format!("{vp}.title"),
                "variant title must not be empty",
            ));
        }
        let price_ok = obj
            .get("price_minor")
            .and_then(serde_json::Value::as_i64)
            .filter(|&p| (0..=100_000_000).contains(&p));
        if price_ok.is_none() {
            errors.push(IrValidationError::new(
                format!("{vp}.price_minor"),
                "variant price_minor must be an integer between 0 and 100000000",
            ));
        }
        if let Some(cmp) = obj.get("compare_at_minor") {
            let cmp_val = cmp.as_i64();
            if cmp_val.is_none() || price_ok.is_some_and(|p| cmp_val.unwrap_or(-1) < p) {
                errors.push(IrValidationError::new(
                    format!("{vp}.compare_at_minor"),
                    "variant compare_at_minor must be an integer >= price_minor",
                ));
            }
        }
        if let Some(w) = obj.get("weight_grams")
            && !w.as_i64().is_some_and(|n| n >= 0)
        {
            errors.push(IrValidationError::new(
                format!("{vp}.weight_grams"),
                "variant weight_grams must be a non-negative integer",
            ));
        }
    }
}

fn validate_site_product_skus(doc: &SiteDocument) -> Vec<IrValidationError> {
    let mut errors = Vec::new();
    let mut seen = BTreeSet::new();
    for (c_idx, col) in doc.collections.iter().enumerate() {
        if col.kind != CollectionKind::Products {
            continue;
        }
        for (i_idx, item) in col.items.iter().enumerate() {
            let Some(variants) = item
                .fields
                .get("variants")
                .and_then(serde_json::Value::as_array)
            else {
                continue;
            };
            for (v_idx, var) in variants.iter().enumerate() {
                if let Some(sku) = var.get("sku").and_then(serde_json::Value::as_str)
                    && is_valid_product_sku(sku)
                    && !seen.insert(sku.to_string())
                {
                    errors.push(IrValidationError::new(
                        format!("collections[{c_idx}].items[{i_idx}].fields.variants[{v_idx}].sku"),
                        format!("duplicate variant sku '{sku}' across site"),
                    ));
                }
            }
        }
    }
    errors
}

fn validate_nodes(
    doc: &SiteDocument,
    nodes: &[Node],
    base_path: &str,
    depth: usize,
    errors: &mut Vec<IrValidationError>,
) {
    if depth >= MAX_IR_NODE_DEPTH {
        errors.push(IrValidationError::new(
            base_path,
            format!("node nesting depth exceeds maximum limit ({MAX_IR_NODE_DEPTH})"),
        ));
        return;
    }
    for (idx, node) in nodes.iter().enumerate() {
        let node_path = format!("{base_path}[{idx}]");
        match node {
            Node::Element { children, .. } => {
                validate_nodes(
                    doc,
                    children,
                    &format!("{node_path}.children"),
                    depth + 1,
                    errors,
                );
            }
            Node::Text { .. } => {}
            Node::SlotRef { fallback, .. } => {
                validate_nodes(
                    doc,
                    fallback,
                    &format!("{node_path}.fallback"),
                    depth + 1,
                    errors,
                );
            }
            Node::ComponentInstance {
                component, slots, ..
            } => {
                if !doc.components.contains_key(component) {
                    errors.push(IrValidationError::new(
                        format!("{node_path}.component"),
                        format!("referenced component '{component}' is not defined"),
                    ));
                }
                for (slot_name, slot_nodes) in slots {
                    validate_nodes(
                        doc,
                        slot_nodes,
                        &format!("{node_path}.slots.{slot_name}"),
                        depth + 1,
                        errors,
                    );
                }
            }
            Node::Conditional {
                then_nodes,
                else_nodes,
                ..
            } => {
                validate_nodes(
                    doc,
                    then_nodes,
                    &format!("{node_path}.then_nodes"),
                    depth + 1,
                    errors,
                );
                validate_nodes(
                    doc,
                    else_nodes,
                    &format!("{node_path}.else_nodes"),
                    depth + 1,
                    errors,
                );
            }
            Node::Loop { body, .. } => {
                validate_nodes(
                    doc,
                    body,
                    &format!("{node_path}.body"),
                    depth + 1,
                    errors,
                );
            }
        }
    }
}

#[cfg(test)]
mod commerce_tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;
    use crate::types::{
        CollectionFieldSchema, CollectionItem, CollectionRouting, Page,
    };

    fn base_commerce_doc(variants: serde_json::Value, currency: &str) -> SiteDocument {
        let product = CollectionItem {
            uid: Some("prod-1".into()),
            slug: "hearth-coffee".into(),
            title: "Hearth Roast".into(),
            summary: None,
            draft: false,
            fields: BTreeMap::from([("variants".into(), variants)]),
        };
        SiteDocument {
            slug: "shop-demo".into(),
            name: "Shop Demo".into(),
            base_url: "https://shop.example".into(),
            commerce: Some(CommerceConfig {
                enabled: true,
                currency: currency.into(),
                shop_path: "/shop".into(),
                cart_path: "/cart".into(),
                visitor_identity_enabled: false,
                oauth_providers: Vec::new(),
                magic_link_enabled: false,
            }),
            collections: vec![CollectionDef {
                uid: Some("col-1".into()),
                id: "products".into(),
                name: "Products".into(),
                kind: CollectionKind::Products,
                description: None,
                fields: vec![CollectionFieldSchema {
                    name: "description".into(),
                    label: "Description".into(),
                    kind: CollectionFieldKind::Text,
                    required: false,
                    default_value: None,
                    description: None,
                }],
                routing: Some(CollectionRouting {
                    list_path: "/shop".into(),
                    detail_pattern: "/shop/{slug}".into(),
                    page_size: 12,
                    list_component: None,
                    detail_component: None,
                }),
                blog: None,
                items: vec![product],
            }],
            pages: vec![Page {
                id: "home".into(),
                route: RoutePattern::Static { path: "/".into() },
                title: "Home".into(),
                description: None,
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body: Vec::new(),
                translations: BTreeMap::new(),
            }],
            ..SiteDocument::default()
        }
    }

    #[test]
    fn validates_valid_product_catalog() {
        let doc = base_commerce_doc(
            json!([
                {"sku": "COFFEE-12OZ", "title": "12 oz", "price_minor": 1600, "in_stock": true},
                {"sku": "COFFEE-2LB", "title": "2 lb", "price_minor": 3200, "compare_at_minor": 3600}
            ]),
            "USD",
        );
        assert!(validate_ir(&doc).is_empty(), "{:?}", validate_ir(&doc));
    }

    #[test]
    fn rejects_invalid_currency_negative_price_and_duplicate_sku() {
        let bad_curr = base_commerce_doc(
            json!([{"sku": "SKU-1", "title": "One", "price_minor": 100}]),
            "usd",
        );
        assert!(validate_ir(&bad_curr).iter().any(|e| e.path == "commerce.currency"));

        let bad_price = base_commerce_doc(
            json!([{"sku": "SKU-1", "title": "One", "price_minor": -5}]),
            "USD",
        );
        assert!(
            validate_ir(&bad_price)
                .iter()
                .any(|e| e.path.ends_with(".price_minor"))
        );

        let mut dup = base_commerce_doc(
            json!([{"sku": "DUP-SKU", "title": "One", "price_minor": 100}]),
            "USD",
        );
        let mut second_col = dup.collections[0].clone();
        second_col.uid = Some("col-2".into());
        second_col.id = "merch".into();
        second_col.routing = Some(CollectionRouting {
            list_path: "/merch".into(),
            detail_pattern: "/merch/{slug}".into(),
            page_size: 12,
            list_component: None,
            detail_component: None,
        });
        dup.collections.push(second_col);
        assert!(
            validate_ir(&dup)
                .iter()
                .any(|e| e.message.contains("duplicate variant sku 'DUP-SKU'"))
        );
    }

    #[test]
    fn bookings_validation_catches_invalid_fields() {
        let mut doc = SiteDocument {
            slug: "studio-demo".into(),
            name: "Studio Demo".into(),
            base_url: "https://studio.example".into(),
            bookings: Some(SiteBookingsConfig {
                enabled: true,
                path: Some("/book".into()),
                title: Some("Book a session".into()),
                description: None,
                timezone: "America/New_York".into(),
                slot_duration_minutes: 30,
                buffer_minutes: 15,
                lookahead_days: 30,
                windows: vec![BookingWindow {
                    weekday: 1,
                    start_time: "09:00".into(),
                    end_time: "17:00".into(),
                }],
                auto_zoom: false,
                services: vec![crate::types::BookingServiceDef {
                    id: "consult".into(),
                    name: "Consultation".into(),
                    description: None,
                    duration_minutes: 30,
                    buffer_minutes: 10,
                    min_party_size: Some(1),
                    max_party_size: Some(4),
                    resource_ids: vec!["staff-1".into()],
                    auto_video: false,
                    deposit: Some(BookingDepositConfig {
                        enabled: true,
                        amount_cents: 2500,
                        currency: "USD".into(),
                        provider: "stripe".into(),
                        hold_minutes: 15,
                    }),
                }],
                resources: vec![crate::types::BookingResourceDef {
                    id: "staff-1".into(),
                    name: "Alex".into(),
                    kind: crate::types::BookingResourceKind::Staff,
                    capacity: Some(4),
                    timezone: None,
                    windows: Vec::new(),
                    calendar_id: None,
                    active: true,
                }],
                deposit: None,
                reminders: Some(BookingReminderConfig {
                    enabled: true,
                    offsets_hours: vec![24, 2],
                    include_cancel_link: true,
                }),
            }),
            pages: vec![crate::types::Page {
                id: "home".into(),
                route: RoutePattern::Static { path: "/".into() },
                title: "Home".into(),
                description: None,
                canonical: None,
                noindex: false,
                is_not_found: false,
                open_graph: None,
                json_ld: Vec::new(),
                scripts: Vec::new(),
                body: Vec::new(),
                translations: BTreeMap::new(),
            }],
            ..SiteDocument::default()
        };
        assert!(validate_ir(&doc).is_empty());

        let b = doc.bookings.as_mut().unwrap();
        b.timezone = "../bad".into();
        b.windows.push(BookingWindow {
            weekday: 7,
            start_time: "18:00".into(),
            end_time: "09:00".into(),
        });
        b.services[0].resource_ids.push("missing".into());
        b.services[0].min_party_size = Some(6);
        b.services[0].deposit.as_mut().unwrap().amount_cents = 0;
        b.reminders.as_mut().unwrap().offsets_hours = vec![0, 200];
        let errs = validate_ir(&doc);
        let paths: Vec<&str> = errs.iter().map(|e| e.path.as_str()).collect();
        assert!(paths.contains(&"bookings.timezone"));
        assert!(paths.contains(&"bookings.windows[1].weekday"));
        assert!(paths.contains(&"bookings.windows[1]"));
        assert!(paths.contains(&"bookings.services[0].resource_ids[1]"));
        assert!(paths.contains(&"bookings.services[0]"));
        assert!(paths.contains(&"bookings.services[0].deposit.amount_cents"));
        assert!(paths.contains(&"bookings.reminders.offsets_hours[0]"));
        assert!(paths.contains(&"bookings.reminders.offsets_hours[1]"));
    }
}
