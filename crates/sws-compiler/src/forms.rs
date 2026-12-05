//! Deterministic, WCAG 2.2 AA accessible form renderer for [`sws_ir::FormSchema`] (`#103`).
//!
//! Renders native semantic HTML controls (`<input>`, `<textarea>`, `<select>`,
//! `<label>`, `aria-describedby` help text, honeypot, `<noscript>` notice,
//! `.cf-turnstile`, and `role="status" aria-live="polite"` live region) matching
//! the `forms.js` progressive-enhancement contract without emitting any
//! `data-sws-*` preview attributes.

use std::collections::BTreeMap;

use serde_json::Value;
use sws_ir::{FormFieldKind, FormSchema, Node, SiteDocument, is_newsletter_form};

use crate::expand::ExpandedNode;

/// Cloudflare always-pass Turnstile test sitekey for local development.
pub const DEFAULT_TURNSTILE_SITE_KEY: &str = "1x00000000000000000000AA";
/// Canonical progressive-enhancement island path.
pub const FORMS_JS_SRC: &str = "/js/forms.js";
/// Canonical Cloudflare Turnstile loader URL.
pub const TURNSTILE_SCRIPT_SRC: &str = "https://challenges.cloudflare.com/turnstile/v0/api.js";

/// Resolve the Turnstile sitekey configured on `doc`, falling back to the
/// Cloudflare always-pass test key for local authoring.
#[must_use]
pub fn form_turnstile_site_key(doc: &SiteDocument) -> String {
    doc.metadata
        .get("turnstile_site_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| DEFAULT_TURNSTILE_SITE_KEY.to_string(), str::to_string)
}

/// Return `true` when any page in `doc` contains an auto-rendered
/// `<form data-form-id="...">` block.
#[must_use]
pub fn has_generated_form_blocks(doc: &SiteDocument) -> bool {
    doc.pages.iter().any(|p| nodes_have_form_block(&p.body))
}

fn nodes_have_form_block(nodes: &[Node]) -> bool {
    for node in nodes {
        if let Node::Element {
            tag,
            attrs,
            children,
            ..
        } = node
        {
            if tag.eq_ignore_ascii_case("form")
                && children.is_empty()
                && attrs.contains_key("data-form-id")
            {
                return true;
            }
            if nodes_have_form_block(children) {
                return true;
            }
        }
        for (_, list) in sws_ir::edit::ids::child_lists(node) {
            if nodes_have_form_block(list) {
                return true;
            }
        }
    }
    false
}

fn el(
    tag: &str,
    attrs: &[(&str, &str)],
    classes: &[&str],
    children: Vec<ExpandedNode>,
) -> ExpandedNode {
    let mut attr_map = BTreeMap::new();
    for (k, v) in attrs {
        attr_map.insert((*k).to_string(), (*v).to_string());
    }
    ExpandedNode::Element {
        uid: None,
        tag: tag.to_string(),
        attrs: attr_map,
        classes: classes.iter().map(|s| (*s).to_string()).collect(),
        children,
    }
}

fn txt(value: &str) -> ExpandedNode {
    ExpandedNode::Text(value.to_string())
}

fn is_checked_default(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "true" | "yes" | "on" | "1" | "checked"
    )
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

/// Render all inner children for a `<form data-form-id="...">` block from
/// `schema`, preserving native semantics, Turnstile, and CAN-SPAM invariants.
pub(crate) fn render_form_children(
    schema: &FormSchema,
    page_route: &str,
    turnstile_site_key: &str,
) -> Vec<ExpandedNode> {
    let prefix = format!("form-{}", schema.id);
    let newsletter = is_newsletter_form(schema);
    let mut out = Vec::new();
    let mut has_source_route = false;
    let has_consent_text_field = schema.fields.iter().any(|f| f.name == "consent_text");

    for field in &schema.fields {
        let input_id = format!("{prefix}-{}", field.name);
        let help_id = format!("{input_id}-help");
        let help_trimmed = field
            .help_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        match field.kind {
            FormFieldKind::Hidden => {
                let mut attrs = BTreeMap::new();
                attrs.insert("type".to_string(), "hidden".to_string());
                attrs.insert("name".to_string(), field.name.clone());
                attrs.insert(
                    "value".to_string(),
                    field.default_value.clone().unwrap_or_default(),
                );
                out.push(ExpandedNode::Element {
                    uid: None,
                    tag: "input".to_string(),
                    attrs,
                    classes: Vec::new(),
                    children: Vec::new(),
                });
            }
            FormFieldKind::Route => {
                if field.name == "source_route" {
                    has_source_route = true;
                }
                let route_val = field
                    .default_value
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(page_route);
                let mut attrs = BTreeMap::new();
                attrs.insert("type".to_string(), "hidden".to_string());
                attrs.insert("name".to_string(), field.name.clone());
                attrs.insert("value".to_string(), route_val.to_string());
                out.push(ExpandedNode::Element {
                    uid: None,
                    tag: "input".to_string(),
                    attrs,
                    classes: Vec::new(),
                    children: Vec::new(),
                });
            }
            FormFieldKind::Checkbox => {
                let mut input_attrs = BTreeMap::new();
                input_attrs.insert("id".to_string(), input_id.clone());
                input_attrs.insert("type".to_string(), "checkbox".to_string());
                input_attrs.insert("name".to_string(), field.name.clone());
                input_attrs.insert("value".to_string(), "yes".to_string());
                if field.required {
                    input_attrs.insert("required".to_string(), "required".to_string());
                }
                // CAN-SPAM hard rule: consent checkboxes are NEVER pre-checked.
                let is_consent = field.name == "consent" || newsletter;
                if !is_consent
                    && field
                        .default_value
                        .as_deref()
                        .is_some_and(is_checked_default)
                {
                    input_attrs.insert("checked".to_string(), "checked".to_string());
                }
                if help_trimmed.is_some() {
                    input_attrs.insert("aria-describedby".to_string(), help_id.clone());
                }

                let mut group_children = vec![
                    ExpandedNode::Element {
                        uid: None,
                        tag: "input".to_string(),
                        attrs: input_attrs,
                        classes: Vec::new(),
                        children: Vec::new(),
                    },
                    el("label", &[("for", &input_id)], &[], vec![txt(&field.label)]),
                ];
                if let Some(help) = help_trimmed {
                    group_children.push(el("p", &[("id", &help_id)], &["hint"], vec![txt(help)]));
                }
                out.push(el("div", &[], &["field", "checkbox"], group_children));

                if newsletter && field.name == "consent" && !has_consent_text_field {
                    let consent_copy = truncate_chars(field.label.trim(), 500);
                    out.push(el(
                        "input",
                        &[
                            ("type", "hidden"),
                            ("name", "consent_text"),
                            ("value", &consent_copy),
                        ],
                        &[],
                        Vec::new(),
                    ));
                }
            }
            FormFieldKind::Textarea => {
                let mut attrs = BTreeMap::new();
                attrs.insert("id".to_string(), input_id.clone());
                attrs.insert("name".to_string(), field.name.clone());
                attrs.insert("rows".to_string(), "4".to_string());
                if field.required {
                    attrs.insert("required".to_string(), "required".to_string());
                }
                if let Some(max_chars) = field.max_chars {
                    attrs.insert("maxlength".to_string(), max_chars.to_string());
                }
                if let Some(ph) = field
                    .placeholder
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    attrs.insert("placeholder".to_string(), ph.to_string());
                }
                if help_trimmed.is_some() {
                    attrs.insert("aria-describedby".to_string(), help_id.clone());
                }
                let children = field
                    .default_value
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|v| vec![txt(v)])
                    .unwrap_or_default();

                let mut group_children = vec![
                    el("label", &[("for", &input_id)], &[], vec![txt(&field.label)]),
                    ExpandedNode::Element {
                        uid: None,
                        tag: "textarea".to_string(),
                        attrs,
                        classes: Vec::new(),
                        children,
                    },
                ];
                if let Some(help) = help_trimmed {
                    group_children.push(el("p", &[("id", &help_id)], &["hint"], vec![txt(help)]));
                }
                out.push(el("div", &[], &["field"], group_children));
            }
            FormFieldKind::Select => {
                let mut attrs = BTreeMap::new();
                attrs.insert("id".to_string(), input_id.clone());
                attrs.insert("name".to_string(), field.name.clone());
                if field.required {
                    attrs.insert("required".to_string(), "required".to_string());
                }
                if help_trimmed.is_some() {
                    attrs.insert("aria-describedby".to_string(), help_id.clone());
                }

                let default_opt = field
                    .default_value
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let mut opt_nodes = Vec::new();
                if !field.required || default_opt.is_none() {
                    opt_nodes.push(el(
                        "option",
                        &[("value", "")],
                        &[],
                        vec![txt("Select an option")],
                    ));
                }
                for opt in &field.options {
                    let mut o_attrs = BTreeMap::new();
                    o_attrs.insert("value".to_string(), opt.value.clone());
                    if default_opt == Some(opt.value.as_str()) {
                        o_attrs.insert("selected".to_string(), "selected".to_string());
                    }
                    opt_nodes.push(ExpandedNode::Element {
                        uid: None,
                        tag: "option".to_string(),
                        attrs: o_attrs,
                        classes: Vec::new(),
                        children: vec![txt(&opt.label)],
                    });
                }

                let mut group_children = vec![
                    el("label", &[("for", &input_id)], &[], vec![txt(&field.label)]),
                    ExpandedNode::Element {
                        uid: None,
                        tag: "select".to_string(),
                        attrs,
                        classes: Vec::new(),
                        children: opt_nodes,
                    },
                ];
                if let Some(help) = help_trimmed {
                    group_children.push(el("p", &[("id", &help_id)], &["hint"], vec![txt(help)]));
                }
                out.push(el("div", &[], &["field"], group_children));
            }
            FormFieldKind::Text
            | FormFieldKind::Email
            | FormFieldKind::Phone
            | FormFieldKind::Date
            | FormFieldKind::Integer => {
                let mut attrs = BTreeMap::new();
                attrs.insert("id".to_string(), input_id.clone());
                attrs.insert("name".to_string(), field.name.clone());

                let input_type = match field.kind {
                    FormFieldKind::Text => "text",
                    FormFieldKind::Email => "email",
                    FormFieldKind::Phone => "tel",
                    FormFieldKind::Date => "date",
                    FormFieldKind::Integer => "number",
                    _ => unreachable!(),
                };
                attrs.insert("type".to_string(), input_type.to_string());

                match field.kind {
                    FormFieldKind::Email => {
                        attrs.insert("inputmode".to_string(), "email".to_string());
                        attrs.insert(
                            "maxlength".to_string(),
                            field.max_chars.unwrap_or(254).to_string(),
                        );
                        attrs.insert(
                            "autocomplete".to_string(),
                            field
                                .autocomplete
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .unwrap_or("email")
                                .to_string(),
                        );
                    }
                    FormFieldKind::Phone => {
                        attrs.insert("inputmode".to_string(), "tel".to_string());
                        attrs.insert(
                            "maxlength".to_string(),
                            field.max_chars.unwrap_or(32).to_string(),
                        );
                        attrs.insert(
                            "autocomplete".to_string(),
                            field
                                .autocomplete
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .unwrap_or("tel")
                                .to_string(),
                        );
                    }
                    FormFieldKind::Integer => {
                        attrs.insert("inputmode".to_string(), "numeric".to_string());
                        attrs.insert("step".to_string(), "1".to_string());
                        if let Some(min_v) = field.min {
                            attrs.insert("min".to_string(), min_v.to_string());
                        }
                        if let Some(max_v) = field.max {
                            attrs.insert("max".to_string(), max_v.to_string());
                        }
                    }
                    FormFieldKind::Date => {
                        if let Some(ac) = field
                            .autocomplete
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            attrs.insert("autocomplete".to_string(), ac.to_string());
                        }
                    }
                    FormFieldKind::Text => {
                        if let Some(max_chars) = field.max_chars {
                            attrs.insert("maxlength".to_string(), max_chars.to_string());
                        }
                        if let Some(ac) = field
                            .autocomplete
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            attrs.insert("autocomplete".to_string(), ac.to_string());
                        }
                    }
                    _ => {}
                }

                if field.required {
                    attrs.insert("required".to_string(), "required".to_string());
                }
                if let Some(ph) = field
                    .placeholder
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    attrs.insert("placeholder".to_string(), ph.to_string());
                }
                if let Some(val) = field
                    .default_value
                    .as_deref()
                    .filter(|s| !s.is_empty())
                {
                    attrs.insert("value".to_string(), val.to_string());
                }
                if help_trimmed.is_some() {
                    attrs.insert("aria-describedby".to_string(), help_id.clone());
                }

                let mut group_children = vec![
                    el("label", &[("for", &input_id)], &[], vec![txt(&field.label)]),
                    ExpandedNode::Element {
                        uid: None,
                        tag: "input".to_string(),
                        attrs,
                        classes: Vec::new(),
                        children: Vec::new(),
                    },
                ];
                if let Some(help) = help_trimmed {
                    group_children.push(el("p", &[("id", &help_id)], &["hint"], vec![txt(help)]));
                }
                out.push(el("div", &[], &["field"], group_children));
            }
        }
    }

    if !has_source_route {
        out.push(el(
            "input",
            &[
                ("type", "hidden"),
                ("name", "source_route"),
                ("value", page_route),
            ],
            &[],
            Vec::new(),
        ));
    }

    let hp_id = format!("{prefix}-website");
    out.push(el(
        "div",
        &[("aria-hidden", "true")],
        &["hp"],
        vec![
            el(
                "label",
                &[("for", &hp_id)],
                &[],
                vec![txt("Leave this field blank")],
            ),
            el(
                "input",
                &[
                    ("id", &hp_id),
                    ("type", "text"),
                    ("name", "website"),
                    ("tabindex", "-1"),
                    ("autocomplete", "off"),
                ],
                &[],
                Vec::new(),
            ),
        ],
    ));

    out.push(el(
        "noscript",
        &[],
        &[],
        vec![el(
            "p",
            &[],
            &[],
            vec![txt(
                "This form requires JavaScript for spam verification. Without it, submission is disabled.",
            )],
        )],
    ));

    let turnstile_action = if newsletter {
        "newsletter"
    } else if schema.turnstile_action.trim().is_empty() {
        schema.id.as_str()
    } else {
        schema.turnstile_action.trim()
    };
    let ts_id = format!("{prefix}-turnstile");
    out.push(el(
        "div",
        &[
            ("id", &ts_id),
            ("data-sitekey", turnstile_site_key),
            ("data-action", turnstile_action),
        ],
        &["cf-turnstile"],
        Vec::new(),
    ));

    let submit_id = format!("{prefix}-submit");
    let submit_label = if newsletter { "Subscribe" } else { "Send message" };
    out.push(el(
        "button",
        &[("id", &submit_id), ("type", "submit")],
        &["btn"],
        vec![txt(submit_label)],
    ));

    let status_id = format!("{prefix}-status");
    out.push(el(
        "div",
        &[
            ("id", &status_id),
            ("role", "status"),
            ("aria-live", "polite"),
        ],
        &["form-status"],
        Vec::new(),
    ));

    out
}
