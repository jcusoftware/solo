//! Integration contract tests for `sws-import` (#83, #84, #85, #86, #87).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sws_assets::hash::sha256_hex;
use sws_import::util::ieee_crc32;
use sws_import::{
    ImportFileEntry, ImportInputTree, ImportLimits, ImportSourceKind,
    import_entries, import_folder, import_source, import_zip_bytes, write_imported_project_atomic,
};
use sws_ir::edit::{Command, CommandBatch, apply_batch};
use sws_ir::{Node, validate_ir};

static SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sws-import-test-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn make_png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let mut crc_buf = Vec::with_capacity(4 + data.len());
        crc_buf.extend_from_slice(tag);
        crc_buf.extend_from_slice(data);
        out.extend_from_slice(&ieee_crc32(&crc_buf).to_be_bytes());
    }

    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(2); // RGB
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    push_chunk(&mut png, b"IHDR", &ihdr);

    let row_bytes = 1 + (width as usize) * 3;
    let mut raw = Vec::with_capacity(row_bytes * (height as usize));
    for _ in 0..height {
        raw.push(0); // filter None
        raw.extend(std::iter::repeat_n(rgb, width as usize).flatten());
    }
    let idat = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    push_chunk(&mut png, b"IDAT", &idat);
    push_chunk(&mut png, b"IEND", &[]);
    png
}

fn make_gif(width: u16, height: u16) -> Vec<u8> {
    let mut gif = Vec::new();
    gif.extend_from_slice(b"GIF89a");
    gif.extend_from_slice(&width.to_le_bytes());
    gif.extend_from_slice(&height.to_le_bytes());
    gif.extend_from_slice(&[0x80, 0x00, 0x00]); // 2-color GCT
    gif.extend_from_slice(&[0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF]);
    gif.push(0x2C);
    gif.extend_from_slice(&0u16.to_le_bytes());
    gif.extend_from_slice(&0u16.to_le_bytes());
    gif.extend_from_slice(&width.to_le_bytes());
    gif.extend_from_slice(&height.to_le_bytes());
    gif.push(0x00);
    gif.push(0x02); // min LZW code size
    gif.extend_from_slice(&[0x02, 0x44, 0x01, 0x00]);
    gif.push(0x3B);
    gif
}

fn make_jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    jpg.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    jpg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
    jpg.extend_from_slice(&height.to_be_bytes());
    jpg.extend_from_slice(&width.to_be_bytes());
    jpg.extend_from_slice(&[0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9]);
    jpg
}

fn make_webp_vp8x(width: u32, height: u32) -> Vec<u8> {
    let mut webp = Vec::new();
    webp.extend_from_slice(b"RIFF");
    webp.extend_from_slice(&22u32.to_le_bytes());
    webp.extend_from_slice(b"WEBP");
    webp.extend_from_slice(b"VP8X");
    webp.extend_from_slice(&10u32.to_le_bytes());
    webp.extend_from_slice(&[0u8; 4]);
    let w_m1 = width - 1;
    let h_m1 = height - 1;
    webp.extend_from_slice(&[
        (w_m1 & 0xFF) as u8,
        ((w_m1 >> 8) & 0xFF) as u8,
        ((w_m1 >> 16) & 0xFF) as u8,
        (h_m1 & 0xFF) as u8,
        ((h_m1 >> 8) & 0xFF) as u8,
        ((h_m1 >> 16) & 0xFF) as u8,
    ]);
    webp
}

struct ZipSpec<'a> {
    path: &'a str,
    bytes: &'a [u8],
    method: u16,
    flags: u16,
    ext_attrs: u32,
    ver_made: u16,
    override_uncomp_size: Option<u32>,
}

fn build_zip(specs: &[ZipSpec<'_>]) -> Vec<u8> {
    let mut archive = Vec::new();
    let mut cd = Vec::new();
    for spec in specs {
        let compressed = if spec.method == 8 {
            miniz_oxide::deflate::compress_to_vec(spec.bytes, 6)
        } else {
            spec.bytes.to_vec()
        };
        let crc = ieee_crc32(spec.bytes);
        let uncomp_len = spec.override_uncomp_size.unwrap_or(spec.bytes.len() as u32);
        let comp_len = compressed.len() as u32;
        let name_bytes = spec.path.as_bytes();
        let local_offset = archive.len() as u32;

        // Local file header
        archive.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
        archive.extend_from_slice(&20u16.to_le_bytes());
        archive.extend_from_slice(&spec.flags.to_le_bytes());
        archive.extend_from_slice(&spec.method.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive.extend_from_slice(&crc.to_le_bytes());
        archive.extend_from_slice(&comp_len.to_le_bytes());
        archive.extend_from_slice(&uncomp_len.to_le_bytes());
        archive.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive.extend_from_slice(name_bytes);
        archive.extend_from_slice(&compressed);

        // Central directory header
        cd.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
        cd.extend_from_slice(&spec.ver_made.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&spec.flags.to_le_bytes());
        cd.extend_from_slice(&spec.method.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&comp_len.to_le_bytes());
        cd.extend_from_slice(&uncomp_len.to_le_bytes());
        cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&spec.ext_attrs.to_le_bytes());
        cd.extend_from_slice(&local_offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }

    let cd_offset = archive.len() as u32;
    let cd_size = cd.len() as u32;
    archive.extend_from_slice(&cd);

    // EOCD
    archive.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
    archive.extend_from_slice(&0u16.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes());
    archive.extend_from_slice(&(specs.len() as u16).to_le_bytes());
    archive.extend_from_slice(&(specs.len() as u16).to_le_bytes());
    archive.extend_from_slice(&cd_size.to_le_bytes());
    archive.extend_from_slice(&cd_offset.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes());
    archive
}

fn find_first_text_uid(nodes: &[Node], needle: &str) -> Option<String> {
    for node in nodes {
        match node {
            Node::Text { uid, value } if value.contains(needle) => return uid.clone(),
            Node::Element { children, .. } => {
                if let Some(found) = find_first_text_uid(children, needle) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

#[test]
fn issue_83_feasibility_folder_import_edit_reopen_and_source_removal() {
    let tmp = TempDir::new("83");
    let src_dir = tmp.path().join("maple-books");
    fs::create_dir_all(src_dir.join("images")).unwrap();

    let banner_png = make_png(8, 6, [30, 90, 140]);
    let banner_sha = sha256_hex(&banner_png);
    let alt_png = make_png(12, 8, [180, 70, 40]);

    fs::write(
        src_dir.join("styles.css"),
        b"body { background: #123456; font-family: fantasy; }\n",
    )
    .unwrap();
    fs::write(src_dir.join("images/banner.png"), &banner_png).unwrap();
    fs::write(
        src_dir.join("index.html"),
        br#"<!doctype html><html lang="en-US"><head><title>Maple Street Books</title><meta name="description" content="Independent neighborhood bookshop on Maple Street."><link rel="stylesheet" href="styles.css"></head><body><header><nav aria-label="Main"><ul><li><a href="index.html">Home</a></li><li><a href="about.html#story">About Us</a></li></ul></nav></header><main><h1>Maple Street Books</h1><p>Curated reads and quiet corners.</p><img src="images/banner.png" alt="Front window display of Maple Street Books"></main><footer><p>412 Maple Street</p></footer></body></html>"#,
    )
    .unwrap();
    fs::write(
        src_dir.join("about.html"),
        br#"<!doctype html><html lang="en-US"><head><title>About Maple Street Books</title><link rel="stylesheet" href="styles.css"></head><body><header><nav aria-label="Main"><ul><li><a href="index.html">Home</a></li></ul></nav></header><main><section id="story"><h1>Our Story</h1><p>Founded as a fictional neighborhood bookshop.</p></section></main><footer><p>Maple Street Books</p></footer></body></html>"#,
    )
    .unwrap();

    let result = import_folder(&src_dir, &ImportLimits::default(), true);
    assert!(result.ok, "import failed: {:?}", result.diagnostics);
    assert_eq!(result.routes.len(), 2);
    assert_eq!(result.assets.len(), 1);
    assert_eq!(result.assets[0].sha256, banner_sha);

    let dest_dir = tmp.path().join("solo-project");
    let staged = write_imported_project_atomic(&result, &dest_dir).expect("stage project");
    assert_eq!(staged.page_count, 2);
    assert_eq!(staged.asset_count, 1);

    // Edit heading and swap image in native Solo IR via canonical reducer, save, then delete source.
    let reopened_str = fs::read_to_string(&staged.ir_path).unwrap();
    let doc: sws_ir::SiteDocument = serde_json::from_str(&reopened_str).unwrap();
    assert!(validate_ir(&doc).is_empty());
    let h1_text_uid = find_first_text_uid(&doc.pages[0].body, "Maple Street Books").expect("h1 text uid");

    let new_asset_id = "imp-replacement-00112233".to_string();
    let new_asset_file = format!("assets/{new_asset_id}.png");
    fs::write(dest_dir.join(&new_asset_file), &alt_png).unwrap();

    let batch = CommandBatch::new(vec![
        Command::SetText {
            uid: h1_text_uid,
            value: "Maple Street Books & Press".to_string(),
        },
        Command::UpsertMediaAsset {
            asset: sws_ir::MediaAsset {
                id: new_asset_id.clone(),
                src: format!("/{new_asset_file}"),
                content_type: "image/png".to_string(),
                bytes: alt_png.len() as u64,
                width: 12,
                height: 8,
                alt: "Updated press showcase photo".to_string(),
                decorative: false,
                focal_point: None,
                crop: None,
                sizes: None,
            },
        },
    ]);
    let (edited_doc, _) = apply_batch(&doc, &batch).expect("apply edit batch");
    fs::write(&staged.ir_path, sws_ir::edit::canonical_json(&edited_doc)).unwrap();

    // Remove the original source folder completely.
    fs::remove_dir_all(&src_dir).unwrap();
    assert!(!src_dir.exists());

    // Reopen saved IR and compile without the source folder.
    let final_doc: sws_ir::SiteDocument =
        serde_json::from_str(&fs::read_to_string(&staged.ir_path).unwrap()).unwrap();
    assert!(final_doc.media.contains_key(&new_asset_id));
    let compiled = sws_compiler::compile_site(
        &final_doc,
        None,
        &sws_compiler::CompileOptions::default(),
    )
    .expect("compile reopened imported project");
    let home_html = compiled.files.get("index.html").unwrap();
    let about_html = compiled.files.get("about/index.html").unwrap();
    let css = compiled.files.get("styles.css").unwrap();

    assert!(home_html.contains("Maple Street Books &amp; Press"), "{home_html}");
    assert!(home_html.contains("href=\"/about#story\""), "{home_html}");
    assert!(!home_html.contains("about.html"), "{home_html}");
    assert!(about_html.contains("Our Story"), "{about_html}");
    assert!(!css.contains("#123456"), "source CSS must never leak: {css}");
}

#[test]
fn issue_84_raster_sniffing_unsafe_paths_collisions_and_determinism() {
    let png = make_png(4, 4, [10, 20, 30]);
    let gif = make_gif(6, 5);
    let jpg = make_jpeg(10, 8);
    let webp = make_webp_vp8x(12, 9);

    // 1. All 4 raster formats (PNG, JPEG, WebP, GIF) + spoofed .png containing SVG + missing asset + remote + data URI.
    let html = br#"<!doctype html><html lang="en"><head><title>Assets Gallery</title></head><body><main><h1>Gallery</h1>
        <img src="img/pic.png" alt="PNG photo">
        <img src="img/anim.gif" alt="GIF photo">
        <img src="img/photo.png" alt="Actually JPEG">
        <img src="img/modern.webp" alt="WebP photo">
        <img src="img/spoofed.png" alt="Fake PNG with SVG">
        <img src="img/missing.png" alt="Missing asset">
        <img src="../outside.png" alt="Traversal asset">
        <img src="https://cdn.example/remote.png" alt="Remote">
        <img src="data:image/png;base64,AAAA" alt="Data URI">
    </main></body></html>"#;

    let entries = vec![
        ImportFileEntry { path: "index.html".into(), bytes: html.to_vec() },
        ImportFileEntry { path: "img/pic.png".into(), bytes: png.clone() },
        ImportFileEntry { path: "img/anim.gif".into(), bytes: gif.clone() },
        ImportFileEntry { path: "img/photo.png".into(), bytes: jpg.clone() },
        ImportFileEntry { path: "img/modern.webp".into(), bytes: webp.clone() },
        ImportFileEntry { path: "img/spoofed.png".into(), bytes: b"<svg onload=alert(1)></svg>".to_vec() },
        ImportFileEntry { path: "fonts/body.woff2".into(), bytes: b"wOF2....".to_vec() },
        ImportFileEntry { path: "video/clip.mp4".into(), bytes: b"\0\0\0\x18ftypmp42".to_vec() },
    ];

    let res_a = import_entries(ImportSourceKind::Folder, "gallery", entries.clone(), &ImportLimits::default(), false);
    let res_b = import_entries(ImportSourceKind::Folder, "gallery", entries, &ImportLimits::default(), false);
    assert!(res_a.ok, "{:?}", res_a.diagnostics);
    assert_eq!(res_a.ir_json, res_b.ir_json, "conversion must be deterministic");
    assert_eq!(res_a.asset_manifest, res_b.asset_manifest);
    assert_eq!(res_a.assets.len(), 4);

    // JPEG stored inside .png was sniffed and stored as .jpg with extension-mismatch warning.
    assert!(res_a.assets.iter().any(|a| a.content_type == "image/jpeg" && a.file.ends_with(".jpg")));
    assert!(res_a.assets.iter().any(|a| a.content_type == "image/gif" && a.data == gif));
    assert!(res_a.assets.iter().any(|a| a.content_type == "image/webp" && a.width == 12 && a.height == 9));
    assert!(res_a.assets.iter().any(|a| a.content_type == "image/png" && a.data == png));

    let codes: Vec<&str> = res_a.diagnostics.iter().map(|d| d.code.as_str()).collect();
    for expected in [
        "asset_extension_mismatch",
        "unsupported_asset_format",
        "missing_asset",
        "unsafe_asset_path",
        "remote_asset_omitted",
        "data_uri_asset_omitted",
        "unsupported_asset_omitted",
    ] {
        assert!(codes.contains(&expected), "missing diagnostic {expected} in {codes:?}");
    }

    // 2. Case collision rejection.
    let case_err = import_entries(
        ImportSourceKind::Folder,
        "collision",
        vec![
            ImportFileEntry { path: "index.html".into(), bytes: b"<h1>Hi</h1>".to_vec() },
            ImportFileEntry { path: "img/Hero.png".into(), bytes: png.clone() },
            ImportFileEntry { path: "img/hero.png".into(), bytes: png },
        ],
        &ImportLimits::default(),
        false,
    );
    assert!(!case_err.ok);
    assert!(case_err.diagnostics.iter().any(|d| d.code == "path_case_collision"));

    // 3. Unsafe input paths rejected (`..`, leading `/`, Windows drive letter, NUL).
    for bad in ["../secret.html", "/etc/passwd", "C:\\site\\index.html", "bad\0.html"] {
        let tree = ImportInputTree::from_entries(
            ImportSourceKind::Folder,
            "bad",
            vec![ImportFileEntry { path: bad.into(), bytes: b"hi".to_vec() }],
            &ImportLimits::default(),
        );
        assert!(tree.is_err(), "expected unsafe path error for {bad:?}");
    }
}

#[test]
fn issue_85_html_conversion_routes_links_collisions_and_missing_alt() {
    let png = make_png(4, 4, [50, 100, 150]);
    let index_html = br#"<!doctype html>
    <html lang="fr">
    <head>
      <title>Accueil Demo</title>
      <meta name="description" content="Description de test.">
      <style>body { color: red; }</style>
    </head>
    <body>
      <script>window.__hack = true;</script>
      <div class="wrapper">
        <h3>Heading starting at H3</h3>
        <p>Hello <b>bold</b> and <i>italic</i> with <a href="guide/index.html#sec">Guide</a> and <a href="missing.html">Broken</a> and <a href="javascript:alert(1)">Bad JS</a>.</p>
        <ul><li>One</li><li>Two</li></ul>
        <blockquote>Quote</blockquote>
        <figure><img src="hero.png"><figcaption>Missing alt stays missing</figcaption></figure>
        <form action="/submit"><input type="text" name="email"><button>Send</button></form>
      </div>
    </body>
    </html>"#;
    let guide_html = br#"<!doctype html><html lang="fr"><head><title>Guide</title></head><body><main><h1 id="sec">Guide</h1><p>Content</p></main></body></html>"#;

    let res = import_entries(
        ImportSourceKind::Folder,
        "site",
        vec![
            ImportFileEntry { path: "index.html".into(), bytes: index_html.to_vec() },
            ImportFileEntry { path: "guide/index.html".into(), bytes: guide_html.to_vec() },
            ImportFileEntry { path: "hero.png".into(), bytes: png },
        ],
        &ImportLimits::default(),
        false,
    );
    assert!(res.ok, "{:?}", res.diagnostics);
    let doc = res.document.as_ref().unwrap();
    assert_eq!(doc.locale, "fr");
    assert_eq!(doc.pages[0].description.as_deref(), Some("Description de test."));
    let ir_json = res.ir_json.as_ref().unwrap();
    assert!(!ir_json.contains("window.__hack"));
    assert!(!ir_json.contains("color: red"));
    assert!(!ir_json.contains("javascript:"));
    assert!(!ir_json.contains("<form"));

    // Verify missing alt was NOT invented, and compiler flags img_missing_alt while IR stays openable.
    assert!(res.diagnostics.iter().any(|d| d.code == "missing_image_alt"));
    assert!(res.diagnostics.iter().any(|d| d.code == "form_omitted_rebuild_manually"));
    assert!(res.diagnostics.iter().any(|d| d.code == "script_omitted"));
    assert!(res.diagnostics.iter().any(|d| d.code == "unresolved_link_target"));
    assert!(res.diagnostics.iter().any(|d| d.code == "heading_repaired"));
    assert!(res.url_rewrites.iter().any(|r| r.original_href == "guide/index.html#sec" && r.rewritten_href == "/guide#sec"));

    let comp_diags = sws_compiler::check_site_diagnostics(doc, None, None, &sws_compiler::CompileOptions::default());
    assert!(
        comp_diags.iter().any(|d| d.code == "img_missing_alt"),
        "compiler must block publish until missing alt is fixed: {comp_diags:?}"
    );

    // Route collision: about.html and about/index.html MUST block with route_collision.
    let collision = import_entries(
        ImportSourceKind::Folder,
        "collide",
        vec![
            ImportFileEntry { path: "index.html".into(), bytes: b"<h1>Home</h1>".to_vec() },
            ImportFileEntry { path: "about.html".into(), bytes: b"<h1>About A</h1>".to_vec() },
            ImportFileEntry { path: "about/index.html".into(), bytes: b"<h1>About B</h1>".to_vec() },
        ],
        &ImportLimits::default(),
        false,
    );
    assert!(!collision.ok);
    assert!(collision.diagnostics.iter().any(|d| d.code == "route_collision"));
}

#[test]
fn issue_86_folder_vs_zip_equivalence_zip_bombs_symlinks_and_atomic_staging() {
    let png = make_png(4, 4, [20, 120, 60]);
    let index_bytes = br#"<!doctype html><html lang="en"><head><title>Equivalence Demo</title></head><body><main><h1>Home</h1><p><a href="about.html">About</a></p><img src="img/logo.png" alt="Logo"></main></body></html>"#;
    let about_bytes = br#"<!doctype html><html lang="en"><head><title>About Demo</title></head><body><main><h1>About</h1></main></body></html>"#;

    let tmp = TempDir::new("86");
    let folder_dir = tmp.path().join("demo");
    fs::create_dir_all(folder_dir.join("img")).unwrap();
    fs::write(folder_dir.join("index.html"), index_bytes).unwrap();
    fs::write(folder_dir.join("about.html"), about_bytes).unwrap();
    fs::write(folder_dir.join("img/logo.png"), &png).unwrap();

    // Equivalent ZIP wrapped inside top-level `demo/` folder (like `zip -r demo.zip demo/`).
    let zip_bytes = build_zip(&[
        ZipSpec { path: "demo/index.html", bytes: index_bytes, method: 8, flags: 0, ext_attrs: 0, ver_made: 0x031E, override_uncomp_size: None },
        ZipSpec { path: "demo/about.html", bytes: about_bytes, method: 8, flags: 0, ext_attrs: 0, ver_made: 0x031E, override_uncomp_size: None },
        ZipSpec { path: "demo/img/logo.png", bytes: &png, method: 0, flags: 0, ext_attrs: 0, ver_made: 0x031E, override_uncomp_size: None },
    ]);
    let zip_path = tmp.path().join("demo.zip");
    fs::write(&zip_path, &zip_bytes).unwrap();

    let res_folder = import_source(&folder_dir, &ImportLimits::default(), false);
    let res_zip = import_source(&zip_path, &ImportLimits::default(), false);
    assert!(res_folder.ok, "{:?}", res_folder.diagnostics);
    assert!(res_zip.ok, "{:?}", res_zip.diagnostics);
    assert_eq!(res_folder.ir_json, res_zip.ir_json);
    assert_eq!(res_folder.asset_manifest, res_zip.asset_manifest);
    assert_eq!(res_folder.diagnostics, res_zip.diagnostics);
    assert_eq!(res_folder.routes, res_zip.routes);
    assert_eq!(res_folder.url_rewrites, res_zip.url_rewrites);

    // 1. Zip bomb (high compression ratio): 200 KB of zeroes compresses < 500 bytes (> 400x).
    let zeros = vec![0u8; 200 * 1024];
    let bomb_zip = build_zip(&[ZipSpec {
        path: "index.html",
        bytes: &zeros,
        method: 8,
        flags: 0,
        ext_attrs: 0,
        ver_made: 0x031E,
        override_uncomp_size: None,
    }]);
    let bomb_res = import_zip_bytes("bomb.zip", &bomb_zip, &ImportLimits::default(), false);
    assert!(!bomb_res.ok);
    assert!(bomb_res.diagnostics.iter().any(|d| d.code == "zip_compression_ratio_exceeded"));

    // 2. Lying header (claims 100 bytes, actually expands past max_file_bytes).
    let small_limits = ImportLimits {
        max_file_bytes: 1024,
        ..ImportLimits::default()
    };
    let big_payload = vec![b'a'; 8192];
    let lying_zip = build_zip(&[ZipSpec {
        path: "index.html",
        bytes: &big_payload,
        method: 8,
        flags: 0,
        ext_attrs: 0,
        ver_made: 0x031E,
        override_uncomp_size: Some(100),
    }]);
    let lying_res = import_zip_bytes("lying.zip", &lying_zip, &small_limits, false);
    assert!(!lying_res.ok);
    assert!(lying_res.diagnostics.iter().any(|d| d.code == "file_size_limit_exceeded"));

    // 3. Symlink entry in ZIP rejected.
    let sym_zip = build_zip(&[ZipSpec {
        path: "index.html",
        bytes: b"/etc/passwd",
        method: 0,
        flags: 0,
        ext_attrs: 0o120777 << 16,
        ver_made: 3 << 8,
        override_uncomp_size: None,
    }]);
    let sym_res = import_zip_bytes("symlink.zip", &sym_zip, &ImportLimits::default(), false);
    assert!(!sym_res.ok);
    assert!(sym_res.diagnostics.iter().any(|d| d.code == "symlink_not_allowed"));

    // 4. Traversal entry in ZIP rejected.
    let trav_zip = build_zip(&[ZipSpec {
        path: "../evil.html",
        bytes: b"<h1>x</h1>",
        method: 0,
        flags: 0,
        ext_attrs: 0,
        ver_made: 0x031E,
        override_uncomp_size: None,
    }]);
    let trav_res = import_zip_bytes("trav.zip", &trav_zip, &ImportLimits::default(), false);
    assert!(!trav_res.ok);
    assert!(trav_res.diagnostics.iter().any(|d| d.code == "unsafe_path"));

    // 5. Encrypted ZIP entry rejected.
    let enc_zip = build_zip(&[ZipSpec {
        path: "index.html",
        bytes: b"<h1>x</h1>",
        method: 0,
        flags: 0x0001,
        ext_attrs: 0,
        ver_made: 0x031E,
        override_uncomp_size: None,
    }]);
    let enc_res = import_zip_bytes("enc.zip", &enc_zip, &ImportLimits::default(), false);
    assert!(!enc_res.ok);
    assert!(enc_res.diagnostics.iter().any(|d| d.code == "encrypted_zip_entry"));

    // 6. Malformed/truncated ZIP rejected.
    let bad_res = import_zip_bytes("bad.zip", b"not a zip at all", &ImportLimits::default(), false);
    assert!(!bad_res.ok);
    assert!(bad_res.diagnostics.iter().any(|d| d.code == "malformed_zip"));

    // 7. Atomic staging refuses blocking error and leaves zero partial directories behind.
    let err_dest = tmp.path().join("should-not-exist");
    assert!(write_imported_project_atomic(&trav_res, &err_dest).is_err());
    assert!(!err_dest.exists());
    for entry in fs::read_dir(tmp.path()).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!name.starts_with(".solo-import-stage-"), "leftover stage dir: {name}");
    }

    // 8. Host symlink in folder rejected.
    #[cfg(unix)]
    {
        let sym_folder = tmp.path().join("sym-folder");
        fs::create_dir_all(&sym_folder).unwrap();
        fs::write(sym_folder.join("index.html"), b"<h1>Hi</h1>").unwrap();
        std::os::unix::fs::symlink(folder_dir.join("about.html"), sym_folder.join("link.html")).unwrap();
        let sym_folder_res = import_folder(&sym_folder, &ImportLimits::default(), false);
        assert!(!sym_folder_res.ok);
        assert!(sym_folder_res.diagnostics.iter().any(|d| d.code == "symlink_not_allowed"));
    }
}

#[test]
fn issue_87_inert_reference_preview_strips_scripts_forms_links_and_external_urls() {
    let png = make_png(4, 4, [200, 100, 50]);
    let html = br#"<!doctype html>
    <html>
    <head>
      <title>Adversarial Ref</title>
      <link rel="stylesheet" href="local.css">
      <link rel="stylesheet" href="https://evil.example/track.css">
      <meta http-equiv="refresh" content="0;url=https://evil.example/">
    </head>
    <body>
      <script>window.__xss = 1;</script>
      <h1 onclick="alert(1)">Heading</h1>
      <a href="https://evil.example/out" target="_top">Leave</a>
      <form action="https://evil.example/steal" method="post"><input name="x"><button>Go</button></form>
      <img src="pic.png" alt="Local">
      <img src="https://evil.example/pixel.png" alt="Tracker">
    </body>
    </html>"#;
    let css = b"@import url('https://evil.example/x.css'); body { color: #222; background: url('pic.png'); } .bad { width: expression(alert(1)); } </style><script>alert(2)</script>";

    let res = import_entries(
        ImportSourceKind::Folder,
        "adv",
        vec![
            ImportFileEntry { path: "index.html".into(), bytes: html.to_vec() },
            ImportFileEntry { path: "local.css".into(), bytes: css.to_vec() },
            ImportFileEntry { path: "pic.png".into(), bytes: png },
        ],
        &ImportLimits::default(),
        true,
    );
    assert!(res.ok);
    assert_eq!(res.reference_previews.len(), 1);
    let preview = &res.reference_previews[0];
    assert!(preview.srcdoc_html.contains("Content-Security-Policy"));
    assert!(preview.srcdoc_html.contains("script-src 'none'"));
    assert!(!preview.srcdoc_html.contains("<script"));
    assert!(!preview.srcdoc_html.contains("onclick="));
    assert!(!preview.srcdoc_html.contains("http-equiv=\"refresh\""));
    assert!(!preview.srcdoc_html.contains(" href=\"https://evil.example"));
    assert!(!preview.srcdoc_html.contains("action=\"https://evil.example"));
    assert!(!preview.srcdoc_html.contains("@import"));
    assert!(preview.srcdoc_html.contains("data-sws-inert-href=\"https://evil.example/out\""));
    assert!(preview.srcdoc_html.contains("data:image/png;base64,"));
    assert!(!preview.omitted_items.is_empty());
}

#[test]
fn issue_86_zip_local_header_offset_overflow_is_malformed_not_panic() {
    let html = br#"<!doctype html><html lang="en"><head><title>Overflow</title></head><body><main><h1>Hi</h1></main></body></html>"#;
    let mut zip = build_zip(&[ZipSpec {
        path: "index.html",
        bytes: html,
        method: 0,
        flags: 0,
        ext_attrs: 0,
        ver_made: 0x031E,
        override_uncomp_size: None,
    }]);

    // Patch the single central-directory record's local file header offset
    // (CD record offset + 42) to a value whose `+ 30` overflows `usize` on
    // wasm32 (32-bit): 0xFFFFFFF7 + 30 wraps there (v0.4.1 review F-01). The
    // reader must return the same `malformed_zip` diagnostic instead of
    // panicking at the add (debug) or slicing out of bounds (release).
    let cd_pos = 30 + "index.html".len() + html.len();
    let bad_local_offset = u32::MAX - 8;
    zip[cd_pos + 42..cd_pos + 46].copy_from_slice(&bad_local_offset.to_le_bytes());

    let res = import_zip_bytes("overflow.zip", &zip, &ImportLimits::default(), false);
    assert!(
        !res.ok,
        "overflow-inducing local_offset must block the import, not panic"
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "malformed_zip" && d.message.contains("corrupt local header")),
        "{:?}",
        res.diagnostics
    );
}

#[test]
fn imported_title_and_description_are_capped_on_char_boundaries() {
    // v0.4.1 review F-07: untrusted <title> / <meta description> must be capped
    // at import time (256 chars / 2 KiB), truncated on char boundaries, and
    // `SiteDocument.name` (derived from the first page title) inherits the cap.
    let big_title = "T".repeat(100 * 1024);
    // 3-byte chars so the 2 KiB byte cap lands mid-character and must back off.
    let big_description = "\u{20AC}".repeat(1000); // 3000 bytes
    let html = format!(
        r#"<!doctype html><html lang="en"><head><title>{big_title}</title><meta name="description" content="{big_description}"></head><body><main><h1>Caps</h1></main></body></html>"#
    );
    let res = import_entries(
        ImportSourceKind::Folder,
        "caps",
        vec![ImportFileEntry {
            path: "index.html".into(),
            bytes: html.into_bytes(),
        }],
        &ImportLimits::default(),
        false,
    );
    assert!(res.ok, "{:?}", res.diagnostics);
    let doc = res.document.as_ref().expect("imported document");
    let page = &doc.pages[0];
    assert_eq!(page.title, "T".repeat(256));
    assert_eq!(
        doc.name.chars().count(),
        256,
        "site name derives from the first page title and must inherit the cap"
    );
    let description = page.description.as_deref().expect("description");
    assert_eq!(description.chars().count(), 682); // floor(2048 / 3)
    assert_eq!(description.len(), 2046); // backed off to a char boundary
}

#[test]
fn directory_index_pages_flag_url_changed() {
    // v0.4.1 review F-19: `about/index.html` -> `/about` changes the public URL
    // and must be flagged (`route_normalized`), while the root `index.html` ->
    // `/` mapping stays unflagged.
    let about = br#"<!doctype html><html lang="en"><head><title>About</title></head><body><main><h1>About</h1></main></body></html>"#;
    let res = import_entries(
        ImportSourceKind::Folder,
        "dir-index",
        vec![
            ImportFileEntry {
                path: "index.html".into(),
                bytes: b"<h1>Home</h1>".to_vec(),
            },
            ImportFileEntry {
                path: "about/index.html".into(),
                bytes: about.to_vec(),
            },
        ],
        &ImportLimits::default(),
        false,
    );
    assert!(res.ok, "{:?}", res.diagnostics);
    let route_flags: Vec<(&str, bool)> = res
        .routes
        .iter()
        .map(|r| (r.source_path.as_str(), r.url_changed))
        .collect();
    assert_eq!(
        route_flags,
        vec![("index.html", false), ("about/index.html", true)]
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "route_normalized" && d.path == "about/index.html"),
        "{:?}",
        res.diagnostics
    );
}
