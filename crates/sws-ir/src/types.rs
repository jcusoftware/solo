//! Core type definitions for the Solo Website System (SWS) Intermediate Representation.
//!
//! All associative maps use [`std::collections::BTreeMap`] so serialization and
//! compilation remain deterministic across platforms and targets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const fn default_schema_version() -> u32 {
    1
}

fn default_locale() -> String {
    "en-US".to_string()
}

fn default_form_method() -> String {
    "POST".to_string()
}

/// Complete, domain-agnostic intermediate representation of a static/edge website.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "jsonschema", schemars(extend("required" = ["slug", "name", "base_url", "pages"])))]
#[cfg_attr(
    feature = "jsonschema",
    schemars(
        description = "Deterministic intermediate representation for a Solo Website System (SWS) site."
    )
)]
pub struct SiteDocument {
    #[serde(default = "default_schema_version")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 1)))]
    pub schema_version: u32,
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9]+(?:-[a-z0-9]+)*$")))]
    pub slug: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub name: String,
    #[serde(default = "default_locale")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub locale: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("format" = "uri", "pattern" = "^https://[^\\s/]+(/.*)?$")))]
    pub base_url: String,
    #[serde(default)]
    pub tokens: DesignTokens,
    #[serde(default)]
    pub breakpoints: Vec<Breakpoint>,
    #[serde(default)]
    pub styles: Vec<IrStyleRule>,
    #[serde(default)]
    pub components: BTreeMap<String, ComponentDef>,
    #[serde(default)]
    pub forms: BTreeMap<String, FormSchema>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<CollectionDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commerce: Option<CommerceConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<SiteEventsConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bookings: Option<SiteBookingsConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<SearchConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analytics: Option<AnalyticsConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent: Option<ConsentConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announcement: Option<AnnouncementBarConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup: Option<PopupConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub social_links: Vec<SocialLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locales: Vec<LocaleConfig>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub faqs: BTreeMap<String, Vec<FaqItem>>,
    #[serde(default)]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minItems" = 1)))]
    pub pages: Vec<Page>,
    #[serde(default)]
    pub seo: SeoMeta,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub media: BTreeMap<String, MediaAsset>,
    #[serde(default)]
    pub scripts: Vec<ScriptRef>,
    #[serde(default)]
    pub data: BTreeMap<String, Value>,
    #[serde(default)]
    pub metadata: BTreeMap<String, Value>,
}

impl Default for SiteDocument {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            slug: String::new(),
            name: String::new(),
            locale: default_locale(),
            base_url: String::new(),
            tokens: DesignTokens::default(),
            breakpoints: Vec::new(),
            styles: Vec::new(),
            components: BTreeMap::new(),
            forms: BTreeMap::new(),
            collections: Vec::new(),
            commerce: None,
            events: None,
            bookings: None,
            search: None,
            analytics: None,
            consent: None,
            announcement: None,
            popup: None,
            social_links: Vec::new(),
            locales: Vec::new(),
            faqs: BTreeMap::new(),
            pages: Vec::new(),
            seo: SeoMeta::default(),
            media: BTreeMap::new(),
            scripts: Vec::new(),
            data: BTreeMap::new(),
            metadata: BTreeMap::new(),
        }
    }
}

/// Design system tokens for colors, typography, spacing, radii, and contrast checks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct DesignTokens {
    #[serde(default)]
    #[cfg_attr(feature = "jsonschema", schemars(extend("additionalProperties" = {"type": "string", "pattern": "^#[0-9a-fA-F]{6}$"})))]
    pub colors: BTreeMap<String, String>,
    #[serde(default)]
    pub fonts: FontTokens,
    #[serde(default)]
    pub spacing: BTreeMap<String, String>,
    #[serde(default)]
    pub radii: BTreeMap<String, String>,
    #[serde(default)]
    pub contrast_pairs: Vec<ContrastPair>,
}

/// Font stack tokens for body, heading, and monospace text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct FontTokens {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub body: String,
    #[serde(default)]
    pub heading: Option<String>,
    #[serde(default)]
    pub mono: Option<String>,
}

impl Default for FontTokens {
    fn default() -> Self {
        Self {
            body: "system-ui, sans-serif".to_string(),
            heading: None,
            mono: None,
        }
    }
}

/// Declared foreground/background color token pair with minimum WCAG contrast ratio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct ContrastPair {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub foreground: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub background: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("exclusiveMinimum" = 0)))]
    pub min_ratio: f64,
    #[serde(default)]
    pub usage: Option<String>,
}

/// Responsive media-query breakpoint definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct Breakpoint {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub id: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub media_query: String,
    #[serde(default)]
    pub min_width: Option<String>,
}

/// Deterministic CSS rule emitted by the IR compiler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct IrStyleRule {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub id: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub selector: String,
    #[serde(default)]
    pub breakpoint: Option<String>,
    #[serde(default)]
    pub pseudo: Option<String>,
    #[serde(default)]
    pub declarations: BTreeMap<String, String>,
}

/// Reusable template component definition with typed props and named slots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct ComponentDef {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub name: String,
    #[serde(default)]
    pub props: BTreeMap<String, PropSpec>,
    #[serde(default)]
    pub slots: Vec<String>,
    #[serde(default)]
    pub template: Vec<Node>,
}

/// Specification for a single component prop.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct PropSpec {
    #[serde(default)]
    pub kind: PropKind,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub description: Option<String>,
}

/// Supported value types for component props.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PropKind {
    #[default]
    String,
    Number,
    Boolean,
    Array,
    Object,
    Json,
}

/// Progressive-enhancement form definition bound to Turnstile and edge handlers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct FormSchema {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub id: String,
    #[serde(default)]
    pub action: String,
    #[serde(default = "default_form_method")]
    pub method: String,
    #[serde(default)]
    pub turnstile_action: String,
    #[serde(default)]
    pub fields: Vec<FormFieldSchema>,
}

/// Field specification within a [`FormSchema`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct FormFieldSchema {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub name: String,
    #[serde(default)]
    pub label: String,
    pub kind: FormFieldKind,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub help_text: Option<String>,
    #[serde(default)]
    pub default_value: Option<String>,
    #[serde(default)]
    pub options: Vec<FormFieldOption>,
    #[serde(default)]
    pub max_chars: Option<usize>,
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub max: Option<i64>,
    #[serde(default)]
    pub autocomplete: Option<String>,
}

/// Supported form field control types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FormFieldKind {
    Text,
    Textarea,
    Email,
    Phone,
    Date,
    Integer,
    Select,
    Checkbox,
    Hidden,
    Route,
}

/// Selectable option for [`FormFieldKind::Select`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct FormFieldOption {
    pub value: String,
    pub label: String,
}

/// Individual static or parameterized page in a [`SiteDocument`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct Page {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub id: String,
    pub route: RoutePattern,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub canonical: Option<String>,
    #[serde(default)]
    pub noindex: bool,
    #[serde(default)]
    pub is_not_found: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_graph: Option<PageOpenGraph>,
    #[serde(default)]
    pub json_ld: Vec<JsonLdBlock>,
    #[serde(default)]
    pub scripts: Vec<ScriptRef>,
    #[serde(default)]
    pub body: Vec<Node>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, PageLocaleVariant>,
}

/// Site-level locale configuration for multilingual sites (`#111`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct LocaleConfig {
    /// Stable editor identity; unique across the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
    pub uid: Option<String>,
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-zA-Z]{2,3}(?:-[a-zA-Z0-9]{2,8})*$")))]
    pub code: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_prefix: Option<String>,
    #[serde(default)]
    pub is_default: bool,
}

/// Per-locale page variant (`#111`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct PageLocaleVariant {
    /// Stable editor identity; unique across the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
    pub uid: Option<String>,
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^/")))]
    pub path: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_graph: Option<PageOpenGraph>,
    #[serde(default)]
    pub body: Vec<Node>,
}

/// Frequently asked question item attached to a page for `FAQPage` JSON-LD (`#115`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct FaqItem {
    /// Stable editor identity; unique across the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
    pub uid: Option<String>,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub question: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub answer: String,
}

/// Route pattern for a [`Page`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutePattern {
    Static {
        #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^/")))]
        path: String,
    },
    #[cfg_attr(feature = "jsonschema", schemars(extend("required" = ["kind", "pattern", "params"])))]
    Dynamic {
        #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^/")))]
        pattern: String,
        #[serde(default)]
        #[cfg_attr(feature = "jsonschema", schemars(extend("minItems" = 1, "items" = {"type": "string", "minLength": 1})))]
        params: Vec<String>,
    },
}

/// Structured JSON-LD script block attached to a [`Page`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct JsonLdBlock {
    #[serde(default)]
    pub id: Option<String>,
    pub data: Value,
}

fn default_redirect_status() -> u16 {
    301
}

/// Page-level Open Graph and Twitter Card metadata (`#101`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct PageOpenGraph {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_alt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub og_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twitter_card: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub generate_card: bool,
}

/// HTTP redirect rule validated at compile time and emitted as `_redirects` (`#102`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct RedirectRule {
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^/")))]
    pub from: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^/")))]
    pub to: String,
    #[serde(default = "default_redirect_status")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 301, "maximum" = 308)))]
    pub status: u16,
}

/// Site-wide SEO, robots.txt, and sitemap configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct SeoMeta {
    #[serde(default)]
    pub title_template: Option<String>,
    #[serde(default)]
    pub default_description: Option<String>,
    #[serde(default)]
    pub robots_allow: Vec<String>,
    #[serde(default)]
    pub robots_disallow: Vec<String>,
    #[serde(default)]
    pub sitemap_routes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redirects: Vec<RedirectRule>,
}

/// External or bundled script reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct ScriptRef {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub src: String,
    #[serde(default)]
    pub async_load: bool,
    #[serde(default)]
    pub defer: bool,
}

/// Normalized focal point (`0.0..=1.0`) for responsive `object-position` (#99).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct FocalPoint {
    pub x: f64,
    pub y: f64,
}

/// Normalized crop rectangle (`0.0..=1.0`) applied non-destructively at build time (#99).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct CropRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Media library image asset metadata backed by the `#63` bounded asset store (#99).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct MediaAsset {
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
    pub id: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub src: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub content_type: String,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub alt: String,
    #[serde(default)]
    pub decorative: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focal_point: Option<FocalPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<CropRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sizes: Option<String>,
}

/// Renderable DOM/template node inside a [`Page`] or [`ComponentDef`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Node {
    Element {
        /// Stable editor identity; never rendered, unique across the document.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
        uid: Option<String>,
        #[serde(default)]
        id: Option<String>,
        #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
        tag: String,
        #[serde(default)]
        attrs: BTreeMap<String, String>,
        #[serde(default)]
        classes: Vec<String>,
        #[serde(default)]
        style_refs: Vec<String>,
        #[serde(default)]
        children: Vec<Node>,
    },
    Text {
        /// Stable editor identity; never rendered, unique across the document.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
        uid: Option<String>,
        value: String,
    },
    SlotRef {
        /// Stable editor identity; never rendered, unique across the document.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
        uid: Option<String>,
        #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
        name: String,
        #[serde(default)]
        fallback: Vec<Node>,
    },
    ComponentInstance {
        /// Stable editor identity; never rendered, unique across the document.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
        uid: Option<String>,
        #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
        component: String,
        #[serde(default)]
        props: BTreeMap<String, Value>,
        #[serde(default)]
        slots: BTreeMap<String, Vec<Node>>,
    },
    Conditional {
        /// Stable editor identity; never rendered, unique across the document.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
        uid: Option<String>,
        #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
        expr: String,
        #[serde(default)]
        then_nodes: Vec<Node>,
        #[serde(default)]
        else_nodes: Vec<Node>,
    },
    Loop {
        /// Stable editor identity; never rendered, unique across the document.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
        uid: Option<String>,
        #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
        item_var: String,
        #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
        collection_expr: String,
        #[serde(default)]
        body: Vec<Node>,
    },
}

const fn default_collection_page_size() -> u32 {
    10
}

/// Supported value kinds for fields in a [`CollectionDef`] (`#104`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum CollectionFieldKind {
    Text,
    RichText,
    Number,
    Boolean,
    Date,
    Slug,
    Url,
    MediaRef,
    StringList,
}

/// Field schema within a [`CollectionDef`] (`#104`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct CollectionFieldSchema {
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z][a-z0-9_]{0,63}$")))]
    pub name: String,
    #[serde(default)]
    pub label: String,
    pub kind: CollectionFieldKind,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Static list and item-detail routing configuration for a [`CollectionDef`] (`#104`, `#106`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct CollectionRouting {
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^/")))]
    pub list_path: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^/")))]
    pub detail_pattern: String,
    #[serde(default = "default_collection_page_size")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 1, "maximum" = 100)))]
    pub page_size: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_component: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail_component: Option<String>,
}

/// Single entry inside a [`CollectionDef`] (`#104`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct CollectionItem {
    /// Stable editor identity; unique across the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
    pub uid: Option<String>,
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9]+(?:-[a-z0-9]+)*$")))]
    pub slug: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
}

/// Event source for the core public events calendar (`#110`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum EventsSource {
    #[default]
    D1OrCms,
    GoogleCalendarSync,
}

/// Site-level static search index configuration (`#109`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct SearchConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 1024, "maximum" = 131072)))]
    pub max_index_bytes: Option<usize>,
}

/// Site-level public events calendar configuration (`#110`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct SiteEventsConfig {
    pub enabled: bool,
    #[serde(default)]
    pub source: EventsSource,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub timezone: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Kind of bookable resource (`#147`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BookingResourceKind {
    Staff,
    Room,
    Equipment,
    Table,
    #[default]
    Generic,
}

/// Weekly recurring availability window in local wall time (`#146`, `#147`).
/// `weekday` follows JS/Unix convention: `0` = Sunday .. `6` = Saturday.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct BookingWindow {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 0, "maximum" = 6)))]
    pub weekday: u8,
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^([01][0-9]|2[0-3]):[0-5][0-9]$")))]
    pub start_time: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^([01][0-9]|2[0-3]):[0-5][0-9]$")))]
    pub end_time: String,
}

const fn default_booking_hold_minutes() -> u16 {
    15
}

const fn default_booking_slot_duration() -> u16 {
    30
}

const fn default_booking_lookahead_days() -> u16 {
    60
}

fn default_booking_provider() -> String {
    "stripe".to_string()
}

/// Deposit / prepaid checkout configuration for bookings (`#149`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct BookingDepositConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub amount_cents: u64,
    #[serde(default = "default_currency")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[A-Z]{3}$")))]
    pub currency: String,
    #[serde(default = "default_booking_provider")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("enum" = ["stripe", "paypal"])))]
    pub provider: String,
    #[serde(default = "default_booking_hold_minutes")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 5, "maximum" = 60)))]
    pub hold_minutes: u16,
}

/// Transactional reminder configuration for bookings (`#150`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct BookingReminderConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    #[cfg_attr(feature = "jsonschema", schemars(extend("maxItems" = 5, "items" = {"type": "integer", "minimum": 1, "maximum": 168})))]
    pub offsets_hours: Vec<u16>,
    #[serde(default = "default_true")]
    pub include_cancel_link: bool,
}

/// Bookable resource (staff member, room, equipment, table, or generic slot) (`#147`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct BookingResourceDef {
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9_-]{0,63}$")))]
    pub id: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub name: String,
    #[serde(default)]
    pub kind: BookingResourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 1, "maximum" = 500)))]
    pub capacity: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<BookingWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar_id: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
}

/// Bookable service definition linking duration, buffer, party bounds, and resources (`#146`, `#147`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct BookingServiceDef {
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9_-]{0,63}$")))]
    pub id: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default = "default_booking_slot_duration")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 5, "maximum" = 480)))]
    pub duration_minutes: u16,
    #[serde(default)]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 0, "maximum" = 1440)))]
    pub buffer_minutes: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 1, "maximum" = 500)))]
    pub min_party_size: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 1, "maximum" = 500)))]
    pub max_party_size: Option<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resource_ids: Vec<String>,
    #[serde(default)]
    pub auto_video: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deposit: Option<BookingDepositConfig>,
}

/// Site-level core bookings configuration (`#146`, `#147`, `#148`, `#149`, `#150`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct SiteBookingsConfig {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub timezone: String,
    #[serde(default = "default_booking_slot_duration")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 5, "maximum" = 480)))]
    pub slot_duration_minutes: u16,
    #[serde(default)]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 0, "maximum" = 1440)))]
    pub buffer_minutes: u16,
    #[serde(default = "default_booking_lookahead_days")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("minimum" = 1, "maximum" = 365)))]
    pub lookahead_days: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<BookingWindow>,
    #[serde(default)]
    pub auto_zoom: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<BookingServiceDef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<BookingResourceDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deposit: Option<BookingDepositConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminders: Option<BookingReminderConfig>,
}

/// Semantic kind for a [`CollectionDef`] (`#110`, `#107`, `#108`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum CollectionKind {
    #[default]
    Generic,
    Blog,
    Events,
    Gallery,
    Products,
}

impl CollectionKind {
    #[must_use]
    pub const fn is_generic(&self) -> bool {
        matches!(self, Self::Generic)
    }
}

fn default_currency() -> String {
    "USD".to_string()
}

fn default_shop_path() -> String {
    "/shop".to_string()
}

fn default_cart_path() -> String {
    "/cart".to_string()
}

/// Site-level commerce & visitor-identity configuration (`#128`, `#129`, `#130`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct CommerceConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_currency")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[A-Z]{3}$")))]
    pub currency: String,
    #[serde(default = "default_shop_path")]
    pub shop_path: String,
    #[serde(default = "default_cart_path")]
    pub cart_path: String,
    #[serde(default)]
    pub visitor_identity_enabled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub oauth_providers: Vec<String>,
    #[serde(default)]
    pub magic_link_enabled: bool,
}

impl Default for CommerceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            currency: default_currency(),
            shop_path: default_shop_path(),
            cart_path: default_cart_path(),
            visitor_identity_enabled: false,
            oauth_providers: Vec::new(),
            magic_link_enabled: false,
        }
    }
}

/// Blog author profile metadata (`#107`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct BlogAuthor {
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Configuration for a [`CollectionKind::Blog`] collection (`#107`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct BlogConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_path_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_path_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_path_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atom_path: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub authors: BTreeMap<String, BlogAuthor>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub comments_enabled: bool,
}

/// Schema-driven repeatable content collection (`#104`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct CollectionDef {
    /// Stable editor identity; unique across the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9._-]{0,63}$")))]
    pub uid: Option<String>,
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9]+(?:-[a-z0-9]+)*$")))]
    pub id: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub name: String,
    #[serde(default, skip_serializing_if = "CollectionKind::is_generic")]
    pub kind: CollectionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub fields: Vec<CollectionFieldSchema>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<CollectionRouting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blog: Option<BlogConfig>,
    #[serde(default)]
    pub items: Vec<CollectionItem>,
}

/// Schema-only update payload for `Command::UpdateCollection` (`#104`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct CollectionSchemaPatch {
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9]+(?:-[a-z0-9]+)*$")))]
    pub id: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub name: String,
    #[serde(default, skip_serializing_if = "CollectionKind::is_generic")]
    pub kind: CollectionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub fields: Vec<CollectionFieldSchema>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<CollectionRouting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blog: Option<BlogConfig>,
}

/// Optional cookieless analytics and conversion aggregation configuration (`#120`, `#121`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct AnalyticsConfig {
    #[serde(default, skip_serializing_if = "is_false")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[0-9a-f]{32}$")))]
    pub cloudflare_beacon_token: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub track_conversions: bool,
}

/// Consent category for optional third-party tools (`#122`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ConsentCategory {
    Analytics,
    Marketing,
    Functional,
}

/// Third-party script gated behind explicit visitor consent (`#122`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct ConsentTool {
    #[cfg_attr(feature = "jsonschema", schemars(extend("pattern" = "^[a-z0-9][a-z0-9_-]{0,63}$")))]
    pub id: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("minLength" = 1)))]
    pub label: String,
    #[cfg_attr(feature = "jsonschema", schemars(extend("format" = "uri", "pattern" = "^https://[^\\s]+$")))]
    pub script_src: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub async_load: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub defer: bool,
    pub category: ConsentCategory,
}

/// Conditional consent banner configuration (`#122`).
/// When `None` or `tools` is empty, compiled sites emit zero banner HTML,
/// zero consent JS, and zero cookies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct ConsentConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner_body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accept_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reject_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manage_label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ConsentTool>,
}

/// Placement of an accessible site-wide announcement bar (`#125`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AnnouncementPosition {
    #[default]
    Top,
    Bottom,
}

/// Accessible, flow-layout announcement bar configuration (`#125`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct AnnouncementBarConfig {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_href: Option<String>,
    #[serde(default = "default_true")]
    pub dismissible: bool,
    #[serde(default)]
    pub position: AnnouncementPosition,
}

/// Accessible, opt-in `<dialog>` pop-up configuration (`#125`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct PopupConfig {
    pub id: String,
    pub title: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta_href: Option<String>,
    #[serde(default = "default_popup_trigger_label")]
    pub trigger_label: String,
    #[serde(default = "default_popup_dismiss_label")]
    pub dismiss_label: String,
}

fn default_true() -> bool {
    true
}

fn default_popup_trigger_label() -> String {
    "Show announcement".to_string()
}

fn default_popup_dismiss_label() -> String {
    "Close".to_string()
}

/// Outbound social profile link rendered in `<nav aria-label="Social links">` (`#126`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "jsonschema", derive(schemars::JsonSchema))]
pub struct SocialLink {
    pub platform: String,
    pub label: String,
    pub url: String,
}
