//! Host-only filesystem folder reader and atomic project staging writer (#83, #86).

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use sws_assets::hash::sha256_hex;
use sws_ir::{SiteDocument, edit::check_editable};

use crate::ImportResult;
use crate::input::{
    ImportDiagnostic, ImportFileEntry, ImportInputTree, ImportLimits, ImportSourceKind,
    normalize_relative_path,
};

static STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Summary returned after [`write_imported_project_atomic`] commits a project directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StagedProjectSummary {
    pub project_dir: PathBuf,
    pub ir_path: PathBuf,
    pub manifest_path: PathBuf,
    pub report_path: PathBuf,
    pub asset_count: usize,
    pub page_count: usize,
}

struct StagingGuard {
    path: PathBuf,
    armed: bool,
}

impl StagingGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StagingGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// Read a local static-site folder into a bounded, symlink-free [`ImportInputTree`].
pub fn read_folder_to_tree(
    source_dir: &Path,
    limits: &ImportLimits,
) -> Result<ImportInputTree, Vec<ImportDiagnostic>> {
    let source_label = source_dir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("imported-site")
        .to_string();

    let root_meta = fs::symlink_metadata(source_dir).map_err(|e| {
        vec![ImportDiagnostic::error(
            "source_unreadable",
            source_dir.display().to_string(),
            None,
            format!("cannot read source directory '{}': {e}", source_dir.display()),
        )]
    })?;
    if root_meta.file_type().is_symlink() {
        return Err(vec![ImportDiagnostic::error(
            "symlink_not_allowed",
            source_dir.display().to_string(),
            None,
            "source root directory must not be a symbolic link",
        )]);
    }
    if !root_meta.is_dir() {
        return Err(vec![ImportDiagnostic::error(
            "source_not_directory",
            source_dir.display().to_string(),
            None,
            format!("'{}' is not a directory", source_dir.display()),
        )]);
    }

    let mut stack: Vec<(PathBuf, String)> = vec![(source_dir.to_path_buf(), String::new())];
    let mut entries: Vec<ImportFileEntry> = Vec::new();
    let mut total_bytes: usize = 0;

    while let Some((dir_path, rel_prefix)) = stack.pop() {
        let read_dir = fs::read_dir(&dir_path).map_err(|e| {
            vec![ImportDiagnostic::error(
                "source_unreadable",
                dir_path.display().to_string(),
                None,
                format!("failed to list '{}': {e}", dir_path.display()),
            )]
        })?;

        let mut children: Vec<(String, PathBuf)> = Vec::new();
        for item in read_dir {
            let entry = item.map_err(|e| {
                vec![ImportDiagnostic::error(
                    "source_unreadable",
                    dir_path.display().to_string(),
                    None,
                    format!("failed to read directory entry in '{}': {e}", dir_path.display()),
                )]
            })?;
            let name = entry.file_name().to_str().map(str::to_string).ok_or_else(|| {
                vec![ImportDiagnostic::error(
                    "unsafe_path",
                    entry.path().display().to_string(),
                    None,
                    "non-UTF-8 filename in import directory",
                )]
            })?;
            children.push((name, entry.path()));
        }
        // Sort ascending, then push directories in reverse so LIFO pops deterministically.
        children.sort_by(|a, b| a.0.cmp(&b.0));

        let mut subdirs: Vec<(PathBuf, String)> = Vec::new();
        for (name, full_path) in children {
            let rel = if rel_prefix.is_empty() {
                name
            } else {
                format!("{rel_prefix}/{name}")
            };
            let norm_rel = normalize_relative_path(&rel, limits).map_err(|d| vec![d])?;

            let meta = fs::symlink_metadata(&full_path).map_err(|e| {
                vec![ImportDiagnostic::error(
                    "source_unreadable",
                    &norm_rel,
                    None,
                    format!("cannot inspect '{norm_rel}': {e}"),
                )]
            })?;
            if meta.file_type().is_symlink() {
                return Err(vec![ImportDiagnostic::error(
                    "symlink_not_allowed",
                    &norm_rel,
                    None,
                    format!("symbolic link '{norm_rel}' is not allowed in import source"),
                )]);
            }

            if meta.is_dir() {
                subdirs.push((full_path, norm_rel));
                continue;
            }
            if !meta.is_file() {
                return Err(vec![ImportDiagnostic::error(
                    "unsupported_file_type",
                    &norm_rel,
                    None,
                    format!("special filesystem entry '{norm_rel}' is not supported"),
                )]);
            }
            if entries.len() >= limits.max_file_count {
                return Err(vec![ImportDiagnostic::error(
                    "file_count_exceeded",
                    &norm_rel,
                    None,
                    format!("folder exceeds maximum of {} files", limits.max_file_count),
                )]);
            }
            if meta.len() > limits.max_file_bytes as u64 {
                return Err(vec![ImportDiagnostic::error(
                    "file_size_limit_exceeded",
                    &norm_rel,
                    None,
                    format!(
                        "file '{norm_rel}' ({} bytes) exceeds limit of {} bytes",
                        meta.len(),
                        limits.max_file_bytes
                    ),
                )]);
            }

            let file = File::open(&full_path).map_err(|e| {
                vec![ImportDiagnostic::error(
                    "source_unreadable",
                    &norm_rel,
                    None,
                    format!("failed to open '{norm_rel}': {e}"),
                )]
            })?;
            let mut buf = Vec::with_capacity((meta.len() as usize).min(limits.max_file_bytes));
            file.take(limits.max_file_bytes as u64 + 1)
                .read_to_end(&mut buf)
                .map_err(|e| {
                    vec![ImportDiagnostic::error(
                        "source_unreadable",
                        &norm_rel,
                        None,
                        format!("failed to read '{norm_rel}': {e}"),
                    )]
                })?;
            if buf.len() > limits.max_file_bytes {
                return Err(vec![ImportDiagnostic::error(
                    "file_size_limit_exceeded",
                    &norm_rel,
                    None,
                    format!(
                        "file '{norm_rel}' exceeded limit of {} bytes while reading",
                        limits.max_file_bytes
                    ),
                )]);
            }
            match total_bytes.checked_add(buf.len()) {
                Some(next) if next <= limits.max_total_expanded_bytes => {
                    total_bytes = next;
                }
                _ => {
                    return Err(vec![ImportDiagnostic::error(
                        "expanded_size_limit_exceeded",
                        &norm_rel,
                        None,
                        format!(
                            "folder payload exceeds limit of {} bytes",
                            limits.max_total_expanded_bytes
                        ),
                    )]);
                }
            }
            entries.push(ImportFileEntry {
                path: norm_rel,
                bytes: buf,
            });
        }

        for sub in subdirs.into_iter().rev() {
            stack.push(sub);
        }
    }

    ImportInputTree::from_entries(ImportSourceKind::Folder, source_label, entries, limits)
}

/// Read a bounded `.zip` file from disk into an [`ImportInputTree`].
pub fn read_zip_file_to_tree(
    zip_path: &Path,
    limits: &ImportLimits,
) -> Result<ImportInputTree, Vec<ImportDiagnostic>> {
    let source_label = zip_path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("imported-site.zip")
        .to_string();

    let meta = fs::symlink_metadata(zip_path).map_err(|e| {
        vec![ImportDiagnostic::error(
            "source_unreadable",
            zip_path.display().to_string(),
            None,
            format!("cannot inspect ZIP archive '{}': {e}", zip_path.display()),
        )]
    })?;
    if meta.file_type().is_symlink() {
        return Err(vec![ImportDiagnostic::error(
            "symlink_not_allowed",
            zip_path.display().to_string(),
            None,
            "ZIP source file must not be a symbolic link",
        )]);
    }
    if !meta.is_file() {
        return Err(vec![ImportDiagnostic::error(
            "source_not_file",
            zip_path.display().to_string(),
            None,
            format!("'{}' is not a regular file", zip_path.display()),
        )]);
    }
    if meta.len() > limits.max_archive_bytes as u64 {
        return Err(vec![ImportDiagnostic::error(
            "archive_too_large",
            &source_label,
            None,
            format!(
                "ZIP archive is {} bytes, exceeding limit of {} bytes",
                meta.len(),
                limits.max_archive_bytes
            ),
        )]);
    }

    let file = File::open(zip_path).map_err(|e| {
        vec![ImportDiagnostic::error(
            "source_unreadable",
            &source_label,
            None,
            format!("failed to open '{}': {e}", zip_path.display()),
        )]
    })?;
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(limits.max_archive_bytes));
    file.take(limits.max_archive_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| {
            vec![ImportDiagnostic::error(
                "source_unreadable",
                &source_label,
                None,
                format!("failed to read '{}': {e}", zip_path.display()),
            )]
        })?;

    crate::zip::read_zip_to_tree(&source_label, &bytes, limits)
}

/// Atomically stage and commit an imported Solo project directory (`site.ir.json`, `assets/`,
/// `assets-manifest.json`, and `import-report.json`). Never leaves partial output on failure
/// and never overwrites an existing destination directory.
pub fn write_imported_project_atomic(
    result: &ImportResult,
    dest_dir: &Path,
) -> Result<StagedProjectSummary, String> {
    if !result.ok || result.blocking_errors > 0 {
        return Err(format!(
            "refusing to write project with {} blocking error(s)",
            result.blocking_errors
        ));
    }
    let ir_json = result
        .ir_json
        .as_deref()
        .ok_or_else(|| "missing converted IR document".to_string())?;
    let doc = result
        .document
        .as_ref()
        .ok_or_else(|| "missing converted SiteDocument".to_string())?;

    if dest_dir.exists() {
        return Err(format!(
            "destination '{}' already exists; choose a new project directory",
            dest_dir.display()
        ));
    }

    let parent = match dest_dir.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&parent)
        .map_err(|e| format!("failed to create parent directory '{}': {e}", parent.display()))?;

    let pid = std::process::id();
    let staging_dir = loop {
        let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".solo-import-stage-{pid}-{seq}"));
        match fs::create_dir(&candidate) {
            Ok(()) => break candidate,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "failed to create staging directory '{}': {e}",
                    candidate.display()
                ));
            }
        }
    };

    let mut guard = StagingGuard::new(staging_dir.clone());

    let ir_path = staging_dir.join("site.ir.json");
    fs::write(&ir_path, ir_json.as_bytes())
        .map_err(|e| format!("failed to write staged '{}': {e}", ir_path.display()))?;

    if !result.assets.is_empty() {
        let assets_dir = staging_dir.join("assets");
        fs::create_dir_all(&assets_dir)
            .map_err(|e| format!("failed to create staged assets dir: {e}"))?;
        for asset in &result.assets {
            let rel = normalize_relative_path(&asset.file, &ImportLimits::default())
                .map_err(|d| d.message)?;
            let target = staging_dir.join(&rel);
            if let Some(p) = target.parent() {
                fs::create_dir_all(p)
                    .map_err(|e| format!("failed to create asset subdir: {e}"))?;
            }
            fs::write(&target, &asset.data)
                .map_err(|e| format!("failed to write staged asset '{}': {e}", target.display()))?;
            let written = fs::read(&target)
                .map_err(|e| format!("failed to verify staged asset '{}': {e}", target.display()))?;
            if sha256_hex(&written) != asset.sha256 {
                return Err(format!(
                    "staged asset '{}' failed SHA-256 verification",
                    asset.file
                ));
            }
        }
    }

    let manifest_path = staging_dir.join("assets-manifest.json");
    let manifest_json = serde_json::to_string_pretty(&result.asset_manifest)
        .map_err(|e| format!("failed to serialize assets-manifest.json: {e}"))?
        + "\n";
    fs::write(&manifest_path, manifest_json.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", manifest_path.display()))?;

    let report_path = staging_dir.join("import-report.json");
    let report = serde_json::json!({
        "format": "sws-import-report-v1",
        "source_kind": result.source_kind,
        "source_name": result.source_name,
        "ok": result.ok,
        "blocking_errors": result.blocking_errors,
        "warning_count": result.warning_count,
        "info_count": result.info_count,
        "routes": result.routes,
        "url_rewrites": result.url_rewrites,
        "diagnostics": result.diagnostics,
    });
    let report_json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("failed to serialize import-report.json: {e}"))?
        + "\n";
    fs::write(&report_path, report_json.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", report_path.display()))?;

    // Verify the staged IR round-trips cleanly and satisfies the editor gate before committing.
    let reread_ir = fs::read_to_string(&ir_path)
        .map_err(|e| format!("failed to verify staged site.ir.json: {e}"))?;
    let parsed: SiteDocument = serde_json::from_str(&reread_ir)
        .map_err(|e| format!("staged site.ir.json invalid JSON: {e}"))?;
    check_editable(&parsed).map_err(|e| format!("staged site.ir.json not editable: {e}"))?;

    fs::rename(&staging_dir, dest_dir).map_err(|e| {
        format!(
            "failed to commit staged project to '{}': {e}",
            dest_dir.display()
        )
    })?;
    guard.disarm();

    Ok(StagedProjectSummary {
        project_dir: dest_dir.to_path_buf(),
        ir_path: dest_dir.join("site.ir.json"),
        manifest_path: dest_dir.join("assets-manifest.json"),
        report_path: dest_dir.join("import-report.json"),
        asset_count: result.assets.len(),
        page_count: doc.pages.len(),
    })
}
