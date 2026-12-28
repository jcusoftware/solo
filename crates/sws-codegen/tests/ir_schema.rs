//! Proof that the site-document schema generated from the Rust types is not
//! looser than the original hand-written `schema.rs` schema.
//!
//! `fixtures/site-document.schema.legacy.json` is a frozen copy of the schema
//! the hand-written generator produced before codegen (`main` at the time of
//! issue #56). The tests below compare it with the generated schema by
//! constraint inventory and by accept/reject agreement over a rich document,
//! a table of targeted edits and automatic structural mutations. The only
//! deliberate differences are the editor `uid` field (issue #55), which the
//! legacy schema could not know about, and the `u32` bound on
//! `schema_version`, which serde enforces and the legacy schema did not.

mod common;

use std::collections::BTreeSet;

use common::{rich_base, schema_of, with};
use serde_json::{Value, json};
use sws_codegen::validate::{unresolved_refs, unsupported_keywords, validate};

const LEGACY: &str = include_str!("fixtures/site-document.schema.legacy.json");

fn legacy() -> Value {
    serde_json::from_str(LEGACY).expect("legacy schema parses")
}

fn generated() -> Value {
    schema_of("site-document")
}

fn ok(schema: &Value, doc: &Value) -> bool {
    validate(schema, doc).is_empty()
}

#[test]
fn both_schemas_use_only_validator_supported_keywords() {
    for schema in [legacy(), generated()] {
        assert_eq!(unsupported_keywords(&schema), Vec::<String>::new());
        assert_eq!(unresolved_refs(&schema), Vec::<String>::new());
    }
}

#[test]
fn schema_keeps_the_original_id_and_draft() {
    let (old, new) = (legacy(), generated());
    assert_eq!(old["$id"], new["$id"]);
    assert_eq!(old["$schema"], new["$schema"]);
}

#[test]
fn rich_base_is_valid_under_both_schemas() {
    let base = rich_base();
    assert_eq!(validate(&legacy(), &base), Vec::<String>::new());
    assert_eq!(validate(&generated(), &base), Vec::<String>::new());
}

/// Pointers of every string that the legacy schema gave `minLength: 1`.
const NON_EMPTY: &[&str] = &[
    "/name",
    "/locale",
    "/tokens/fonts/body",
    "/tokens/contrast_pairs/0/foreground",
    "/tokens/contrast_pairs/0/background",
    "/breakpoints/0/id",
    "/breakpoints/0/media_query",
    "/styles/0/id",
    "/styles/0/selector",
    "/components/card/name",
    "/components/card/template/0/tag",
    "/components/card/template/0/children/0/name",
    "/forms/contact/id",
    "/forms/contact/fields/0/name",
    "/pages/0/id",
    "/pages/0/scripts/0/src",
    "/scripts/0/src",
    "/pages/0/body/0/tag",
    "/pages/0/body/1/name",
    "/pages/0/body/2/component",
    "/pages/0/body/3/expr",
    "/pages/0/body/4/item_var",
    "/pages/0/body/4/collection_expr",
    "/pages/1/route/params/0",
];

fn targeted() -> Vec<(String, Option<Value>)> {
    let mut rows: Vec<(String, Option<Value>)> = Vec::new();
    let mut add = |ptr: &str, value: Option<Value>| rows.push((ptr.to_string(), value));
    for ptr in NON_EMPTY {
        add(ptr, Some(json!("")));
        add(ptr, Some(json!("x")));
        add(ptr, Some(json!(" ")));
        add(ptr, None);
    }
    for v in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!("1"),
        json!(1),
        json!(2),
    ] {
        add("/schema_version", Some(v));
    }
    for v in ["A", "a--b", "-a", "a-", "", "a_b", "a b", "a-b", "a1", "0"] {
        add("/slug", Some(json!(v)));
    }
    for v in [
        "http://x.test",
        "https://",
        "https://a b",
        "https://x.test",
        "https://x.test/p",
        "https://x.test/p q",
        "ftp://x.test",
        "https:///x",
        "HTTPS://x.test",
        "",
    ] {
        add("/base_url", Some(json!(v)));
    }
    add("/pages", Some(json!([])));
    add("/pages", None);
    for v in [
        "#fff", "#GGGGGG", "#abcdef", "#ABCDEF", "ffffff", "#1234567", "red", "",
    ] {
        add("/tokens/colors/bg", Some(json!(v)));
        add("/tokens/colors/extra", Some(json!(v)));
    }
    for v in [
        json!(0),
        json!(-1),
        json!(0.1),
        json!(21),
        json!("4"),
        json!(null),
    ] {
        add("/tokens/contrast_pairs/0/min_ratio", Some(v));
    }
    for v in [
        json!(-1),
        json!(0),
        json!(1.5),
        json!(null),
        json!(10),
        json!("1"),
    ] {
        add("/forms/contact/fields/0/max_chars", Some(v));
    }
    for v in ["x", "/x", "", "/"] {
        add("/pages/0/route/path", Some(json!(v)));
        add("/pages/1/route/pattern", Some(json!(v)));
    }
    add("/pages/1/route/params", Some(json!([])));
    add("/pages/1/route/params", None);
    add("/pages/1/route/params", Some(json!([""])));
    add("/pages/1/route/params", Some(json!(["a", "b"])));
    add(
        "/pages/1/route",
        Some(json!({ "kind": "dynamic", "pattern": "/p" })),
    );
    add(
        "/pages/1/route",
        Some(json!({ "kind": "dynamic", "pattern": "/p", "params": ["a"] })),
    );
    add("/pages/1/route", Some(json!({ "kind": "static" })));
    add(
        "/pages/1/route",
        Some(json!({ "kind": "other", "path": "/" })),
    );
    add(
        "/pages/1/route",
        Some(json!({ "kind": "static", "path": "/", "pattern": "/x" })),
    );
    for kind in [
        "text", "textarea", "email", "phone", "date", "integer", "select", "checkbox", "hidden",
        "route", "number", "",
    ] {
        add("/forms/contact/fields/0/kind", Some(json!(kind)));
    }
    for kind in [
        "string", "number", "boolean", "array", "object", "json", "date", "",
    ] {
        add("/components/card/props/title/kind", Some(json!(kind)));
    }
    for v in [
        json!({ "type": "element" }),
        json!({ "type": "zz", "tag": "p" }),
    ] {
        add("/pages/0/body/0", Some(v));
    }
    for (ptr, v) in [
        ("/tokens/fonts/heading", json!(null)),
        ("/tokens/fonts/heading", json!("")),
        ("/tokens/fonts/mono", json!("m")),
        ("/tokens/fonts/mono", json!(1)),
        ("/pages/0/description", json!("d")),
        ("/pages/0/description", json!(1)),
        ("/forms/contact/method", json!("GET")),
        ("/forms/contact/method", json!(1)),
        ("/components/card/props/title/default", json!({ "a": 1 })),
        ("/data/new", json!(null)),
        ("/metadata/new", json!({ "a": 1 })),
    ] {
        add(ptr, Some(v));
    }
    for v in [json!("x"), json!({ "a": "b" }), json!([1])] {
        add("/pages/0/json_ld/0/data", Some(v));
    }
    add("/pages/0/json_ld/0/data", None);
    rows
}

#[test]
fn targeted_constraint_table_agrees_with_the_legacy_schema() {
    let (old, new) = (legacy(), generated());
    let base = rich_base();
    let (mut accepted, mut rejected) = (0, 0);
    for (ptr, value) in targeted() {
        let doc = with(&base, &ptr, value.clone());
        let (a, b) = (ok(&old, &doc), ok(&new, &doc));
        assert_eq!(
            a,
            b,
            "schemas disagree at {ptr} = {value:?}\nlegacy: {:?}\ngenerated: {:?}",
            validate(&old, &doc),
            validate(&new, &doc)
        );
        if a {
            accepted += 1;
        } else {
            rejected += 1;
        }
    }
    println!("targeted: {accepted} accepted / {rejected} rejected by both schemas");
    assert!(
        accepted > 40 && rejected > 100,
        "{accepted} accepted / {rejected} rejected"
    );
}

fn collect_paths(value: &Value, here: &str, out: &mut Vec<String>) {
    out.push(here.to_string());
    match value {
        Value::Object(m) => {
            for (k, v) in m {
                let key = k.replace('~', "~0").replace('/', "~1");
                collect_paths(v, &format!("{here}/{key}"), out);
            }
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                collect_paths(v, &format!("{here}/{i}"), out);
            }
        }
        _ => {}
    }
}

#[test]
fn structural_mutations_agree_with_the_legacy_schema() {
    let (old, new) = (legacy(), generated());
    let base = rich_base();
    let mut paths = Vec::new();
    collect_paths(&base, "", &mut paths);
    let swaps = [
        json!(null),
        json!(true),
        json!(-1),
        json!(0),
        json!(""),
        json!("zz"),
        json!([]),
        json!({}),
        json!(1.5),
        json!(4_294_967_296_u64),
    ];
    let (mut checked, mut rejected) = (0, 0);
    for path in paths.iter().filter(|p| !p.is_empty()) {
        let mut cases = vec![with(&base, path, None)];
        cases.extend(swaps.iter().map(|s| with(&base, path, Some(s.clone()))));
        if base.pointer(path).is_some_and(Value::is_object) {
            cases.push(with(&base, &format!("{path}/zz_unknown"), Some(json!(1))));
        }
        for doc in cases {
            let (a, b) = (ok(&old, &doc), ok(&new, &doc));
            // Deliberate difference: `schema_version` is a `u32`, so the
            // generated schema bounds it at u32::MAX like serde does; the
            // legacy schema had no `maximum`.
            if path == "/schema_version" && doc["schema_version"] == json!(4_294_967_296_u64) {
                assert!(a && !b, "legacy accepts, generated rejects: u32 width");
                continue;
            }
            assert_eq!(
                a,
                b,
                "schemas disagree on a mutation at {path}\nlegacy: {:?}\ngenerated: {:?}",
                validate(&old, &doc),
                validate(&new, &doc)
            );
            checked += 1;
            rejected += usize::from(!a);
        }
    }
    let doc = with(&base, "/zz_unknown", Some(json!(1)));
    assert!(!ok(&old, &doc) && !ok(&new, &doc));
    println!("structural: {checked} mutations ({rejected} rejected) agree");
    assert!(
        checked > 1000 && rejected > 500,
        "{checked} checked / {rejected} rejected"
    );
}

/// Every (schema location, keyword, value) a schema uses, in a comparable
/// form. Locations are JSON pointers into the schema, so a constraint that
/// moved to another field is a difference. Only real schema positions are
/// walked: a property that is itself named `required` is a name, not a keyword.
fn constraint_inventory(schema: &Value) -> BTreeSet<String> {
    const KEYWORDS: &[&str] = &[
        "type",
        "pattern",
        "enum",
        "const",
        "minimum",
        "maximum",
        "exclusiveMinimum",
        "exclusiveMaximum",
        "minLength",
        "maxLength",
        "minItems",
        "maxItems",
        "uniqueItems",
        "format",
        "minProperties",
        "required",
    ];
    fn canon(k: &str, child: &Value) -> String {
        match child {
            Value::Array(a) if matches!(k, "required" | "enum" | "type") => {
                let mut items: Vec<String> = a.iter().map(Value::to_string).collect();
                items.sort();
                format!("[{}]", items.join(","))
            }
            other => other.to_string(),
        }
    }
    fn walk(schema: &Value, at: &str, out: &mut BTreeSet<String>) {
        let Value::Object(m) = schema else { return };
        for (k, child) in m {
            let here = format!("{at}/{k}");
            if KEYWORDS.contains(&k.as_str()) {
                out.insert(format!("{here}={}", canon(k, child)));
            }
            match k.as_str() {
                "properties" | "$defs" | "patternProperties" => {
                    if let Value::Object(named) = child {
                        for (name, sub) in named {
                            walk(sub, &format!("{here}/{name}"), out);
                        }
                    }
                }
                "additionalProperties" => {
                    if child == &Value::Bool(false) {
                        out.insert(format!("{here}=false"));
                    }
                    walk(child, &here, out);
                }
                "items" | "not" | "if" | "then" | "else" => walk(child, &here, out),
                "oneOf" | "anyOf" | "allOf" => {
                    if let Value::Array(branches) = child {
                        out.insert(format!("{here}[{} branches]", branches.len()));
                        for (i, b) in branches.iter().enumerate() {
                            walk(b, &format!("{here}/{i}"), out);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(schema, "", &mut out);
    out
}

/// Legacy constraints that the generated schema does not repeat verbatim.
/// Asserted exactly, so a new gap (or a closed one) forces a conscious edit.
const MISSING_FROM_GENERATED: &[&str] = &[];

/// Constraints only the generated schema has: the deliberate additions, each
/// listed with its exact schema location.
///
/// * the editor `uid` field on every `Node` variant (issue #55): its pattern
///   and its `string | null` type;
/// * the `media` map and its `MediaAsset`, `CropRect`, and `FocalPoint`
///   definitions (issue #99);
/// * `type: "string"` next to the `const` discriminator (`type` / `kind`) of
///   each tagged-union branch: redundant with `const`, so no behaviour change;
/// * `maximum` of `schema_version` (a `u32`).
fn added_by_generated() -> Vec<String> {
    let mut added = vec![
        "/properties/media/type=\"object\"".to_string(),
        "/properties/schema_version/maximum=4294967295".to_string(),
        "/$defs/CropRect/additionalProperties=false".to_string(),
        "/$defs/CropRect/properties/height/type=\"number\"".to_string(),
        "/$defs/CropRect/properties/width/type=\"number\"".to_string(),
        "/$defs/CropRect/properties/x/type=\"number\"".to_string(),
        "/$defs/CropRect/properties/y/type=\"number\"".to_string(),
        "/$defs/CropRect/required=[\"height\",\"width\",\"x\",\"y\"]".to_string(),
        "/$defs/CropRect/type=\"object\"".to_string(),
        "/$defs/FocalPoint/additionalProperties=false".to_string(),
        "/$defs/FocalPoint/properties/x/type=\"number\"".to_string(),
        "/$defs/FocalPoint/properties/y/type=\"number\"".to_string(),
        "/$defs/FocalPoint/required=[\"x\",\"y\"]".to_string(),
        "/$defs/FocalPoint/type=\"object\"".to_string(),
        "/$defs/MediaAsset/additionalProperties=false".to_string(),
        "/$defs/MediaAsset/properties/alt/type=\"string\"".to_string(),
        "/$defs/MediaAsset/properties/bytes/minimum=0".to_string(),
        "/$defs/MediaAsset/properties/bytes/type=\"integer\"".to_string(),
        "/$defs/MediaAsset/properties/content_type/minLength=1".to_string(),
        "/$defs/MediaAsset/properties/content_type/type=\"string\"".to_string(),
        "/$defs/MediaAsset/properties/crop/anyOf/1/type=\"null\"".to_string(),
        "/$defs/MediaAsset/properties/crop/anyOf[2 branches]".to_string(),
        "/$defs/MediaAsset/properties/decorative/type=\"boolean\"".to_string(),
        "/$defs/MediaAsset/properties/focal_point/anyOf/1/type=\"null\"".to_string(),
        "/$defs/MediaAsset/properties/focal_point/anyOf[2 branches]".to_string(),
        "/$defs/MediaAsset/properties/height/maximum=4294967295".to_string(),
        "/$defs/MediaAsset/properties/height/minimum=0".to_string(),
        "/$defs/MediaAsset/properties/height/type=\"integer\"".to_string(),
        "/$defs/MediaAsset/properties/id/pattern=\"^[a-z0-9][a-z0-9._-]{0,63}$\"".to_string(),
        "/$defs/MediaAsset/properties/id/type=\"string\"".to_string(),
        "/$defs/MediaAsset/properties/sizes/type=[\"null\",\"string\"]".to_string(),
        "/$defs/MediaAsset/properties/src/minLength=1".to_string(),
        "/$defs/MediaAsset/properties/src/type=\"string\"".to_string(),
        "/$defs/MediaAsset/properties/width/maximum=4294967295".to_string(),
        "/$defs/MediaAsset/properties/width/minimum=0".to_string(),
        "/$defs/MediaAsset/properties/width/type=\"integer\"".to_string(),
        "/$defs/MediaAsset/required=[\"bytes\",\"content_type\",\"height\",\"id\",\"src\",\"width\"]"
            .to_string(),
        "/$defs/MediaAsset/type=\"object\"".to_string(),
        "/$defs/Page/properties/open_graph/anyOf/1/type=\"null\"".to_string(),
        "/$defs/Page/properties/open_graph/anyOf[2 branches]".to_string(),
        "/$defs/PageOpenGraph/additionalProperties=false".to_string(),
        "/$defs/PageOpenGraph/properties/description/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PageOpenGraph/properties/generate_card/type=\"boolean\"".to_string(),
        "/$defs/PageOpenGraph/properties/image/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PageOpenGraph/properties/image_alt/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PageOpenGraph/properties/og_type/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PageOpenGraph/properties/title/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PageOpenGraph/properties/twitter_card/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PageOpenGraph/type=\"object\"".to_string(),
        "/$defs/RedirectRule/additionalProperties=false".to_string(),
        "/$defs/RedirectRule/properties/from/pattern=\"^/\"".to_string(),
        "/$defs/RedirectRule/properties/from/type=\"string\"".to_string(),
        "/$defs/RedirectRule/properties/status/maximum=308".to_string(),
        "/$defs/RedirectRule/properties/status/minimum=301".to_string(),
        "/$defs/RedirectRule/properties/status/type=\"integer\"".to_string(),
        "/$defs/RedirectRule/properties/to/pattern=\"^/\"".to_string(),
        "/$defs/RedirectRule/properties/to/type=\"string\"".to_string(),
        "/$defs/RedirectRule/required=[\"from\",\"to\"]".to_string(),
        "/$defs/RedirectRule/type=\"object\"".to_string(),
        "/$defs/SeoMeta/properties/redirects/type=\"array\"".to_string(),
        "/$defs/SiteBookingsConfig/additionalProperties=false".to_string(),
        "/$defs/SiteBookingsConfig/properties/auto_zoom/type=\"boolean\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/buffer_minutes/maximum=1440".to_string(),
        "/$defs/SiteBookingsConfig/properties/buffer_minutes/minimum=0".to_string(),
        "/$defs/SiteBookingsConfig/properties/buffer_minutes/type=\"integer\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/deposit/anyOf/1/type=\"null\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/deposit/anyOf[2 branches]".to_string(),
        "/$defs/SiteBookingsConfig/properties/description/type=[\"null\",\"string\"]".to_string(),
        "/$defs/SiteBookingsConfig/properties/enabled/type=\"boolean\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/lookahead_days/maximum=365".to_string(),
        "/$defs/SiteBookingsConfig/properties/lookahead_days/minimum=1".to_string(),
        "/$defs/SiteBookingsConfig/properties/lookahead_days/type=\"integer\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/path/type=[\"null\",\"string\"]".to_string(),
        "/$defs/SiteBookingsConfig/properties/reminders/anyOf/1/type=\"null\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/reminders/anyOf[2 branches]".to_string(),
        "/$defs/SiteBookingsConfig/properties/resources/type=\"array\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/services/type=\"array\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/slot_duration_minutes/maximum=480".to_string(),
        "/$defs/SiteBookingsConfig/properties/slot_duration_minutes/minimum=5".to_string(),
        "/$defs/SiteBookingsConfig/properties/slot_duration_minutes/type=\"integer\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/timezone/minLength=1".to_string(),
        "/$defs/SiteBookingsConfig/properties/timezone/type=\"string\"".to_string(),
        "/$defs/SiteBookingsConfig/properties/title/type=[\"null\",\"string\"]".to_string(),
        "/$defs/SiteBookingsConfig/properties/windows/type=\"array\"".to_string(),
        "/$defs/SiteBookingsConfig/required=[\"enabled\",\"timezone\"]".to_string(),
        "/$defs/SiteBookingsConfig/type=\"object\"".to_string(),
        "/properties/collections/type=\"array\"".to_string(),
        "/$defs/BlogAuthor/additionalProperties=false".to_string(),
        "/$defs/BlogAuthor/properties/bio/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BlogAuthor/properties/name/minLength=1".to_string(),
        "/$defs/BlogAuthor/properties/name/type=\"string\"".to_string(),
        "/$defs/BlogAuthor/properties/url/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BlogAuthor/required=[\"name\"]".to_string(),
        "/$defs/BlogAuthor/type=\"object\"".to_string(),
        "/$defs/BlogConfig/additionalProperties=false".to_string(),
        "/$defs/BlogConfig/properties/atom_path/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BlogConfig/properties/author_path_prefix/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BlogConfig/properties/authors/type=\"object\"".to_string(),
        "/$defs/BlogConfig/properties/category_path_prefix/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BlogConfig/properties/rss_path/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BlogConfig/properties/tag_path_prefix/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BlogConfig/type=\"object\"".to_string(),
        "/$defs/BookingDepositConfig/additionalProperties=false".to_string(),
        "/$defs/BookingDepositConfig/properties/amount_cents/minimum=0".to_string(),
        "/$defs/BookingDepositConfig/properties/amount_cents/type=\"integer\"".to_string(),
        "/$defs/BookingDepositConfig/properties/currency/pattern=\"^[A-Z]{3}$\"".to_string(),
        "/$defs/BookingDepositConfig/properties/currency/type=\"string\"".to_string(),
        "/$defs/BookingDepositConfig/properties/enabled/type=\"boolean\"".to_string(),
        "/$defs/BookingDepositConfig/properties/hold_minutes/maximum=60".to_string(),
        "/$defs/BookingDepositConfig/properties/hold_minutes/minimum=5".to_string(),
        "/$defs/BookingDepositConfig/properties/hold_minutes/type=\"integer\"".to_string(),
        "/$defs/BookingDepositConfig/properties/provider/enum=[\"paypal\",\"stripe\"]".to_string(),
        "/$defs/BookingDepositConfig/properties/provider/type=\"string\"".to_string(),
        "/$defs/BookingDepositConfig/type=\"object\"".to_string(),
        "/$defs/BookingReminderConfig/additionalProperties=false".to_string(),
        "/$defs/BookingReminderConfig/properties/enabled/type=\"boolean\"".to_string(),
        "/$defs/BookingReminderConfig/properties/include_cancel_link/type=\"boolean\"".to_string(),
        "/$defs/BookingReminderConfig/properties/offsets_hours/items/maximum=168".to_string(),
        "/$defs/BookingReminderConfig/properties/offsets_hours/items/minimum=1".to_string(),
        "/$defs/BookingReminderConfig/properties/offsets_hours/items/type=\"integer\"".to_string(),
        "/$defs/BookingReminderConfig/properties/offsets_hours/maxItems=5".to_string(),
        "/$defs/BookingReminderConfig/properties/offsets_hours/type=\"array\"".to_string(),
        "/$defs/BookingReminderConfig/type=\"object\"".to_string(),
        "/$defs/BookingResourceDef/additionalProperties=false".to_string(),
        "/$defs/BookingResourceDef/properties/active/type=\"boolean\"".to_string(),
        "/$defs/BookingResourceDef/properties/calendar_id/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BookingResourceDef/properties/capacity/maximum=500".to_string(),
        "/$defs/BookingResourceDef/properties/capacity/minimum=1".to_string(),
        "/$defs/BookingResourceDef/properties/capacity/type=[\"integer\",\"null\"]".to_string(),
        "/$defs/BookingResourceDef/properties/id/pattern=\"^[a-z0-9][a-z0-9_-]{0,63}$\"".to_string(),
        "/$defs/BookingResourceDef/properties/id/type=\"string\"".to_string(),
        "/$defs/BookingResourceDef/properties/name/minLength=1".to_string(),
        "/$defs/BookingResourceDef/properties/name/type=\"string\"".to_string(),
        "/$defs/BookingResourceDef/properties/timezone/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BookingResourceDef/properties/windows/type=\"array\"".to_string(),
        "/$defs/BookingResourceDef/required=[\"id\",\"name\"]".to_string(),
        "/$defs/BookingResourceDef/type=\"object\"".to_string(),
        "/$defs/BookingResourceKind/enum=[\"equipment\",\"generic\",\"room\",\"staff\",\"table\"]".to_string(),
        "/$defs/BookingResourceKind/type=\"string\"".to_string(),
        "/$defs/BookingServiceDef/additionalProperties=false".to_string(),
        "/$defs/BookingServiceDef/properties/auto_video/type=\"boolean\"".to_string(),
        "/$defs/BookingServiceDef/properties/buffer_minutes/maximum=1440".to_string(),
        "/$defs/BookingServiceDef/properties/buffer_minutes/minimum=0".to_string(),
        "/$defs/BookingServiceDef/properties/buffer_minutes/type=\"integer\"".to_string(),
        "/$defs/BookingServiceDef/properties/deposit/anyOf/1/type=\"null\"".to_string(),
        "/$defs/BookingServiceDef/properties/deposit/anyOf[2 branches]".to_string(),
        "/$defs/BookingServiceDef/properties/description/type=[\"null\",\"string\"]".to_string(),
        "/$defs/BookingServiceDef/properties/duration_minutes/maximum=480".to_string(),
        "/$defs/BookingServiceDef/properties/duration_minutes/minimum=5".to_string(),
        "/$defs/BookingServiceDef/properties/duration_minutes/type=\"integer\"".to_string(),
        "/$defs/BookingServiceDef/properties/id/pattern=\"^[a-z0-9][a-z0-9_-]{0,63}$\"".to_string(),
        "/$defs/BookingServiceDef/properties/id/type=\"string\"".to_string(),
        "/$defs/BookingServiceDef/properties/max_party_size/maximum=500".to_string(),
        "/$defs/BookingServiceDef/properties/max_party_size/minimum=1".to_string(),
        "/$defs/BookingServiceDef/properties/max_party_size/type=[\"integer\",\"null\"]".to_string(),
        "/$defs/BookingServiceDef/properties/min_party_size/maximum=500".to_string(),
        "/$defs/BookingServiceDef/properties/min_party_size/minimum=1".to_string(),
        "/$defs/BookingServiceDef/properties/min_party_size/type=[\"integer\",\"null\"]".to_string(),
        "/$defs/BookingServiceDef/properties/name/minLength=1".to_string(),
        "/$defs/BookingServiceDef/properties/name/type=\"string\"".to_string(),
        "/$defs/BookingServiceDef/properties/resource_ids/items/type=\"string\"".to_string(),
        "/$defs/BookingServiceDef/properties/resource_ids/type=\"array\"".to_string(),
        "/$defs/BookingServiceDef/required=[\"id\",\"name\"]".to_string(),
        "/$defs/BookingServiceDef/type=\"object\"".to_string(),
        "/$defs/BookingWindow/additionalProperties=false".to_string(),
        "/$defs/BookingWindow/properties/end_time/pattern=\"^([01][0-9]|2[0-3]):[0-5][0-9]$\"".to_string(),
        "/$defs/BookingWindow/properties/end_time/type=\"string\"".to_string(),
        "/$defs/BookingWindow/properties/start_time/pattern=\"^([01][0-9]|2[0-3]):[0-5][0-9]$\"".to_string(),
        "/$defs/BookingWindow/properties/start_time/type=\"string\"".to_string(),
        "/$defs/BookingWindow/properties/weekday/maximum=6".to_string(),
        "/$defs/BookingWindow/properties/weekday/minimum=0".to_string(),
        "/$defs/BookingWindow/properties/weekday/type=\"integer\"".to_string(),
        "/$defs/BookingWindow/required=[\"end_time\",\"start_time\",\"weekday\"]".to_string(),
        "/$defs/BookingWindow/type=\"object\"".to_string(),
        "/$defs/CollectionDef/additionalProperties=false".to_string(),
        "/$defs/CollectionDef/properties/blog/anyOf/1/type=\"null\"".to_string(),
        "/$defs/CollectionDef/properties/blog/anyOf[2 branches]".to_string(),
        "/$defs/CollectionDef/properties/description/type=[\"null\",\"string\"]".to_string(),
        "/$defs/CollectionDef/properties/fields/type=\"array\"".to_string(),
        "/$defs/CollectionDef/properties/id/pattern=\"^[a-z0-9]+(?:-[a-z0-9]+)*$\"".to_string(),
        "/$defs/CollectionDef/properties/id/type=\"string\"".to_string(),
        "/$defs/CollectionDef/properties/items/type=\"array\"".to_string(),
        "/$defs/CollectionDef/properties/name/minLength=1".to_string(),
        "/$defs/CollectionDef/properties/name/type=\"string\"".to_string(),
        "/$defs/CollectionDef/properties/routing/anyOf/1/type=\"null\"".to_string(),
        "/$defs/CollectionDef/properties/routing/anyOf[2 branches]".to_string(),
        "/$defs/CollectionDef/properties/uid/pattern=\"^[a-z0-9][a-z0-9._-]{0,63}$\"".to_string(),
        "/$defs/CollectionDef/properties/uid/type=[\"null\",\"string\"]".to_string(),
        "/$defs/CollectionDef/required=[\"id\",\"name\"]".to_string(),
        "/$defs/CollectionDef/type=\"object\"".to_string(),
        "/$defs/CollectionKind/enum=[\"blog\",\"events\",\"gallery\",\"generic\",\"products\"]".to_string(),
        "/$defs/CollectionKind/type=\"string\"".to_string(),
        "/$defs/CommerceConfig/additionalProperties=false".to_string(),
        "/$defs/CommerceConfig/properties/cart_path/type=\"string\"".to_string(),
        "/$defs/CommerceConfig/properties/currency/pattern=\"^[A-Z]{3}$\"".to_string(),
        "/$defs/CommerceConfig/properties/currency/type=\"string\"".to_string(),
        "/$defs/CommerceConfig/properties/enabled/type=\"boolean\"".to_string(),
        "/$defs/CommerceConfig/properties/magic_link_enabled/type=\"boolean\"".to_string(),
        "/$defs/CommerceConfig/properties/oauth_providers/items/type=\"string\"".to_string(),
        "/$defs/CommerceConfig/properties/oauth_providers/type=\"array\"".to_string(),
        "/$defs/CommerceConfig/properties/shop_path/type=\"string\"".to_string(),
        "/$defs/CommerceConfig/properties/visitor_identity_enabled/type=\"boolean\"".to_string(),
        "/$defs/CommerceConfig/type=\"object\"".to_string(),
        "/properties/commerce/anyOf/1/type=\"null\"".to_string(),
        "/properties/commerce/anyOf[2 branches]".to_string(),
        "/$defs/EventsSource/enum=[\"d1_or_cms\",\"google_calendar_sync\"]".to_string(),
        "/$defs/EventsSource/type=\"string\"".to_string(),
        "/$defs/SearchConfig/additionalProperties=false".to_string(),
        "/$defs/SearchConfig/properties/enabled/type=\"boolean\"".to_string(),
        "/$defs/SearchConfig/properties/index_path/type=[\"null\",\"string\"]".to_string(),
        "/$defs/SearchConfig/properties/max_index_bytes/maximum=131072".to_string(),
        "/$defs/SearchConfig/properties/max_index_bytes/minimum=1024".to_string(),
        "/$defs/SearchConfig/properties/max_index_bytes/type=[\"integer\",\"null\"]".to_string(),
        "/$defs/SearchConfig/properties/search_path/type=[\"null\",\"string\"]".to_string(),
        "/$defs/SearchConfig/type=\"object\"".to_string(),
        "/$defs/SiteEventsConfig/additionalProperties=false".to_string(),
        "/$defs/SiteEventsConfig/properties/description/type=[\"null\",\"string\"]".to_string(),
        "/$defs/SiteEventsConfig/properties/enabled/type=\"boolean\"".to_string(),
        "/$defs/SiteEventsConfig/properties/heading/type=[\"null\",\"string\"]".to_string(),
        "/$defs/SiteEventsConfig/properties/path/type=[\"null\",\"string\"]".to_string(),
        "/$defs/SiteEventsConfig/properties/timezone/minLength=1".to_string(),
        "/$defs/SiteEventsConfig/properties/timezone/type=\"string\"".to_string(),
        "/$defs/SiteEventsConfig/required=[\"enabled\",\"timezone\"]".to_string(),
        "/$defs/SiteEventsConfig/type=\"object\"".to_string(),
        "/properties/events/anyOf/1/type=\"null\"".to_string(),
        "/properties/events/anyOf[2 branches]".to_string(),
        "/properties/search/anyOf/1/type=\"null\"".to_string(),
        "/properties/search/anyOf[2 branches]".to_string(),
        "/$defs/CollectionFieldKind/enum=[\"boolean\",\"date\",\"media_ref\",\"number\",\"rich_text\",\"slug\",\"string_list\",\"text\",\"url\"]".to_string(),
        "/$defs/CollectionFieldKind/type=\"string\"".to_string(),
        "/$defs/CollectionFieldSchema/additionalProperties=false".to_string(),
        "/$defs/CollectionFieldSchema/properties/description/type=[\"null\",\"string\"]".to_string(),
        "/$defs/CollectionFieldSchema/properties/label/type=\"string\"".to_string(),
        "/$defs/CollectionFieldSchema/properties/name/pattern=\"^[a-z][a-z0-9_]{0,63}$\"".to_string(),
        "/$defs/CollectionFieldSchema/properties/name/type=\"string\"".to_string(),
        "/$defs/CollectionFieldSchema/properties/required/type=\"boolean\"".to_string(),
        "/$defs/CollectionFieldSchema/required=[\"kind\",\"name\"]".to_string(),
        "/$defs/CollectionFieldSchema/type=\"object\"".to_string(),
        "/$defs/CollectionItem/additionalProperties=false".to_string(),
        "/$defs/CollectionItem/properties/draft/type=\"boolean\"".to_string(),
        "/$defs/CollectionItem/properties/fields/type=\"object\"".to_string(),
        "/$defs/CollectionItem/properties/slug/pattern=\"^[a-z0-9]+(?:-[a-z0-9]+)*$\"".to_string(),
        "/$defs/CollectionItem/properties/slug/type=\"string\"".to_string(),
        "/$defs/CollectionItem/properties/summary/type=[\"null\",\"string\"]".to_string(),
        "/$defs/CollectionItem/properties/title/minLength=1".to_string(),
        "/$defs/CollectionItem/properties/title/type=\"string\"".to_string(),
        "/$defs/CollectionItem/properties/uid/pattern=\"^[a-z0-9][a-z0-9._-]{0,63}$\"".to_string(),
        "/$defs/CollectionItem/properties/uid/type=[\"null\",\"string\"]".to_string(),
        "/$defs/CollectionItem/required=[\"slug\",\"title\"]".to_string(),
        "/$defs/CollectionItem/type=\"object\"".to_string(),
        "/$defs/CollectionRouting/additionalProperties=false".to_string(),
        "/$defs/CollectionRouting/properties/detail_component/type=[\"null\",\"string\"]".to_string(),
        "/$defs/CollectionRouting/properties/detail_pattern/pattern=\"^/\"".to_string(),
        "/$defs/CollectionRouting/properties/detail_pattern/type=\"string\"".to_string(),
        "/$defs/CollectionRouting/properties/list_component/type=[\"null\",\"string\"]".to_string(),
        "/$defs/CollectionRouting/properties/list_path/pattern=\"^/\"".to_string(),
        "/$defs/CollectionRouting/properties/list_path/type=\"string\"".to_string(),
        "/$defs/CollectionRouting/properties/page_size/maximum=100".to_string(),
        "/$defs/CollectionRouting/properties/page_size/minimum=1".to_string(),
        "/$defs/CollectionRouting/properties/page_size/type=\"integer\"".to_string(),
        "/$defs/CollectionRouting/required=[\"detail_pattern\",\"list_path\"]".to_string(),
        "/$defs/CollectionRouting/type=\"object\"".to_string(),
        "/$defs/BlogConfig/properties/comments_enabled/type=\"boolean\"".to_string(),
        "/$defs/FaqItem/additionalProperties=false".to_string(),
        "/$defs/FaqItem/properties/answer/minLength=1".to_string(),
        "/$defs/FaqItem/properties/answer/type=\"string\"".to_string(),
        "/$defs/FaqItem/properties/question/minLength=1".to_string(),
        "/$defs/FaqItem/properties/question/type=\"string\"".to_string(),
        "/$defs/FaqItem/properties/uid/pattern=\"^[a-z0-9][a-z0-9._-]{0,63}$\"".to_string(),
        "/$defs/FaqItem/properties/uid/type=[\"null\",\"string\"]".to_string(),
        "/$defs/FaqItem/required=[\"answer\",\"question\"]".to_string(),
        "/$defs/FaqItem/type=\"object\"".to_string(),
        "/$defs/LocaleConfig/additionalProperties=false".to_string(),
        "/$defs/LocaleConfig/properties/code/pattern=\"^[a-zA-Z]{2,3}(?:-[a-zA-Z0-9]{2,8})*$\"".to_string(),
        "/$defs/LocaleConfig/properties/code/type=\"string\"".to_string(),
        "/$defs/LocaleConfig/properties/is_default/type=\"boolean\"".to_string(),
        "/$defs/LocaleConfig/properties/label/minLength=1".to_string(),
        "/$defs/LocaleConfig/properties/label/type=\"string\"".to_string(),
        "/$defs/LocaleConfig/properties/path_prefix/type=[\"null\",\"string\"]".to_string(),
        "/$defs/LocaleConfig/properties/uid/pattern=\"^[a-z0-9][a-z0-9._-]{0,63}$\"".to_string(),
        "/$defs/LocaleConfig/properties/uid/type=[\"null\",\"string\"]".to_string(),
        "/$defs/LocaleConfig/required=[\"code\",\"label\"]".to_string(),
        "/$defs/LocaleConfig/type=\"object\"".to_string(),
        "/$defs/Page/properties/translations/type=\"object\"".to_string(),
        "/$defs/PageLocaleVariant/additionalProperties=false".to_string(),
        "/$defs/PageLocaleVariant/properties/body/type=\"array\"".to_string(),
        "/$defs/PageLocaleVariant/properties/description/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PageLocaleVariant/properties/open_graph/anyOf/1/type=\"null\"".to_string(),
        "/$defs/PageLocaleVariant/properties/open_graph/anyOf[2 branches]".to_string(),
        "/$defs/PageLocaleVariant/properties/path/pattern=\"^/\"".to_string(),
        "/$defs/PageLocaleVariant/properties/path/type=\"string\"".to_string(),
        "/$defs/PageLocaleVariant/properties/title/minLength=1".to_string(),
        "/$defs/PageLocaleVariant/properties/title/type=\"string\"".to_string(),
        "/$defs/PageLocaleVariant/properties/uid/pattern=\"^[a-z0-9][a-z0-9._-]{0,63}$\"".to_string(),
        "/$defs/PageLocaleVariant/properties/uid/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PageLocaleVariant/required=[\"path\",\"title\"]".to_string(),
        "/$defs/PageLocaleVariant/type=\"object\"".to_string(),
        "/properties/faqs/additionalProperties/type=\"array\"".to_string(),
        "/properties/faqs/type=\"object\"".to_string(),
        "/properties/locales/type=\"array\"".to_string(),
        "/$defs/AnalyticsConfig/additionalProperties=false".to_string(),
        "/$defs/AnalyticsConfig/properties/cloudflare_beacon_token/pattern=\"^[0-9a-f]{32}$\""
            .to_string(),
        "/$defs/AnalyticsConfig/properties/cloudflare_beacon_token/type=[\"null\",\"string\"]"
            .to_string(),
        "/$defs/AnalyticsConfig/properties/enabled/type=\"boolean\"".to_string(),
        "/$defs/AnalyticsConfig/properties/track_conversions/type=\"boolean\"".to_string(),
        "/$defs/AnalyticsConfig/type=\"object\"".to_string(),
        "/$defs/ConsentCategory/enum=[\"analytics\",\"functional\",\"marketing\"]".to_string(),
        "/$defs/ConsentCategory/type=\"string\"".to_string(),
        "/$defs/ConsentConfig/additionalProperties=false".to_string(),
        "/$defs/ConsentConfig/properties/accept_label/type=[\"null\",\"string\"]".to_string(),
        "/$defs/ConsentConfig/properties/banner_body/type=[\"null\",\"string\"]".to_string(),
        "/$defs/ConsentConfig/properties/banner_title/type=[\"null\",\"string\"]".to_string(),
        "/$defs/ConsentConfig/properties/manage_label/type=[\"null\",\"string\"]".to_string(),
        "/$defs/ConsentConfig/properties/reject_label/type=[\"null\",\"string\"]".to_string(),
        "/$defs/ConsentConfig/properties/tools/type=\"array\"".to_string(),
        "/$defs/ConsentConfig/type=\"object\"".to_string(),
        "/$defs/ConsentTool/additionalProperties=false".to_string(),
        "/$defs/ConsentTool/properties/async_load/type=\"boolean\"".to_string(),
        "/$defs/ConsentTool/properties/defer/type=\"boolean\"".to_string(),
        "/$defs/ConsentTool/properties/id/pattern=\"^[a-z0-9][a-z0-9_-]{0,63}$\"".to_string(),
        "/$defs/ConsentTool/properties/id/type=\"string\"".to_string(),
        "/$defs/ConsentTool/properties/label/minLength=1".to_string(),
        "/$defs/ConsentTool/properties/label/type=\"string\"".to_string(),
        "/$defs/ConsentTool/properties/script_src/format=\"uri\"".to_string(),
        "/$defs/ConsentTool/properties/script_src/pattern=\"^https://[^\\\\s]+$\"".to_string(),
        "/$defs/ConsentTool/properties/script_src/type=\"string\"".to_string(),
        "/$defs/ConsentTool/required=[\"category\",\"id\",\"label\",\"script_src\"]".to_string(),
        "/$defs/ConsentTool/type=\"object\"".to_string(),
        "/properties/analytics/anyOf/1/type=\"null\"".to_string(),
        "/properties/analytics/anyOf[2 branches]".to_string(),
        "/properties/consent/anyOf/1/type=\"null\"".to_string(),
        "/properties/consent/anyOf[2 branches]".to_string(),
        "/$defs/AnnouncementBarConfig/additionalProperties=false".to_string(),
        "/$defs/AnnouncementBarConfig/properties/dismissible/type=\"boolean\"".to_string(),
        "/$defs/AnnouncementBarConfig/properties/id/type=\"string\"".to_string(),
        "/$defs/AnnouncementBarConfig/properties/link_href/type=[\"null\",\"string\"]".to_string(),
        "/$defs/AnnouncementBarConfig/properties/link_label/type=[\"null\",\"string\"]".to_string(),
        "/$defs/AnnouncementBarConfig/properties/text/type=\"string\"".to_string(),
        "/$defs/AnnouncementBarConfig/required=[\"id\",\"text\"]".to_string(),
        "/$defs/AnnouncementBarConfig/type=\"object\"".to_string(),
        "/$defs/AnnouncementPosition/enum=[\"bottom\",\"top\"]".to_string(),
        "/$defs/AnnouncementPosition/type=\"string\"".to_string(),
        "/$defs/PopupConfig/additionalProperties=false".to_string(),
        "/$defs/PopupConfig/properties/body/type=\"string\"".to_string(),
        "/$defs/PopupConfig/properties/cta_href/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PopupConfig/properties/cta_label/type=[\"null\",\"string\"]".to_string(),
        "/$defs/PopupConfig/properties/dismiss_label/type=\"string\"".to_string(),
        "/$defs/PopupConfig/properties/id/type=\"string\"".to_string(),
        "/$defs/PopupConfig/properties/title/type=\"string\"".to_string(),
        "/$defs/PopupConfig/properties/trigger_label/type=\"string\"".to_string(),
        "/$defs/PopupConfig/required=[\"body\",\"id\",\"title\"]".to_string(),
        "/$defs/PopupConfig/type=\"object\"".to_string(),
        "/$defs/SocialLink/additionalProperties=false".to_string(),
        "/$defs/SocialLink/properties/label/type=\"string\"".to_string(),
        "/$defs/SocialLink/properties/platform/type=\"string\"".to_string(),
        "/$defs/SocialLink/properties/url/type=\"string\"".to_string(),
        "/$defs/SocialLink/required=[\"label\",\"platform\",\"url\"]".to_string(),
        "/$defs/SocialLink/type=\"object\"".to_string(),
        "/properties/announcement/anyOf/1/type=\"null\"".to_string(),
        "/properties/announcement/anyOf[2 branches]".to_string(),
        "/properties/bookings/anyOf/1/type=\"null\"".to_string(),
        "/properties/bookings/anyOf[2 branches]".to_string(),
        "/properties/popup/anyOf/1/type=\"null\"".to_string(),
        "/properties/popup/anyOf[2 branches]".to_string(),
        "/properties/social_links/type=\"array\"".to_string(),
    ];
    for i in 0..6 {
        let node = format!("/$defs/Node/oneOf/{i}/properties");
        added.push(format!("{node}/type/type=\"string\""));
        added.push(format!("{node}/uid/pattern=\"^[a-z0-9][a-z0-9._-]{{0,63}}$\""));
        added.push(format!("{node}/uid/type=[\"null\",\"string\"]"));
    }
    for i in 0..2 {
        added.push(format!(
            "/$defs/RoutePattern/oneOf/{i}/properties/kind/type=\"string\""
        ));
    }
    added.sort();
    added
}

#[test]
fn every_legacy_constraint_is_present_in_the_generated_schema() {
    let old = constraint_inventory(&legacy());
    let new = constraint_inventory(&generated());
    let missing: Vec<&str> = old.difference(&new).map(String::as_str).collect();
    assert_eq!(
        missing, MISSING_FROM_GENERATED,
        "legacy constraints missing from the generated schema"
    );
    let added: Vec<String> = new.difference(&old).cloned().collect();
    assert_eq!(
        added,
        added_by_generated(),
        "generated schema has constraints the legacy schema did not"
    );
    assert!(old.len() > 25, "inventory too small: {}", old.len());
}

#[test]
fn uid_is_the_only_deliberate_difference() {
    let (old, new) = (legacy(), generated());
    let element = json!({ "type": "element", "tag": "p", "uid": "index.p" });
    let with_uid = |node: Value| with(&rich_base(), "/pages/0/body/0", Some(node));
    assert!(!ok(&old, &with_uid(element.clone())), "legacy rejects uid");
    assert!(
        ok(&new, &with_uid(element)),
        "generated accepts a valid uid"
    );
    let variants = [
        json!({ "type": "text", "value": "v", "uid": "a" }),
        json!({ "type": "slot_ref", "name": "n", "uid": "a" }),
        json!({ "type": "component_instance", "component": "card", "uid": "a" }),
        json!({ "type": "conditional", "expr": "x", "uid": "a" }),
        json!({ "type": "loop", "item_var": "i", "collection_expr": "c", "uid": "a" }),
    ];
    for node in variants {
        assert!(ok(&new, &with_uid(node.clone())), "{node}");
        for bad in ["", "A", "-a", "a b", "a/b", "é", &"a".repeat(65)] {
            let mut n = node.clone();
            n["uid"] = json!(bad);
            assert!(!ok(&new, &with_uid(n)), "uid {bad:?} must be rejected");
        }
        let mut n = node.clone();
        n["uid"] = json!(7);
        assert!(!ok(&new, &with_uid(n)), "non-string uid must be rejected");
    }
    // boundary: 64 characters is the longest valid uid
    let mut n = json!({ "type": "text", "value": "v" });
    n["uid"] = json!("a".repeat(64));
    assert!(ok(&new, &with_uid(n)));
    // uid is never required (legacy documents have none)
    assert!(ok(&new, &rich_base()));
}

/// `description` / `title` annotations of the legacy schema must survive
/// generation, at the same schema location.
#[test]
fn legacy_annotations_are_preserved() {
    fn annotations(v: &Value, at: &str, out: &mut Vec<(String, Value)>) {
        let Value::Object(m) = v else { return };
        for (k, c) in m {
            match (k.as_str(), c) {
                ("title" | "description", Value::String(_)) => {
                    out.push((format!("{at}/{k}"), c.clone()));
                }
                ("properties" | "$defs" | "patternProperties", Value::Object(named)) => {
                    for (n, sub) in named {
                        annotations(sub, &format!("{at}/{k}/{n}"), out);
                    }
                }
                ("items" | "additionalProperties" | "not" | "if" | "then" | "else", _) => {
                    annotations(c, &format!("{at}/{k}"), out);
                }
                ("oneOf" | "anyOf" | "allOf", Value::Array(branches)) => {
                    for (i, b) in branches.iter().enumerate() {
                        annotations(b, &format!("{at}/{k}/{i}"), out);
                    }
                }
                _ => {}
            }
        }
    }
    let (old, new) = (legacy(), generated());
    let mut found = Vec::new();
    annotations(&old, "", &mut found);
    assert!(!found.is_empty());
    for (ptr, text) in found {
        assert_eq!(new.pointer(&ptr), Some(&text), "annotation {ptr} changed");
    }
}

#[test]
fn collections_schema_validates_valid_documents_and_rejects_invalid_fixtures() {
    let schema = generated();
    let mut doc = rich_base();
    doc["collections"] = json!([
        {
            "uid": "col.blog",
            "id": "blog",
            "name": "Blog",
            "description": "Journal posts",
            "fields": [
                { "name": "author", "label": "Author", "kind": "text", "required": true },
                { "name": "tags", "label": "Tags", "kind": "string_list", "required": false }
            ],
            "routing": {
                "list_path": "/blog",
                "detail_pattern": "/blog/{slug}",
                "page_size": 10
            },
            "items": [
                {
                    "uid": "col.blog.hello",
                    "slug": "hello-world",
                    "title": "Hello World",
                    "summary": "Intro post",
                    "draft": false,
                    "fields": {
                        "author": "Alex Mercer",
                        "tags": ["news"]
                    }
                }
            ]
        }
    ]);
    assert!(ok(&schema, &doc), "valid collection document must pass");

    // Invalid collection fixtures must be rejected:
    let mut bad_id = doc.clone();
    bad_id["collections"][0]["id"] = json!("Invalid_Slug");
    assert!(!ok(&schema, &bad_id), "invalid collection id rejected");

    let mut empty_name = doc.clone();
    empty_name["collections"][0]["name"] = json!("");
    assert!(!ok(&schema, &empty_name), "empty collection name rejected");

    let mut bad_field_name = doc.clone();
    bad_field_name["collections"][0]["fields"][0]["name"] = json!("Bad-Field");
    assert!(!ok(&schema, &bad_field_name), "invalid field name rejected");

    let mut bad_field_kind = doc.clone();
    bad_field_kind["collections"][0]["fields"][0]["kind"] = json!("unknown_kind");
    assert!(!ok(&schema, &bad_field_kind), "unknown field kind rejected");

    let mut bad_page_size = doc.clone();
    bad_page_size["collections"][0]["routing"]["page_size"] = json!(0);
    assert!(!ok(&schema, &bad_page_size), "page_size 0 rejected");

    let mut over_page_size = doc.clone();
    over_page_size["collections"][0]["routing"]["page_size"] = json!(101);
    assert!(!ok(&schema, &over_page_size), "page_size 101 rejected");

    let mut bad_list_path = doc.clone();
    bad_list_path["collections"][0]["routing"]["list_path"] = json!("blog");
    assert!(!ok(&schema, &bad_list_path), "list_path without / rejected");

    let mut bad_item_slug = doc.clone();
    bad_item_slug["collections"][0]["items"][0]["slug"] = json!("Bad Slug");
    assert!(!ok(&schema, &bad_item_slug), "invalid item slug rejected");

    let mut empty_item_title = doc.clone();
    empty_item_title["collections"][0]["items"][0]["title"] = json!("");
    assert!(!ok(&schema, &empty_item_title), "empty item title rejected");

    let mut bad_col_uid = doc.clone();
    bad_col_uid["collections"][0]["uid"] = json!("Bad Uid");
    assert!(!ok(&schema, &bad_col_uid), "invalid collection uid rejected");

    let mut bad_item_uid = doc.clone();
    bad_item_uid["collections"][0]["items"][0]["uid"] = json!("-bad");
    assert!(!ok(&schema, &bad_item_uid), "invalid item uid rejected");
}
