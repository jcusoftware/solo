//! Bounded, deterministic static site importer (`sws-import`) for Solo Website System.
//!
//! Shared across the native `solo` CLI and browser `sws-wasm` so folder and ZIP
//! imports use one normalized input contract (`ImportInputTree`), produce
//! deterministic Solo IR (`SiteDocument`), copy allowlisted raster assets
//! (`AssetManifest`), emit structured per-page diagnostics, and build an inert
//! session-only reference preview (`ReferencePreview`).

pub mod assets;
pub mod convert;
#[cfg(not(target_arch = "wasm32"))]
pub mod fs_io;
pub mod html;
pub mod input;
pub mod reference;
pub mod routes;
pub mod util;
pub mod zip;

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use serde::{Deserialize, Serialize};
use sws_ir::{SiteDocument, edit::canonical_json};

pub use assets::{AssetManifest, AssetManifestEntry, ImportedAsset, is_allowlisted_raster, sniff_raster_dimensions};
#[cfg(not(target_arch = "wasm32"))]
pub use fs_io::{StagedProjectSummary, read_folder_to_tree, read_zip_file_to_tree, write_imported_project_atomic};
pub use input::{
    ImportDiagnostic, ImportDiagnosticSeverity, ImportFileEntry, ImportInputTree, ImportLimits,
    ImportSourceKind, normalize_relative_path, resolve_local_ref,
};
pub use reference::{INERT_REFERENCE_CSP, ReferencePreview, build_reference_preview};
pub use routes::{ImportRouteEntry, UrlRewrite, is_html_file, normalize_html_route};

/// Complete result of importing a static folder or ZIP archive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportResult {
    pub source_kind: ImportSourceKind,
    pub source_name: String,
    pub ok: bool,
    pub blocking_errors: usize,
    pub warning_count: usize,
    pub info_count: usize,
    pub document: Option<SiteDocument>,
    pub ir_json: Option<String>,
    pub routes: Vec<ImportRouteEntry>,
    pub url_rewrites: Vec<UrlRewrite>,
    pub asset_manifest: AssetManifest,
    #[serde(skip)]
    pub assets: Vec<ImportedAsset>,
    pub diagnostics: Vec<ImportDiagnostic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reference_previews: Vec<ReferencePreview>,
}

/// Convert a validated [`ImportInputTree`] into Solo IR, portable assets, diagnostics,
/// and optional inert reference previews.
#[must_use]
pub fn import_tree(
    tree: &ImportInputTree,
    limits: &ImportLimits,
    include_reference_previews: bool,
) -> ImportResult {
    let mut diagnostics = Vec::new();
    let table = routes::discover_routes(tree, limits, &mut diagnostics);
    let mut url_rewrites = Vec::new();
    let converted = convert::convert_site(tree, &table, &mut url_rewrites, &mut diagnostics);

    assets::diagnose_non_html_files(tree, &converted.referenced_source_assets, &mut diagnostics);

    let mut per_page_counts: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for d in &diagnostics {
        let entry = per_page_counts.entry(d.path.as_str()).or_insert((0, 0));
        match d.severity {
            ImportDiagnosticSeverity::Error => entry.0 += 1,
            ImportDiagnosticSeverity::Warning => entry.1 += 1,
            ImportDiagnosticSeverity::Info => {}
        }
    }

    let routes: Vec<ImportRouteEntry> = table
        .pages
        .iter()
        .map(|p| {
            let (errs, warns) = per_page_counts
                .get(p.source_path.as_str())
                .copied()
                .unwrap_or((0, 0));
            let title = converted
                .page_titles
                .get(&p.source_path)
                .cloned()
                .unwrap_or_else(|| p.page_id.clone());
            ImportRouteEntry {
                source_path: p.source_path.clone(),
                page_id: p.page_id.clone(),
                route: p.route.clone(),
                is_not_found: p.is_not_found,
                url_changed: p.url_changed,
                title,
                blocking_errors: errs,
                warnings: warns,
            }
        })
        .collect();

    let reference_previews = if include_reference_previews {
        table
            .pages
            .iter()
            .map(|p| {
                build_reference_preview(
                    tree,
                    &p.doc,
                    &p.source_path,
                    &p.route,
                    &converted.imported_assets,
                    limits,
                )
            })
            .collect()
    } else {
        Vec::new()
    };

    let blocking_errors = diagnostics
        .iter()
        .filter(|d| d.severity == ImportDiagnosticSeverity::Error)
        .count();
    let warning_count = diagnostics
        .iter()
        .filter(|d| d.severity == ImportDiagnosticSeverity::Warning)
        .count();
    let info_count = diagnostics
        .iter()
        .filter(|d| d.severity == ImportDiagnosticSeverity::Info)
        .count();
    let ok = blocking_errors == 0;

    let (document, ir_json) = if ok {
        let json = canonical_json(&converted.document);
        (Some(converted.document), Some(json))
    } else {
        (None, None)
    };

    ImportResult {
        source_kind: tree.source_kind,
        source_name: tree.source_name.clone(),
        ok,
        blocking_errors,
        warning_count,
        info_count,
        document,
        ir_json,
        routes,
        url_rewrites,
        asset_manifest: converted.asset_manifest,
        assets: converted.imported_assets,
        diagnostics,
        reference_previews,
    }
}

/// Build an error [`ImportResult`] from input-stage validation diagnostics.
#[must_use]
pub fn error_result(
    source_kind: ImportSourceKind,
    source_name: impl Into<String>,
    diagnostics: Vec<ImportDiagnostic>,
) -> ImportResult {
    let blocking_errors = diagnostics
        .iter()
        .filter(|d| d.severity == ImportDiagnosticSeverity::Error)
        .count()
        .max(1);
    let warning_count = diagnostics
        .iter()
        .filter(|d| d.severity == ImportDiagnosticSeverity::Warning)
        .count();
    let info_count = diagnostics
        .iter()
        .filter(|d| d.severity == ImportDiagnosticSeverity::Info)
        .count();

    ImportResult {
        source_kind,
        source_name: source_name.into(),
        ok: false,
        blocking_errors,
        warning_count,
        info_count,
        document: None,
        ir_json: None,
        routes: Vec::new(),
        url_rewrites: Vec::new(),
        asset_manifest: AssetManifest {
            format: "sws-asset-manifest-v1".to_string(),
            total_bytes: 0,
            entries: Vec::new(),
        },
        assets: Vec::new(),
        diagnostics,
        reference_previews: Vec::new(),
    }
}

/// Import a static site from raw ZIP archive bytes (shared by CLI and browser Wasm).
#[must_use]
pub fn import_zip_bytes(
    source_name: &str,
    zip_bytes: &[u8],
    limits: &ImportLimits,
    include_reference_previews: bool,
) -> ImportResult {
    match zip::read_zip_to_tree(source_name, zip_bytes, limits) {
        Ok(tree) => import_tree(&tree, limits, include_reference_previews),
        Err(diags) => error_result(ImportSourceKind::Zip, source_name, diags),
    }
}

/// Import a static site from a list of `(path, bytes)` entries (used by browser folder input and tests).
#[must_use]
pub fn import_entries(
    source_kind: ImportSourceKind,
    source_name: &str,
    entries: Vec<ImportFileEntry>,
    limits: &ImportLimits,
    include_reference_previews: bool,
) -> ImportResult {
    match ImportInputTree::from_entries(source_kind, source_name, entries, limits) {
        Ok(tree) => import_tree(&tree, limits, include_reference_previews),
        Err(diags) => error_result(source_kind, source_name, diags),
    }
}

/// Import a static site from a local directory on disk (native CLI / tests).
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn import_folder(
    source_dir: &Path,
    limits: &ImportLimits,
    include_reference_previews: bool,
) -> ImportResult {
    let source_name = source_dir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("imported-site");
    match fs_io::read_folder_to_tree(source_dir, limits) {
        Ok(tree) => import_tree(&tree, limits, include_reference_previews),
        Err(diags) => error_result(ImportSourceKind::Folder, source_name, diags),
    }
}

/// Import a static site from either a directory or a `.zip` file on disk.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn import_source(
    source: &Path,
    limits: &ImportLimits,
    include_reference_previews: bool,
) -> ImportResult {
    let is_dir = fs_io_is_dir(source);
    if is_dir {
        import_folder(source, limits, include_reference_previews)
    } else {
        let source_name = source
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("imported-site.zip");
        match fs_io::read_zip_file_to_tree(source, limits) {
            Ok(tree) => import_tree(&tree, limits, include_reference_previews),
            Err(diags) => error_result(ImportSourceKind::Zip, source_name, diags),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn fs_io_is_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}
