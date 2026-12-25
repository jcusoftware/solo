//! Safe attachment download handler for `GET /api/downloads/:sha256` (`#108`).
//!
//! Serves allowlisted non-HTML/non-SVG files with verified SHA-256 integrity,
//! `Content-Disposition: attachment`, `X-Content-Type-Options: nosniff`, and
//! sanitized filenames.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sws_assets::hash::sha256_hex;
use sws_assets::validate::{
    DownloadKind, is_sha256, safe_download_headers, sniff_download,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadManifestEntry {
    pub filename: String,
    pub content_type: String,
    pub asset_path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadsManifest {
    #[serde(default)]
    pub files: BTreeMap<String, DownloadManifestEntry>,
}

/// Parse `downloads-manifest.json` and look up an entry by lowercase SHA-256.
#[must_use]
pub fn lookup_manifest_entry(manifest_json: &str, sha256: &str) -> Option<DownloadManifestEntry> {
    if !is_sha256(sha256) {
        return None;
    }
    let manifest: DownloadsManifest = serde_json::from_str(manifest_json).ok()?;
    let entry = manifest.files.get(sha256)?;
    if !entry.asset_path.starts_with('/') || entry.asset_path.starts_with("//") || entry.asset_path.contains("..") {
        return None;
    }
    Some(entry.clone())
}

/// Verify declared MIME type, magic-byte sniffing, and SHA-256 integrity.
pub fn verify_download_bytes(
    declared_mime: &str,
    expected_sha256: &str,
    bytes: &[u8],
) -> Result<DownloadKind, &'static str> {
    let kind = DownloadKind::from_mime(declared_mime).ok_or("unsupported_content_type")?;
    let sniffed = sniff_download(kind, bytes).ok_or("content_type_mismatch")?;
    if sniffed != kind {
        return Err("content_type_mismatch");
    }
    if sha256_hex(bytes) != expected_sha256 {
        return Err("integrity_check_failed");
    }
    Ok(kind)
}

/// Build safe response headers `(Content-Type, Content-Disposition, X-Content-Type-Options)`.
#[must_use]
pub fn build_download_response_headers(
    kind: DownloadKind,
    filename: &str,
) -> Vec<(String, String)> {
    safe_download_headers(kind, filename)
}

#[cfg(target_arch = "wasm32")]
pub mod wasm {
    use sws_security::headers::API_CACHE_CONTROL;
    use sws_security::response::error_body;
    use sws_security::worker_utils::json_response;
    use worker::{Env, Method, Request, Response, Result};

    use super::{
        build_download_response_headers, lookup_manifest_entry, verify_download_bytes,
    };

    pub async fn handle(req: &Request, env: &Env, sha: &str) -> Result<Response> {
        let url = req.url()?;
        let origin = url.origin().ascii_serialization();
        let manifest_url = format!("{origin}/downloads-manifest.json");
        let assets = env.assets("ASSETS")?;
        let mut manifest_resp = assets
            .fetch_request(Request::new(&manifest_url, Method::Get)?)
            .await?;
        if manifest_resp.status_code() != 200 {
            return json_response(404, &error_body("not_found"));
        }
        let manifest_text = manifest_resp.text().await?;
        let Some(entry) = lookup_manifest_entry(&manifest_text, sha) else {
            return json_response(404, &error_body("not_found"));
        };

        let asset_url = format!("{origin}{}", entry.asset_path);
        let mut asset_resp = assets
            .fetch_request(Request::new(&asset_url, Method::Get)?)
            .await?;
        if asset_resp.status_code() != 200 {
            return json_response(404, &error_body("not_found"));
        }
        let bytes = asset_resp.bytes().await?;
        let kind = match verify_download_bytes(&entry.content_type, sha, &bytes) {
            Ok(k) => k,
            Err(code) => return json_response(400, &error_body(code)),
        };

        let resp = Response::from_bytes(bytes)?.with_status(200);
        let hdrs = resp.headers();
        for (name, value) in build_download_response_headers(kind, &entry.filename) {
            hdrs.set(&name, &value)?;
        }
        hdrs.set("Cache-Control", API_CACHE_CONTROL)?;
        Ok(resp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_valid_pdf_and_rejects_tampered_or_html_payloads() {
        let pdf = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n";
        let sha = sha256_hex(pdf);
        let manifest = serde_json::json!({
            "files": {
                &sha: {
                    "filename": "../menu/seasonal.pdf",
                    "content_type": "application/pdf",
                    "asset_path": format!("/assets/{sha}.pdf")
                }
            }
        })
        .to_string();

        let entry = lookup_manifest_entry(&manifest, &sha).expect("found");
        let kind = verify_download_bytes(&entry.content_type, &sha, pdf).expect("verified");
        assert_eq!(kind, DownloadKind::Pdf);

        let headers = build_download_response_headers(kind, &entry.filename);
        assert!(headers.contains(&(
            "Content-Disposition".to_string(),
            "attachment; filename=\"seasonal.pdf\"".to_string()
        )));
        assert!(headers.contains(&("Content-Type".to_string(), "application/pdf".to_string())));

        // Tampered bytes fail integrity check.
        assert_eq!(
            verify_download_bytes(&entry.content_type, &sha, b"%PDF-1.7\ntampered"),
            Err("integrity_check_failed")
        );
        // HTML disguised as text/plain fails sniffing.
        let html = b"<html><script>alert(1)</script></html>";
        let html_sha = sha256_hex(html);
        assert_eq!(
            verify_download_bytes("text/plain", &html_sha, html),
            Err("content_type_mismatch")
        );
    }
}
