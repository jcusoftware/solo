//! `solo import` command handler (#83–#86).

use std::path::Path;

use sws_import::{
    ImportDiagnosticSeverity, ImportLimits, import_source, write_imported_project_atomic,
};

/// Import a static site folder or `.zip` archive into a standalone Solo project directory.
pub fn cmd_import(
    source: &Path,
    dest: Option<&Path>,
    dry_run: bool,
    json_output: bool,
) -> Result<bool, String> {
    if !dry_run && dest.is_none() {
        return Err("destination <DEST> is required unless --dry-run is specified".to_string());
    }

    let limits = ImportLimits::default();
    let result = import_source(source, &limits, false);

    let staged = if !dry_run && result.ok {
        let target = dest.expect("dest checked above");
        Some(write_imported_project_atomic(&result, target)?)
    } else {
        None
    };

    if json_output {
        let payload = serde_json::json!({
            "source_kind": result.source_kind,
            "source_name": result.source_name,
            "ok": result.ok,
            "blocking_errors": result.blocking_errors,
            "warning_count": result.warning_count,
            "info_count": result.info_count,
            "routes": result.routes,
            "url_rewrites": result.url_rewrites,
            "asset_manifest": result.asset_manifest,
            "diagnostics": result.diagnostics,
            "staged": staged,
        });
        let out = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("failed to serialize import report: {e}"))?;
        println!("{out}");
    } else {
        println!(
            "solo import: {} ({} page(s), {} raster asset(s), {} error(s), {} warning(s))",
            result.source_name,
            result.routes.len(),
            result.assets.len(),
            result.blocking_errors,
            result.warning_count,
        );
        for route in &result.routes {
            let changed = if route.url_changed { " [url-changed]" } else { "" };
            println!("  route: {} <- {}{}", route.route, route.source_path, changed);
        }
        for rw in &result.url_rewrites {
            println!(
                "  link:  {} : {} -> {}",
                rw.source_page, rw.original_href, rw.rewritten_href
            );
        }
        for asset in &result.assets {
            println!(
                "  asset: {} ({}, {}x{}, {} B, sha256:{})",
                asset.file,
                asset.content_type,
                asset.width,
                asset.height,
                asset.bytes,
                &asset.sha256[..12]
            );
        }
        for diag in &result.diagnostics {
            let sev = match diag.severity {
                ImportDiagnosticSeverity::Error => "error",
                ImportDiagnosticSeverity::Warning => "warning",
                ImportDiagnosticSeverity::Info => "info",
            };
            if diag.severity != ImportDiagnosticSeverity::Info {
                eprintln!("{sev} [{}] {}: {}", diag.code, diag.path, diag.message);
            }
        }
        if let Some(summary) = staged {
            println!(
                "solo import: wrote project to {} ({} page(s), {} asset(s))",
                summary.project_dir.display(),
                summary.page_count,
                summary.asset_count
            );
        }
    }

    Ok(result.ok)
}
