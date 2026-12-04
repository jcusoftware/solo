//! Host-only build-time image cropping, responsive resizing, and selective
//! emission of referenced media assets (#99).

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::ImageFormat;
use image::imageops::FilterType;
use sws_compiler::media::{
    effective_dimensions, planned_variant_widths, referenced_media_ids, variant_path,
};
use sws_ir::{MediaAsset, SiteDocument};

fn find_media_source(asset: &MediaAsset, input_path: &Path) -> Result<PathBuf, String> {
    let rel_from_assets = asset.src.trim_start_matches('/').to_string();
    let filename = Path::new(&rel_from_assets)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| asset.id.clone());

    let mut roots = Vec::new();
    if let Some(parent) = input_path.parent() {
        roots.push(parent.to_path_buf());
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    for root in roots {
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
        asset.id,
        asset.src,
        input_path.display()
    ))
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
/// `crop`, resize to responsive widths `[400, 800, 1200]`, and write only
/// referenced assets into `<out_public>/assets/...`.
pub fn materialize_referenced_media(
    doc: &SiteDocument,
    input_path: &Path,
    out_public: &Path,
) -> Result<usize, String> {
    let referenced = referenced_media_ids(doc);
    if referenced.is_empty() {
        return Ok(0);
    }

    let mut written = 0usize;
    for id in referenced {
        let Some(asset) = doc.media.get(&id) else {
            continue;
        };
        let src_path = find_media_source(asset, input_path)?;
        let raw = fs::read(&src_path)
            .map_err(|e| format!("failed to read media '{}': {e}", src_path.display()))?;

        if asset.content_type == "image/avif" {
            let rel = asset.src.trim_start_matches('/');
            let dst = out_public.join(rel);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
            }
            fs::write(&dst, &raw)
                .map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;
            written += 1;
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

        let (eff_w, eff_h) = effective_dimensions(asset);
        let widths = planned_variant_widths(eff_w);
        let cropped_w = cropped.width().max(1);
        let cropped_h = cropped.height().max(1);

        for target_w in widths {
            let target_h = ((u64::from(cropped_h) * u64::from(target_w) + u64::from(cropped_w) / 2)
                / u64::from(cropped_w))
            .max(1) as u32;
            let resized = if target_w == cropped_w && target_h == cropped_h {
                cropped.clone()
            } else {
                cropped.resize_exact(target_w, target_h, FilterType::Triangle)
            };
            let _ = eff_h;

            let mut buf = Cursor::new(Vec::new());
            resized
                .write_to(&mut buf, fmt)
                .map_err(|e| format!("failed to encode media variant '{id}' ({target_w}w): {e}"))?;
            let rel = variant_path(asset, target_w).trim_start_matches('/').to_string();
            let dst = out_public.join(&rel);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
            }
            fs::write(&dst, buf.into_inner())
                .map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;
            written += 1;
        }
    }
    Ok(written)
}
