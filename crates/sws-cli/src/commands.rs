//! Core command implementations (`init`, `build`, `check`, `export`) for `solo`.

use std::collections::BTreeMap;
#[cfg(feature = "pack-hospitality")]
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sws_assets::hash::sha256_hex;
use sws_compiler::{
    CompileOptions, CompiledSite, DiagnosticLevel, check_site_diagnostics, compile_from_json,
    compile_site_with_raw,
};
use sws_ir::{Node, SiteDocument};
#[cfg(feature = "pack-hospitality")]
use sws_pack_hospitality::abc::{CITATIONS as ABC_CITATIONS, lint_json_value};
#[cfg(feature = "pack-hospitality")]
use sws_pack_hospitality::compiler::HospitalityPlugin;
use sws_plugin::PluginRegistry;
use sws_security::headers::{SECURITY_HEADERS, parse_headers_block};

#[cfg(feature = "pack-hospitality")]
use crate::templates::starter_hospitality_venue;
use crate::templates::{
    EXPORT_DEV_VARS_EXAMPLE, MIGRATION_0001_INIT_SQL, ir_forms_to_worker_schemas_json,
    render_export_cargo_toml, render_export_readme, render_export_static_readme,
    render_export_static_wrangler_jsonc, render_export_worker_lib,
    render_export_wrangler_jsonc_with_forms, render_scaffold_github_deploy_workflow,
    render_scaffold_gitignore, render_scaffold_pre_commit_hook, starter_readme,
};

/// Construct the default [`PluginRegistry`] with compiled-in vertical packs registered.
#[must_use]
pub fn default_registry() -> PluginRegistry {
    #[cfg_attr(not(feature = "pack-hospitality"), allow(unused_mut))]
    let mut registry = PluginRegistry::new();
    #[cfg(feature = "pack-hospitality")]
    registry
        .register(Box::new(HospitalityPlugin))
        .expect("built-in hospitality pack must satisfy the current plugin ABI");
    registry
}

/// Default compilation options used by CLI commands.
#[must_use]
pub fn default_compile_options() -> CompileOptions {
    CompileOptions {
        include_headers_file: true,
        ..CompileOptions::default()
    }
}

/// Merge pack-contributed extra files into compile options (feature wiring).
///
/// This is the allowed `crates/sws-cli` exception (AGENTS.md §1): hospitality
/// venues contribute deterministic pack assets — the events calendar assets
/// (`events-config.json` marker + `js/events-client.js`) when
/// `scheduling.events.enabled`, and the sandbox demo checkout catalog
/// (`demo-checkout-catalog.json`) when `checkout` is configured; every other
/// input compiles unchanged with an empty extra-file map.
pub fn compile_options_with_pack_extras(input_json: &str) -> Result<CompileOptions, String> {
    let mut options = default_compile_options();
    let raw: Value = serde_json::from_str(input_json)
        .map_err(|e| format!("invalid JSON input: {e}"))?;
    options.extra_files = pack_extra_files(&raw)?;
    Ok(options)
}

#[cfg(feature = "pack-hospitality")]
fn pack_extra_files(input: &Value) -> Result<BTreeMap<String, String>, String> {
    // Only hospitality manifests (venue shape) carry pack asset sections.
    if !(input.get("menu").is_some() && input.get("nap").is_some() && input.get("hours").is_some())
    {
        return Ok(BTreeMap::new());
    }
    let venue: sws_pack_hospitality::venue::VenueManifest =
        serde_json::from_value(input.clone())
            .map_err(|e| format!("invalid venue manifest: {e}"))?;
    let mut files =
        sws_pack_hospitality::events::events_extra_files(&venue).unwrap_or_default();
    files.extend(sws_pack_hospitality::bookings::bookings_extra_files(&venue).unwrap_or_default());
    files.extend(sws_pack_hospitality::compiler::checkout_extra_files(&venue));
    Ok(files)
}

#[cfg(not(feature = "pack-hospitality"))]
fn pack_extra_files(_input: &Value) -> Result<BTreeMap<String, String>, String> {
    Ok(BTreeMap::new())
}

/// Structured issue emitted by `solo check` and MCP `run_a11y_and_plugin_checks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckIssue {
    pub source: String,
    pub level: String,
    pub code: String,
    pub path: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation: Option<String>,
}

/// Summary counts for [`CheckReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckSummary {
    pub error_count: usize,
    pub warning_count: usize,
    pub plugin_finding_count: usize,
}

/// Structured report returned by `solo check --json` and MCP `run_a11y_and_plugin_checks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    pub ok: bool,
    pub input: String,
    pub kind: String,
    pub errors: Vec<CheckIssue>,
    pub warnings: Vec<CheckIssue>,
    pub plugin_findings: Vec<CheckIssue>,
    pub summary: CheckSummary,
}

/// Options controlling standalone `solo export`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportOptions {
    pub verify: bool,
    pub static_only: bool,
    pub hooks: bool,
    pub ci: Option<String>,
}

/// List all 10 built-in starter templates (#97).
pub fn cmd_list_templates() {
    for meta in sws_compiler::starters::STARTER_CATALOG {
        let mode = if meta.has_form { "worker" } else { "static" };
        println!("{}\t{}\t{}\t{}", meta.id, meta.category, mode, meta.name);
    }
}

/// Initialize a starter project directory (`solo init`).
#[cfg_attr(not(test), allow(dead_code))]
pub fn cmd_init(dir: &Path, pack: Option<&str>) -> Result<(), String> {
    cmd_init_with_template(dir, pack, None, false, None)
}

/// Initialize a starter project directory with optional Git hooks & GitHub Actions workflow (`#191`).
#[cfg_attr(not(test), allow(dead_code))]
pub fn cmd_init_with_options(
    dir: &Path,
    pack: Option<&str>,
    hooks: bool,
    ci: Option<&str>,
) -> Result<(), String> {
    cmd_init_with_template(dir, pack, None, hooks, ci)
}

/// Initialize a starter project directory using `--template <id>` or `--pack hospitality` (#97, #191).
pub fn cmd_init_with_template(
    dir: &Path,
    pack: Option<&str>,
    template: Option<&str>,
    hooks: bool,
    ci: Option<&str>,
) -> Result<(), String> {
    let (manifest_name, manifest_json, static_only) = match pack {
        #[cfg(feature = "pack-hospitality")]
        Some("hospitality") => {
            if template.is_some() {
                return Err("cannot combine --pack with --template".to_string());
            }
            let venue = starter_hospitality_venue();
            let json = serde_json::to_string_pretty(&venue)
                .map_err(|e| format!("failed to serialize starter venue manifest: {e}"))?;
            ("venue.json", format!("{json}\n"), false)
        }
        #[cfg(not(feature = "pack-hospitality"))]
        Some("hospitality") => {
            if template.is_some() {
                return Err("cannot combine --pack with --template".to_string());
            }
            return Err(
                "pack 'hospitality' is not compiled into this solo binary; rebuild with `--features pack-hospitality`"
                    .to_string(),
            );
        }
        None => {
            let tmpl_id = template.unwrap_or("starter");
            let doc = sws_compiler::starters::starter_document(tmpl_id).ok_or_else(|| {
                let ids: Vec<&str> = sws_compiler::starters::STARTER_CATALOG
                    .iter()
                    .map(|m| m.id)
                    .collect();
                format!(
                    "unknown template '{tmpl_id}'; supported templates: {}",
                    ids.join(", ")
                )
            })?;
            let is_static_only = !site_requires_worker(&doc);
            let json = serde_json::to_string_pretty(&doc)
                .map_err(|e| format!("failed to serialize starter site IR: {e}"))?;
            ("site.ir.json", format!("{json}\n"), is_static_only)
        }
        Some(other) => {
            return Err(format!(
                "unsupported pack '{other}'; supported packs: hospitality"
            ));
        }
    };

    fs::create_dir_all(dir)
        .map_err(|e| format!("failed to create directory '{}': {e}", dir.display()))?;

    let manifest_path = dir.join(manifest_name);
    fs::write(&manifest_path, manifest_json)
        .map_err(|e| format!("failed to write '{}': {e}", manifest_path.display()))?;

    let readme_path = dir.join("README.md");
    fs::write(&readme_path, starter_readme(manifest_name))
        .map_err(|e| format!("failed to write '{}': {e}", readme_path.display()))?;

    write_scaffold_files(dir, manifest_name, static_only, hooks, ci)?;

    println!(
        "solo init: created {} and {}",
        manifest_path.display(),
        readme_path.display()
    );
    Ok(())
}

/// Compile a site manifest/IR JSON into `<outdir>` or verify existing files with `--check`.
pub fn cmd_build(input: &Path, outdir: &Path, check: bool) -> Result<(), String> {
    let input_json = fs::read_to_string(input)
        .map_err(|e| format!("failed to read input '{}': {e}", input.display()))?;

    let registry = default_registry();
    let options = compile_options_with_pack_extras(&input_json)?;
    let compiled = compile_from_json(&input_json, &registry, &options)
        .map_err(|e| format!("compilation failed for '{}': {e}", input.display()))?;

    report_compiler_diagnostics(&compiled)?;

    let total_bytes = compiled.index_html_bytes + compiled.styles_css_bytes;
    let suffix = if check { " (check)" } else { "" };
    println!(
        "solo build: index.html {} B + styles.css {} B = {} B{suffix}",
        compiled.index_html_bytes, compiled.styles_css_bytes, total_bytes
    );

    let raw: Value = serde_json::from_str(&input_json)
        .map_err(|e| format!("invalid JSON in '{}': {e}", input.display()))?;
    let (mut doc, _kind) = parse_value_to_ir_unmerged(&raw, &registry)?;
    let _ = registry.apply_to_document(&mut doc);

    if check {
        let mut diffs = check_compiled_files(outdir, &compiled.files)?;
        diffs.extend(check_used_bundled_fonts(&doc, input, outdir)?);
        if !diffs.is_empty() {
            for msg in &diffs {
                eprintln!("stale: {msg}");
            }
            return Err(format!(
                "{} file(s) in '{}' are missing or out of date",
                diffs.len(),
                outdir.display()
            ));
        }
    } else {
        write_compiled_files(outdir, &compiled.files)?;
        copy_used_bundled_fonts(&doc, input, outdir)?;
        crate::media::materialize_referenced_media(&doc, input, outdir)?;
    }

    Ok(())
}

/// Run validation, WCAG/compiler checks, plugin/ABC lint, and optional `_headers` parity check.
pub fn cmd_check(
    input: &Path,
    headers_file: Option<&Path>,
    json_output: bool,
) -> Result<bool, String> {
    let raw_str = fs::read_to_string(input)
        .map_err(|e| format!("failed to read input '{}': {e}", input.display()))?;
    let raw: Value = serde_json::from_str(&raw_str)
        .map_err(|e| format!("invalid JSON in '{}': {e}", input.display()))?;

    let registry = default_registry();
    let report = run_checks_on_value(&raw, &input.display().to_string(), headers_file, &registry);

    if json_output {
        let out = serde_json::to_string_pretty(&report)
            .map_err(|e| format!("failed to serialize check report: {e}"))?;
        println!("{out}");
    } else {
        print_human_check_report(&report);
    }

    Ok(report.ok)
}

/// Export a deployable Cloudflare Workers + Static Assets + D1 bundle (`solo export`).
#[cfg_attr(not(test), allow(dead_code))]
pub fn cmd_export(input: &Path, outdir: &Path) -> Result<(), String> {
    cmd_export_with_options(input, outdir, &ExportOptions::default())
}

/// Export a verified standalone bundle with optional static-only mode, `--verify`,
/// and opt-in Git hooks / GitHub Actions workflow scaffolding (`#79`, `#191`).
pub fn cmd_export_with_options(
    input: &Path,
    outdir: &Path,
    opts: &ExportOptions,
) -> Result<(), String> {
    let input_json = fs::read_to_string(input)
        .map_err(|e| format!("failed to read input '{}': {e}", input.display()))?;
    let raw: Value = serde_json::from_str(&input_json)
        .map_err(|e| format!("invalid JSON in '{}': {e}", input.display()))?;

    let registry = default_registry();
    // Keep canonical re-importable IR clean (before merging plugin forms into saved site.ir.json),
    // and resolve merged doc only for compiling + static-vs-worker detection.
    let (canonical_doc, _kind) = parse_value_to_ir_unmerged(&raw, &registry)?;
    let mut compiled_doc = canonical_doc.clone();
    registry
        .apply_to_document(&mut compiled_doc)
        .map_err(|e| format!("plugin IR transform failed: {e}"))?;

    let mut options = default_compile_options();
    options.extra_files = pack_extra_files(&raw)?;
    let compiled = compile_site_with_raw(&compiled_doc, Some(&raw), Some(&registry), &options)
        .map_err(|e| format!("compilation failed for '{}': {e}", input.display()))?;

    report_compiler_diagnostics(&compiled)?;

    let auto_static = !site_requires_worker(&compiled_doc);
    let static_only = opts.static_only || auto_static;

    let public_dir = outdir.join("public");
    write_compiled_files(&public_dir, &compiled.files)?;
    copy_used_bundled_fonts(&compiled_doc, input, &public_dir)?;
    crate::media::materialize_referenced_media(&compiled_doc, input, &public_dir)?;
    crate::media::copy_referenced_project_assets(&compiled_doc, input, outdir)?;

    // Emit canonical, re-importable SiteDocument IR alongside version lock (#79).
    let ir_pretty = serde_json::to_string_pretty(&canonical_doc)
        .map_err(|e| format!("failed to serialize canonical IR: {e}"))?;
    let ir_text = format!("{ir_pretty}\n");
    let ir_path = outdir.join("site.ir.json");
    fs::write(&ir_path, ir_text.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", ir_path.display()))?;

    if static_only {
        let wrangler_path = outdir.join("wrangler.jsonc");
        fs::write(&wrangler_path, render_export_static_wrangler_jsonc(&compiled_doc.slug))
            .map_err(|e| format!("failed to write '{}': {e}", wrangler_path.display()))?;

        let readme_path = outdir.join("README.md");
        fs::write(&readme_path, render_export_static_readme(&compiled_doc.slug))
            .map_err(|e| format!("failed to write '{}': {e}", readme_path.display()))?;
    } else {
        let src_dir = outdir.join("src");
        fs::create_dir_all(&src_dir).map_err(|e| {
            format!(
                "failed to create src directory '{}': {e}",
                src_dir.display()
            )
        })?;
        let worker_lib_path = src_dir.join("lib.rs");
        fs::write(&worker_lib_path, render_export_worker_lib())
            .map_err(|e| format!("failed to write '{}': {e}", worker_lib_path.display()))?;

        let cargo_toml_path = outdir.join("Cargo.toml");
        fs::write(&cargo_toml_path, render_export_cargo_toml(&compiled_doc.slug))
            .map_err(|e| format!("failed to write '{}': {e}", cargo_toml_path.display()))?;

        let migrations_dir = outdir.join("migrations");
        fs::create_dir_all(&migrations_dir).map_err(|e| {
            format!(
                "failed to create migrations directory '{}': {e}",
                migrations_dir.display()
            )
        })?;
        let migration_path = migrations_dir.join("0001_init.sql");
        fs::write(&migration_path, MIGRATION_0001_INIT_SQL)
            .map_err(|e| format!("failed to write '{}': {e}", migration_path.display()))?;

        let form_schemas_json = ir_forms_to_worker_schemas_json(&compiled_doc.forms);
        let wrangler_path = outdir.join("wrangler.jsonc");
        fs::write(
            &wrangler_path,
            render_export_wrangler_jsonc_with_forms(
                &compiled_doc.slug,
                &compiled_doc.base_url,
                form_schemas_json.as_deref(),
            ),
        )
        .map_err(|e| format!("failed to write '{}': {e}", wrangler_path.display()))?;

        let dev_vars_path = outdir.join(".dev.vars.example");
        fs::write(&dev_vars_path, EXPORT_DEV_VARS_EXAMPLE)
            .map_err(|e| format!("failed to write '{}': {e}", dev_vars_path.display()))?;

        let readme_path = outdir.join("README.md");
        fs::write(&readme_path, render_export_readme(&compiled_doc.slug))
            .map_err(|e| format!("failed to write '{}': {e}", readme_path.display()))?;
    }

    write_scaffold_files(outdir, "site.ir.json", static_only, opts.hooks, opts.ci.as_deref())?;

    // Write deterministic version + SHA-256 lockfile covering emitted files (#79).
    let lock_json = build_export_lockfile(
        &compiled_doc,
        &ir_text,
        static_only,
        &compiled.files,
    );
    let lock_path = outdir.join("solo-export.lock.json");
    fs::write(&lock_path, lock_json.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", lock_path.display()))?;

    if static_only {
        println!(
            "solo export: wrote {} public file(s), static wrangler.jsonc, site.ir.json, and solo-export.lock.json",
            compiled.files.len(),
        );
    } else {
        println!(
            "solo export: wrote {} public file(s), standalone Rust Worker, site.ir.json, and solo-export.lock.json",
            compiled.files.len(),
        );
    }

    if opts.verify {
        verify_export_dir(outdir, static_only, &compiled.files)?;
    }

    Ok(())
}

/// Unpack and verify a downloaded `SWSBNDL1` publish archive into a standalone directory (`#80`).
pub fn cmd_export_from_bundle(
    bundle_path: &Path,
    outdir: &Path,
    verify: bool,
) -> Result<(), String> {
    let raw = fs::read(bundle_path)
        .map_err(|e| format!("failed to read bundle '{}': {e}", bundle_path.display()))?;
    if raw.len() < 12 || &raw[..8] != b"SWSBNDL1" {
        return Err("invalid bundle: missing SWSBNDL1 magic header".to_string());
    }
    let header_len = u32::from_be_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    if header_len > 512 * 1024 || 12 + header_len > raw.len() {
        return Err("invalid bundle: malformed header length".to_string());
    }
    let header: Value = serde_json::from_slice(&raw[12..12 + header_len])
        .map_err(|e| format!("invalid bundle header JSON: {e}"))?;

    let mut cursor = 12 + header_len;
    let worker_dir = outdir.join("worker");
    fs::create_dir_all(&worker_dir)
        .map_err(|e| format!("failed to create '{}': {e}", worker_dir.display()))?;
    if let Some(modules) = header
        .get("worker")
        .and_then(|w| w.get("modules"))
        .and_then(Value::as_array)
    {
        for module in modules {
            let name = module
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalid bundle module entry".to_string())?;
            let size = module
                .get("size")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalid bundle module size".to_string())? as usize;
            let end = cursor
                .checked_add(size)
                .filter(|e| *e <= raw.len())
                .ok_or_else(|| format!("truncated bundle module '{name}'"))?;
            let safe_rel = safe_relative_path(name)?;
            let target = worker_dir.join(safe_rel);
            if let Some(p) = target.parent() {
                fs::create_dir_all(p).map_err(|e| format!("mkdir failed: {e}"))?;
            }
            fs::write(&target, &raw[cursor..end])
                .map_err(|e| format!("failed to write '{}': {e}", target.display()))?;
            cursor = end;
        }
    }

    let public_dir = outdir.join("public");
    fs::create_dir_all(&public_dir)
        .map_err(|e| format!("failed to create '{}': {e}", public_dir.display()))?;
    let mut file_hashes = BTreeMap::new();
    let files = header
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalid bundle: missing files array".to_string())?;
    for f in files {
        let rel = f
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalid bundle file path".to_string())?;
        let size = f
            .get("size")
            .and_then(Value::as_u64)
            .ok_or_else(|| "invalid bundle file size".to_string())? as usize;
        let end = cursor
            .checked_add(size)
            .filter(|e| *e <= raw.len())
            .ok_or_else(|| format!("truncated bundle file '{rel}'"))?;
        let bytes = &raw[cursor..end];
        let safe_rel = safe_relative_path(rel)?;
        let target = public_dir.join(&safe_rel);
        if let Some(p) = target.parent() {
            fs::create_dir_all(p).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        fs::write(&target, bytes)
            .map_err(|e| format!("failed to write '{}': {e}", target.display()))?;
        file_hashes.insert(
            rel.to_string(),
            json!({ "bytes": bytes.len(), "sha256": sha256_hex(bytes) }),
        );
        cursor = end;
    }

    if cursor != raw.len() {
        return Err("invalid bundle: trailing bytes after declared payload".to_string());
    }

    // Ensure Cloudflare static `_headers` exists matching SECURITY_HEADERS cleanly.
    let headers_path = public_dir.join("_headers");
    if !headers_path.exists() {
        let mut hdr_txt = String::from("/*\n");
        for (name, val) in SECURITY_HEADERS {
            hdr_txt.push_str(&format!("  {name}: {val}\n"));
        }
        fs::write(&headers_path, hdr_txt.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", headers_path.display()))?;
    }

    let lock = json!({
        "format": "sws-bundle-unpack-v1",
        "solo_version": env!("CARGO_PKG_VERSION"),
        "revision_id": header.get("revision_id").cloned().unwrap_or(Value::Null),
        "revision_sha256": header.get("revision_sha256").cloned().unwrap_or(Value::Null),
        "files": file_hashes,
    });
    fs::write(
        outdir.join("solo-export.lock.json"),
        serde_json::to_string_pretty(&lock).unwrap_or_default() + "\n",
    )
    .map_err(|e| format!("failed to write solo-export.lock.json: {e}"))?;

    if verify {
        let h_issues = check_headers_parity(&headers_path);
        if !h_issues.is_empty() {
            return Err(format!(
                "bundle verify header parity failed: {}",
                h_issues
                    .into_iter()
                    .map(|i| i.message)
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }
        verify_public_html_dir(&public_dir)?;
    }

    println!(
        "solo export --from-bundle: extracted {} public file(s) to {}",
        files.len(),
        outdir.display()
    );
    Ok(())
}

fn node_contains_form_or_api(nodes: &[Node]) -> bool {
    for node in nodes {
        if let Node::Element { tag, attrs, .. } = node
            && (tag == "form" || attrs.values().any(|v| v.contains("/api/")))
        {
            return true;
        }
        for (_, list) in sws_ir::edit::ids::child_lists(node) {
            if node_contains_form_or_api(list) {
                return true;
            }
        }
    }
    false
}

/// Detect whether a compiled IR requires the stateful Rust Worker (`/api/*` or forms).
#[must_use]
pub fn site_requires_worker(doc: &SiteDocument) -> bool {
    if !doc.forms.is_empty() {
        return true;
    }
    if doc.scripts.iter().any(|s| s.src.contains("forms.js") || s.src.contains("turnstile")) {
        return true;
    }
    doc.pages.iter().any(|p| {
        p.scripts
            .iter()
            .any(|s| s.src.contains("forms.js") || s.src.contains("turnstile"))
            || node_contains_form_or_api(&p.body)
    })
}

fn write_scaffold_files(
    dir: &Path,
    manifest_file: &str,
    static_only: bool,
    hooks: bool,
    ci: Option<&str>,
) -> Result<(), String> {
    if hooks {
        let gitignore_path = dir.join(".gitignore");
        fs::write(&gitignore_path, render_scaffold_gitignore())
            .map_err(|e| format!("failed to write '{}': {e}", gitignore_path.display()))?;

        let hooks_dir = dir.join(".githooks");
        fs::create_dir_all(&hooks_dir)
            .map_err(|e| format!("failed to create '{}': {e}", hooks_dir.display()))?;
        let hook_path = hooks_dir.join("pre-commit");
        fs::write(&hook_path, render_scaffold_pre_commit_hook(manifest_file))
            .map_err(|e| format!("failed to write '{}': {e}", hook_path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&hook_path)
                .map_err(|e| format!("metadata failed: {e}"))?
                .permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&hook_path, perms)
                .map_err(|e| format!("chmod failed: {e}"))?;
        }
    }

    if let Some(provider) = ci {
        if provider != "github" {
            return Err(format!(
                "unsupported --ci provider '{provider}'; supported: github"
            ));
        }
        let wf_dir = dir.join(".github").join("workflows");
        fs::create_dir_all(&wf_dir)
            .map_err(|e| format!("failed to create '{}': {e}", wf_dir.display()))?;
        let wf_path = wf_dir.join("deploy.yml");
        fs::write(
            &wf_path,
            render_scaffold_github_deploy_workflow(
                manifest_file,
                env!("CARGO_PKG_VERSION"),
                static_only,
            ),
        )
        .map_err(|e| format!("failed to write '{}': {e}", wf_path.display()))?;
    }

    Ok(())
}

fn build_export_lockfile(
    doc: &SiteDocument,
    ir_text: &str,
    static_only: bool,
    public_files: &BTreeMap<String, String>,
) -> String {
    let mut files_map = BTreeMap::new();
    for (rel, body) in public_files {
        files_map.insert(
            format!("public/{rel}"),
            json!({
                "bytes": body.len(),
                "sha256": sha256_hex(body.as_bytes()),
            }),
        );
    }
    let lock = json!({
        "format": "sws-export-lock-v1",
        "solo_version": env!("CARGO_PKG_VERSION"),
        "schema_version": doc.schema_version,
        "slug": doc.slug,
        "mode": if static_only { "static" } else { "worker" },
        "license": "MIT OR Apache-2.0",
        "rust_toolchain": "1.100.0",
        "worker_build": "0.9.0",
        "ir_sha256": sha256_hex(ir_text.as_bytes()),
        "files": files_map,
    });
    serde_json::to_string_pretty(&lock).unwrap_or_else(|_| "{}".to_string()) + "\n"
}

fn verify_public_html_dir(public_dir: &Path) -> Result<(), String> {
    let mut stack = vec![public_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("failed to inspect '{}': {e}", dir.display()))?;
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()) == Some("html") {
                let html = fs::read_to_string(&p)
                    .map_err(|e| format!("failed to read '{}': {e}", p.display()))?;
                if html.contains("data-sws-uid") || html.contains("data-sws-section") {
                    return Err(format!(
                        "preview instrumentation leaked into exported HTML '{}'",
                        p.display()
                    ));
                }
                let lower = html.to_ascii_lowercase();
                if !lower.contains("<!doctype html>")
                    || !lower.contains("<html lang=")
                    || !lower.contains("<main")
                {
                    return Err(format!(
                        "exported HTML '{}' failed baseline accessibility structure check",
                        p.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

fn verify_export_dir(
    outdir: &Path,
    static_only: bool,
    expected_public: &BTreeMap<String, String>,
) -> Result<(), String> {
    // 1. Header parity on public/_headers and embedded SECURITY_HEADERS in Worker lib.rs.
    let headers_path = outdir.join("public").join("_headers");
    let header_issues = check_headers_parity(&headers_path);
    if !header_issues.is_empty() {
        return Err(format!(
            "export --verify header parity failed: {}",
            header_issues
                .into_iter()
                .map(|i| i.message)
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }

    // 2. Verify zero preview instrumentation + accessible HTML landmark structure.
    verify_public_html_dir(&outdir.join("public"))?;

    // 3. Re-import site.ir.json and verify lossless round-trip + checks pass.
    let ir_path = outdir.join("site.ir.json");
    let ir_raw_text = fs::read_to_string(&ir_path)
        .map_err(|e| format!("failed to read exported '{}': {e}", ir_path.display()))?;
    let ir_val: Value = serde_json::from_str(&ir_raw_text)
        .map_err(|e| format!("exported site.ir.json invalid JSON: {e}"))?;
    let registry = default_registry();
    let report = run_checks_on_value(&ir_val, "site.ir.json", Some(&headers_path), &registry);
    if !report.errors.is_empty() {
        return Err(format!(
            "export --verify IR/a11y check failed with {} error(s): {}",
            report.errors.len(),
            report.errors[0].message
        ));
    }
    let diffs = check_compiled_files(&outdir.join("public"), expected_public)?;
    if !diffs.is_empty() {
        return Err(format!("export --verify public file drift: {}", diffs.join("; ")));
    }
    verify_exported_fonts(&outdir.join("public"), expected_public)?;

    if !static_only {
        // 4. Verify Cargo.toml licensing and permissive dependencies.
        let cargo_toml_path = outdir.join("Cargo.toml");
        let cargo_toml = fs::read_to_string(&cargo_toml_path)
            .map_err(|e| format!("missing '{}' in Worker export: {e}", cargo_toml_path.display()))?;
        if !cargo_toml.contains("license = \"MIT OR Apache-2.0\"") {
            return Err("export --verify: Cargo.toml missing MIT OR Apache-2.0 license".to_string());
        }
        let worker_lib = fs::read_to_string(outdir.join("src").join("lib.rs"))
            .map_err(|e| format!("missing exported src/lib.rs: {e}"))?;
        for (name, value) in SECURITY_HEADERS {
            if !worker_lib.contains(name) || !worker_lib.contains(value) {
                return Err(format!(
                    "export --verify: src/lib.rs missing security header '{name}'"
                ));
            }
        }

        // 5. Verify wasm32 compilation (offline cache first; fall back to normal cargo check).
        let offline = Command::new("cargo")
            .args(["check", "--target", "wasm32-unknown-unknown", "--offline", "--manifest-path"])
            .arg(&cargo_toml_path)
            .output()
            .map_err(|e| format!("export --verify failed to run cargo: {e}"))?;
        if !offline.status.success() {
            let online = Command::new("cargo")
                .args(["check", "--target", "wasm32-unknown-unknown", "--manifest-path"])
                .arg(&cargo_toml_path)
                .output()
                .map_err(|e| format!("export --verify failed to run cargo: {e}"))?;
            if !online.status.success() {
                return Err(format!(
                    "export --verify wasm32 check failed:\n{}",
                    String::from_utf8_lossy(&online.stderr)
                ));
            }
        }
    }

    println!(
        "solo export --verify: PASS (mode={}, headers parity, a11y, IR round-trip{})",
        if static_only { "static" } else { "worker" },
        if static_only { "" } else { ", license, wasm32 check" }
    );
    Ok(())
}

/// Serve a compiled site directory over local HTTP on 127.0.0.1 (`solo preview`).
///
/// Blocks in the foreground until Ctrl-C (SIGINT) terminates the process.
/// The Cloudflare `_headers` file, if present, is served as a static file and
/// never applied as HTTP headers (it is a Cloudflare-only directive).
pub fn cmd_preview(outdir: &Path, port: u16) -> Result<(), String> {
    crate::preview::serve_forever(outdir, port)
}

/// Convert a parsed JSON value (`SiteDocument` or plugin-supported manifest) into [`SiteDocument`].
pub fn parse_value_to_ir(
    raw: &Value,
    registry: &PluginRegistry,
) -> Result<(SiteDocument, String), String> {
    let (mut doc, kind) = parse_value_to_ir_unmerged(raw, registry)?;
    registry
        .apply_to_document(&mut doc)
        .map_err(|e| format!("plugin IR transform failed: {e}"))?;
    Ok((doc, kind))
}

/// Like [`parse_value_to_ir`] but stops before `PluginRegistry::apply_to_document`:
/// pack-contributed components, form schemas and IR transforms are not merged
/// in. `solo edit eject` saves this form so contributions are not baked into
/// the saved file (every later `build`/`check` merges them again).
pub fn parse_value_to_ir_unmerged(
    raw: &Value,
    registry: &PluginRegistry,
) -> Result<(SiteDocument, String), String> {
    if registry.list().iter().any(|p| p.can_transform_input(raw)) {
        let doc = registry
            .transform_input_with(None, raw)
            .map_err(|e| format!("plugin input transformation failed: {e}"))?;
        return Ok((doc, "venue_manifest".to_string()));
    }

    let doc: SiteDocument = serde_json::from_value(raw.clone())
        .map_err(|e| format!("failed to parse SiteDocument IR: {e}"))?;
    Ok((doc, "site_ir".to_string()))
}

/// Run full IR, WCAG/compiler, plugin, ABC, and optional `_headers` checks on a JSON value.
#[must_use]
pub fn run_checks_on_value(
    raw: &Value,
    input_label: &str,
    headers_path: Option<&Path>,
    registry: &PluginRegistry,
) -> CheckReport {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut plugin_findings = Vec::new();
    let mut kind = "partial_json".to_string();

    let plugin_claimed = registry.list().iter().any(|p| p.can_transform_input(raw));
    #[cfg(feature = "pack-hospitality")]
    let heuristic_venue = is_likely_venue_manifest(raw);
    #[cfg(not(feature = "pack-hospitality"))]
    let heuristic_venue = false;
    if plugin_claimed || heuristic_venue {
        kind = "venue_manifest".to_string();
        match registry.transform_input_with(None, raw) {
            Ok(doc) => {
                collect_doc_checks(
                    &doc,
                    Some(raw),
                    registry,
                    &mut errors,
                    &mut warnings,
                    &mut plugin_findings,
                );
            }
            Err(err) => {
                errors.push(CheckIssue {
                    source: err.plugin_id,
                    level: "error".to_string(),
                    code: "manifest_invalid".to_string(),
                    path: "$".to_string(),
                    message: err.message,
                    citation: None,
                });
            }
        }
    } else if let Ok(doc) = serde_json::from_value::<SiteDocument>(raw.clone()) {
        kind = "site_ir".to_string();
        collect_doc_checks(
            &doc,
            Some(raw),
            registry,
            &mut errors,
            &mut warnings,
            &mut plugin_findings,
        );
    } else if is_likely_site_document(raw) {
        kind = "site_ir".to_string();
        if let Err(err) = serde_json::from_value::<SiteDocument>(raw.clone()) {
            errors.push(CheckIssue {
                source: "ir".to_string(),
                level: "error".to_string(),
                code: "ir_parse_error".to_string(),
                path: "$".to_string(),
                message: err.to_string(),
                citation: None,
            });
        }
    }

    // Run hospitality advisory ABC lint directly on raw JSON only when the
    // hospitality pack feature is enabled (covers partial fixtures like `abc-bad.json`).
    #[cfg(feature = "pack-hospitality")]
    {
        let mut seen_plugin_keys: BTreeSet<(String, String, String)> = plugin_findings
            .iter()
            .map(|f| (f.code.clone(), f.path.clone(), f.message.clone()))
            .collect();
        for jf in lint_json_value(raw) {
            let code = jf.finding.rule.to_string();
            let key = (code.clone(), jf.path.clone(), jf.finding.message.clone());
            if seen_plugin_keys.insert(key) {
                plugin_findings.push(CheckIssue {
                    source: "sws-pack-hospitality".to_string(),
                    level: "advisory".to_string(),
                    code,
                    path: jf.path,
                    message: jf.finding.message,
                    citation: Some(ABC_CITATIONS.to_string()),
                });
            }
        }
    }

    if let Some(hpath) = headers_path {
        errors.extend(check_headers_parity(hpath));
    }

    let error_count = errors.len();
    let warning_count = warnings.len();
    let plugin_finding_count = plugin_findings.len();
    let ok = error_count == 0 && plugin_finding_count == 0;

    CheckReport {
        ok,
        input: input_label.to_string(),
        kind,
        errors,
        warnings,
        plugin_findings,
        summary: CheckSummary {
            error_count,
            warning_count,
            plugin_finding_count,
        },
    }
}

fn collect_doc_checks(
    doc: &SiteDocument,
    raw: Option<&Value>,
    registry: &PluginRegistry,
    errors: &mut Vec<CheckIssue>,
    warnings: &mut Vec<CheckIssue>,
    plugin_findings: &mut Vec<CheckIssue>,
) {
    let options = default_compile_options();
    // Pass `None` for registry here so plugin diagnostics are collected separately
    // into `plugin_findings` without duplicating or downgrading advisory items.
    let compiler_diags = check_site_diagnostics(doc, raw, None, &options);
    for diag in compiler_diags {
        let issue = CheckIssue {
            source: "compiler".to_string(),
            level: match diag.level {
                DiagnosticLevel::Error => "error".to_string(),
                DiagnosticLevel::Warning => "warning".to_string(),
            },
            code: diag.code,
            path: diag.path,
            message: diag.message,
            citation: None,
        };
        match diag.level {
            DiagnosticLevel::Error => errors.push(issue),
            DiagnosticLevel::Warning => warnings.push(issue),
        }
    }

    for pd in registry.collect_diagnostics(doc, raw) {
        plugin_findings.push(CheckIssue {
            source: pd.plugin_id,
            level: match pd.severity {
                sws_plugin::DiagnosticSeverity::Error => "error".to_string(),
                sws_plugin::DiagnosticSeverity::Warning => "warning".to_string(),
                sws_plugin::DiagnosticSeverity::Advisory => "advisory".to_string(),
            },
            code: pd.rule,
            path: pd.path,
            message: pd.message,
            citation: pd.citation,
        });
    }
}

#[cfg(feature = "pack-hospitality")]
fn is_likely_venue_manifest(raw: &Value) -> bool {
    let Some(obj) = raw.as_object() else {
        return false;
    };
    obj.contains_key("nap")
        || obj.contains_key("brand")
        || obj.contains_key("hours")
        || obj.contains_key("integrations")
        || obj
            .get("$schema")
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("venue"))
}

fn is_likely_site_document(raw: &Value) -> bool {
    let Some(obj) = raw.as_object() else {
        return false;
    };
    obj.contains_key("pages")
        || obj.contains_key("base_url")
        || obj.contains_key("tokens")
        || obj.contains_key("schema_version")
}

/// Verify a `_headers` file's `/*` block matches [`SECURITY_HEADERS`] identically.
#[must_use]
pub fn check_headers_parity(path: &Path) -> Vec<CheckIssue> {
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(err) => {
            return vec![CheckIssue {
                source: "security".to_string(),
                level: "error".to_string(),
                code: "headers_read_error".to_string(),
                path: path.display().to_string(),
                message: format!("failed to read headers file '{}': {err}", path.display()),
                citation: None,
            }];
        }
    };
    check_headers_parity_str(&content, &path.display().to_string())
}

/// Verify `_headers` text against [`SECURITY_HEADERS`].
#[must_use]
pub fn check_headers_parity_str(content: &str, path_label: &str) -> Vec<CheckIssue> {
    let mut issues = Vec::new();
    let parsed = parse_headers_block(content, "/*");
    if parsed.is_empty() {
        issues.push(CheckIssue {
            source: "security".to_string(),
            level: "error".to_string(),
            code: "headers_parity".to_string(),
            path: path_label.to_string(),
            message: "missing '/*' block or no header entries found in _headers".to_string(),
            citation: None,
        });
        return issues;
    }

    for (name, expected_value) in SECURITY_HEADERS {
        let matches: Vec<&(String, String)> = parsed
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(name))
            .collect();
        match matches.as_slice() {
            [] => issues.push(CheckIssue {
                source: "security".to_string(),
                level: "error".to_string(),
                code: "headers_parity".to_string(),
                path: format!("{path_label}#{name}"),
                message: format!("missing required security header '{name}'"),
                citation: None,
            }),
            [(actual_name, actual_value)] => {
                if actual_value != expected_value {
                    issues.push(CheckIssue {
                        source: "security".to_string(),
                        level: "error".to_string(),
                        code: "headers_parity".to_string(),
                        path: format!("{path_label}#{actual_name}"),
                        message: format!(
                            "header '{actual_name}' mismatch: expected '{expected_value}', got '{actual_value}'"
                        ),
                        citation: None,
                    });
                }
            }
            _ => issues.push(CheckIssue {
                source: "security".to_string(),
                level: "error".to_string(),
                code: "headers_parity".to_string(),
                path: format!("{path_label}#{name}"),
                message: format!("duplicate security header '{name}' in '/*' block"),
                citation: None,
            }),
        }
    }

    for (actual_name, _) in &parsed {
        if !SECURITY_HEADERS
            .iter()
            .any(|(expected_name, _)| expected_name.eq_ignore_ascii_case(actual_name))
        {
            issues.push(CheckIssue {
                source: "security".to_string(),
                level: "error".to_string(),
                code: "headers_parity".to_string(),
                path: format!("{path_label}#{actual_name}"),
                message: format!("unexpected header '{actual_name}' in '/*' block"),
                citation: None,
            });
        }
    }

    issues
}

fn report_compiler_diagnostics(compiled: &CompiledSite) -> Result<(), String> {
    let mut error_count = 0usize;
    for diag in &compiled.diagnostics {
        match diag.level {
            DiagnosticLevel::Error => {
                error_count += 1;
                eprintln!("error [{}] {}: {}", diag.code, diag.path, diag.message);
            }
            DiagnosticLevel::Warning => {
                eprintln!("warning [{}] {}: {}", diag.code, diag.path, diag.message);
            }
        }
    }
    if error_count > 0 {
        return Err(format!("compiler reported {error_count} error(s)"));
    }
    Ok(())
}

fn safe_relative_path(rel_path: &str) -> Result<PathBuf, String> {
    let trimmed = rel_path.trim_start_matches('/');
    if trimmed.is_empty() {
        return Err("compiled output path must not be empty".to_string());
    }
    let path = Path::new(trimmed);
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("unsafe compiled output path '{rel_path}'"));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(format!("invalid compiled output path '{rel_path}'"));
    }
    Ok(clean)
}

/// Write compiled files deterministically into `outdir`.
pub fn write_compiled_files(outdir: &Path, files: &BTreeMap<String, String>) -> Result<(), String> {
    fs::create_dir_all(outdir)
        .map_err(|e| format!("failed to create directory '{}': {e}", outdir.display()))?;

    for (rel_path, contents) in files {
        let safe_rel = safe_relative_path(rel_path)?;
        let full_path = outdir.join(safe_rel);
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!("failed to create directory '{}': {e}", parent.display())
            })?;
        }
        fs::write(&full_path, contents.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", full_path.display()))?;
    }
    Ok(())
}

/// Compare existing files in `outdir` byte-for-byte against `files`.
pub fn check_compiled_files(
    outdir: &Path,
    files: &BTreeMap<String, String>,
) -> Result<Vec<String>, String> {
    let mut diffs = Vec::new();
    for (rel_path, expected) in files {
        let safe_rel = safe_relative_path(rel_path)?;
        let full_path = outdir.join(&safe_rel);
        match fs::read(&full_path) {
            Ok(actual) => {
                if actual != expected.as_bytes() {
                    diffs.push(format!(
                        "{} differs (expected {} B, found {} B)",
                        safe_rel.display(),
                        expected.len(),
                        actual.len()
                    ));
                }
            }
            Err(_) => {
                diffs.push(format!("{} is missing", safe_rel.display()));
            }
        }
    }
    Ok(diffs)
}

fn find_bundled_fonts_dir(input_path: &Path) -> Option<std::path::PathBuf> {
    if let Ok(env_dir) = std::env::var("SWS_FONTS_DIR") {
        let p = std::path::PathBuf::from(env_dir);
        if p.join("manifest.json").is_file() {
            return Some(p);
        }
    }
    let mut seeds = Vec::new();
    if let Some(parent) = input_path.parent() {
        seeds.push(parent.to_path_buf());
    }
    if let Ok(cwd) = std::env::current_dir() {
        seeds.push(cwd);
    }
    seeds.push(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));

    for seed in seeds {
        let mut cur = seed.as_path();
        loop {
            let candidate = cur.join("core").join("fonts");
            if candidate.join("manifest.json").is_file() {
                return Some(candidate);
            }
            match cur.parent() {
                Some(next) => cur = next,
                None => break,
            }
        }
    }
    None
}

fn copy_used_bundled_fonts(
    doc: &SiteDocument,
    input_path: &Path,
    out_public: &Path,
) -> Result<(), String> {
    let used = sws_compiler::fonts::resolve_used_font_faces(&doc.tokens.fonts);
    if used.is_empty() {
        return Ok(());
    }
    let fonts_src = find_bundled_fonts_dir(input_path).ok_or_else(|| {
        "site uses bundled self-hosted fonts, but core/fonts/manifest.json could not be located (set SWS_FONTS_DIR)".to_string()
    })?;
    let fonts_out = out_public.join("fonts");
    fs::create_dir_all(&fonts_out)
        .map_err(|e| format!("failed to create '{}': {e}", fonts_out.display()))?;
    for (_, face) in used {
        let src = fonts_src.join(face.file);
        let dst = fonts_out.join(face.file);
        let bytes = fs::read(&src)
            .map_err(|e| format!("failed to read bundled font '{}': {e}", src.display()))?;
        fs::write(&dst, &bytes)
            .map_err(|e| format!("failed to write font '{}': {e}", dst.display()))?;
    }
    Ok(())
}

fn check_used_bundled_fonts(
    doc: &SiteDocument,
    input_path: &Path,
    out_public: &Path,
) -> Result<Vec<String>, String> {
    let used = sws_compiler::fonts::resolve_used_font_faces(&doc.tokens.fonts);
    if used.is_empty() {
        return Ok(Vec::new());
    }
    let fonts_src = find_bundled_fonts_dir(input_path).ok_or_else(|| {
        "site uses bundled self-hosted fonts, but core/fonts/manifest.json could not be located (set SWS_FONTS_DIR)".to_string()
    })?;
    let mut diffs = Vec::new();
    for (_, face) in used {
        let src = fonts_src.join(face.file);
        let dst = out_public.join("fonts").join(face.file);
        let expected = fs::read(&src)
            .map_err(|e| format!("failed to read bundled font '{}': {e}", src.display()))?;
        match fs::read(&dst) {
            Ok(actual) if actual == expected => {}
            Ok(actual) => diffs.push(format!(
                "fonts/{} differs (expected {} B, found {} B)",
                face.file,
                expected.len(),
                actual.len()
            )),
            Err(_) => diffs.push(format!("fonts/{} is missing", face.file)),
        }
    }
    Ok(diffs)
}

fn verify_exported_fonts(
    public_dir: &Path,
    expected_public: &BTreeMap<String, String>,
) -> Result<(), String> {
    let Some(css) = expected_public.get("styles.css") else {
        return Ok(());
    };
    for line in css.lines() {
        if let Some(start) = line.find("/fonts/") {
            let tail = &line[start + "/fonts/".len()..];
            if let Some(end) = tail.find('"').or_else(|| tail.find('\'')) {
                let fname = &tail[..end];
                let font_path = public_dir.join("fonts").join(fname);
                if !font_path.is_file() {
                    return Err(format!(
                        "export --verify: referenced font '/fonts/{fname}' missing at '{}'",
                        font_path.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

fn print_human_check_report(report: &CheckReport) {
    for issue in &report.errors {
        eprintln!(
            "error [{} / {}] {}: {}",
            issue.source, issue.code, issue.path, issue.message
        );
    }
    for issue in &report.warnings {
        eprintln!(
            "warning [{} / {}] {}: {}",
            issue.source, issue.code, issue.path, issue.message
        );
    }
    for issue in &report.plugin_findings {
        eprintln!(
            "finding [{} / {}] {}: {}",
            issue.source, issue.code, issue.path, issue.message
        );
    }
    println!(
        "solo check ({}): {} error(s), {} warning(s), {} plugin finding(s) -> {}",
        report.kind,
        report.summary.error_count,
        report.summary.warning_count,
        report.summary.plugin_finding_count,
        if report.ok { "PASS" } else { "FAIL" }
    );
}
