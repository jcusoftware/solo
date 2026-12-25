//! Identifier, content-type and storage-key validation.
//!
//! Assets are content-addressed by lowercase hex SHA-256. Every id that reaches a
//! storage key or filesystem path passes [`is_id`] / [`is_sha256`] first, and those
//! charsets exclude `/`, `.`, `\` and NUL, so a key can never traverse.

use crate::error::AssetError;

/// Opaque app ids (`workspaces.id`, `sites.id`): 1..=64 chars of `[a-z0-9_-]`.
pub fn is_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Lowercase 64-char hex SHA-256.
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Allowlisted content kinds. SVG, HTML and PDF are deliberately absent: SVG can
/// carry script, and menus must never be PDF-only (AGENTS.md section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentKind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Avif,
    Woff2,
}

impl ContentKind {
    pub const ALL: [ContentKind; 6] = [
        ContentKind::Png,
        ContentKind::Jpeg,
        ContentKind::Gif,
        ContentKind::Webp,
        ContentKind::Avif,
        ContentKind::Woff2,
    ];

    pub fn mime(self) -> &'static str {
        match self {
            ContentKind::Png => "image/png",
            ContentKind::Jpeg => "image/jpeg",
            ContentKind::Gif => "image/gif",
            ContentKind::Webp => "image/webp",
            ContentKind::Avif => "image/avif",
            ContentKind::Woff2 => "font/woff2",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            ContentKind::Png => "png",
            ContentKind::Jpeg => "jpg",
            ContentKind::Gif => "gif",
            ContentKind::Webp => "webp",
            ContentKind::Avif => "avif",
            ContentKind::Woff2 => "woff2",
        }
    }

    pub fn from_mime(mime: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.mime() == mime)
    }

    pub fn from_ext(ext: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.ext() == ext)
    }
}

/// Parse a `Content-Type` header: media type only (parameters are ignored),
/// case-insensitive, and it must be on the allowlist.
pub fn declared_kind(header: Option<&str>) -> Result<ContentKind, AssetError> {
    let mime = header
        .and_then(|h| h.split(';').next())
        .map(|m| m.trim().to_ascii_lowercase())
        .unwrap_or_default();
    ContentKind::from_mime(&mime).ok_or(AssetError::UnsupportedContentType)
}

/// Identify a file by its leading magic bytes.
pub fn sniff(bytes: &[u8]) -> Option<ContentKind> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(ContentKind::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ContentKind::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(ContentKind::Gif)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ContentKind::Webp)
    } else if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(&bytes[8..12], b"avif" | b"avis")
    {
        Some(ContentKind::Avif)
    } else if bytes.starts_with(b"wOF2") {
        Some(ContentKind::Woff2)
    } else {
        None
    }
}

/// The declared type must equal what the bytes actually are.
pub fn check_declared_vs_sniffed(declared: ContentKind, bytes: &[u8]) -> Result<(), AssetError> {
    match sniff(bytes) {
        Some(actual) if actual == declared => Ok(()),
        _ => Err(AssetError::ContentTypeMismatch),
    }
}

/// R2 object key `workspace/site/sha256/reservation`. Every upload writes to its OWN
/// key (the reservation id is unique per request), so concurrent uploads, deletes and
/// reconciliation can never act on each other's object: an object key is referenced by
/// at most one `assets.object_key` row, and only unreferenced keys are ever deleted.
/// Rejects anything that is not a plain id.
pub fn r2_key(
    workspace_id: &str,
    site_id: &str,
    sha256: &str,
    reservation_id: &str,
) -> Option<String> {
    (is_id(workspace_id) && is_id(site_id) && is_sha256(sha256) && is_id(reservation_id))
        .then(|| format!("{workspace_id}/{site_id}/{sha256}/{reservation_id}"))
}

/// Is `name` (a key with its `ws/site/` prefix removed) shaped `sha256/reservation`?
pub fn is_r2_object_name(name: &str) -> bool {
    name.split_once('/')
        .is_some_and(|(sha, rid)| is_sha256(sha) && is_id(rid))
}

/// R2 listing prefix for one site.
pub fn r2_site_prefix(workspace_id: &str, site_id: &str) -> Option<String> {
    (is_id(workspace_id) && is_id(site_id)).then(|| format!("{workspace_id}/{site_id}/"))
}

/// Allowlisted downloadable file kinds served as `attachment` (`#108`).
/// HTML, SVG, JS, and XML are deliberately excluded to prevent stored XSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadKind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Avif,
    Pdf,
    PlainText,
    Csv,
    Zip,
    Mp3,
    Ogg,
    Wav,
}

impl DownloadKind {
    pub const ALL: [DownloadKind; 12] = [
        DownloadKind::Png,
        DownloadKind::Jpeg,
        DownloadKind::Gif,
        DownloadKind::Webp,
        DownloadKind::Avif,
        DownloadKind::Pdf,
        DownloadKind::PlainText,
        DownloadKind::Csv,
        DownloadKind::Zip,
        DownloadKind::Mp3,
        DownloadKind::Ogg,
        DownloadKind::Wav,
    ];

    #[must_use]
    pub const fn mime(self) -> &'static str {
        match self {
            DownloadKind::Png => "image/png",
            DownloadKind::Jpeg => "image/jpeg",
            DownloadKind::Gif => "image/gif",
            DownloadKind::Webp => "image/webp",
            DownloadKind::Avif => "image/avif",
            DownloadKind::Pdf => "application/pdf",
            DownloadKind::PlainText => "text/plain; charset=utf-8",
            DownloadKind::Csv => "text/csv; charset=utf-8",
            DownloadKind::Zip => "application/zip",
            DownloadKind::Mp3 => "audio/mpeg",
            DownloadKind::Ogg => "audio/ogg",
            DownloadKind::Wav => "audio/wav",
        }
    }

    #[must_use]
    pub const fn ext(self) -> &'static str {
        match self {
            DownloadKind::Png => "png",
            DownloadKind::Jpeg => "jpg",
            DownloadKind::Gif => "gif",
            DownloadKind::Webp => "webp",
            DownloadKind::Avif => "avif",
            DownloadKind::Pdf => "pdf",
            DownloadKind::PlainText => "txt",
            DownloadKind::Csv => "csv",
            DownloadKind::Zip => "zip",
            DownloadKind::Mp3 => "mp3",
            DownloadKind::Ogg => "ogg",
            DownloadKind::Wav => "wav",
        }
    }

    #[must_use]
    pub fn from_mime(header: &str) -> Option<Self> {
        let base = header
            .split(';')
            .next()
            .map(|m| m.trim().to_ascii_lowercase())
            .unwrap_or_default();
        match base.as_str() {
            "image/png" => Some(Self::Png),
            "image/jpeg" => Some(Self::Jpeg),
            "image/gif" => Some(Self::Gif),
            "image/webp" => Some(Self::Webp),
            "image/avif" => Some(Self::Avif),
            "application/pdf" => Some(Self::Pdf),
            "text/plain" => Some(Self::PlainText),
            "text/csv" => Some(Self::Csv),
            "application/zip" => Some(Self::Zip),
            "audio/mpeg" => Some(Self::Mp3),
            "audio/ogg" => Some(Self::Ogg),
            "audio/wav" | "audio/x-wav" => Some(Self::Wav),
            _ => None,
        }
    }
}

fn looks_like_markup(bytes: &[u8]) -> bool {
    let sample_len = bytes.len().min(512);
    let Ok(head) = std::str::from_utf8(&bytes[..sample_len]) else {
        return true;
    };
    let lower = head.trim_start().to_ascii_lowercase();
    lower.starts_with("<!doctype")
        || lower.starts_with("<html")
        || lower.starts_with("<svg")
        || lower.starts_with("<script")
        || lower.starts_with("<?xml")
        || lower.contains("<script")
}

/// Sniff leading magic bytes for a [`DownloadKind`]. Text/CSV is only matched
/// when `declared` is text/CSV, valid UTF-8, and free of HTML/SVG/XML signatures.
#[must_use]
pub fn sniff_download(declared: DownloadKind, bytes: &[u8]) -> Option<DownloadKind> {
    if let Some(img) = sniff(bytes) {
        return Some(match img {
            ContentKind::Png => DownloadKind::Png,
            ContentKind::Jpeg => DownloadKind::Jpeg,
            ContentKind::Gif => DownloadKind::Gif,
            ContentKind::Webp => DownloadKind::Webp,
            ContentKind::Avif => DownloadKind::Avif,
            ContentKind::Woff2 => return None,
        });
    }
    if bytes.starts_with(b"%PDF-") {
        Some(DownloadKind::Pdf)
    } else if bytes.starts_with(b"PK\x03\x04") {
        Some(DownloadKind::Zip)
    } else if bytes.starts_with(b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xFF && matches!(bytes[1], 0xFB | 0xF3 | 0xF2))
    {
        Some(DownloadKind::Mp3)
    } else if bytes.starts_with(b"OggS") {
        Some(DownloadKind::Ogg)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        Some(DownloadKind::Wav)
    } else if matches!(declared, DownloadKind::PlainText | DownloadKind::Csv)
        && !bytes.is_empty()
        && std::str::from_utf8(bytes).is_ok()
        && !looks_like_markup(bytes)
    {
        Some(declared)
    } else {
        None
    }
}

/// Sanitize a download filename for `Content-Disposition: attachment; filename="..."`
/// by keeping only ASCII `[A-Za-z0-9._-]`, preventing header/path injection,
/// and enforcing the canonical extension for `kind`.
#[must_use]
pub fn sanitize_download_filename(raw: &str, kind: DownloadKind) -> String {
    let base_name = raw.rsplit(['/', '\\']).next().unwrap_or(raw).trim();
    let stem = base_name
        .rsplit_once('.')
        .map_or(base_name, |(s, _)| s);
    let mut clean: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    while clean.contains("--") {
        clean = clean.replace("--", "-");
    }
    let clean = clean.trim_matches(|c| c == '-' || c == '.');
    let truncated: String = clean.chars().take(48).collect();
    let final_stem = if truncated.is_empty() {
        "download"
    } else {
        truncated.as_str()
    };
    format!("{final_stem}.{}", kind.ext())
}

/// Canonical safe download headers preventing content-type sniffing and inline XSS.
#[must_use]
pub fn safe_download_headers(kind: DownloadKind, filename: &str) -> Vec<(String, String)> {
    let safe_name = sanitize_download_filename(filename, kind);
    vec![
        ("Content-Type".to_string(), kind.mime().to_string()),
        (
            "Content-Disposition".to_string(),
            format!("attachment; filename=\"{safe_name}\""),
        ),
        ("X-Content-Type-Options".to_string(), "nosniff".to_string()),
    ]
}

/// Local store file name `<sha256>.<ext>`.
pub fn local_file_name(sha256: &str, kind: ContentKind) -> Option<String> {
    is_sha256(sha256).then(|| format!("{sha256}.{}", kind.ext()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0];

    #[test]
    fn ids_and_hashes() {
        assert!(is_id("ws-a_1"));
        for bad in ["", "A", "a/b", "..", "a.b", "a b", "a\0", &"a".repeat(65)] {
            assert!(!is_id(bad), "{bad:?}");
        }
        assert!(is_sha256(&"a".repeat(64)));
        for bad in [&"A".repeat(64), &"a".repeat(63), &"g".repeat(64), "../etc"] {
            assert!(!is_sha256(bad), "{bad:?}");
        }
    }

    #[test]
    fn keys_cannot_traverse() {
        let h = "a".repeat(64);
        assert_eq!(r2_key("ws", "s", &h, "r1"), Some(format!("ws/s/{h}/r1")));
        for (w, s, x, r) in [
            ("..", "s", h.as_str(), "r1"),
            ("ws", "a/b", &h, "r1"),
            ("ws", "s", "../x", "r1"),
            ("ws", "s", &h, "../r"),
            ("ws", "s", &h, ""),
        ] {
            assert_eq!(r2_key(w, s, x, r), None);
        }
        assert!(is_r2_object_name(&format!("{h}/r1")));
        for bad in [h.as_str(), "x/r1", &format!("{h}/a/b"), &format!("{h}/")] {
            assert!(!is_r2_object_name(bad), "{bad}");
        }
        assert_eq!(local_file_name("../x", ContentKind::Png), None);
    }

    #[test]
    fn declared_type_allowlist() {
        assert_eq!(
            declared_kind(Some("IMAGE/PNG; charset=x")),
            Ok(ContentKind::Png)
        );
        for bad in [
            Some("image/svg+xml"),
            Some("text/html"),
            Some("application/pdf"),
            Some(""),
            None,
        ] {
            assert_eq!(
                declared_kind(bad),
                Err(AssetError::UnsupportedContentType),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn sniff_matches_and_rejects_mismatch() {
        assert_eq!(sniff(PNG), Some(ContentKind::Png));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(ContentKind::Jpeg));
        assert_eq!(sniff(b"GIF89a.."), Some(ContentKind::Gif));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some(ContentKind::Webp));
        assert_eq!(sniff(b"\0\0\0\x1cftypavif"), Some(ContentKind::Avif));
        assert_eq!(sniff(b"wOF2...."), Some(ContentKind::Woff2));
        assert_eq!(sniff(b"<html><script>"), None);
        assert_eq!(check_declared_vs_sniffed(ContentKind::Png, PNG), Ok(()));
        assert_eq!(
            check_declared_vs_sniffed(ContentKind::Jpeg, PNG),
            Err(AssetError::ContentTypeMismatch)
        );
        assert_eq!(
            check_declared_vs_sniffed(ContentKind::Png, b"<svg onload=x>"),
            Err(AssetError::ContentTypeMismatch)
        );
    }

    #[test]
    fn mime_and_ext_round_trip() {
        for k in ContentKind::ALL {
            assert_eq!(ContentKind::from_mime(k.mime()), Some(k));
            assert_eq!(ContentKind::from_ext(k.ext()), Some(k));
        }
    }

    #[test]
    fn download_kind_blocks_xss_and_sanitizes_filenames() {
        for bad in ["text/html", "image/svg+xml", "application/javascript", "text/xml"] {
            assert_eq!(DownloadKind::from_mime(bad), None, "{bad}");
        }
        assert_eq!(DownloadKind::from_mime("application/pdf"), Some(DownloadKind::Pdf));
        assert_eq!(
            sniff_download(DownloadKind::PlainText, b"<script>alert(1)</script>"),
            None
        );
        assert_eq!(
            sniff_download(DownloadKind::Pdf, b"%PDF-1.7\n"),
            Some(DownloadKind::Pdf)
        );
        assert_eq!(
            sniff_download(DownloadKind::PlainText, b"hello world\n"),
            Some(DownloadKind::PlainText)
        );
        assert_eq!(
            sanitize_download_filename("../../evil\"\r\nname.html", DownloadKind::Pdf),
            "evil-name.pdf"
        );
        let headers = safe_download_headers(DownloadKind::Pdf, "menu/guide.pdf");
        assert!(headers.contains(&("Content-Type".to_string(), "application/pdf".to_string())));
        assert!(headers.contains(&(
            "Content-Disposition".to_string(),
            "attachment; filename=\"guide.pdf\"".to_string()
        )));
        assert!(headers.contains(&("X-Content-Type-Options".to_string(), "nosniff".to_string())));
    }
}
