//! Portable raster image validation, magic-byte dimension sniffing, and deterministic manifest generation (#84).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sws_assets::hash::sha256_hex;
use sws_assets::validate::{ContentKind, sniff};
use sws_ir::validate::{CARDLESS_MAX_MEDIA_BYTES, CARDLESS_MAX_SITE_MEDIA_BYTES};

use crate::input::{ImportDiagnostic, ImportInputTree, resolve_local_ref};
use crate::util::sanitize_slug_segment;

const MAX_IMAGE_DIM: u32 = 16_384;

/// Deterministic manifest describing copied portable raster assets (`assets-manifest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetManifest {
    pub format: String,
    pub total_bytes: u64,
    pub entries: Vec<AssetManifestEntry>,
}

/// One deterministic asset entry in [`AssetManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetManifestEntry {
    pub id: String,
    pub src: String,
    pub file: String,
    pub content_type: String,
    pub sha256: String,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub source_paths: Vec<String>,
}

/// In-memory portable asset bytes paired with its manifest metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedAsset {
    pub id: String,
    pub src: String,
    pub file: String,
    pub content_type: String,
    pub sha256: String,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub source_paths: Vec<String>,
    #[serde(skip)]
    pub data: Vec<u8>,
}

/// True for the 4 raster image formats allowed in v0.4 static import.
#[must_use]
pub const fn is_allowlisted_raster(kind: ContentKind) -> bool {
    matches!(
        kind,
        ContentKind::Png | ContentKind::Jpeg | ContentKind::Webp | ContentKind::Gif
    )
}

/// Inspect image headers in pure Rust (PNG, GIF, WebP, JPEG) to extract `(width, height)`.
#[must_use]
pub fn sniff_raster_dimensions(kind: ContentKind, bytes: &[u8]) -> Option<(u32, u32)> {
    let dims = match kind {
        ContentKind::Png => parse_png_dims(bytes)?,
        ContentKind::Gif => parse_gif_dims(bytes)?,
        ContentKind::Webp => parse_webp_dims(bytes)?,
        ContentKind::Jpeg => parse_jpeg_dims(bytes)?,
        ContentKind::Avif | ContentKind::Woff2 => return None,
    };
    if dims.0 == 0 || dims.1 == 0 || dims.0 > MAX_IMAGE_DIM || dims.1 > MAX_IMAGE_DIM {
        return None;
    }
    Some(dims)
}

fn parse_png_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((w, h))
}

fn parse_gif_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 10 {
        return None;
    }
    let w = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
    let h = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    Some((w, h))
}

fn parse_webp_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 {
        return None;
    }
    match &bytes[12..16] {
        b"VP8X" => {
            let w = 1 + (u32::from(bytes[24]) | (u32::from(bytes[25]) << 8) | (u32::from(bytes[26]) << 16));
            let h = 1 + (u32::from(bytes[27]) | (u32::from(bytes[28]) << 8) | (u32::from(bytes[29]) << 16));
            Some((w, h))
        }
        b"VP8L" => {
            if bytes.len() < 25 || bytes[20] != 0x2F {
                return None;
            }
            let b0 = u32::from(bytes[21]);
            let b1 = u32::from(bytes[22]);
            let b2 = u32::from(bytes[23]);
            let b3 = u32::from(bytes[24]);
            let bits = b0 | (b1 << 8) | (b2 << 16) | (b3 << 24);
            let w = 1 + (bits & 0x3FFF);
            let h = 1 + ((bits >> 14) & 0x3FFF);
            Some((w, h))
        }
        b"VP8 " => {
            if bytes.len() < 30 || bytes[23..26] != [0x9D, 0x01, 0x2A] {
                return None;
            }
            let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF);
            Some((w, h))
        }
        _ => None,
    }
}

fn parse_jpeg_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 1 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0x00 || (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
            if marker == 0xD9 {
                break;
            }
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof {
            if seg_len < 7 {
                return None;
            }
            let h = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
            let w = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
            return Some((w, h));
        }
        i += seg_len;
    }
    None
}

fn extension_matches_kind(path: &str, kind: ContentKind) -> bool {
    let ext = path
        .rsplit('.')
        .next()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match kind {
        ContentKind::Png => ext == "png",
        ContentKind::Jpeg => matches!(ext.as_str(), "jpg" | "jpeg"),
        ContentKind::Webp => ext == "webp",
        ContentKind::Gif => ext == "gif",
        ContentKind::Avif => ext == "avif",
        ContentKind::Woff2 => ext == "woff2",
    }
}

fn file_stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

/// Deterministic deduplicating collector for allowlisted raster images.
pub struct AssetCollector {
    by_sha: BTreeMap<String, ImportedAsset>,
    path_to_sha: BTreeMap<String, String>,
    used_ids: BTreeSet<String>,
    total_bytes: u64,
    diagnosed_sources: BTreeSet<String>,
}

impl Default for AssetCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetCollector {
    #[must_use]
    pub fn new() -> Self {
        Self {
            by_sha: BTreeMap::new(),
            path_to_sha: BTreeMap::new(),
            used_ids: BTreeSet::new(),
            total_bytes: 0,
            diagnosed_sources: BTreeSet::new(),
        }
    }

    /// Resolve and ingest a local `<img src="...">` relative to `page_source_path`.
    /// Returns `Some(ImportedAsset)` when valid and allowlisted; otherwise emits a clear diagnostic.
    pub fn resolve_image_ref(
        &mut self,
        tree: &ImportInputTree,
        page_source_path: &str,
        page_route: Option<&str>,
        raw_src: &str,
        diagnostics: &mut Vec<ImportDiagnostic>,
    ) -> Option<ImportedAsset> {
        let trimmed = raw_src.trim();
        if trimmed.is_empty() {
            diagnostics.push(ImportDiagnostic::warning(
                "missing_image_src",
                page_source_path,
                page_route.map(str::to_string),
                "image element has an empty src attribute and was omitted",
            ));
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("data:") {
            diagnostics.push(ImportDiagnostic::warning(
                "data_uri_asset_omitted",
                page_source_path,
                page_route.map(str::to_string),
                "inline data: image URI is out of scope for v0.4 import and was omitted",
            ));
            return None;
        }
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//") {
            diagnostics.push(ImportDiagnostic::warning(
                "remote_asset_omitted",
                page_source_path,
                page_route.map(str::to_string),
                format!("remote image '{trimmed}' was omitted (Solo never fetches remote assets)"),
            ));
            return None;
        }

        let (resolved_path, _frag) = match resolve_local_ref(page_source_path, trimmed) {
            Ok(v) => v,
            Err(reason) => {
                diagnostics.push(ImportDiagnostic::warning(
                    "unsafe_asset_path",
                    page_source_path,
                    page_route.map(str::to_string),
                    format!("unsafe local image reference '{trimmed}' ({reason}) was omitted"),
                ));
                return None;
            }
        };

        self.ingest_tree_image(tree, &resolved_path, page_source_path, page_route, diagnostics)
    }

    /// Sniff, validate, deduplicate, and register an existing file inside `tree` as a portable raster asset.
    pub fn ingest_tree_image(
        &mut self,
        tree: &ImportInputTree,
        resolved_path: &str,
        context_path: &str,
        page_route: Option<&str>,
        diagnostics: &mut Vec<ImportDiagnostic>,
    ) -> Option<ImportedAsset> {
        if let Some(sha) = self.path_to_sha.get(resolved_path) {
            return self.by_sha.get(sha).cloned();
        }

        let Some(bytes) = tree.get(resolved_path) else {
            diagnostics.push(ImportDiagnostic::warning(
                "missing_asset",
                context_path,
                page_route.map(str::to_string),
                format!("referenced local image '{resolved_path}' was not found in the import source"),
            ));
            return None;
        };

        let Some(kind) = sniff(bytes).filter(|k| is_allowlisted_raster(*k)) else {
            if self.diagnosed_sources.insert(resolved_path.to_string()) {
                diagnostics.push(ImportDiagnostic::warning(
                    "unsupported_asset_format",
                    resolved_path,
                    page_route.map(str::to_string),
                    format!(
                        "asset '{resolved_path}' is not an allowlisted raster image (PNG, JPEG, WebP, GIF) and was omitted"
                    ),
                ));
            }
            return None;
        };

        let Some((width, height)) = sniff_raster_dimensions(kind, bytes) else {
            if self.diagnosed_sources.insert(resolved_path.to_string()) {
                diagnostics.push(ImportDiagnostic::warning(
                    "invalid_image_dimensions",
                    resolved_path,
                    page_route.map(str::to_string),
                    format!("raster image '{resolved_path}' has malformed or zero dimensions and was omitted"),
                ));
            }
            return None;
        };

        let size = bytes.len() as u64;
        if size == 0 || size > CARDLESS_MAX_MEDIA_BYTES {
            if self.diagnosed_sources.insert(resolved_path.to_string()) {
                diagnostics.push(ImportDiagnostic::warning(
                    "asset_too_large",
                    resolved_path,
                    page_route.map(str::to_string),
                    format!(
                        "image '{resolved_path}' is {size} B, exceeding the {CARDLESS_MAX_MEDIA_BYTES} B Solo asset cap"
                    ),
                ));
            }
            return None;
        }

        if !extension_matches_kind(resolved_path, kind)
            && self.diagnosed_sources.insert(format!("ext:{resolved_path}"))
        {
            diagnostics.push(ImportDiagnostic::warning(
                "asset_extension_mismatch",
                resolved_path,
                page_route.map(str::to_string),
                format!(
                    "image '{resolved_path}' sniffed as {}; copied using canonical '.{}' extension",
                    kind.mime(),
                    kind.ext()
                ),
            ));
        }

        let sha = sha256_hex(bytes);
        if let Some(existing) = self.by_sha.get_mut(&sha) {
            if !existing.source_paths.iter().any(|p| p == resolved_path) {
                existing.source_paths.push(resolved_path.to_string());
                existing.source_paths.sort();
            }
            self.path_to_sha.insert(resolved_path.to_string(), sha.clone());
            return Some(existing.clone());
        }

        if self.total_bytes.saturating_add(size) > CARDLESS_MAX_SITE_MEDIA_BYTES {
            if self.diagnosed_sources.insert(resolved_path.to_string()) {
                diagnostics.push(ImportDiagnostic::warning(
                    "site_media_budget_exceeded",
                    resolved_path,
                    page_route.map(str::to_string),
                    format!(
                        "adding '{resolved_path}' would exceed the {CARDLESS_MAX_SITE_MEDIA_BYTES} B Solo site media cap"
                    ),
                ));
            }
            return None;
        }

        let stem = sanitize_slug_segment(file_stem(resolved_path), 24, "image");
        let base_id = format!("imp-{stem}-{}", &sha[..8]);
        let mut id = base_id.clone();
        let mut suffix = 2usize;
        while !self.used_ids.insert(id.clone()) {
            id = format!("{base_id}-{suffix}");
            suffix += 1;
        }

        let file = format!("assets/{id}.{}", kind.ext());
        let src = format!("/{file}");
        let asset = ImportedAsset {
            id,
            src,
            file,
            content_type: kind.mime().to_string(),
            sha256: sha.clone(),
            bytes: size,
            width,
            height,
            source_paths: vec![resolved_path.to_string()],
            data: bytes.to_vec(),
        };
        self.total_bytes += size;
        self.path_to_sha.insert(resolved_path.to_string(), sha.clone());
        self.by_sha.insert(sha, asset.clone());
        Some(asset)
    }

    /// Consume collected assets into sorted deterministic vectors + [`AssetManifest`].
    #[must_use]
    pub fn finish(self) -> (Vec<ImportedAsset>, AssetManifest) {
        let mut assets: Vec<ImportedAsset> = self.by_sha.into_values().collect();
        assets.sort_by(|a, b| a.id.cmp(&b.id));
        let entries = assets
            .iter()
            .map(|a| AssetManifestEntry {
                id: a.id.clone(),
                src: a.src.clone(),
                file: a.file.clone(),
                content_type: a.content_type.clone(),
                sha256: a.sha256.clone(),
                bytes: a.bytes,
                width: a.width,
                height: a.height,
                source_paths: a.source_paths.clone(),
            })
            .collect();
        let manifest = AssetManifest {
            format: "sws-asset-manifest-v1".to_string(),
            total_bytes: self.total_bytes,
            entries,
        };
        (assets, manifest)
    }
}

/// Emit diagnostics for non-HTML, non-CSS files in `tree` that are out of scope (SVG, fonts, video, etc.)
/// or unused raster files not referenced by HTML `<img>` elements.
pub fn diagnose_non_html_files(
    tree: &ImportInputTree,
    referenced_paths: &BTreeSet<String>,
    diagnostics: &mut Vec<ImportDiagnostic>,
) {
    for (path, bytes) in &tree.files {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".html") || lower.ends_with(".htm") || lower.ends_with(".css") {
            continue;
        }
        if referenced_paths.contains(path) {
            continue;
        }
        if let Some(kind) = sniff(bytes)
            && is_allowlisted_raster(kind)
        {
            diagnostics.push(ImportDiagnostic::info(
                "unreferenced_raster_asset",
                path,
                None,
                format!("raster image '{path}' was not referenced by any HTML <img> and was not copied"),
            ));
        } else {
            diagnostics.push(ImportDiagnostic::info(
                "unsupported_asset_omitted",
                path,
                None,
                format!(
                    "non-raster source asset '{path}' (SVG, font, video, or other file) is out of scope for v0.4 and was omitted"
                ),
            ));
        }
    }
}
