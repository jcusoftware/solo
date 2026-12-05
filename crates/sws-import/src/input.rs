//! Normalized, bounded input contract shared across folder, browser file-list, and ZIP imports.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Hard resource and complexity limits enforced identically across native CLI and browser Wasm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportLimits {
    /// Maximum compressed ZIP input size in bytes (20 MiB).
    pub max_archive_bytes: usize,
    /// Maximum number of files accepted in a single import (500).
    pub max_file_count: usize,
    /// Maximum relative path segment depth (12).
    pub max_path_depth: usize,
    /// Maximum relative path byte length (256).
    pub max_path_bytes: usize,
    /// Maximum size of any individual source file in bytes (2 MiB).
    pub max_file_bytes: usize,
    /// Maximum size of an individual HTML page in bytes (1 MiB).
    pub max_html_bytes: usize,
    /// Maximum aggregate local CSS size loaded for inert reference preview (256 KiB).
    pub max_css_bytes: usize,
    /// Maximum total expanded payload bytes across all files (50 MiB).
    pub max_total_expanded_bytes: usize,
    /// Maximum ZIP uncompressed-to-compressed ratio for entries > 4 KiB (100x).
    pub max_compression_ratio: usize,
    /// Maximum HTML pages converted into Solo pages (20; matches Solo cardless envelope).
    pub max_pages: usize,
}

impl Default for ImportLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 20 * 1024 * 1024,
            max_file_count: 500,
            max_path_depth: 12,
            max_path_bytes: 256,
            max_file_bytes: 2 * 1024 * 1024,
            max_html_bytes: 1024 * 1024,
            max_css_bytes: 256 * 1024,
            max_total_expanded_bytes: 50 * 1024 * 1024,
            max_compression_ratio: 100,
            max_pages: 20,
        }
    }
}

/// Source medium for an import run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportSourceKind {
    Folder,
    Zip,
}

/// Raw file entry supplied to [`ImportInputTree::from_entries`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportFileEntry {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Severity of an import diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportDiagnosticSeverity {
    /// Blocks saving/opening as a valid Solo project until fixed in the source.
    Error,
    /// Non-blocking publish-readiness or accessibility gap requiring user review/repair.
    Warning,
    /// Informational record of deterministic normalization, rewrites, or dropped source constructs.
    Info,
}

/// Structured diagnostic emitted during static site ingestion and conversion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportDiagnostic {
    pub severity: ImportDiagnosticSeverity,
    pub code: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    pub message: String,
}

impl ImportDiagnostic {
    #[must_use]
    pub fn error(
        code: impl Into<String>,
        path: impl Into<String>,
        route: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity: ImportDiagnosticSeverity::Error,
            code: code.into(),
            path: path.into(),
            route,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn warning(
        code: impl Into<String>,
        path: impl Into<String>,
        route: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity: ImportDiagnosticSeverity::Warning,
            code: code.into(),
            path: path.into(),
            route,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn info(
        code: impl Into<String>,
        path: impl Into<String>,
        route: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity: ImportDiagnosticSeverity::Info,
            code: code.into(),
            path: path.into(),
            route,
            message: message.into(),
        }
    }
}

/// Validate and normalize a relative POSIX path inside an imported source tree.
pub fn normalize_relative_path(
    raw: &str,
    limits: &ImportLimits,
) -> Result<String, ImportDiagnostic> {
    if raw.is_empty() {
        return Err(ImportDiagnostic::error(
            "unsafe_path",
            raw,
            None,
            "import entry path must not be empty",
        ));
    }
    if raw.len() > limits.max_path_bytes {
        return Err(ImportDiagnostic::error(
            "path_too_long",
            raw,
            None,
            format!(
                "path exceeds maximum length of {} bytes",
                limits.max_path_bytes
            ),
        ));
    }
    if raw.bytes().any(|b| b <= 0x1F || b == 0x7F) {
        return Err(ImportDiagnostic::error(
            "unsafe_path",
            raw,
            None,
            "path contains NUL or control characters",
        ));
    }
    if raw.starts_with('/') || raw.contains('\\') {
        return Err(ImportDiagnostic::error(
            "unsafe_path",
            raw,
            None,
            "path must be relative with forward slashes (no leading '/' or '\\')",
        ));
    }
    if raw.contains(':') {
        let bytes = raw.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return Err(ImportDiagnostic::error(
                "unsafe_path",
                raw,
                None,
                "Windows drive-letter paths are rejected",
            ));
        }
        return Err(ImportDiagnostic::error(
            "unsafe_path",
            raw,
            None,
            "colon characters are not permitted in imported relative paths",
        ));
    }

    let segments: Vec<&str> = raw.split('/').collect();
    if segments.len() > limits.max_path_depth {
        return Err(ImportDiagnostic::error(
            "path_depth_exceeded",
            raw,
            None,
            format!(
                "path depth {} exceeds maximum of {}",
                segments.len(),
                limits.max_path_depth
            ),
        ));
    }
    for seg in &segments {
        if seg.is_empty() || *seg == "." || *seg == ".." {
            return Err(ImportDiagnostic::error(
                "unsafe_path",
                raw,
                None,
                format!("unsafe path segment in '{raw}'"),
            ));
        }
    }

    Ok(segments.join("/"))
}

/// Resolve a local reference (`href` or `src`) relative to `base_source_path` inside the import tree.
///
/// Returns `Ok((normalized_path, optional_fragment))` for local relative/root-relative paths.
/// Returns `Err(reason_code)` when traversal escapes root or contains unsafe syntax.
pub fn resolve_local_ref(
    base_source_path: &str,
    raw_ref: &str,
) -> Result<(String, Option<String>), &'static str> {
    let trimmed = raw_ref.trim();
    if trimmed.is_empty() {
        return Err("empty");
    }
    if trimmed.bytes().any(|b| b <= 0x1F || b == 0x7F) || trimmed.contains('\\') {
        return Err("unsafe_path");
    }

    // Split optional `#fragment` and `?query` (query string is ignored for static files).
    let (without_frag, frag) = match trimmed.split_once('#') {
        Some((before, f)) => (before, Some(f.to_string())),
        None => (trimmed, None),
    };
    let path_part = without_frag.split('?').next().unwrap_or("");
    if path_part.is_empty() {
        return Err("fragment_only");
    }

    if path_part.starts_with("//") {
        return Err("remote_url");
    }
    if let Some((scheme, _)) = path_part.split_once(':')
        && !scheme.contains('/')
    {
        if scheme.len() == 1 && scheme.as_bytes()[0].is_ascii_alphabetic() {
            return Err("unsafe_path");
        }
        return Err("scheme_url");
    }

    let mut stack: Vec<String> = if path_part.starts_with('/') {
        Vec::new()
    } else {
        let mut dir_parts: Vec<String> = base_source_path
            .split('/')
            .map(str::to_string)
            .collect();
        dir_parts.pop();
        dir_parts
    };

    let rel_part = path_part.trim_start_matches('/');
    let had_trailing_slash = path_part.ends_with('/');
    for seg in rel_part.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if stack.pop().is_none() {
                return Err("path_traversal");
            }
            continue;
        }
        if seg.contains(':') {
            return Err("unsafe_path");
        }
        stack.push(seg.to_string());
    }

    let mut joined = stack.join("/");
    if had_trailing_slash && !joined.is_empty() {
        joined.push('/');
    }
    Ok((joined, frag))
}

/// Deterministic, validated, normalized in-memory tree of imported source files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportInputTree {
    pub source_kind: ImportSourceKind,
    pub source_name: String,
    pub files: BTreeMap<String, Vec<u8>>,
    pub total_bytes: usize,
}

impl ImportInputTree {
    /// Validate raw entries against `limits`, unwrap a single root wrapper directory if present,
    /// check duplicate and case-colliding paths, and return a deterministic [`ImportInputTree`].
    pub fn from_entries(
        source_kind: ImportSourceKind,
        source_name: impl Into<String>,
        entries: Vec<ImportFileEntry>,
        limits: &ImportLimits,
    ) -> Result<Self, Vec<ImportDiagnostic>> {
        let source_name = source_name.into();
        let mut errors = Vec::new();
        if entries.len() > limits.max_file_count {
            errors.push(ImportDiagnostic::error(
                "file_count_exceeded",
                &source_name,
                None,
                format!(
                    "input contains {} files, exceeding limit of {}",
                    entries.len(),
                    limits.max_file_count
                ),
            ));
            return Err(errors);
        }

        let mut normalized: Vec<(String, Vec<u8>)> = Vec::with_capacity(entries.len());
        let mut total_bytes: usize = 0;

        for entry in entries {
            let norm = match normalize_relative_path(&entry.path, limits) {
                Ok(p) => p,
                Err(diag) => {
                    errors.push(diag);
                    continue;
                }
            };
            if entry.bytes.len() > limits.max_file_bytes {
                errors.push(ImportDiagnostic::error(
                    "file_size_limit_exceeded",
                    &norm,
                    None,
                    format!(
                        "file '{}' is {} bytes, exceeding limit of {} bytes",
                        norm,
                        entry.bytes.len(),
                        limits.max_file_bytes
                    ),
                ));
                continue;
            }
            match total_bytes.checked_add(entry.bytes.len()) {
                Some(next) if next <= limits.max_total_expanded_bytes => {
                    total_bytes = next;
                }
                _ => {
                    errors.push(ImportDiagnostic::error(
                        "expanded_size_limit_exceeded",
                        &norm,
                        None,
                        format!(
                            "total expanded bytes exceed limit of {} bytes",
                            limits.max_total_expanded_bytes
                        ),
                    ));
                    return Err(errors);
                }
            }
            normalized.push((norm, entry.bytes));
        }

        if !errors.is_empty() {
            return Err(errors);
        }

        // Unwrap a single shared wrapper directory (common in `zip -r` and `<input webkitdirectory>`)
        // when every entry sits beneath `<root>/` and `<root>/index.html` (or `.htm`) exists.
        if let Some(prefix) = detect_single_root_prefix(&normalized) {
            let strip_len = prefix.len() + 1;
            for (path, _) in &mut normalized {
                *path = path[strip_len..].to_string();
            }
        }

        let mut files = BTreeMap::new();
        let mut folded = BTreeSet::new();
        for (path, bytes) in normalized {
            if files.contains_key(&path) {
                errors.push(ImportDiagnostic::error(
                    "duplicate_path",
                    &path,
                    None,
                    format!("duplicate entry path '{path}'"),
                ));
                continue;
            }
            let lower = path.to_ascii_lowercase();
            if !folded.insert(lower) {
                errors.push(ImportDiagnostic::error(
                    "path_case_collision",
                    &path,
                    None,
                    format!("case-insensitive path collision for '{path}'"),
                ));
                continue;
            }
            files.insert(path, bytes);
        }

        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            source_kind,
            source_name,
            files,
            total_bytes,
        })
    }

    /// Look up a file by exact normalized relative path.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }
}

fn detect_single_root_prefix(entries: &[(String, Vec<u8>)]) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let first_slash = entries[0].0.find('/')?;
    let candidate = &entries[0].0[..first_slash];
    let prefix_with_slash = format!("{candidate}/");
    if !entries
        .iter()
        .all(|(p, _)| p.starts_with(&prefix_with_slash) && p.len() > prefix_with_slash.len())
    {
        return None;
    }
    let has_root_index = entries.iter().any(|(p, _)| {
        let rest = &p[prefix_with_slash.len()..];
        rest.eq_ignore_ascii_case("index.html") || rest.eq_ignore_ascii_case("index.htm")
    });
    if has_root_index {
        Some(candidate.to_string())
    } else {
        None
    }
}
