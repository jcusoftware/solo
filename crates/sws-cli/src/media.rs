//! Host-only build-time image cropping, responsive resizing, byte-identity
//! verification, and selective emission of referenced media assets (#84, #99).

use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::{Component, Path, PathBuf};

use image::ImageFormat;
use image::imageops::FilterType;
use sws_assets::hash::sha256_hex;
use sws_assets::validate::sniff;
use sws_compiler::media::{
    effective_dimensions, planned_variant_widths, referenced_direct_asset_paths,
    referenced_media_ids, variant_path,
};
use sws_import::{AssetManifest, AssetManifestEntry};
use sws_ir::{MediaAsset, SiteDocument};

fn load_manifest_near(input_path: &Path) -> Result<Option<BTreeMap<String, AssetManifestEntry>>, String> {
    let Some(parent) = input_path.parent() else {
        return Ok(None);
    };
    let manifest_path = parent.join("assets-manifest.json");
    if !manifest_path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("failed to read '{}': {e}", manifest_path.display()))?;
    let manifest: AssetManifest = serde_json::from_str(&text)
        .map_err(|e| format!("invalid assets-manifest.json '{}': {e}", manifest_path.display()))?;
    let mut by_src = BTreeMap::new();
    let mut entry_bytes_sum = 0u64;
    for entry in manifest.entries {
        if by_src.contains_key(&entry.src) {
            return Err(format!(
                "duplicate asset src '{}' in assets-manifest.json '{}'",
                entry.src,
                manifest_path.display()
            ));
        }
        entry_bytes_sum = entry_bytes_sum.checked_add(entry.bytes).ok_or_else(|| {
            format!("assets-manifest.json '{}' entry byte sum overflows u64", manifest_path.display())
        })?;
        by_src.insert(entry.src.clone(), entry);
    }
    if entry_bytes_sum != manifest.total_bytes {
        return Err(format!(
            "assets-manifest.json '{}' total_bytes {} does not match entry bytes sum {entry_bytes_sum}",
            manifest_path.display(),
            manifest.total_bytes
        ));
    }
    Ok(Some(by_src))
}

/// Resolve an asset reference to a safe relative path. Absolute references must
/// live under the `/assets/` namespace — the same contract `validate_ir` enforces
/// for media src — instead of being silently rebased onto the project root.
pub(crate) fn safe_rel_asset(rel: &str) -> Result<PathBuf, String> {
    let raw = rel.trim();
    if raw.starts_with('/') && !raw.starts_with("/assets/") {
        return Err(format!("unsafe asset path '{rel}'"));
    }
    let trimmed = raw.trim_start_matches('/');
    if trimmed.is_empty() || trimmed.contains('\\') || trimmed.contains(':') {
        return Err(format!("unsafe asset path '{rel}'"));
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(p) => clean.push(p),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("unsafe asset path '{rel}'"));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(format!("empty asset path '{rel}'"));
    }
    Ok(clean)
}

fn find_asset_file_near(raw_src: &str, id_hint: &str, input_path: &Path) -> Result<PathBuf, String> {
    let rel_from_assets = safe_rel_asset(raw_src)?;
    let filename = rel_from_assets
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| id_hint.to_string());

    let mut roots = Vec::new();
    if let Some(parent) = input_path.parent() {
        roots.push(parent.to_path_buf());
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    for root in roots {
        // Candidate order matters: the full relative path wins first. The bare
        // `.solo` staging fallbacks may substitute a same-named file from a
        // different directory; that is deliberate and safe because
        // `verify_against_manifest` enforces byte identity (SHA-256 +
        // content-type) whenever a project manifest exists, so a substituted
        // file can only pass when it is identical to the verified asset.
        // Manifest-less projects keep the pre-#84 opt-in (unverified) behavior.
        for candidate in [
            root.join(&rel_from_assets),
            root.join(".solo").join("assets").join(&filename),
            root.join(".solo").join(&rel_from_assets),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(format!(
        "referenced media asset '{}' ({}) source file not found near '{}'",
        id_hint,
        raw_src,
        input_path.display()
    ))
}

fn find_media_source(asset: &MediaAsset, input_path: &Path) -> Result<PathBuf, String> {
    find_asset_file_near(&asset.src, &asset.id, input_path)
}

/// Verify raw asset bytes against the project `assets-manifest.json`.
///
/// A missing manifest keeps the historical opt-in behavior (no verification).
/// When a manifest EXISTS, verification fails closed: the asset must have an
/// entry, and SHA-256, content-type, and magic-byte sniff must all agree
/// (F-05). `declared_content_type` is `Some` for `doc.media` assets (cross-checked
/// against the entry) and `None` for direct `/assets/...` references, where the
/// manifest entry is the only content-type declaration.
fn verify_against_manifest(
    src: &str,
    declared_content_type: Option<&str>,
    raw: &[u8],
    manifest: Option<&BTreeMap<String, AssetManifestEntry>>,
) -> Result<(), String> {
    let Some(map) = manifest else {
        return Ok(());
    };
    let Some(entry) = map.get(src) else {
        return Err(format!(
            "asset '{src}' has no entry in assets-manifest.json; refusing to copy unverified asset bytes"
        ));
    };
    let actual_sha = sha256_hex(raw);
    if actual_sha != entry.sha256 {
        return Err(format!(
            "asset '{src}' SHA-256 mismatch against assets-manifest.json (expected {}, got {actual_sha})",
            entry.sha256
        ));
    }
    if let Some(declared) = declared_content_type
        && declared != entry.content_type
    {
        return Err(format!(
            "asset '{src}' content_type mismatch against assets-manifest.json"
        ));
    }
    if let Some(sniffed) = sniff(raw)
        && sniffed.mime() != entry.content_type
    {
        return Err(format!(
            "asset '{src}' magic bytes ({}) do not match declared content_type '{}'",
            sniffed.mime(),
            entry.content_type
        ));
    }
    Ok(())
}

fn target_image_format(content_type: &str) -> Result<ImageFormat, String> {
    match content_type {
        "image/png" => Ok(ImageFormat::Png),
        "image/jpeg" => Ok(ImageFormat::Jpeg),
        "image/webp" => Ok(ImageFormat::WebP),
        other => Err(format!(
            "cannot resize unsupported build-time image format '{other}'"
        )),
    }
}

/// Decode referenced media originals (without mutating them), apply normalized
/// `crop`, resize to responsive widths `[400, 800, 1200]`, preserve exact raw
/// bytes when uncropped at original size (plus passthrough GIF/AVIF), and write
/// only referenced assets into `<out_public>/assets/...`.
pub fn materialize_referenced_media(
    doc: &SiteDocument,
    input_path: &Path,
    out_public: &Path,
) -> Result<usize, String> {
    let referenced = referenced_media_ids(doc);
    let direct_paths = referenced_direct_asset_paths(doc);
    if referenced.is_empty() && direct_paths.is_empty() {
        return Ok(0);
    }

    let manifest = load_manifest_near(input_path)?;
    let mut written = 0usize;

    for id in referenced {
        let Some(asset) = doc.media.get(&id) else {
            continue;
        };
        let src_path = find_media_source(asset, input_path)?;
        let raw = fs::read(&src_path)
            .map_err(|e| format!("failed to read media '{}': {e}", src_path.display()))?;
        verify_against_manifest(
            &asset.src,
            Some(&asset.content_type),
            &raw,
            manifest.as_ref(),
        )?;

        // Always copy the exact original raster asset to `<out_public>/<asset.src>` so byte
        // identity is preserved across build & export.
        let orig_rel = safe_rel_asset(&asset.src)?;
        let orig_dst = out_public.join(&orig_rel);
        if let Some(parent) = orig_dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        fs::write(&orig_dst, &raw)
            .map_err(|e| format!("failed to write '{}': {e}", orig_dst.display()))?;
        written += 1;

        if matches!(asset.content_type.as_str(), "image/avif" | "image/gif") {
            continue;
        }

        let fmt = target_image_format(&asset.content_type)?;
        let decoded = image::load_from_memory(&raw)
            .map_err(|e| format!("failed to decode '{}': {e}", src_path.display()))?;

        let src_w = decoded.width().max(1);
        let src_h = decoded.height().max(1);
        let cropped = if let Some(crop) = &asset.crop {
            let cx = ((f64::from(src_w) * crop.x).round() as u32).min(src_w.saturating_sub(1));
            let cy = ((f64::from(src_h) * crop.y).round() as u32).min(src_h.saturating_sub(1));
            let max_w = src_w.saturating_sub(cx).max(1);
            let max_h = src_h.saturating_sub(cy).max(1);
            let cw = ((f64::from(src_w) * crop.width).round() as u32).clamp(1, max_w);
            let ch = ((f64::from(src_h) * crop.height).round() as u32).clamp(1, max_h);
            decoded.crop_imm(cx, cy, cw, ch)
        } else {
            decoded
        };

        let (eff_w, _eff_h) = effective_dimensions(asset);
        let widths = planned_variant_widths(eff_w);
        let cropped_w = cropped.width().max(1);
        let cropped_h = cropped.height().max(1);

        for target_w in widths {
            let target_h = ((u64::from(cropped_h) * u64::from(target_w) + u64::from(cropped_w) / 2)
                / u64::from(cropped_w))
            .max(1) as u32;
            let rel = safe_rel_asset(&variant_path(asset, target_w))?;
            let dst = out_public.join(&rel);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
            }

            if asset.crop.is_none() && target_w == cropped_w && target_h == cropped_h {
                fs::write(&dst, &raw)
                    .map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;
            } else {
                let resized = if target_w == cropped_w && target_h == cropped_h {
                    cropped.clone()
                } else {
                    cropped.resize_exact(target_w, target_h, FilterType::Triangle)
                };
                let mut buf = Cursor::new(Vec::new());
                resized
                    .write_to(&mut buf, fmt)
                    .map_err(|e| format!("failed to encode media variant '{id}' ({target_w}w): {e}"))?;
                fs::write(&dst, buf.into_inner())
                    .map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;
            }
            written += 1;
        }
    }

    for rel_path in direct_paths {
        // Manifest `src` keys are absolute (`/assets/...`); direct references
        // arrive with the leading slash trimmed.
        let manifest_src = format!("/{rel_path}");
        let src_path = find_asset_file_near(&rel_path, &rel_path, input_path)?;
        let raw = fs::read(&src_path)
            .map_err(|e| format!("failed to read direct asset '{}': {e}", src_path.display()))?;
        verify_against_manifest(&manifest_src, None, &raw, manifest.as_ref())?;
        let safe_rel = safe_rel_asset(&rel_path)?;
        let dst = out_public.join(&safe_rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        fs::write(&dst, &raw)
            .map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;
        written += 1;
    }

    Ok(written)
}

/// Copy referenced project media originals into `<export_outdir>/assets/...` and emit
/// `<export_outdir>/assets-manifest.json` so exported `site.ir.json` stays self-contained
/// after the original project directory is removed (#83, #84).
pub fn copy_referenced_project_assets(
    doc: &SiteDocument,
    input_path: &Path,
    export_outdir: &Path,
) -> Result<(), String> {
    let referenced = referenced_media_ids(doc);
    let direct_paths = referenced_direct_asset_paths(doc);
    if referenced.is_empty() && direct_paths.is_empty() {
        return Ok(());
    }

    let existing_manifest = load_manifest_near(input_path)?;
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;

    for id in referenced {
        let Some(asset) = doc.media.get(&id) else {
            continue;
        };
        let src_path = find_media_source(asset, input_path)?;
        let raw = fs::read(&src_path)
            .map_err(|e| format!("failed to read project media '{}': {e}", src_path.display()))?;
        verify_against_manifest(
            &asset.src,
            Some(&asset.content_type),
            &raw,
            existing_manifest.as_ref(),
        )?;

        let rel = safe_rel_asset(&asset.src)?;
        let dst = export_outdir.join(&rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        if fs::canonicalize(&src_path).ok() != fs::canonicalize(&dst).ok() {
            fs::write(&dst, &raw)
                .map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;
        }
        let sha = sha256_hex(&raw);
        let size = raw.len() as u64;
        total_bytes += size;
        let source_paths = existing_manifest
            .as_ref()
            .and_then(|m| m.get(&asset.src))
            .map(|e| e.source_paths.clone())
            .unwrap_or_default();
        entries.push(AssetManifestEntry {
            id: asset.id.clone(),
            src: asset.src.clone(),
            file: rel.to_string_lossy().replace('\\', "/"),
            content_type: asset.content_type.clone(),
            sha256: sha,
            bytes: size,
            width: asset.width,
            height: asset.height,
            source_paths,
        });
    }

    for rel_path in direct_paths {
        let manifest_src = format!("/{rel_path}");
        if entries.iter().any(|e| e.src == manifest_src) {
            // Already exported as referenced media with the same src; emitting
            // it twice would produce a manifest with duplicate src entries.
            continue;
        }
        let src_path = find_asset_file_near(&rel_path, &rel_path, input_path)?;
        let raw = fs::read(&src_path)
            .map_err(|e| format!("failed to read direct asset '{}': {e}", src_path.display()))?;
        verify_against_manifest(&manifest_src, None, &raw, existing_manifest.as_ref())?;
        let rel = safe_rel_asset(&rel_path)?;
        let dst = export_outdir.join(&rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        if fs::canonicalize(&src_path).ok() != fs::canonicalize(&dst).ok() {
            fs::write(&dst, &raw)
                .map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;
        }
        // The exported manifest must describe direct assets too (#84). Only
        // carry over entries the project manifest already vouches for; a
        // manifest-less project stays opt-in and emits no manifest.
        if let Some(existing) = existing_manifest
            .as_ref()
            .and_then(|m| m.get(&manifest_src))
        {
            let mut entry = existing.clone();
            entry.sha256 = sha256_hex(&raw);
            entry.bytes = raw.len() as u64;
            total_bytes += entry.bytes;
            entries.push(entry);
        }
    }

    if !entries.is_empty() {
        let manifest = AssetManifest {
            format: "sws-asset-manifest-v1".to_string(),
            total_bytes,
            entries,
        };
        let json = serde_json::to_string_pretty(&manifest)
            .map_err(|e| format!("failed to serialize export assets-manifest.json: {e}"))?
            + "\n";
        fs::write(export_outdir.join("assets-manifest.json"), json.as_bytes())
            .map_err(|e| format!("failed to write export assets-manifest.json: {e}"))?;
    }

    Ok(())
}
