//! Starter templates and export scaffolds for the `solo` CLI.

use std::collections::BTreeMap;

use serde_json::json;
#[cfg(test)]
use sws_ir::SiteDocument;
#[cfg(feature = "pack-hospitality")]
use sws_pack_hospitality::venue::{
    Address, Brand, ContrastConfig, ContrastPair as VenueContrastPair, DayHours, Fonts, HappyHour,
    Integrations, Menu, MenuItem, MenuSection, Nap, NewsletterConfig, SeoConfig, TurnstileConfig,
    VenueManifest, contrast_ratio,
};
use sws_security::headers::{API_CACHE_CONTROL, SECURITY_HEADERS};

/// Embedded domain-agnostic Cloudflare D1 schema emitted by `solo export`.
pub const MIGRATION_0001_INIT_SQL: &str =
    include_str!("../../sws-worker-site/migrations/0001_init.sql");

/// Build a minimal, accessible, domain-agnostic [`SiteDocument`] starter (used by unit tests).
#[cfg(test)]
#[must_use]
pub fn starter_site_document() -> SiteDocument {
    sws_compiler::starters::starter_document("starter").expect("built-in starter")
}

/// Build a fictional hospitality [`VenueManifest`] starter with `.example` domain and `555-01xx` phone.
#[cfg(feature = "pack-hospitality")]
#[must_use]
pub fn starter_hospitality_venue() -> VenueManifest {
    let mut hours = BTreeMap::new();
    for day in ["monday", "tuesday", "wednesday", "thursday", "friday"] {
        hours.insert(
            day.to_string(),
            DayHours {
                opens: Some("07:00".to_string()),
                closes: Some("19:00".to_string()),
                closed: None,
            },
        );
    }
    for day in ["saturday", "sunday"] {
        hours.insert(
            day.to_string(),
            DayHours {
                opens: Some("08:00".to_string()),
                closes: Some("18:00".to_string()),
                closed: None,
            },
        );
    }

    let mut palette = BTreeMap::new();
    palette.insert("background".to_string(), "#E9E2D2".to_string());
    palette.insert("text".to_string(), "#241207".to_string());
    palette.insert("surface".to_string(), "#F6F1E7".to_string());
    palette.insert("accent".to_string(), "#7A1F2B".to_string());
    palette.insert("accent_secondary".to_string(), "#2F5233".to_string());
    palette.insert("muted_text".to_string(), "#5C3A1E".to_string());
    palette.insert("on_accent".to_string(), "#F6F1E7".to_string());
    palette.insert("footer_background".to_string(), "#241207".to_string());
    palette.insert("footer_text".to_string(), "#E9E2D2".to_string());

    let pair_specs = [
        ("text", "background", "body text"),
        ("text", "surface", "body text on cards"),
        ("accent", "background", "links and headings"),
        ("accent", "surface", "prices and links on cards"),
        ("accent_secondary", "background", "dietary tags"),
        ("accent_secondary", "surface", "dietary tags on cards"),
        ("muted_text", "background", "secondary text"),
        ("muted_text", "surface", "item descriptions"),
        ("on_accent", "accent", "button text"),
        ("footer_text", "footer_background", "footer text and links"),
    ];
    let pairs = pair_specs
        .into_iter()
        .map(|(fg, bg, usage)| {
            let ratio = contrast_ratio(&palette[fg], &palette[bg]).unwrap_or(0.0);
            let rounded = (ratio * 100.0).round() / 100.0;
            VenueContrastPair {
                foreground: fg.to_string(),
                background: bg.to_string(),
                ratio: rounded,
                usage: Some(usage.to_string()),
            }
        })
        .collect();

    VenueManifest {
        schema: None,
        schema_version: 1,
        slug: "cedar-and-rye-demo".to_string(),
        name: "Cedar & Rye Café".to_string(),
        legal_disclaimer: Some("Fictional demonstration starter venue".to_string()),
        fictional: Some(true),
        tagline: Some("Neighborhood bakery and coffee bar.".to_string()),
        description: Some(
            "Cedar & Rye Café is a fictional neighborhood bakery and coffee bar starter manifest for Solo Website System."
                .to_string(),
        ),
        category_label: Some("Café & Bakery".to_string()),
        business_types: vec!["CafeOrCoffeeShop".to_string()],
        cuisine: vec!["Coffee".to_string(), "Pastries".to_string()],
        price_range: Some("$$".to_string()),
        locale: Some("en-US".to_string()),
        timezone: Some("America/New_York".to_string()),
        nap: Nap {
            name: "Cedar & Rye Café".to_string(),
            address: Address {
                street: "1200 Maplewood Lane".to_string(),
                locality: "Arlington".to_string(),
                region: "VA".to_string(),
                postal_code: "22201".to_string(),
                country: "US".to_string(),
            },
            phone: "+1-703-555-0188".to_string(),
            email: "hello@cedar-and-rye.example".to_string(),
            website: "https://cedar-and-rye.example".to_string(),
        },
        geo: None,
        hours,
        holiday_overrides: Vec::new(),
        booking_url: None,
        venue_accessibility: vec![
            "Step-free entrance from Maplewood Lane.".to_string(),
            "Accessible restroom on the main floor.".to_string(),
        ],
        brand: Brand {
            palette,
            contrast: ContrastConfig {
                wcag_target: Some(
                    "AA text 4.5:1 for every foreground/background pair actually rendered"
                        .to_string(),
                ),
                pairs,
            },
            fonts: Fonts {
                body: "system-ui, -apple-system, \"Segoe UI\", Roboto, sans-serif".to_string(),
                heading: Some("Georgia, \"Times New Roman\", serif".to_string()),
            },
        },
        modules: BTreeMap::new(),
        integrations: Integrations {
            toast: None,
            seating_policy: "walk_in_only".to_string(),
            opentable: None,
            resy: None,
            inkind: None,
            turnstile: Some(TurnstileConfig {
                site_key: "1x00000000000000000000AA".to_string(),
                test_key: Some(true),
            }),
            reservation_embed: None,
        },
        newsletter: Some(NewsletterConfig {
            enabled: true,
            blurb: Some("Occasional seasonal menu updates.".to_string()),
            consent_text: "Yes, email me Cedar & Rye Café updates. I can unsubscribe at any time."
                .to_string(),
            privacy_note: Some(
                "We never sell your email. Every message includes an unsubscribe link.".to_string(),
            ),
        }),
        scheduling: None,
        happy_hour: Some(HappyHour {
            days: vec![
                "monday".to_string(),
                "tuesday".to_string(),
                "wednesday".to_string(),
                "thursday".to_string(),
                "friday".to_string(),
            ],
            start: "15:00".to_string(),
            end: "18:00".to_string(),
            offers: vec![
                "$2 off pour-over flights".to_string(),
                "Half-price house pastries after 4pm".to_string(),
            ],
            notes: Some("Offers subject to availability.".to_string()),
        }),
        menu: Menu {
            name: "Daytime Menu".to_string(),
            currency: "USD".to_string(),
            sections: vec![
                MenuSection {
                    id: "coffee".to_string(),
                    name: "Coffee & Tea".to_string(),
                    description: None,
                    items: vec![
                        MenuItem {
                            name: "Espresso".to_string(),
                            description: Some("Double shot of our seasonal espresso roast.".to_string()),
                            price: Some("3.50".to_string()),
                            price_note: None,
                            contains_alcohol: Some(false),
                            dietary: vec!["vegan".to_string(), "gluten-free".to_string()],
                        },
                        MenuItem {
                            name: "Oat Latte".to_string(),
                            description: Some("Espresso with steamed oat milk.".to_string()),
                            price: Some("5.25".to_string()),
                            price_note: None,
                            contains_alcohol: Some(false),
                            dietary: vec!["vegan".to_string()],
                        },
                    ],
                },
                MenuSection {
                    id: "pastries".to_string(),
                    name: "Baked Goods".to_string(),
                    description: None,
                    items: vec![MenuItem {
                        name: "Rye Croissant".to_string(),
                        description: Some("Laminated with stone-ground rye flour.".to_string()),
                        price: Some("4.50".to_string()),
                        price_note: None,
                        contains_alcohol: Some(false),
                        dietary: vec!["vegetarian".to_string()],
                    }],
                },
            ],
        },
        checkout: None,
        seo: Some(SeoConfig {
            title: Some("Cedar & Rye Café — Fictional Starter Venue".to_string()),
            description: Some(
                "Fictional demonstration café starter manifest for Solo Website System."
                    .to_string(),
            ),
            routes: vec!["/".to_string()],
        }),
    }
}

/// Starter README.md for `solo init`.
#[must_use]
pub fn starter_readme(manifest_file: &str) -> String {
    format!(
        "# Solo Project\n\n\
         Starter manifest: `{manifest_file}`\n\n\
         ## Common commands\n\n\
         ```sh\n\
         solo check {manifest_file}\n\
         solo build {manifest_file} public\n\
         solo build {manifest_file} public --check\n\
         solo export {manifest_file} dist\n\
         ```\n"
    )
}

/// Example local `.dev.vars` template emitted by `solo export` (never commit `.dev.vars`).
pub const EXPORT_DEV_VARS_EXAMPLE: &str = "\
# Local-only secrets for `wrangler dev` (copy to .dev.vars; never commit .dev.vars).\n\
# Cloudflare Turnstile always-pass TEST secret for local development:\n\
TURNSTILE_SECRET_KEY=1x0000000000000000000000000000000AA\n\
# Local development only: allows the TEST dummy secret above. With DEV_MODE unset,\n\
# a TEST secret is rejected with 503 (fail closed) — production must replace the\n\
# TEST secret via `npx wrangler secret put TURNSTILE_SECRET_KEY` and must NOT set this.\n\
DEV_MODE=true\n";

/// Convert non-newsletter IR [`sws_ir::FormSchema`] entries into the
/// `FORM_SCHEMAS_JSON` var format consumed by `sws-worker-site` and exported Workers (#103).
#[must_use]
pub fn ir_forms_to_worker_schemas_json(
    forms: &BTreeMap<String, sws_ir::FormSchema>,
) -> Option<String> {
    let mut out = serde_json::Map::new();
    for (id, form) in forms {
        if sws_ir::is_newsletter_form(form) {
            continue;
        }
        let mut fields_json = Vec::with_capacity(form.fields.len());
        for f in &form.fields {
            let kind_val = match f.kind {
                sws_ir::FormFieldKind::Text => json!({
                    "text": {
                        "max_chars": f.max_chars.unwrap_or(200),
                        "multiline": false,
                    }
                }),
                sws_ir::FormFieldKind::Textarea => json!({
                    "text": {
                        "max_chars": f.max_chars.unwrap_or(4000),
                        "multiline": true,
                    }
                }),
                sws_ir::FormFieldKind::Email => json!("email"),
                sws_ir::FormFieldKind::Phone => json!({
                    "phone": {
                        "max_chars": f.max_chars.unwrap_or(32),
                    }
                }),
                sws_ir::FormFieldKind::Date => json!("date"),
                sws_ir::FormFieldKind::Integer => json!({
                    "integer": {
                        "min": f.min.unwrap_or(0),
                        "max": f.max.unwrap_or(1_000_000),
                    }
                }),
                sws_ir::FormFieldKind::Select => {
                    let opts: Vec<String> = f.options.iter().map(|o| o.value.clone()).collect();
                    json!({ "enum": opts })
                }
                sws_ir::FormFieldKind::Checkbox => json!("checkbox"),
                sws_ir::FormFieldKind::Hidden => json!({
                    "text": {
                        "max_chars": f.max_chars.unwrap_or(500),
                        "multiline": false,
                    }
                }),
                sws_ir::FormFieldKind::Route => json!({
                    "route": { "allowed": null }
                }),
            };
            fields_json.push(json!({
                "name": f.name,
                "required": f.required,
                "kind": kind_val,
            }));
        }
        out.insert(
            id.clone(),
            json!({
                "id": form.id,
                "turnstile_action": form.turnstile_action,
                "fields": fields_json,
            }),
        );
    }
    if out.is_empty() {
        None
    } else {
        serde_json::to_string(&serde_json::Value::Object(out)).ok()
    }
}

/// Render a Cloudflare Workers `wrangler.jsonc` configuration for `solo export`.
#[allow(dead_code)]
#[must_use]
pub fn render_export_wrangler_jsonc(slug: &str, base_url: &str) -> String {
    render_export_wrangler_jsonc_with_forms(slug, base_url, None)
}

/// Render a Cloudflare Workers `wrangler.jsonc` configuration for `solo export`,
/// embedding custom `FORM_SCHEMAS_JSON` when non-newsletter IR forms are present (#103).
#[must_use]
pub fn render_export_wrangler_jsonc_with_forms(
    slug: &str,
    base_url: &str,
    form_schemas_json: Option<&str>,
) -> String {
    let worker_name = sanitize_worker_name(slug);
    let host = extract_host(base_url).unwrap_or("site.example");
    let mut vars = serde_json::Map::new();
    vars.insert("BUILD_VERSION".into(), json!("0.1.0"));
    vars.insert(
        "TURNSTILE_SITE_KEY".into(),
        json!("1x00000000000000000000AA"),
    );
    vars.insert("RESEND_FROM".into(), json!(format!("noreply@{host}")));
    vars.insert("FORM_TO".into(), json!(format!("hello@{host}")));
    vars.insert("INQUIRY_TO".into(), json!(format!("hello@{host}")));
    if let Some(schemas_json) = form_schemas_json {
        vars.insert("FORM_SCHEMAS_JSON".into(), json!(schemas_json));
    }
    let config = json!({
        "name": worker_name,
        "main": "build/index.js",
        "compatibility_date": "2026-11-01",
        "workers_dev": true,
        "build": {
            "command": "worker-build --release",
            "watch_dir": "src"
        },
        "assets": {
            "directory": "./public",
            "binding": "ASSETS",
            "run_worker_first": ["/api/*"],
            "not_found_handling": "404-page",
            "html_handling": "auto-trailing-slash"
        },
        "d1_databases": [
            {
                "binding": "DB",
                "database_name": format!("{worker_name}-db"),
                "migrations_dir": "migrations",
                "database_id": "00000000-0000-0000-0000-000000000000"
            }
        ],
        "vars": vars,
        "observability": {
            "enabled": true
        }
    });
    let pretty = serde_json::to_string_pretty(&config).unwrap_or_else(|_| "{}".to_string());
    format!(
        "// Cloudflare Workers + Static Assets + D1 export generated by `solo export`.\n\
         // Requires: `cargo install worker-build@^0.9 --locked` (Rust wasm32-unknown-unknown target).\n\
         // Replace `database_id` and `TURNSTILE_SITE_KEY` before production deploy.\n\
         // Optional defense-in-depth: add `ALLOWED_HOSTNAMES` to `vars` as a comma-separated\n\
         // list of the exact hostnames siteverify should accept (e.g. \"www.example.com\").\n\
         // Leave it unset locally — `wrangler dev` reports 127.0.0.1:8787 and would fail the check.\n\
         {pretty}\n"
    )
}

/// Render a standalone Rust Cloudflare Worker `Cargo.toml` for `solo export`.
#[must_use]
pub fn render_export_cargo_toml(slug: &str) -> String {
    let pkg_name = sanitize_worker_name(slug);
    format!(
        r#"[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"
license = "MIT OR Apache-2.0"
publish = false

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
serde_json = "1"

[target.'cfg(target_arch = "wasm32")'.dependencies]
worker = {{ version = "0.9", features = ["d1"] }}
console_error_panic_hook = {{ version = "0.1", optional = true }}

[features]
default = ["console_error_panic_hook"]

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = "debuginfo"
panic = "abort"
"#
    )
}

/// Render a static-assets-only `wrangler.jsonc` (`#191`) for form-free sites or
/// `solo export --static` without Cargo, `worker-build`, or D1 migrations.
#[must_use]
pub fn render_export_static_wrangler_jsonc(slug: &str) -> String {
    let worker_name = sanitize_worker_name(slug);
    let config = json!({
        "name": worker_name,
        "compatibility_date": "2026-11-01",
        "workers_dev": true,
        "assets": {
            "directory": "./public",
            "not_found_handling": "404-page",
            "html_handling": "auto-trailing-slash"
        }
    });
    let pretty = serde_json::to_string_pretty(&config).unwrap_or_else(|_| "{}".to_string());
    format!(
        "// Cloudflare Workers Static Assets export generated by `solo export --static`.\n\
         // No Rust Worker, worker-build, or D1 database required.\n\
         {pretty}\n"
    )
}

/// Render a static-only exported project `README.md` (`#191`).
#[must_use]
pub fn render_export_static_readme(slug: &str) -> String {
    let worker_name = sanitize_worker_name(slug);
    format!(
        "# {worker_name}\n\n\
         Static Cloudflare Workers Assets export generated by `solo export --static`.\n\n\
         ## Verification & deploy\n\n\
         ```sh\n\
         solo check site.ir.json --headers-file public/_headers\n\
         solo build site.ir.json public --check\n\
         npx wrangler deploy\n\
         ```\n"
    )
}

/// Render default `.gitignore` for `solo init --hooks` / `solo export --hooks` (`#191`).
#[must_use]
pub fn render_scaffold_gitignore() -> String {
    "\
target/
build/
node_modules/
.wrangler/
.dev.vars
*.env
.env
.env.*
!.env.example
.solo-assets/
"
    .to_string()
}

/// Render opt-in `.githooks/pre-commit` script (`#191`).
/// Non-interactive: never blocks waiting on standard input.
#[must_use]
pub fn render_scaffold_pre_commit_hook(manifest_file: &str) -> String {
    format!(
        "#!/bin/sh\n\
set -eu\n\
\n\
# Opt-in Solo pre-commit validation (never blocks on stdin).\n\
MANIFEST=\"{manifest_file}\"\n\
if [ ! -f \"$MANIFEST\" ]; then\n\
  echo \"solo pre-commit: manifest '$MANIFEST' not found; skipping.\" >&2\n\
  exit 0\n\
fi\n\
\n\
if ! command -v solo >/dev/null 2>&1; then\n\
  echo \"solo pre-commit: 'solo' CLI not found on PATH; install solo before committing.\" >&2\n\
  exit 1\n\
fi\n\
\n\
TMP_PUBLIC=$(mktemp -d)\n\
trap 'rm -rf \"$TMP_PUBLIC\"' EXIT\n\
\n\
solo build \"$MANIFEST\" \"$TMP_PUBLIC\"\n\
solo check \"$MANIFEST\" --headers-file \"$TMP_PUBLIC/_headers\"\n\
\n\
if [ -d public ]; then\n\
  solo build \"$MANIFEST\" public --check\n\
fi\n"
    )
}

/// Render opt-in `.github/workflows/deploy.yml` (`#191`).
/// Emits local CI config only — zero GitHub API write credentials, PRs, or dispatch.
#[must_use]
pub fn render_scaffold_github_deploy_workflow(
    manifest_file: &str,
    solo_version: &str,
    static_only: bool,
) -> String {
    let deploy_step = if static_only {
        "\
      - uses: actions/setup-node@v4
        if: steps.cf.outputs.enabled == 'true'
        with:
          node-version: 22
      - name: Deploy static assets with Wrangler
        if: steps.cf.outputs.enabled == 'true'
        env:
          CLOUDFLARE_API_TOKEN: ${{ secrets.CLOUDFLARE_API_TOKEN }}
        run: npx --yes wrangler@^4 deploy"
    } else {
        "\
      - uses: dtolnay/rust-toolchain@master
        if: steps.cf.outputs.enabled == 'true'
        with:
          toolchain: 1.100.0
          targets: wasm32-unknown-unknown
      - name: Install worker-build
        if: steps.cf.outputs.enabled == 'true'
        run: cargo install worker-build@0.9.0 --locked
      - uses: actions/setup-node@v4
        if: steps.cf.outputs.enabled == 'true'
        with:
          node-version: 22
      - name: Deploy Cloudflare Worker + Static Assets
        if: steps.cf.outputs.enabled == 'true'
        env:
          CLOUDFLARE_API_TOKEN: ${{ secrets.CLOUDFLARE_API_TOKEN }}
        run: npx --yes wrangler@^4 deploy"
    };

    format!(
        "\
# Generated by `solo` (--ci github).
# Validates every pull request and push with the pinned, SHA-256-verified `solo` CLI.
# Deploy runs only when CLOUDFLARE_API_TOKEN is configured.
# To restrict deploys strictly to release tags (refs/tags/v*), remove the
# `github.ref == 'refs/heads/main'` clause in the `deploy` job `if:` expression.
name: solo-site-ci

on:
  pull_request:
  push:
    branches: [main]
    tags: ['v*']

permissions:
  contents: read

jobs:
  verify:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Download pinned SHA-256-verified solo CLI
        env:
          SOLO_TAG: v{solo_version}
          SOLO_TARGET: x86_64-unknown-linux-gnu
        run: |
          set -eu
          mkdir -p \"$HOME/.local/bin\"
          BASE_URL=\"https://github.com/jcusoftware/solo/releases/download/$SOLO_TAG\"
          ARCHIVE=\"solo-$SOLO_TAG-$SOLO_TARGET.tar.gz\"
          curl -fsSL \"$BASE_URL/$ARCHIVE\" -o \"$ARCHIVE\"
          curl -fsSL \"$BASE_URL/SHA256SUMS.txt\" -o SHA256SUMS.txt
          sha256sum --ignore-missing -c SHA256SUMS.txt
          tar -xzf \"$ARCHIVE\" -C \"$HOME/.local/bin\"
          rm -f \"$ARCHIVE\" SHA256SUMS.txt
          echo \"$HOME/.local/bin\" >> \"$GITHUB_PATH\"
      - name: Build & verify manifest + headers
        run: |
          set -eu
          TMP_PUBLIC=$(mktemp -d)
          solo build {manifest_file} \"$TMP_PUBLIC\"
          solo check {manifest_file} --headers-file \"$TMP_PUBLIC/_headers\"
          if [ -d public ]; then
            solo build {manifest_file} public --check
          fi
          rm -rf \"$TMP_PUBLIC\"

  deploy:
    needs: verify
    if: github.event_name == 'push' && (github.ref == 'refs/heads/main' || startsWith(github.ref, 'refs/tags/v'))
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Check Cloudflare deploy credentials (fail-closed if unset)
        id: cf
        env:
          CLOUDFLARE_API_TOKEN: ${{{{ secrets.CLOUDFLARE_API_TOKEN }}}}
        run: |
          if [ -z \"${{CLOUDFLARE_API_TOKEN:-}}\" ]; then
            echo \"::warning::CLOUDFLARE_API_TOKEN is not set; skipping Cloudflare deploy.\"
            echo \"enabled=false\" >> \"$GITHUB_OUTPUT\"
            exit 0
          fi
          echo \"enabled=true\" >> \"$GITHUB_OUTPUT\"
{deploy_step}
"
    )
}

/// Render an exported project `README.md` with build, D1 migration, and deploy instructions.
#[must_use]
pub fn render_export_readme(slug: &str) -> String {
    let worker_name = sanitize_worker_name(slug);
    format!(
        "# {worker_name}\n\n\
         Standalone Rust Cloudflare Worker + Static Assets + D1 bundle exported by `solo export`.\n\n\
         ## Local development\n\n\
         ```sh\n\
         rustup target add wasm32-unknown-unknown\n\
         cargo install worker-build@^0.9 --locked\n\
         cp .dev.vars.example .dev.vars\n\
         npx wrangler d1 migrations apply DB --local\n\
         npx wrangler dev --port 8787\n\
         ```\n\n\
         ## Production deploy\n\n\
         1. Run `npx wrangler d1 create {worker_name}-db` and place the returned `database_id` into `wrangler.jsonc`.\n\
         2. Set your Turnstile secret (`npx wrangler secret put TURNSTILE_SECRET_KEY`) and replace `TURNSTILE_SITE_KEY` in `wrangler.jsonc`.\n\
         3. Apply remote migrations (`npx wrangler d1 migrations apply DB --remote`) and run `npx wrangler deploy`.\n"
    )
}

fn escape_rust_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out
}

/// Render a self-contained `src/lib.rs` Cloudflare Worker enforcing dual security headers,
/// bounded form/newsletter validation, Turnstile verification, and D1 persistence.
#[must_use]
pub fn render_export_worker_lib() -> String {
    let mut headers_entries = String::new();
    for (name, value) in SECURITY_HEADERS {
        headers_entries.push_str(&format!(
            "    (\"{}\", \"{}\"),\n",
            escape_rust_str(name),
            escape_rust_str(value),
        ));
    }

    format!(
        r#"//! Standalone Cloudflare Worker + Static Assets entrypoint generated by `solo export`.
//! Keeps pure routing, validation, and header logic host-testable (`cargo test`).

use std::collections::BTreeMap;

use serde_json::{{Value, json}};

pub const API_CACHE_CONTROL: &str = "{API_CACHE_CONTROL}";
pub const MAX_BODY_BYTES: usize = 16 * 1024;
pub const MAX_TURNSTILE_TOKEN: usize = 2048;
pub const HONEYPOT_FIELD: &str = "website";
pub const TURNSTILE_FIELD: &str = "cf-turnstile-response";

pub const SECURITY_HEADERS: &[(&str, &str)] = &[
{headers_entries}];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {{
    Health,
    HealthHead,
    FormSubmit(String),
    InquireCompat,
    Newsletter,
    MethodNotAllowed(&'static str),
    NotFound,
    Asset,
}}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaType {{
    Json,
    FormUrlEncoded,
}}

#[must_use]
pub fn is_valid_form_id(id: &str) -> bool {{
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9')
        && bytes[1..]
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}}

#[must_use]
pub fn route(method: &str, path: &str) -> Route {{
    let m = method.to_ascii_uppercase();
    match path {{
        "/api/health" => match m.as_str() {{
            "GET" => Route::Health,
            "HEAD" => Route::HealthHead,
            _ => Route::MethodNotAllowed("GET, HEAD"),
        }},
        "/api/inquire" => match m.as_str() {{
            "POST" => Route::InquireCompat,
            _ => Route::MethodNotAllowed("POST"),
        }},
        "/api/newsletter" => match m.as_str() {{
            "POST" => Route::Newsletter,
            _ => Route::MethodNotAllowed("POST"),
        }},
        p if p.starts_with("/api/forms/") => {{
            let id = &p["/api/forms/".len()..];
            if is_valid_form_id(id) {{
                match m.as_str() {{
                    "POST" => Route::FormSubmit(id.to_string()),
                    _ => Route::MethodNotAllowed("POST"),
                }}
            }} else {{
                Route::NotFound
            }}
        }}
        p if p == "/api" || p.starts_with("/api/") => Route::NotFound,
        _ => Route::Asset,
    }}
}}

#[must_use]
pub fn health_body(version: &str) -> Value {{
    json!({{
        "status": "ok",
        "service": env!("CARGO_PKG_NAME"),
        "version": version,
    }})
}}

#[must_use]
pub fn has_disallowed_control(s: &str, allow_newlines: bool) -> bool {{
    s.chars()
        .any(|c| c.is_control() && !(allow_newlines && matches!(c, '\n' | '\r' | '\t')))
}}

#[must_use]
pub fn is_valid_email(raw: &str) -> bool {{
    let email = raw.trim();
    if email.len() < 3 || email.len() > 254 {{
        return false;
    }}
    let Some((local, domain)) = email.split_once('@') else {{
        return false;
    }};
    if local.is_empty() || local.len() > 64 || domain.contains('@') {{
        return false;
    }}
    let local_ok = local.bytes().all(|b| {{
        b.is_ascii_alphanumeric() || b"!#$%&'*+/=?^_`{{|}}~.-".contains(&b)
    }}) && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..");
    let labels: Vec<&str> = domain.split('.').collect();
    let tld_ok = labels
        .last()
        .is_some_and(|tld| tld.len() >= 2 && tld.bytes().any(|b| b.is_ascii_alphabetic()));
    let domain_ok = labels.len() >= 2
        && tld_ok
        && labels.iter().all(|l| {{
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }});
    local_ok && domain_ok
}}

#[must_use]
pub fn is_valid_route(raw: &str) -> bool {{
    let route = raw.trim();
    route.starts_with('/')
        && route.len() <= 200
        && !route.contains("//")
        && !route.split('/').any(|seg| seg == "..")
        && route
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
}}

#[must_use]
pub fn is_turnstile_test_secret(secret: &str) -> bool {{
    matches!(
        secret.trim(),
        "1x0000000000000000000000000000000AA"
            | "2x0000000000000000000000000000000AA"
            | "3x0000000000000000000000000000000AA"
    )
}}

#[must_use]
pub fn is_valid_phone(raw: &str) -> bool {{
    let p = raw.trim();
    if p.is_empty() || p.len() > 32 {{
        return false;
    }}
    let mut digits = 0usize;
    for b in p.bytes() {{
        if b.is_ascii_digit() {{
            digits += 1;
        }} else if !matches!(b, b' ' | b'+' | b'-' | b'(' | b')' | b'.' | b'x' | b'X') {{
            return false;
        }}
    }}
    digits >= 7
}}

#[must_use]
pub fn is_valid_date(raw: &str) -> bool {{
    let b = raw.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {{
        return false;
    }}
    let Ok(year) = raw[0..4].parse::<u32>() else {{
        return false;
    }};
    let Ok(month) = raw[5..7].parse::<u32>() else {{
        return false;
    }};
    let Ok(day) = raw[8..10].parse::<u32>() else {{
        return false;
    }};
    if !(1900..=2100).contains(&year) || !(1..=12).contains(&month) || day == 0 {{
        return false;
    }}
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let max_day = match month {{
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    }};
    day <= max_day
}}

#[must_use]
pub fn parse_content_type(content_type: Option<&str>) -> Option<MediaType> {{
    let mut parts = content_type?.split(';');
    let mime = parts.next()?.trim().to_ascii_lowercase();
    for param in parts {{
        if let Some((k, v)) = param.split_once('=')
            && k.trim().eq_ignore_ascii_case("charset")
        {{
            let cs = v.trim().trim_matches('"').trim_matches('\'');
            if !cs.eq_ignore_ascii_case("utf-8") && !cs.eq_ignore_ascii_case("utf8") {{
                return None;
            }}
        }}
    }}
    match mime.as_str() {{
        "application/json" => Some(MediaType::Json),
        "application/x-www-form-urlencoded" => Some(MediaType::FormUrlEncoded),
        _ => None,
    }}
}}

pub fn parse_fields(content_type: Option<&str>, body: &[u8]) -> Result<BTreeMap<String, String>, &'static str> {{
    let media_type = parse_content_type(content_type).ok_or("unsupported_media_type")?;
    if body.len() > MAX_BODY_BYTES {{
        return Err("payload_too_large");
    }}
    let text = std::str::from_utf8(body).map_err(|_| "malformed_body")?;
    let mut out = BTreeMap::new();
    match media_type {{
        MediaType::Json => {{
            let val: Value = serde_json::from_str(text).map_err(|_| "malformed_body")?;
            let obj = val.as_object().ok_or("malformed_body")?;
            for (k, v) in obj {{
                let s = match v {{
                    Value::Null => continue,
                    Value::String(s) => s.clone(),
                    Value::Bool(b) => b.to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => return Err("malformed_body"),
                }};
                out.insert(k.clone(), s);
            }}
            Ok(out)
        }}
        MediaType::FormUrlEncoded => {{
            for pair in text.split('&') {{
                if pair.is_empty() {{
                    continue;
                }}
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                out.insert(decode_form_component(k)?, decode_form_component(v)?);
            }}
            Ok(out)
        }}
    }}
}}

#[must_use]
pub fn form_encode(pairs: &[(&str, &str)]) -> String {{
    let mut out = String::new();
    for (i, (k, v)) in pairs.iter().enumerate() {{
        if i > 0 {{
            out.push('&');
        }}
        for (j, part) in [k, v].iter().enumerate() {{
            if j == 1 {{
                out.push('=');
            }}
            for b in part.bytes() {{
                match b {{
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {{
                        out.push(b as char);
                    }}
                    _ => out.push_str(&format!("%{{b:02X}}")),
                }}
            }}
        }}
    }}
    out
}}

#[must_use]
pub fn is_explicit_consent(raw: Option<&str>) -> bool {{
    raw.map(|s| s.trim().to_ascii_lowercase())
        .is_some_and(|s| matches!(s.as_str(), "true" | "yes" | "on" | "1"))
}}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportFieldKind {{
    Text {{ max_chars: usize, multiline: bool }},
    Email,
    Phone {{ max_chars: usize }},
    Date,
    Integer {{ min: i64, max: i64 }},
    Enum(Vec<String>),
    Checkbox,
    Route {{ allowed: Option<Vec<String>> }},
}}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFieldRule {{
    pub name: String,
    pub required: bool,
    pub kind: ExportFieldKind,
}}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFormSchema {{
    pub id: String,
    pub turnstile_action: String,
    pub fields: Vec<ExportFieldRule>,
}}

#[must_use]
pub fn default_form_schemas() -> BTreeMap<String, ExportFormSchema> {{
    let mut schemas = BTreeMap::new();
    schemas.insert(
        "contact".to_string(),
        ExportFormSchema {{
            id: "contact".to_string(),
            turnstile_action: "contact".to_string(),
            fields: vec![
                ExportFieldRule {{
                    name: "name".to_string(),
                    required: true,
                    kind: ExportFieldKind::Text {{ max_chars: 100, multiline: false }},
                }},
                ExportFieldRule {{
                    name: "email".to_string(),
                    required: true,
                    kind: ExportFieldKind::Email,
                }},
                ExportFieldRule {{
                    name: "phone".to_string(),
                    required: false,
                    kind: ExportFieldKind::Phone {{ max_chars: 32 }},
                }},
                ExportFieldRule {{
                    name: "message".to_string(),
                    required: true,
                    kind: ExportFieldKind::Text {{ max_chars: 4000, multiline: true }},
                }},
                ExportFieldRule {{
                    name: "source_route".to_string(),
                    required: false,
                    kind: ExportFieldKind::Route {{ allowed: None }},
                }},
            ],
        }},
    );
    schemas.insert(
        "inquire".to_string(),
        ExportFormSchema {{
            id: "inquire".to_string(),
            turnstile_action: "inquire".to_string(),
            fields: vec![
                ExportFieldRule {{
                    name: "kind".to_string(),
                    required: true,
                    kind: ExportFieldKind::Enum(vec!["private_event".to_string(), "contact".to_string()]),
                }},
                ExportFieldRule {{
                    name: "name".to_string(),
                    required: true,
                    kind: ExportFieldKind::Text {{ max_chars: 100, multiline: false }},
                }},
                ExportFieldRule {{
                    name: "email".to_string(),
                    required: true,
                    kind: ExportFieldKind::Email,
                }},
                ExportFieldRule {{
                    name: "phone".to_string(),
                    required: false,
                    kind: ExportFieldKind::Phone {{ max_chars: 32 }},
                }},
                ExportFieldRule {{
                    name: "event_date".to_string(),
                    required: false,
                    kind: ExportFieldKind::Date,
                }},
                ExportFieldRule {{
                    name: "guest_count".to_string(),
                    required: false,
                    kind: ExportFieldKind::Integer {{ min: 1, max: 1000 }},
                }},
                ExportFieldRule {{
                    name: "message".to_string(),
                    required: true,
                    kind: ExportFieldKind::Text {{ max_chars: 4000, multiline: true }},
                }},
                ExportFieldRule {{
                    name: "source_route".to_string(),
                    required: false,
                    kind: ExportFieldKind::Route {{ allowed: None }},
                }},
            ],
        }},
    );
    schemas
}}

fn parse_field_kind(val: &Value) -> Option<ExportFieldKind> {{
    if let Some(s) = val.as_str() {{
        return match s {{
            "email" => Some(ExportFieldKind::Email),
            "date" => Some(ExportFieldKind::Date),
            "checkbox" => Some(ExportFieldKind::Checkbox),
            _ => None,
        }};
    }}
    let obj = val.as_object()?;
    if let Some(t) = obj.get("text").and_then(Value::as_object) {{
        let max_chars = t.get("max_chars").and_then(Value::as_u64)? as usize;
        let multiline = t.get("multiline").and_then(Value::as_bool).unwrap_or(false);
        return Some(ExportFieldKind::Text {{ max_chars, multiline }});
    }}
    if let Some(p) = obj.get("phone").and_then(Value::as_object) {{
        let max_chars = p.get("max_chars").and_then(Value::as_u64)? as usize;
        return Some(ExportFieldKind::Phone {{ max_chars }});
    }}
    if let Some(i) = obj.get("integer").and_then(Value::as_object) {{
        let min = i.get("min").and_then(Value::as_i64)?;
        let max = i.get("max").and_then(Value::as_i64)?;
        return Some(ExportFieldKind::Integer {{ min, max }});
    }}
    if let Some(arr) = obj.get("enum").and_then(Value::as_array) {{
        let mut opts = Vec::with_capacity(arr.len());
        for item in arr {{
            opts.push(item.as_str()?.to_string());
        }}
        return Some(ExportFieldKind::Enum(opts));
    }}
    if let Some(r) = obj.get("route").and_then(Value::as_object) {{
        let allowed = match r.get("allowed") {{
            Some(Value::Array(arr)) => {{
                let mut list = Vec::with_capacity(arr.len());
                for item in arr {{
                    list.push(item.as_str()?.to_string());
                }}
                Some(list)
            }}
            _ => None,
        }};
        return Some(ExportFieldKind::Route {{ allowed }});
    }}
    None
}}

#[must_use]
pub fn load_form_schemas(json_override: Option<&str>) -> BTreeMap<String, ExportFormSchema> {{
    let mut schemas = default_form_schemas();
    let Some(raw) = json_override.map(str::trim).filter(|s| !s.is_empty()) else {{
        return schemas;
    }};
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {{
        return schemas;
    }};
    for (key, val) in map {{
        if !is_valid_form_id(&key) {{
            continue;
        }}
        let Some(obj) = val.as_object() else {{
            continue;
        }};
        let id = obj.get("id").and_then(Value::as_str).unwrap_or("");
        let resolved_id = if id.is_empty() {{ key.as_str() }} else if id == key {{ id }} else {{ continue }};
        let turnstile_action = obj
            .get("turnstile_action")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(resolved_id)
            .to_string();
        let Some(fields_arr) = obj.get("fields").and_then(Value::as_array) else {{
            continue;
        }};
        let mut rules = Vec::with_capacity(fields_arr.len());
        let mut ok = true;
        for fval in fields_arr {{
            let Some(fobj) = fval.as_object() else {{ ok = false; break; }};
            let Some(name) = fobj.get("name").and_then(Value::as_str) else {{ ok = false; break; }};
            let required = fobj.get("required").and_then(Value::as_bool).unwrap_or(false);
            let Some(kind) = fobj.get("kind").and_then(parse_field_kind) else {{ ok = false; break; }};
            rules.push(ExportFieldRule {{
                name: name.to_string(),
                required,
                kind,
            }});
        }}
        if ok {{
            schemas.insert(
                key.clone(),
                ExportFormSchema {{
                    id: resolved_id.to_string(),
                    turnstile_action,
                    fields: rules,
                }},
            );
        }}
    }}
    schemas
}}

pub fn get_trimmed<'a>(fields: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {{
    fields.get(key).map(|s| s.trim()).filter(|s| !s.is_empty())
}}

pub fn validate_form_submission(
    schema: &ExportFormSchema,
    fields: &BTreeMap<String, String>,
) -> Result<(String, serde_json::Map<String, Value>), (&'static str, serde_json::Map<String, Value>)> {{
    if get_trimmed(fields, HONEYPOT_FIELD).is_some() {{
        return Err(("submission_rejected", serde_json::Map::new()));
    }}

    let mut errs = serde_json::Map::new();
    let mut values = serde_json::Map::new();
    let mut source_route: Option<String> = None;

    for rule in &schema.fields {{
        match &rule.kind {{
            ExportFieldKind::Text {{ max_chars, multiline }} => match get_trimmed(fields, &rule.name) {{
                None => {{
                    if rule.required {{
                        errs.insert(rule.name.clone(), json!("required"));
                    }}
                }}
                Some(v) if v.chars().count() > *max_chars => {{
                    errs.insert(rule.name.clone(), json!("too_long"));
                }}
                Some(v) if has_disallowed_control(v, *multiline) => {{
                    errs.insert(rule.name.clone(), json!("invalid_characters"));
                }}
                Some(v) => {{
                    values.insert(rule.name.clone(), json!(v));
                }}
            }},
            ExportFieldKind::Email => match get_trimmed(fields, &rule.name) {{
                None => {{
                    if rule.required {{
                        errs.insert(rule.name.clone(), json!("required"));
                    }}
                }}
                Some(e) if !is_valid_email(e) => {{
                    errs.insert(rule.name.clone(), json!("invalid"));
                }}
                Some(e) => {{
                    values.insert(rule.name.clone(), json!(e.to_ascii_lowercase()));
                }}
            }},
            ExportFieldKind::Phone {{ max_chars }} => match get_trimmed(fields, &rule.name) {{
                None => {{
                    if rule.required {{
                        errs.insert(rule.name.clone(), json!("required"));
                    }}
                }}
                Some(p) if p.chars().count() > *max_chars => {{
                    errs.insert(rule.name.clone(), json!("too_long"));
                }}
                Some(p) if !is_valid_phone(p) => {{
                    errs.insert(rule.name.clone(), json!("invalid"));
                }}
                Some(p) => {{
                    values.insert(rule.name.clone(), json!(p));
                }}
            }},
            ExportFieldKind::Date => match get_trimmed(fields, &rule.name) {{
                None => {{
                    if rule.required {{
                        errs.insert(rule.name.clone(), json!("required"));
                    }}
                }}
                Some(d) if d.chars().count() > 10 => {{
                    errs.insert(rule.name.clone(), json!("too_long"));
                }}
                Some(d) if !is_valid_date(d) => {{
                    errs.insert(rule.name.clone(), json!("invalid"));
                }}
                Some(d) => {{
                    values.insert(rule.name.clone(), json!(d));
                }}
            }},
            ExportFieldKind::Integer {{ min, max }} => match get_trimmed(fields, &rule.name) {{
                None => {{
                    if rule.required {{
                        errs.insert(rule.name.clone(), json!("required"));
                    }}
                }}
                Some(raw) => match raw.parse::<i64>() {{
                    Ok(n) if (*min..=*max).contains(&n) => {{
                        values.insert(rule.name.clone(), json!(n));
                    }}
                    _ => {{
                        errs.insert(rule.name.clone(), json!("invalid"));
                    }}
                }},
            }},
            ExportFieldKind::Enum(allowed) => match get_trimmed(fields, &rule.name) {{
                None => {{
                    if rule.required {{
                        errs.insert(rule.name.clone(), json!("required"));
                    }}
                }}
                Some(v) if allowed.iter().any(|a| a == v) => {{
                    values.insert(rule.name.clone(), json!(v));
                }}
                Some(_) => {{
                    errs.insert(rule.name.clone(), json!("invalid"));
                }}
            }},
            ExportFieldKind::Checkbox => {{
                let raw = get_trimmed(fields, &rule.name);
                if is_explicit_consent(raw) {{
                    values.insert(rule.name.clone(), json!(true));
                }} else if rule.required {{
                    errs.insert(rule.name.clone(), json!("required"));
                }} else if raw.is_some() {{
                    values.insert(rule.name.clone(), json!(false));
                }}
            }}
            ExportFieldKind::Route {{ allowed }} => match get_trimmed(fields, &rule.name) {{
                None => {{
                    if rule.required {{
                        errs.insert(rule.name.clone(), json!("required"));
                    }}
                }}
                Some(r) => {{
                    let ok = is_valid_route(r)
                        && allowed.as_ref().is_none_or(|list| list.iter().any(|a| a == r));
                    if ok {{
                        if rule.name == "source_route" {{
                            source_route = Some(r.to_string());
                        }}
                        values.insert(rule.name.clone(), json!(r));
                    }} else {{
                        errs.insert(rule.name.clone(), json!("invalid"));
                    }}
                }}
            }},
        }}
    }}

    if let Some(tok) = get_trimmed(fields, TURNSTILE_FIELD)
        && tok.len() > MAX_TURNSTILE_TOKEN
    {{
        errs.insert(TURNSTILE_FIELD.to_string(), json!("too_long"));
    }}

    if !errs.is_empty() {{
        return Err(("validation_failed", errs));
    }}

    let resolved_route = source_route.unwrap_or_else(|| {{
        get_trimmed(fields, "source_route")
            .filter(|r| is_valid_route(r))
            .map(str::to_string)
            .unwrap_or_else(|| "/".to_string())
    }});
    Ok((resolved_route, values))
}}

#[must_use]
pub fn iso8601_utc(millis: u64) -> String {{
    let secs = millis / 1000;
    let ms = millis % 1000;
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 {{ mp + 3 }} else {{ mp - 9 }};
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{{y:04}}-{{m:02}}-{{d:02}}T{{:02}}:{{:02}}:{{:02}}.{{ms:03}}Z",
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    )
}}

fn decode_form_component(raw: &str) -> Result<String, &'static str> {{
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {{
        match bytes[i] {{
            b'+' => {{
                decoded.push(b' ');
                i += 1;
            }}
            b'%' => {{
                if i + 2 >= bytes.len() {{
                    return Err("malformed_body");
                }}
                let hi = (bytes[i + 1] as char).to_digit(16).ok_or("malformed_body")? as u8;
                let lo = (bytes[i + 2] as char).to_digit(16).ok_or("malformed_body")? as u8;
                decoded.push((hi << 4) | lo);
                i += 3;
            }}
            b => {{
                decoded.push(b);
                i += 1;
            }}
        }}
    }}
    String::from_utf8(decoded).map_err(|_| "malformed_body")
}}

#[cfg(target_arch = "wasm32")]
mod wasm {{
    use std::future::Future;
    use std::task::Poll;
    use std::time::Duration;

    use serde_json::json;
    use worker::wasm_bindgen::{{JsCast, JsValue}};
    use worker::wasm_bindgen_futures::JsFuture;
    use worker::{{
        AbortSignal, Context, Delay, Env, Fetch, Headers, Method, Request, RequestInit, Response,
        Result, console_error, console_warn, event, js_sys, web_sys,
    }};

    use super::{{
        API_CACHE_CONTROL, HONEYPOT_FIELD, MAX_BODY_BYTES, MAX_TURNSTILE_TOKEN, Route,
        SECURITY_HEADERS, TURNSTILE_FIELD, form_encode, get_trimmed, has_disallowed_control,
        health_body, is_turnstile_test_secret, is_valid_email, is_valid_route, iso8601_utc,
        load_form_schemas, parse_content_type, parse_fields, route, validate_form_submission,
    }};

    const SITEVERIFY_URL: &str = "https://challenges.cloudflare.com/turnstile/v0/siteverify";
    const OUTBOUND_TIMEOUT: Duration = Duration::from_secs(10);

    #[event(start)]
    fn start() {{
        #[cfg(feature = "console_error_panic_hook")]
        console_error_panic_hook::set_once();
    }}

    #[event(fetch)]
    async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {{
        let resp = match handle(req, &env).await {{
            Ok(r) => r,
            Err(e) => {{
                console_error!("unhandled error: {{e}}");
                json_response(500, &json!({{ "ok": false, "error": "internal_error" }}))?
            }}
        }};
        with_security_headers(resp)
    }}

    fn with_security_headers(resp: Response) -> Result<Response> {{
        let headers = Headers::new();
        for (name, value) in resp.headers().entries() {{
            headers.append(&name, &value)?;
        }}
        for (name, value) in SECURITY_HEADERS {{
            headers.set(name, value)?;
        }}
        Ok(resp.with_headers(headers))
    }}

    fn json_response(status: u16, body: &serde_json::Value) -> Result<Response> {{
        let resp = Response::from_json(body)?.with_status(status);
        resp.headers().set("Cache-Control", API_CACHE_CONTROL)?;
        Ok(resp)
    }}

    fn var(env: &Env, name: &str) -> Option<String> {{
        env.var(name)
            .ok()
            .map(|v| v.to_string().trim().to_string())
            .filter(|s| !s.is_empty())
    }}

    fn secret(env: &Env, name: &str) -> Option<String> {{
        env.secret(name)
            .ok()
            .map(|v| v.to_string().trim().to_string())
            .filter(|s| !s.is_empty())
    }}

    async fn with_timeout<F, T>(dur: Duration, fut: F) -> std::result::Result<T, ()>
    where
        F: Future<Output = T>,
    {{
        let mut fut = std::pin::pin!(fut);
        let mut delay = std::pin::pin!(Delay::from(dur));
        std::future::poll_fn(|cx| {{
            if let Poll::Ready(v) = fut.as_mut().poll(cx) {{
                return Poll::Ready(Ok(v));
            }}
            if delay.as_mut().poll(cx).is_ready() {{
                return Poll::Ready(Err(()));
            }}
            Poll::Pending
        }})
        .await
    }}

    async fn handle(mut req: Request, env: &Env) -> Result<Response> {{
        let method = req.method();
        let path = req.path();
        match route(method.as_ref(), &path) {{
            Route::Health => {{
                let version = var(env, "BUILD_VERSION")
                    .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
                json_response(200, &health_body(&version))
            }}
            Route::HealthHead => {{
                let resp = Response::empty()?.with_status(200);
                resp.headers().set("Content-Type", "application/json")?;
                resp.headers().set("Cache-Control", API_CACHE_CONTROL)?;
                Ok(resp)
            }}
            Route::FormSubmit(form_id) => submit_form(&mut req, env, &form_id, false).await,
            Route::InquireCompat => submit_form(&mut req, env, "inquire", true).await,
            Route::Newsletter => submit_newsletter(&mut req, env).await,
            Route::MethodNotAllowed(allow) => {{
                let resp = json_response(405, &json!({{ "ok": false, "error": "method_not_allowed" }}))?;
                resp.headers().set("Allow", allow)?;
                Ok(resp)
            }}
            Route::NotFound => json_response(404, &json!({{ "ok": false, "error": "not_found" }})),
            Route::Asset => env.assets("ASSETS")?.fetch_request(req).await,
        }}
    }}

    async fn read_body_fields(
        req: &mut Request,
    ) -> Result<std::result::Result<std::collections::BTreeMap<String, String>, Response>> {{
        let ct = req.headers().get("Content-Type")?;
        if parse_content_type(ct.as_deref()).is_none() {{
            return Ok(Err(json_response(
                415,
                &json!({{ "ok": false, "error": "unsupported_media_type" }}),
            )?));
        }}
        if let Some(len) = req
            .headers()
            .get("Content-Length")?
            .and_then(|v| v.trim().parse::<usize>().ok())
            && len > MAX_BODY_BYTES
        {{
            return Ok(Err(json_response(
                413,
                &json!({{ "ok": false, "error": "payload_too_large" }}),
            )?));
        }}
        let bytes = match req.inner().body() {{
            None => Vec::new(),
            Some(stream) => {{
                let Ok(reader) = stream
                    .get_reader()
                    .dyn_into::<web_sys::ReadableStreamDefaultReader>()
                else {{
                    return Ok(Err(json_response(
                        400,
                        &json!({{ "ok": false, "error": "malformed_body" }}),
                    )?));
                }};
                let mut buf = Vec::new();
                loop {{
                    let chunk_js = match JsFuture::from(reader.read()).await {{
                        Ok(v) => v,
                        Err(_) => {{
                            reader.release_lock();
                            return Ok(Err(json_response(
                                400,
                                &json!({{ "ok": false, "error": "malformed_body" }}),
                            )?));
                        }}
                    }};
                    let done = js_sys::Reflect::get(&chunk_js, &JsValue::from_str("done"))
                        .ok()
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if done {{
                        break;
                    }}
                    let Ok(val) = js_sys::Reflect::get(&chunk_js, &JsValue::from_str("value")) else {{
                        reader.release_lock();
                        return Ok(Err(json_response(
                            400,
                            &json!({{ "ok": false, "error": "malformed_body" }}),
                        )?));
                    }};
                    if val.is_undefined() || val.is_null() {{
                        continue;
                    }}
                    let Ok(arr) = val.dyn_into::<js_sys::Uint8Array>() else {{
                        reader.release_lock();
                        return Ok(Err(json_response(
                            400,
                            &json!({{ "ok": false, "error": "malformed_body" }}),
                        )?));
                    }};
                    let chunk_len = arr.length() as usize;
                    if buf.len().saturating_add(chunk_len) > MAX_BODY_BYTES {{
                        let _ = reader.cancel();
                        reader.release_lock();
                        return Ok(Err(json_response(
                            413,
                            &json!({{ "ok": false, "error": "payload_too_large" }}),
                        )?));
                    }}
                    let old_len = buf.len();
                    buf.resize(old_len + chunk_len, 0);
                    arr.copy_to(&mut buf[old_len..]);
                }}
                reader.release_lock();
                buf
            }}
        }};
        match parse_fields(ct.as_deref(), &bytes) {{
            Ok(fields) => Ok(Ok(fields)),
            Err("unsupported_media_type") => Ok(Err(json_response(
                415,
                &json!({{ "ok": false, "error": "unsupported_media_type" }}),
            )?)),
            Err("payload_too_large") => Ok(Err(json_response(
                413,
                &json!({{ "ok": false, "error": "payload_too_large" }}),
            )?)),
            Err(code) => Ok(Err(json_response(
                400,
                &json!({{ "ok": false, "error": code }}),
            )?)),
        }}
    }}

    async fn verify_turnstile(
        env: &Env,
        req: &Request,
        token: Option<&str>,
        expected_action: &str,
    ) -> Result<Option<Response>> {{
        let dev_mode = var(env, "DEV_MODE").as_deref() == Some("true");
        let Some(secret_key) = secret(env, "TURNSTILE_SECRET_KEY") else {{
            if dev_mode {{
                console_warn!("TURNSTILE_SECRET_KEY missing; DEV_MODE=true skips verification");
                return Ok(None);
            }}
            return Ok(Some(json_response(
                503,
                &json!({{ "ok": false, "error": "turnstile_unconfigured" }}),
            )?));
        }};
        let is_test_secret = is_turnstile_test_secret(&secret_key);
        if is_test_secret && !dev_mode {{
            console_error!(
                "TURNSTILE_SECRET_KEY is a Cloudflare TEST key but DEV_MODE is unset; \
                 refusing submission (fail closed)"
            );
            return Ok(Some(json_response(
                503,
                &json!({{ "ok": false, "error": "turnstile_unconfigured" }}),
            )?));
        }}
        let relax_dev_checks = dev_mode && is_test_secret;
        let Some(token) = token.map(str::trim).filter(|s| !s.is_empty()) else {{
            return Ok(Some(json_response(
                400,
                &json!({{ "ok": false, "error": "turnstile_required" }}),
            )?));
        }};
        if token.len() > MAX_TURNSTILE_TOKEN {{
            return Ok(Some(json_response(
                400,
                &json!({{
                    "ok": false,
                    "error": "validation_failed",
                    "fields": {{ TURNSTILE_FIELD: "too_long" }}
                }}),
            )?));
        }}
        let ip = req.headers().get("CF-Connecting-IP")?.unwrap_or_default();
        let mut pairs = vec![("secret", secret_key.as_str()), ("response", token)];
        if !ip.is_empty() {{
            pairs.push(("remoteip", ip.as_str()));
        }}
        let headers = Headers::new();
        headers.set("Content-Type", "application/x-www-form-urlencoded")?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(JsValue::from_str(&form_encode(&pairs))));
        let outbound = Request::new_with_init(SITEVERIFY_URL, &init)?;
        let controller = web_sys::AbortController::new()?;
        let signal = AbortSignal::from(controller.signal());
        let verdict = match with_timeout(OUTBOUND_TIMEOUT, async {{
            match Fetch::Request(outbound).send_with_signal(&signal).await {{
                Ok(mut resp) => {{
                    let status = resp.status_code();
                    if !(200..300).contains(&status) {{
                        console_error!("turnstile siteverify HTTP {{status}}");
                        return None;
                    }}
                    resp.json::<serde_json::Value>().await.ok()
                }}
                Err(e) => {{
                    console_error!("turnstile siteverify fetch failed: {{e}}");
                    None
                }}
            }}
        }})
        .await
        {{
            Ok(v) => v,
            Err(()) => {{
                controller.abort();
                console_error!("turnstile siteverify timed out");
                None
            }}
        }};
        let Some(verdict) = verdict else {{
            return Ok(Some(json_response(
                503,
                &json!({{ "ok": false, "error": "turnstile_unavailable" }}),
            )?));
        }};
        if verdict["success"].as_bool() == Some(true) {{
            if !relax_dev_checks {{
                let action = verdict["action"].as_str().unwrap_or("");
                if action != expected_action {{
                    console_warn!("turnstile action mismatch: expected {{expected_action}}, got {{action:?}}");
                    return Ok(Some(json_response(
                        403,
                        &json!({{ "ok": false, "error": "turnstile_failed" }}),
                    )?));
                }}
                if let Some(raw_hosts) = var(env, "ALLOWED_HOSTNAMES") {{
                    let hostname = verdict["hostname"].as_str().unwrap_or("").trim();
                    let allowed: Vec<&str> = raw_hosts
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !allowed.is_empty()
                        && !allowed.iter().any(|h| h.eq_ignore_ascii_case(hostname))
                    {{
                        console_warn!("turnstile hostname rejected: {{hostname:?}}");
                        return Ok(Some(json_response(
                            403,
                            &json!({{ "ok": false, "error": "turnstile_failed" }}),
                        )?));
                    }}
                }}
            }}
            Ok(None)
        }} else {{
            Ok(Some(json_response(
                403,
                &json!({{ "ok": false, "error": "turnstile_failed" }}),
            )?))
        }}
    }}

    async fn submit_form(
        req: &mut Request,
        env: &Env,
        form_id: &str,
        compat_inquire: bool,
    ) -> Result<Response> {{
        let mut schemas = load_form_schemas(var(env, "FORM_SCHEMAS_JSON").as_deref());
        let Some(schema) = schemas.remove(form_id) else {{
            return json_response(404, &json!({{ "ok": false, "error": "unknown_form" }}));
        }};

        let fields = match read_body_fields(req).await? {{
            Ok(f) => f,
            Err(r) => return Ok(r),
        }};

        let (source_route, payload_obj) = match validate_form_submission(&schema, &fields) {{
            Ok(res) => res,
            Err(("submission_rejected", _)) => {{
                return json_response(400, &json!({{ "ok": false, "error": "submission_rejected" }}));
            }}
            Err((_, errs)) => {{
                return json_response(
                    400,
                    &json!({{ "ok": false, "error": "validation_failed", "fields": errs }}),
                );
            }}
        }};

        let token = get_trimmed(&fields, TURNSTILE_FIELD);
        let expected_action = if compat_inquire {{
            "inquire"
        }} else {{
            schema.turnstile_action.as_str()
        }};
        if let Some(resp) = verify_turnstile(env, req, token, expected_action).await? {{
            return Ok(resp);
        }}

        let payload_json = serde_json::Value::Object(payload_obj).to_string();

        let stmt = env
            .d1("DB")?
            .prepare(
                "INSERT INTO form_submissions (form_id, payload_json, source_route) \
                 VALUES (?1, ?2, ?3) RETURNING id",
            )
            .bind(&[
                JsValue::from_str(form_id),
                JsValue::from_str(&payload_json),
                JsValue::from_str(&source_route),
            ])?;
        let id = match stmt.first::<f64>(Some("id")).await {{
            Ok(Some(id)) => id as i64,
            Ok(None) => {{
                console_error!("form_submissions insert returned no id");
                return json_response(500, &json!({{ "ok": false, "error": "storage_failed" }}));
            }}
            Err(e) => {{
                console_error!("form_submissions insert failed: {{e}}");
                return json_response(500, &json!({{ "ok": false, "error": "storage_failed" }}));
            }}
        }};
        if compat_inquire {{
            json_response(201, &json!({{ "ok": true, "id": id }}))
        }} else {{
            json_response(201, &json!({{ "ok": true, "id": id, "form_id": form_id }}))
        }}
    }}

    async fn submit_newsletter(req: &mut Request, env: &Env) -> Result<Response> {{
        let fields = match read_body_fields(req).await? {{
            Ok(f) => f,
            Err(r) => return Ok(r),
        }};
        if fields.get(HONEYPOT_FIELD).is_some_and(|v| !v.trim().is_empty()) {{
            return json_response(400, &json!({{ "ok": false, "error": "submission_rejected" }}));
        }}

        let email = fields.get("email").map(|s| s.trim()).unwrap_or("");
        let consent_ok = fields
            .get("consent")
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on"));
        let source_route = fields.get("source_route").map(|s| s.trim()).unwrap_or("/");
        let consent_text = fields
            .get("consent_text")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());
        let token = fields.get(TURNSTILE_FIELD).map(|s| s.trim()).filter(|s| !s.is_empty());

        let mut errs = serde_json::Map::new();
        if !is_valid_email(email) {{
            errs.insert("email".into(), json!(if email.is_empty() {{ "required" }} else {{ "invalid" }}));
        }}
        if !consent_ok {{
            errs.insert("consent".into(), json!("required"));
        }}
        if !is_valid_route(source_route) {{
            errs.insert("source_route".into(), json!("invalid"));
        }}
        if let Some(ct) = consent_text {{
            if ct.chars().count() > 500 {{
                errs.insert("consent_text".into(), json!("too_long"));
            }} else if has_disallowed_control(ct, false) {{
                errs.insert("consent_text".into(), json!("invalid_characters"));
            }}
        }}
        if token.is_some_and(|t| t.len() > MAX_TURNSTILE_TOKEN) {{
            errs.insert(TURNSTILE_FIELD.into(), json!("too_long"));
        }}
        if !errs.is_empty() {{
            return json_response(
                400,
                &json!({{ "ok": false, "error": "validation_failed", "fields": errs }}),
            );
        }}

        if let Some(resp) = verify_turnstile(env, req, token, "newsletter").await? {{
            return Ok(resp);
        }}

        let now = iso8601_utc(worker::Date::now().as_millis());
        let consent_js = consent_text.map(JsValue::from_str).unwrap_or(JsValue::NULL);
        if let Err(e) = env
            .d1("DB")?
            .prepare(
                "INSERT INTO newsletter_subscribers (email, status, consent_timestamp, source_route, consent_text) \
                 VALUES (?1, 'subscribed', ?2, ?3, ?4) \
                 ON CONFLICT(email) DO NOTHING",
            )
            .bind(&[
                JsValue::from_str(&email.to_ascii_lowercase()),
                JsValue::from_str(&now),
                JsValue::from_str(source_route),
                consent_js,
            ])?
            .run()
            .await
        {{
            console_error!("newsletter insert failed: {{e}}");
            return json_response(500, &json!({{ "ok": false, "error": "storage_failed" }}));
        }}

        json_response(
            201,
            &json!({{ "ok": true, "status": "received", "consent_timestamp": now }}),
        )
    }}
}}

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn routes_and_validation_work() {{
        assert_eq!(route("GET", "/api/health"), Route::Health);
        assert_eq!(
            route("POST", "/api/forms/contact"),
            Route::FormSubmit("contact".to_string())
        );
        assert_eq!(route("POST", "/api/inquire"), Route::InquireCompat);
        assert_eq!(route("POST", "/api/newsletter"), Route::Newsletter);
        assert_eq!(route("GET", "/"), Route::Asset);
        assert!(is_valid_email("guest@example.test"));
        assert!(!is_valid_email("bad@email"));
        assert!(!is_valid_email("bad\u{{0007}}@example.test"));
        assert!(is_valid_route("/contact"));
        assert!(!is_valid_route("//evil.example"));
        assert!(!is_valid_route("/a?b=1"));
        assert!(!is_valid_route("/../etc/passwd"));
        assert!(is_valid_phone("+1 (703) 555-0100"));
        assert!(!is_valid_phone("123"));
        assert!(is_valid_date("2028-02-29"));
        assert!(!is_valid_date("2027-02-29"));
        assert_eq!(
            form_encode(&[("secret", "live"), ("response", "tok&secret=test")]),
            "secret=live&response=tok%26secret%3Dtest"
        );
        assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00.000Z");
        assert!(parse_content_type(Some("application/json; charset=utf-8")).is_some());
        assert!(parse_content_type(Some("application/json; charset=utf-16")).is_none());
        assert!(is_turnstile_test_secret("1x0000000000000000000000000000000AA"));
        assert!(!is_turnstile_test_secret("0x4AAAAAALiveSecret"));
        assert_eq!(SECURITY_HEADERS.len(), 7);

        let over_cap = vec![b'a'; MAX_BODY_BYTES + 1];
        assert_eq!(
            parse_fields(Some("application/x-www-form-urlencoded"), &over_cap),
            Err("payload_too_large")
        );

        let custom_json = json!({{
            "quote": {{
                "id": "quote",
                "turnstile_action": "quote",
                "fields": [
                    {{ "name": "email", "required": true, "kind": "email" }},
                    {{ "name": "tier", "required": true, "kind": {{ "enum": ["basic", "pro"] }} }},
                    {{ "name": "seats", "required": true, "kind": {{ "integer": {{ "min": 1, "max": 50 }} }} }},
                    {{ "name": "terms", "required": true, "kind": "checkbox" }}
                ]
            }}
        }}).to_string();
        let schemas = load_form_schemas(Some(&custom_json));
        let quote = &schemas["quote"];
        let mut bad = BTreeMap::new();
        bad.insert("email".into(), "sam@example.test".into());
        bad.insert("tier".into(), "enterprise".into());
        bad.insert("seats".into(), "99".into());
        let (_, errs) = validate_form_submission(quote, &bad).unwrap_err();
        assert_eq!(errs["tier"], json!("invalid"));
        assert_eq!(errs["seats"], json!("invalid"));
        assert_eq!(errs["terms"], json!("required"));

        let mut ok_fields = BTreeMap::new();
        ok_fields.insert("email".into(), "Sam@Example.test".into());
        ok_fields.insert("tier".into(), "pro".into());
        ok_fields.insert("seats".into(), "12".into());
        ok_fields.insert("terms".into(), "yes".into());
        ok_fields.insert("source_route".into(), "/quote".into());
        let (route_out, vals) = validate_form_submission(quote, &ok_fields).unwrap();
        assert_eq!(route_out, "/quote");
        assert_eq!(vals["email"], json!("sam@example.test"));
        assert_eq!(vals["seats"], json!(12));
        assert_eq!(vals["terms"], json!(true));
    }}
}}
"#
    )
}

fn sanitize_worker_name(slug: &str) -> String {
    let cleaned: String = slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "sws-site".to_string()
    } else {
        trimmed.to_string()
    }
}

fn extract_host(base_url: &str) -> Option<&str> {
    let rest = base_url
        .strip_prefix("https://")
        .or_else(|| base_url.strip_prefix("http://"))?;
    let host_port = rest.split(['/', '?', '#']).next()?;
    let host = host_port.split(':').next()?;
    if host.is_empty() { None } else { Some(host) }
}
