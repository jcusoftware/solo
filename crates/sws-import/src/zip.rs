//! Bounded, pure-Rust ZIP archive reader built over `miniz_oxide` (#86).
//!
//! Enforces archive size, entry count, path safety, symlink rejection,
//! compression ratio, and bounded DEFLATE inflation (`decompress_to_vec_with_limit`)
//! identically on host and `wasm32`.

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

use crate::input::{
    ImportDiagnostic, ImportFileEntry, ImportInputTree, ImportLimits, ImportSourceKind,
    normalize_relative_path,
};
use crate::util::ieee_crc32;

const EOCD_SIG: [u8; 4] = [0x50, 0x4B, 0x05, 0x06];
const CD_SIG: [u8; 4] = [0x50, 0x4B, 0x01, 0x02];
const LFH_SIG: [u8; 4] = [0x50, 0x4B, 0x03, 0x04];

fn read_u16(buf: &[u8], off: usize) -> Option<u16> {
    let slice = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(buf: &[u8], off: usize) -> Option<u32> {
    let slice = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Parse and validate a ZIP byte buffer into a normalized [`ImportInputTree`].
pub fn read_zip_to_tree(
    source_name: &str,
    zip_bytes: &[u8],
    limits: &ImportLimits,
) -> Result<ImportInputTree, Vec<ImportDiagnostic>> {
    if zip_bytes.len() > limits.max_archive_bytes {
        return Err(vec![ImportDiagnostic::error(
            "archive_too_large",
            source_name,
            None,
            format!(
                "ZIP archive is {} bytes, exceeding limit of {} bytes",
                zip_bytes.len(),
                limits.max_archive_bytes
            ),
        )]);
    }
    if zip_bytes.len() < 22 {
        return Err(vec![ImportDiagnostic::error(
            "malformed_zip",
            source_name,
            None,
            "ZIP archive is truncated (smaller than 22-byte header)",
        )]);
    }

    let min_eocd = zip_bytes.len().saturating_sub(22 + 65_535);
    let mut eocd_pos = None;
    let mut i = zip_bytes.len() - 22;
    loop {
        if zip_bytes[i..i + 4] == EOCD_SIG
            && let Some(comment_len) = read_u16(zip_bytes, i + 20)
            && i + 22 + usize::from(comment_len) == zip_bytes.len()
        {
            eocd_pos = Some(i);
            break;
        }
        if i <= min_eocd {
            break;
        }
        i -= 1;
    }

    let Some(eocd) = eocd_pos else {
        return Err(vec![ImportDiagnostic::error(
            "malformed_zip",
            source_name,
            None,
            "missing or invalid ZIP End-of-Central-Directory record",
        )]);
    };

    let disk = read_u16(zip_bytes, eocd + 4).unwrap_or(0);
    let cd_disk = read_u16(zip_bytes, eocd + 6).unwrap_or(0);
    let entries_disk = read_u16(zip_bytes, eocd + 8).unwrap_or(0);
    let total_entries = read_u16(zip_bytes, eocd + 10).unwrap_or(0);
    let cd_size = read_u32(zip_bytes, eocd + 12).unwrap_or(0) as usize;
    let cd_offset = read_u32(zip_bytes, eocd + 16).unwrap_or(0) as usize;

    if disk != 0
        || cd_disk != 0
        || entries_disk != total_entries
        || total_entries == u16::MAX
        || cd_size == u32::MAX as usize
        || cd_offset == u32::MAX as usize
    {
        return Err(vec![ImportDiagnostic::error(
            "malformed_zip",
            source_name,
            None,
            "multi-disk or ZIP64 archives are not supported",
        )]);
    }

    let Some(cd_end) = cd_offset.checked_add(cd_size) else {
        return Err(vec![ImportDiagnostic::error(
            "malformed_zip",
            source_name,
            None,
            "ZIP central directory bounds overflow",
        )]);
    };
    if cd_end > eocd {
        return Err(vec![ImportDiagnostic::error(
            "malformed_zip",
            source_name,
            None,
            "ZIP central directory extends past end of archive",
        )]);
    }

    let max_zip_records = limits.max_file_count.saturating_mul(2).saturating_add(64);
    if usize::from(total_entries) > max_zip_records {
        return Err(vec![ImportDiagnostic::error(
            "file_count_exceeded",
            source_name,
            None,
            format!(
                "ZIP declares {total_entries} entries, exceeding maximum ({max_zip_records})"
            ),
        )]);
    }

    let mut entries = Vec::new();
    let mut running_expanded: usize = 0;
    let mut cursor = cd_offset;

    for _ in 0..total_entries {
        if cursor + 46 > cd_end || zip_bytes[cursor..cursor + 4] != CD_SIG {
            return Err(vec![ImportDiagnostic::error(
                "malformed_zip",
                source_name,
                None,
                "corrupt ZIP central directory entry",
            )]);
        }

        let ver_made = read_u16(zip_bytes, cursor + 4).unwrap_or(0);
        let flags = read_u16(zip_bytes, cursor + 8).unwrap_or(0);
        let method = read_u16(zip_bytes, cursor + 10).unwrap_or(0);
        let crc32 = read_u32(zip_bytes, cursor + 16).unwrap_or(0);
        let comp_size = read_u32(zip_bytes, cursor + 20).unwrap_or(0) as usize;
        let uncomp_size = read_u32(zip_bytes, cursor + 24).unwrap_or(0) as usize;
        let name_len = usize::from(read_u16(zip_bytes, cursor + 28).unwrap_or(0));
        let extra_len = usize::from(read_u16(zip_bytes, cursor + 30).unwrap_or(0));
        let comment_len = usize::from(read_u16(zip_bytes, cursor + 32).unwrap_or(0));
        let ext_attrs = read_u32(zip_bytes, cursor + 38).unwrap_or(0);
        let local_offset = read_u32(zip_bytes, cursor + 42).unwrap_or(0) as usize;

        let record_end = cursor
            .checked_add(46)
            .and_then(|v| v.checked_add(name_len))
            .and_then(|v| v.checked_add(extra_len))
            .and_then(|v| v.checked_add(comment_len));
        let Some(next_cursor) = record_end.filter(|&e| e <= cd_end) else {
            return Err(vec![ImportDiagnostic::error(
                "malformed_zip",
                source_name,
                None,
                "ZIP central directory entry extends past directory end",
            )]);
        };

        let name_bytes = &zip_bytes[cursor + 46..cursor + 46 + name_len];
        let Ok(raw_name) = std::str::from_utf8(name_bytes) else {
            return Err(vec![ImportDiagnostic::error(
                "unsafe_path",
                source_name,
                None,
                "ZIP entry filename is not valid UTF-8",
            )]);
        };
        cursor = next_cursor;

        // Reject Unix/macOS symlinks (`S_IFLNK = 0o120000`).
        let creator_os = ver_made >> 8;
        if matches!(creator_os, 3 | 19) {
            let unix_mode = (ext_attrs >> 16) & 0o170000;
            if unix_mode == 0o120000 {
                return Err(vec![ImportDiagnostic::error(
                    "symlink_not_allowed",
                    raw_name,
                    None,
                    format!("symbolic link '{raw_name}' is not allowed in imported archives"),
                )]);
            }
        }

        if flags & 0x0041 != 0 {
            return Err(vec![ImportDiagnostic::error(
                "encrypted_zip_entry",
                raw_name,
                None,
                format!("encrypted ZIP entry '{raw_name}' is not supported"),
            )]);
        }

        if raw_name.ends_with('/') {
            let trimmed_dir = raw_name.trim_end_matches('/');
            if trimmed_dir.is_empty() {
                return Err(vec![ImportDiagnostic::error(
                    "unsafe_path",
                    raw_name,
                    None,
                    "unsafe root directory entry '/' in ZIP",
                )]);
            }
            if let Err(diag) = normalize_relative_path(trimmed_dir, limits) {
                return Err(vec![diag]);
            }
            continue;
        }

        let norm_path = match normalize_relative_path(raw_name, limits) {
            Ok(p) => p,
            Err(diag) => return Err(vec![diag]),
        };

        if entries.len() >= limits.max_file_count {
            return Err(vec![ImportDiagnostic::error(
                "file_count_exceeded",
                &norm_path,
                None,
                format!(
                    "ZIP exceeds maximum of {} file entries",
                    limits.max_file_count
                ),
            )]);
        }

        if !matches!(method, 0 | 8) {
            return Err(vec![ImportDiagnostic::error(
                "unsupported_zip_compression",
                &norm_path,
                None,
                format!("unsupported ZIP compression method {method} for '{norm_path}'"),
            )]);
        }

        if uncomp_size > limits.max_file_bytes {
            return Err(vec![ImportDiagnostic::error(
                "file_size_limit_exceeded",
                &norm_path,
                None,
                format!(
                    "ZIP entry '{norm_path}' declares {uncomp_size} bytes, exceeding limit of {} bytes",
                    limits.max_file_bytes
                ),
            )]);
        }

        if method == 0 && comp_size != uncomp_size {
            return Err(vec![ImportDiagnostic::error(
                "malformed_zip",
                &norm_path,
                None,
                format!("stored ZIP entry '{norm_path}' has mismatched compressed/uncompressed sizes"),
            )]);
        }

        if method == 8
            && uncomp_size > 4096
            && (comp_size == 0 || uncomp_size / comp_size > limits.max_compression_ratio)
        {
            return Err(vec![ImportDiagnostic::error(
                "zip_compression_ratio_exceeded",
                &norm_path,
                None,
                format!(
                    "ZIP entry '{norm_path}' exceeds maximum {}x compression ratio",
                    limits.max_compression_ratio
                ),
            )]);
        }

        // Check local file header and extract compressed slice. `local_offset`
        // is attacker-controlled, so mirror the checked arithmetic used above:
        // a raw `+ 30` overflows `usize` (32-bit) on wasm32 and traps instead
        // of returning the diagnostic below.
        if !matches!(local_offset.checked_add(30), Some(end) if end <= cd_offset)
            || zip_bytes[local_offset..local_offset + 4] != LFH_SIG
        {
            return Err(vec![ImportDiagnostic::error(
                "malformed_zip",
                &norm_path,
                None,
                format!("corrupt local header for ZIP entry '{norm_path}'"),
            )]);
        }
        let lf_name_len = usize::from(read_u16(zip_bytes, local_offset + 26).unwrap_or(0));
        let lf_extra_len = usize::from(read_u16(zip_bytes, local_offset + 28).unwrap_or(0));
        let Some(data_start) = local_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(lf_name_len))
            .and_then(|v| v.checked_add(lf_extra_len))
        else {
            return Err(vec![ImportDiagnostic::error(
                "malformed_zip",
                &norm_path,
                None,
                "ZIP local header overflow",
            )]);
        };
        let Some(data_end) = data_start.checked_add(comp_size) else {
            return Err(vec![ImportDiagnostic::error(
                "malformed_zip",
                &norm_path,
                None,
                "ZIP payload bounds overflow",
            )]);
        };
        if data_end > cd_offset {
            return Err(vec![ImportDiagnostic::error(
                "malformed_zip",
                &norm_path,
                None,
                format!("ZIP payload for '{norm_path}' extends past central directory"),
            )]);
        }

        let compressed = &zip_bytes[data_start..data_end];
        let decompressed = if method == 0 {
            compressed.to_vec()
        } else {
            match decompress_to_vec_with_limit(compressed, limits.max_file_bytes) {
                Ok(out) => out,
                Err(err) if err.status == TINFLStatus::HasMoreOutput => {
                    return Err(vec![ImportDiagnostic::error(
                        "file_size_limit_exceeded",
                        &norm_path,
                        None,
                        format!(
                            "ZIP entry '{norm_path}' expanded past per-file limit of {} bytes",
                            limits.max_file_bytes
                        ),
                    )]);
                }
                Err(_) => {
                    return Err(vec![ImportDiagnostic::error(
                        "malformed_zip",
                        &norm_path,
                        None,
                        format!("failed to inflate ZIP entry '{norm_path}'"),
                    )]);
                }
            }
        };

        if decompressed.len() != uncomp_size {
            return Err(vec![ImportDiagnostic::error(
                "malformed_zip",
                &norm_path,
                None,
                format!(
                    "ZIP entry '{norm_path}' expanded to {} bytes (declared {uncomp_size})",
                    decompressed.len()
                ),
            )]);
        }

        if method == 8
            && decompressed.len() > 4096
            && (comp_size == 0 || decompressed.len() / comp_size > limits.max_compression_ratio)
        {
            return Err(vec![ImportDiagnostic::error(
                "zip_compression_ratio_exceeded",
                &norm_path,
                None,
                format!(
                    "ZIP entry '{norm_path}' exceeded maximum {}x compression ratio",
                    limits.max_compression_ratio
                ),
            )]);
        }

        match running_expanded.checked_add(decompressed.len()) {
            Some(next) if next <= limits.max_total_expanded_bytes => {
                running_expanded = next;
            }
            _ => {
                return Err(vec![ImportDiagnostic::error(
                    "expanded_size_limit_exceeded",
                    &norm_path,
                    None,
                    format!(
                        "total expanded ZIP payload exceeds limit of {} bytes",
                        limits.max_total_expanded_bytes
                    ),
                )]);
            }
        }

        if ieee_crc32(&decompressed) != crc32 {
            return Err(vec![ImportDiagnostic::error(
                "malformed_zip",
                &norm_path,
                None,
                format!("CRC-32 mismatch for ZIP entry '{norm_path}'"),
            )]);
        }

        entries.push(ImportFileEntry {
            path: norm_path,
            bytes: decompressed,
        });
    }

    if cursor != cd_end {
        return Err(vec![ImportDiagnostic::error(
            "malformed_zip",
            source_name,
            None,
            "trailing bytes in ZIP central directory",
        )]);
    }

    ImportInputTree::from_entries(ImportSourceKind::Zip, source_name, entries, limits)
}
