//! Unit and integration tests for `sws-cli` and the stdio MCP server.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use sws_ir::{SiteDocument, validate_ir};
#[cfg(feature = "pack-hospitality")]
use sws_pack_hospitality::abc::lint_json_value;
#[cfg(feature = "pack-hospitality")]
use sws_pack_hospitality::venue::{VenueManifest, validate_venue};
#[cfg(feature = "pack-hospitality")]
use sws_security::headers::render_headers_file;
use sws_security::headers::SECURITY_HEADERS;

use crate::commands::{
    CheckReport, cmd_build, cmd_check, cmd_export, cmd_init, default_registry, run_checks_on_value,
};
use crate::mcp::serve_mcp;
use crate::templates::{MIGRATION_0001_INIT_SQL, starter_site_document};
#[cfg(feature = "pack-hospitality")]
use crate::templates::starter_hospitality_venue;

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("sws-cli-test-{label}-{pid}-{id}"));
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

#[test]
fn init_generic_creates_valid_accessible_site_ir() {
    let dir = TempDir::new("init-generic");
    let target = dir.path().join("site");
    cmd_init(&target, None).expect("solo init should succeed");

    let ir_path = target.join("site.ir.json");
    let readme_path = target.join("README.md");
    assert!(ir_path.exists());
    assert!(readme_path.exists());

    let raw_str = fs::read_to_string(&ir_path).expect("read site.ir.json");
    let doc: SiteDocument = serde_json::from_str(&raw_str).expect("parse SiteDocument");
    assert!(
        validate_ir(&doc).is_empty(),
        "starter IR must pass validate_ir: {:?}",
        validate_ir(&doc)
    );
    assert!(cmd_check(&ir_path, None, false).expect("check runs"));

    // Core SWS generic starter must stay free of hospitality/Virginia references.
    let lower = raw_str.to_ascii_lowercase();
    assert!(!lower.contains("virginia"));
    assert!(!lower.contains("shirlington"));
    assert!(!lower.contains("hospitality"));
}

#[cfg(feature = "pack-hospitality")]
#[test]
fn init_hospitality_creates_valid_fictional_venue() {
    let dir = TempDir::new("init-hospitality");
    let target = dir.path().join("venue");
    cmd_init(&target, Some("hospitality")).expect("solo init --pack hospitality should succeed");

    let venue_path = target.join("venue.json");
    let readme_path = target.join("README.md");
    assert!(venue_path.exists());
    assert!(readme_path.exists());

    let raw_str = fs::read_to_string(&venue_path).expect("read venue.json");
    let venue: VenueManifest = serde_json::from_str(&raw_str).expect("parse VenueManifest");
    let errors = validate_venue(&venue);
    assert!(errors.is_empty(), "starter venue errors: {errors:?}");
    assert!(venue.nap.website.ends_with(".example"));
    assert!(venue.nap.email.ends_with(".example"));
    assert!(venue.nap.phone.contains("555-01"));

    let raw_val: Value = serde_json::from_str(&raw_str).expect("parse JSON");
    assert!(lint_json_value(&raw_val).is_empty());
    assert!(cmd_check(&venue_path, None, false).expect("check passes"));
}

#[cfg(not(feature = "pack-hospitality"))]
#[test]
fn core_cli_without_pack_feature_stays_domain_agnostic() {
    assert!(default_registry().list().is_empty());
    let dir = TempDir::new("init-no-pack");
    let err = cmd_init(dir.path(), Some("hospitality")).unwrap_err();
    assert!(err.contains("pack-hospitality"), "{err}");
}

#[test]
fn init_rejects_unknown_pack() {
    let dir = TempDir::new("init-bad-pack");
    let err = cmd_init(dir.path(), Some("unknown-pack")).unwrap_err();
    assert!(err.contains("unsupported pack"));
}

#[test]
fn build_and_build_check_round_trip_and_detect_staleness() {
    let dir = TempDir::new("build-check");
    let site_dir = dir.path().join("src");
    let out_dir = dir.path().join("public");
    cmd_init(&site_dir, None).expect("init");
    let ir_path = site_dir.join("site.ir.json");

    cmd_build(&ir_path, &out_dir, false).expect("initial build");
    assert!(out_dir.join("index.html").exists());
    assert!(out_dir.join("404.html").exists());
    assert!(out_dir.join("styles.css").exists());
    assert!(out_dir.join("robots.txt").exists());
    assert!(out_dir.join("sitemap.xml").exists());
    assert!(out_dir.join("_headers").exists());
    assert!(out_dir.join("js/forms.js").exists());

    // Exact match passes `--check`.
    cmd_build(&ir_path, &out_dir, true).expect("build --check passes");

    // Mutating output fails `--check`.
    let index_path = out_dir.join("index.html");
    let original_index = fs::read_to_string(&index_path).expect("read index.html");
    fs::write(&index_path, format!("{original_index}\n<!-- stale -->")).expect("tamper");
    let stale_err = cmd_build(&ir_path, &out_dir, true).unwrap_err();
    assert!(stale_err.contains("missing or out of date"));

    // Deleting a file also fails `--check`.
    fs::remove_file(&index_path).expect("remove index.html");
    let missing_err = cmd_build(&ir_path, &out_dir, true).unwrap_err();
    assert!(missing_err.contains("missing or out of date"));
}

#[cfg(feature = "pack-hospitality")]
#[test]
fn build_compiles_hospitality_demo_manifest() {
    let dir = TempDir::new("build-demo-venue");
    let out_dir = dir.path().join("public");
    let demo_venue = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packs/hospitality/demo/venue.json");

    cmd_build(&demo_venue, &out_dir, false).expect("build demo venue");
    assert!(out_dir.join("index.html").exists());
    assert!(out_dir.join("styles.css").exists());
    cmd_build(&demo_venue, &out_dir, true).expect("build --check demo venue");

    // Issue #32: the newsletter form emits a <noscript> notice with mailto/tel paths.
    let html = fs::read_to_string(out_dir.join("index.html")).expect("read index.html");
    assert!(html.contains("<noscript><p>This form requires JavaScript for spam verification"), "{html}");
    assert!(html.contains("<a href=\"mailto:hello@shirlington-hearth.example\">"), "{html}");
    assert!(html.contains("<a href=\"tel:+17035550142\">"), "{html}");
    assert!(html.contains("instead.</p></noscript>"), "{html}");
}

#[cfg(feature = "pack-hospitality")]
#[test]
fn build_emits_events_assets_only_when_enabled() {
    use sws_pack_hospitality::events::EVENTS_CLIENT_JS;
    use sws_pack_hospitality::venue::{EventsConfig, EventsSource, SchedulingConfig};

    let dir = TempDir::new("events-assets");
    let venue_path = dir.path().join("venue.json");

    // Without scheduling.events nothing events-related is emitted.
    let out_dir = dir.path().join("out-disabled");
    fs::write(
        &venue_path,
        serde_json::to_string(&starter_hospitality_venue()).expect("serialize starter"),
    )
    .expect("write venue");
    cmd_build(&venue_path, &out_dir, false).expect("build starter venue");
    assert!(!out_dir.join("events/index.html").exists());
    assert!(!out_dir.join("events-config.json").exists());
    assert!(!out_dir.join("js/events-client.js").exists());

    // Enabling scheduling.events emits the page, marker config, and client script.
    let out_dir = dir.path().join("out-enabled");
    let mut venue = starter_hospitality_venue();
    venue.scheduling = Some(SchedulingConfig {
        events: Some(EventsConfig {
            enabled: true,
            source: EventsSource::D1OrCms,
            google_calendar_id: None,
            timezone: "America/New_York".to_string(),
        }),
        bookings: None,
        table_booking: None,
    });
    let slug = venue.slug.clone();
    fs::write(
        &venue_path,
        serde_json::to_string(&venue).expect("serialize venue"),
    )
    .expect("write venue");
    cmd_build(&venue_path, &out_dir, false).expect("build events venue");
    cmd_build(&venue_path, &out_dir, true).expect("build --check events venue");

    let html = fs::read_to_string(out_dir.join("events/index.html")).expect("read events.html");
    assert!(html.contains("<h1>Upcoming free events</h1>"), "{html}");
    assert!(html.contains(r#"<p id="event-status" class="form-status" role="status"></p>"#), "{html}");
    assert!(html.contains(r#"data-timezone="America/New_York""#), "{html}");
    assert!(html.contains("<a href=\"/api/events\">View the event data</a>"), "{html}");
    assert!(html.contains("<script src=\"/js/events-client.js\" defer></script>"), "{html}");
    let index = fs::read_to_string(out_dir.join("index.html")).expect("read index.html");
    assert!(index.contains("<a href=\"/events\">Events</a>"), "{index}");
    let sitemap = fs::read_to_string(out_dir.join("sitemap.xml")).expect("read sitemap.xml");
    assert!(sitemap.contains("<loc>"), "{sitemap}");

    let config = fs::read_to_string(out_dir.join("events-config.json")).expect("read config");
    assert_eq!(
        config,
        format!("{{\"enabled\":true,\"source\":\"d1_or_cms\",\"tenant\":\"{slug}\"}}\n")
    );
    let client = fs::read_to_string(out_dir.join("js/events-client.js")).expect("read client js");
    assert_eq!(client, EVENTS_CLIENT_JS);
}

#[cfg(feature = "pack-hospitality")]
#[test]
fn check_validates_demo_venue_headers_and_abc_bad_fixture() {
    let dir = TempDir::new("check");
    let demo_venue = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packs/hospitality/demo/venue.json");
    let abc_bad = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packs/hospitality/tools/fixtures/abc-bad.json");

    let headers_ok = dir.path().join("_headers");
    fs::write(&headers_ok, render_headers_file()).expect("write _headers");
    assert!(
        cmd_check(&demo_venue, Some(&headers_ok), false).expect("check demo venue + headers"),
        "clean demo venue with matching _headers must pass"
    );

    // Tampered _headers must fail.
    let headers_bad = dir.path().join("_headers.bad");
    fs::write(&headers_bad, "/*\n  X-Frame-Options: SAMEORIGIN\n").expect("write bad headers");
    assert!(
        !cmd_check(&demo_venue, Some(&headers_bad), false).expect("check runs"),
        "mismatched _headers must fail"
    );

    // Partial fixture `abc-bad.json` must fail with ABC findings.
    let raw_bad: Value =
        serde_json::from_str(&fs::read_to_string(&abc_bad).expect("read abc-bad.json"))
            .expect("parse abc-bad.json");
    let report = run_checks_on_value(&raw_bad, "abc-bad.json", None, &default_registry());
    assert!(!report.ok);
    assert_eq!(report.kind, "partial_json");
    assert!(report.errors.is_empty(), "partial fixture should not emit IR parse errors: {:?}", report.errors);
    assert!(
        report.plugin_findings.iter().any(|f| f.code == "bottomless"),
        "expected bottomless finding: {:?}",
        report.plugin_findings
    );
    assert!(
        report
            .plugin_findings
            .iter()
            .any(|f| f.code == "happy_hour_late_end"),
        "expected happy_hour_late_end finding"
    );
    assert!(!cmd_check(&abc_bad, None, true).expect("check --json runs"));
}

#[test]
fn check_rejects_broken_site_ir() {
    let mut doc = starter_site_document();
    doc.slug = "INVALID_SLUG!".to_string();
    let val = serde_json::to_value(&doc).expect("serialize");
    let report = run_checks_on_value(&val, "broken.ir.json", None, &default_registry());
    assert!(!report.ok);
    assert!(report.summary.error_count > 0);
}

#[test]
fn starter_site_uses_forms_contact_js_island_and_baseline_styles() {
    let dir = TempDir::new("starter-site");
    let site_dir = dir.path().join("src");
    let out_dir = dir.path().join("public");
    cmd_init(&site_dir, None).expect("init generic");
    let ir_path = site_dir.join("site.ir.json");
    cmd_build(&ir_path, &out_dir, false).expect("build starter");

    let html = fs::read_to_string(out_dir.join("index.html")).expect("read index.html");
    assert!(html.contains("action=\"/api/forms/contact\""), "{html}");
    assert!(html.contains("js-api-form"), "{html}");
    assert!(html.contains("name=\"website\""), "{html}");
    assert!(html.contains("cf-turnstile"), "{html}");
    assert!(!html.contains("/api/inquire"), "{html}");

    // Issue #32: Turnstile-protected form carries an accessible <noscript> notice.
    assert!(html.contains("<noscript><p>This form requires JavaScript for spam verification"), "{html}");
    assert!(html.contains("</noscript>"), "{html}");

    let css = fs::read_to_string(out_dir.join("styles.css")).expect("read styles.css");
    assert!(css.contains(".skip-link"), "{css}");
    assert!(css.contains(":focus-visible"), "{css}");
    assert!(css.contains(".hp"), "{css}");
}

#[test]
fn export_emits_standalone_rust_worker_wrangler_and_d1_migration() {
    let dir = TempDir::new("export");
    let src_dir = dir.path().join("src-site");
    let out_dir = dir.path().join("dist");
    cmd_init(&src_dir, None).expect("init generic");
    let ir_path = src_dir.join("site.ir.json");

    cmd_export(&ir_path, &out_dir).expect("export starter site");

    assert!(out_dir.join("public/index.html").exists());
    assert!(out_dir.join("public/styles.css").exists());
    assert!(out_dir.join("public/_headers").exists());
    assert!(out_dir.join(".dev.vars.example").exists());
    assert!(out_dir.join("README.md").exists());

    let cargo_toml = fs::read_to_string(out_dir.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(cargo_toml.contains("crate-type = [\"cdylib\", \"rlib\"]"));
    assert!(cargo_toml.contains("worker = { version = \"0.9\""));

    let worker_lib = fs::read_to_string(out_dir.join("src/lib.rs")).expect("read src/lib.rs");
    for (name, value) in SECURITY_HEADERS {
        assert!(worker_lib.contains(name), "missing header {name} in src/lib.rs");
        assert!(worker_lib.contains(value), "missing header value for {name} in src/lib.rs");
    }
    assert!(worker_lib.contains("INSERT INTO form_submissions"));
    assert!(worker_lib.contains("INSERT INTO newsletter_subscribers"));
    assert!(worker_lib.contains("form_encode(&pairs)"));
    assert!(worker_lib.contains("ReadableStreamDefaultReader"));
    assert!(!worker_lib.contains("req.bytes()"));
    assert!(worker_lib.contains("\"/api/inquire\""));
    assert!(worker_lib.contains("consent_timestamp"));
    assert!(!worker_lib.contains("1970-01-01T00:00:00Z\""));

    let dev_vars_example =
        fs::read_to_string(out_dir.join(".dev.vars.example")).expect("read .dev.vars.example");
    // Local dev runs with the TEST dummy secret, which now fails closed unless
    // DEV_MODE is set (issue #6), so the example must ship DEV_MODE enabled.
    assert!(dev_vars_example.contains("DEV_MODE=true"));
    assert!(dev_vars_example.contains("fail closed"));

    let wrangler = fs::read_to_string(out_dir.join("wrangler.jsonc")).expect("read wrangler.jsonc");
    assert!(wrangler.contains("\"starter-site-demo\""), "{wrangler}");
    assert!(wrangler.contains("\"main\": \"build/index.js\""));
    assert!(wrangler.contains("worker-build --release"));
    assert!(wrangler.contains("\"./public\""));
    assert!(wrangler.contains("\"migrations\""));

    let sql = fs::read_to_string(out_dir.join("migrations/0001_init.sql")).expect("read sql");
    assert_eq!(sql, MIGRATION_0001_INIT_SQL);
    assert!(sql.contains("CREATE TABLE IF NOT EXISTS form_submissions"));
    assert!(sql.contains("CREATE TABLE IF NOT EXISTS newsletter_subscribers"));
}

#[test]
fn mcp_stdio_round_trip_supports_all_methods_and_tools() {
    let dir = TempDir::new("mcp");
    let starter = starter_site_document();
    let starter_path = dir.path().join("site.ir.json");
    fs::write(
        &starter_path,
        serde_json::to_string_pretty(&starter).expect("serialize starter"),
    )
    .expect("write starter");

    let patch_req = json!({
        "op": "set_site_meta",
        "name": "Patched Starter Site"
    });

    let requests = [
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "test-client", "version": "0.1.0" }
            }
        }),
        // Notification: must produce NO response line.
        json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "read_site_ir",
                "arguments": { "path": "site.ir.json" }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "apply_ir_patch",
                "arguments": {
                    "ir_json": starter,
                    "patch_json": patch_req
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "compile_preview",
                "arguments": { "ir_json": starter }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "run_a11y_and_plugin_checks",
                "arguments": {
                    "input_json": {
                        "schema_version": 1,
                        "slug": "INVALID_SLUG!",
                        "name": "Broken",
                        "base_url": "https://broken.example",
                        "pages": []
                    }
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "nonexistent_tool",
                "arguments": {}
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "unknown/method"
        }),
    ];

    let input_lines = requests
        .iter()
        .map(|v| serde_json::to_string(v).expect("serialize req"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n{invalid json\n";

    let mut output_buf = Vec::new();
    serve_mcp(Cursor::new(input_lines.as_bytes()), &mut output_buf, dir.path())
        .expect("serve_mcp");

    let output_str = String::from_utf8(output_buf).expect("utf8");
    let responses: Vec<Value> = output_str
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid json response"))
        .collect();

    // 9 requests minus 1 notification + 1 invalid JSON line = 9 responses.
    assert_eq!(responses.len(), 9, "responses: {responses:#?}");

    // 1. initialize
    assert_eq!(responses[0]["id"], json!(1));
    assert_eq!(responses[0]["result"]["protocolVersion"], json!("2024-11-05"));
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], json!("solo-mcp"));

    // 2. tools/list (note id=2 because notification produced no response)
    assert_eq!(responses[1]["id"], json!(2));
    let tools = responses[1]["result"]["tools"].as_array().expect("tools array");
    let tool_names: Vec<&str> = tools
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(
        tool_names,
        vec![
            "read_site_ir",
            "apply_command_batch",
            "apply_ir_patch",
            "compile_preview",
            "run_a11y_and_plugin_checks"
        ]
    );

    // 3. read_site_ir on jailed starter site.ir.json
    assert_eq!(responses[2]["id"], json!(3));
    assert_eq!(responses[2]["result"]["isError"], json!(false));
    let read_text = responses[2]["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    let read_doc: SiteDocument = serde_json::from_str(read_text).expect("SiteDocument");
    assert_eq!(read_doc.slug, "starter-site-demo");

    // 4. apply_ir_patch
    assert_eq!(responses[3]["id"], json!(4));
    assert_eq!(responses[3]["result"]["isError"], json!(false));
    let patched_text = responses[3]["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    let patched_doc: SiteDocument = serde_json::from_str(patched_text).expect("SiteDocument");
    assert_eq!(patched_doc.name, "Patched Starter Site");

    // 5. compile_preview
    assert_eq!(responses[4]["id"], json!(5));
    assert_eq!(responses[4]["result"]["isError"], json!(false));
    let preview_text = responses[4]["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    let preview: Value = serde_json::from_str(preview_text).expect("preview json");
    assert!(preview["files"]["index.html"].is_string());
    assert!(preview["files"]["styles.css"].is_string());
    assert!(preview["index_html_bytes"].as_u64().unwrap_or(0) > 0);
    assert!(preview["styles_css_bytes"].as_u64().unwrap_or(0) > 0);

    // 6. run_a11y_and_plugin_checks
    assert_eq!(responses[5]["id"], json!(6));
    assert_eq!(responses[5]["result"]["isError"], json!(false));
    let check_text = responses[5]["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    let check_report: CheckReport = serde_json::from_str(check_text).expect("CheckReport");
    assert!(!check_report.ok);
    assert!(check_report.summary.error_count > 0);

    // 7. unknown tool -> -32602
    assert_eq!(responses[6]["id"], json!(7));
    assert_eq!(responses[6]["error"]["code"], json!(-32602));

    // 8. unknown method -> -32601
    assert_eq!(responses[7]["id"], json!(8));
    assert_eq!(responses[7]["error"]["code"], json!(-32601));

    // 9. parse error -> -32700
    assert_eq!(responses[8]["id"], Value::Null);
    assert_eq!(responses[8]["error"]["code"], json!(-32700));
}

#[test]
fn mcp_read_site_ir_jails_paths_and_blocks_sensitive_files() {
    let dir = TempDir::new("mcp-jail");
    let root = dir.path().join("workspace");
    let outside = dir.path().join("outside.json");
    let missing_outside = dir.path().join("does-not-exist.json");
    fs::create_dir_all(root.join("private")).expect("create private dir");
    fs::create_dir_all(root.join(".wrangler/state")).expect("create .wrangler dir");
    fs::write(&outside, "{}").expect("write outside");
    fs::write(root.join(".dev.vars"), "TURNSTILE_SECRET_KEY=secret").expect("write .dev.vars");
    fs::write(root.join(".env"), "API_KEY=secret").expect("write .env");
    fs::write(root.join("secrets.env"), "SECRET=1").expect("write secrets.env");
    fs::write(root.join(".npmrc"), "//registry/:_authToken=secret").expect("write .npmrc");
    fs::write(root.join("id_ed25519"), "PRIVATE").expect("write key");
    fs::write(root.join(".wrangler/state/db.sqlite"), "SQLITE").expect("write d1");
    fs::write(root.join("private/dossier.json"), "{}").expect("write dossier");

    let blocked_paths = [
        "../outside.json",
        outside.to_str().expect("utf8 path"),
        ".dev.vars",
        ".env",
        "secrets.env",
        ".npmrc",
        "id_ed25519",
        ".wrangler/state/db.sqlite",
        "private/dossier.json",
    ];

    for (idx, p) in blocked_paths.iter().enumerate() {
        let req = json!({
            "jsonrpc": "2.0",
            "id": idx + 1,
            "method": "tools/call",
            "params": {
                "name": "read_site_ir",
                "arguments": { "path": p }
            }
        });
        let line = format!("{req}\n");
        let mut out = Vec::new();
        serve_mcp(Cursor::new(line.as_bytes()), &mut out, &root).expect("serve_mcp");
        let resp: Value =
            serde_json::from_slice(&out).expect("parse mcp response");
        assert_eq!(
            resp["result"]["isError"],
            json!(true),
            "expected blocked path '{p}' to error, got: {resp}"
        );
    }

    // Existing vs non-existing absolute paths outside workspace must return the same error (no oracle).
    let mut err_msgs = Vec::new();
    for abs in [&outside, &missing_outside] {
        let req = json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "read_site_ir",
                "arguments": { "path": abs.to_str().expect("utf8 path") }
            }
        });
        let mut out = Vec::new();
        serve_mcp(Cursor::new(format!("{req}\n").as_bytes()), &mut out, &root).expect("serve_mcp");
        let resp: Value = serde_json::from_slice(&out).expect("parse mcp response");
        err_msgs.push(resp["result"]["content"][0]["text"].as_str().unwrap_or("").to_string());
    }
    assert_eq!(err_msgs[0], err_msgs[1]);
    assert!(err_msgs[0].contains("outside workspace root"), "{}", err_msgs[0]);
}

#[test]
fn mcp_rejects_oversized_stdin_line_and_recovers() {
    let dir = TempDir::new("mcp-line-limit");
    let huge = " ".repeat((4 * 1024 * 1024) + 128);
    let ping = serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": 42,
        "method": "ping"
    }))
    .expect("serialize ping");
    let stream = format!("{huge}\n{ping}\n");
    let mut out = Vec::new();
    serve_mcp(Cursor::new(stream.as_bytes()), &mut out, dir.path()).expect("serve_mcp");

    let out_str = String::from_utf8(out).expect("utf8");
    let lines: Vec<Value> = out_str
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid json"))
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["error"]["code"], json!(-32600));
    assert_eq!(lines[1]["id"], json!(42));
    assert_eq!(lines[1]["result"], json!({}));
}

// ---------------------------------------------------------------------------
// `solo preview` — local HTTP preview server for compiled output
// ---------------------------------------------------------------------------

use crate::preview;

/// Build a compiled fixture with `cmd_build` from the generic starter IR.
fn preview_fixture(label: &str) -> (TempDir, PathBuf) {
    let dir = TempDir::new(label);
    let out = dir.path().join("out");
    let ir_path = dir.path().join("site.ir.json");
    let doc = starter_site_document();
    let json = serde_json::to_string_pretty(&doc).expect("serialize starter IR");
    fs::write(&ir_path, json).expect("write site.ir.json");
    cmd_build(&ir_path, &out, false).expect("build preview fixture");
    (dir, out)
}

/// Minimal std-only HTTP GET client: returns (status, headers, body).
fn http_get(addr: SocketAddr, target: &str) -> (u16, BTreeMap<String, String>, String) {
    let mut stream = TcpStream::connect(addr).expect("connect to preview server");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    stream
        .write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").as_bytes())
        .expect("write request");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read response");
    let (head, body) = raw.split_once("\r\n\r\n").expect("response head/body split");
    let mut lines = head.lines();
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let headers: BTreeMap<String, String> = lines
        .filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    (status, headers, body.to_string())
}

#[test]
fn preview_serves_compiled_site_with_correct_mime_types() {
    let (_dir, out) = preview_fixture("preview-serve");
    let handle = preview::spawn(&out, 0).expect("spawn preview server");
    let addr = handle.addr();

    // `/` serves the compiled index.html as HTML.
    let (status, headers, body) = http_get(addr, "/");
    assert_eq!(status, 200);
    assert!(
        headers["content-type"].starts_with("text/html"),
        "unexpected content-type: {}",
        headers["content-type"]
    );
    assert!(body.contains("<!doctype html>"), "{body}");

    for (target, mime) in [
        ("/styles.css", "text/css"),
        ("/js/forms.js", "text/javascript"),
        ("/robots.txt", "text/plain"),
        ("/sitemap.xml", "application/xml"),
    ] {
        let (status, headers, _) = http_get(addr, target);
        assert_eq!(status, 200, "{target}");
        assert!(
            headers["content-type"].starts_with(mime),
            "{target}: unexpected content-type {}",
            headers["content-type"]
        );
    }

    // Missing files and directories without an index (no listings) 404.
    for target in ["/missing.html", "/js/"] {
        let (status, _, _) = http_get(addr, target);
        assert_eq!(status, 404, "{target}");
    }

    // `_headers` is served as a static text file and NOT applied as HTTP
    // headers (it is a Cloudflare Static Assets directive, not portable HTTP).
    let (status, headers, body) = http_get(addr, "/_headers");
    assert_eq!(status, 200);
    assert!(
        headers["content-type"].starts_with("text/plain"),
        "unexpected content-type: {}",
        headers["content-type"]
    );
    assert!(
        !headers.contains_key("strict-transport-security"),
        "_headers must not be applied as HTTP headers"
    );
    assert!(body.contains("/*"), "_headers content served verbatim: {body}");

    handle.stop().expect("stop preview server");
}

#[test]
fn preview_rejects_traversal_and_sensitive_files() {
    let (dir, out) = preview_fixture("preview-jail");
    fs::write(out.join(".env"), "SECRET=1").expect("write .env");
    fs::write(out.join("secret.pem"), "key material").expect("write pem");
    // An escape hatch outside the served root via a sibling directory.
    let sibling = dir.path().join("outside");
    fs::create_dir_all(&sibling).expect("create sibling dir");
    fs::write(sibling.join("secret.txt"), "outside").expect("write outside secret");

    let handle = preview::spawn(&out, 0).expect("spawn preview server");
    let addr = handle.addr();

    for target in [
        "/../secrets",
        "/foo/../../etc/passwd",
        "/../outside/secret.txt",
        "/%2e%2e/outside/secret.txt",
        "/.env",
        "/secret.pem",
    ] {
        let (status, _, _) = http_get(addr, target);
        assert_eq!(status, 403, "expected 403 for {target}");
    }

    // Unrelated missing paths still 404 (not 403) — existence is not leaked
    // for in-root files, while escapes are refused outright.
    let (status, _, _) = http_get(addr, "/not-here.txt");
    assert_eq!(status, 404);

    handle.stop().expect("stop preview server");
}

#[test]
fn preview_rejects_non_get_methods_and_stops_cleanly() {
    let (_dir, out) = preview_fixture("preview-stop");
    let handle = preview::spawn(&out, 0).expect("spawn preview server");
    let addr = handle.addr();

    // POST is not allowed for a static preview server.
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .write_all(b"POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .expect("write request");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read response");
    assert!(raw.starts_with("HTTP/1.1 405"), "{raw}");

    handle.stop().expect("preview server stops cleanly");
    // After stop() the bound port refuses new connections.
    let retry = TcpStream::connect_timeout(&addr, Duration::from_secs(1));
    assert!(retry.is_err(), "port should be closed after stop");
}

#[test]
fn mcp_apply_command_batch_updates_uid_addressed_ir_and_is_restorable() {
    let dir = TempDir::new("mcp-batch");
    let starter = starter_site_document();
    let (upgraded, _) = sws_ir::edit::assign_stable_ids(&starter).expect("upgrade");
    let batch = json!({
        "version": 1,
        "commands": [
            { "op": "set_site_meta", "name": "Batch Updated Site" }
        ]
    });
    let req = json!({
        "jsonrpc": "2.0",
        "id": 10,
        "method": "tools/call",
        "params": {
            "name": "apply_command_batch",
            "arguments": {
                "ir_json": upgraded,
                "batch": batch
            }
        }
    });
    let resp = crate::mcp::handle_mcp_line(&req.to_string(), dir.path()).expect("response");
    assert_eq!(resp["result"]["isError"], json!(false), "{resp}");
    let text = resp["result"]["content"][0]["text"].as_str().expect("text");
    let parsed: Value = serde_json::from_str(text).expect("json output");
    assert_eq!(parsed["document"]["name"], json!("Batch Updated Site"));
    assert_eq!(parsed["transaction"]["forward"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["transaction"]["inverse"].as_array().unwrap().len(), 1);
}

#[cfg(feature = "pack-hospitality")]
#[test]
fn mcp_apply_ir_patch_does_not_bake_pack_contributions() {
    let dir = TempDir::new("mcp-no-bake");
    let venue_raw: Value = serde_json::from_str(include_str!(
        "../../../packs/hospitality/demo/venue.json"
    ))
    .expect("parse venue.json");
    let req = json!({
        "jsonrpc": "2.0",
        "id": 11,
        "method": "tools/call",
        "params": {
            "name": "apply_ir_patch",
            "arguments": {
                "ir_json": venue_raw,
                "patch_json": { "op": "set_site_meta", "name": "Unbaked Venue" }
            }
        }
    });
    let resp = crate::mcp::handle_mcp_line(&req.to_string(), dir.path()).expect("response");
    assert_eq!(resp["result"]["isError"], json!(false), "{resp}");
    let text = resp["result"]["content"][0]["text"].as_str().expect("text");
    let doc: sws_ir::SiteDocument = serde_json::from_str(text).expect("parse SiteDocument");
    assert_eq!(doc.name, "Unbaked Venue");
    // Pack-contributed forms (e.g. "inquire") must NOT be baked into saved IR.
    assert!(
        !doc.forms.contains_key("inquire"),
        "pack contributions must not be baked into saved IR: {:?}",
        doc.forms.keys().collect::<Vec<_>>()
    );
}

#[test]
fn export_emits_canonical_ir_lockfile_and_static_only_mode() {
    let dir = TempDir::new("export-static");
    let mut doc = starter_site_document();
    doc.forms.clear();
    doc.scripts.clear();
    fn strip_forms(nodes: &mut Vec<sws_ir::Node>) {
        nodes.retain(|n| {
            !matches!(
                n,
                sws_ir::Node::Element { tag, .. } if tag == "form"
            )
        });
        for node in nodes.iter_mut() {
            if let sws_ir::Node::Element { children, .. } = node {
                strip_forms(children);
            }
        }
    }
    for page in &mut doc.pages {
        page.scripts.clear();
        strip_forms(&mut page.body);
    }
    let ir_path = dir.path().join("static.ir.json");
    fs::write(&ir_path, serde_json::to_string_pretty(&doc).unwrap()).unwrap();

    // Auto-detects form-free site -> static-only export + --verify succeeds cleanly.
    let out_auto = dir.path().join("out-auto");
    crate::commands::cmd_export_with_options(
        &ir_path,
        &out_auto,
        &crate::commands::ExportOptions {
            verify: true,
            static_only: false,
            hooks: false,
            ci: None,
        },
    )
    .expect("auto static export --verify");

    assert!(out_auto.join("public/index.html").exists());
    assert!(out_auto.join("public/_headers").exists());
    assert!(out_auto.join("site.ir.json").exists());
    assert!(out_auto.join("solo-export.lock.json").exists());
    assert!(!out_auto.join("Cargo.toml").exists());
    assert!(!out_auto.join("migrations").exists());
    let wrangler = fs::read_to_string(out_auto.join("wrangler.jsonc")).unwrap();
    assert!(wrangler.contains("\"404-page\""));
    assert!(wrangler.contains("\"auto-trailing-slash\""));
    assert!(!wrangler.contains("d1_databases"));
    let lock: Value = serde_json::from_str(&fs::read_to_string(out_auto.join("solo-export.lock.json")).unwrap()).unwrap();
    assert_eq!(lock["mode"], json!("static"));
    assert_eq!(lock["license"], json!("MIT OR Apache-2.0"));
}

#[test]
fn init_and_export_scaffold_hooks_and_github_workflow() {
    let dir = TempDir::new("scaffold-hooks-ci");
    let proj = dir.path().join("site");
    crate::commands::cmd_init_with_options(&proj, None, true, Some("github"))
        .expect("init with --hooks --ci github");

    let hook = proj.join(".githooks/pre-commit");
    let wf = proj.join(".github/workflows/deploy.yml");
    let gi = proj.join(".gitignore");
    assert!(hook.exists());
    assert!(wf.exists());
    assert!(gi.exists());

    // Pre-commit hook passes POSIX shell syntax validation.
    let sh_check = std::process::Command::new("sh")
        .arg("-n")
        .arg(&hook)
        .output()
        .expect("run sh -n");
    assert!(
        sh_check.status.success(),
        "sh -n failed: {}",
        String::from_utf8_lossy(&sh_check.stderr)
    );

    let hook_txt = fs::read_to_string(&hook).unwrap();
    assert!(hook_txt.contains("solo build"));
    assert!(hook_txt.contains("--headers-file"));
    assert!(hook_txt.contains("--check"));

    let wf_txt = fs::read_to_string(&wf).unwrap();
    assert!(wf_txt.contains("sha256sum --ignore-missing -c SHA256SUMS.txt"));
    assert!(wf_txt.contains("CLOUDFLARE_API_TOKEN"));
    assert!(wf_txt.contains("contents: read"));
    assert!(!wf_txt.contains("repository_dispatch"));
    assert!(!wf_txt.contains("pull-requests: write"));

    // Static-only export also emits deterministic --hooks --ci github files.
    let out_dir = dir.path().join("exported");
    crate::commands::cmd_export_with_options(
        &proj.join("site.ir.json"),
        &out_dir,
        &crate::commands::ExportOptions {
            verify: true,
            static_only: true,
            hooks: true,
            ci: Some("github".to_string()),
        },
    )
    .expect("export --static --verify --hooks --ci github");
    assert!(out_dir.join(".githooks/pre-commit").exists());
    assert!(out_dir.join(".github/workflows/deploy.yml").exists());
    assert!(!out_dir.join("Cargo.toml").exists());
}

#[test]
fn export_from_bundle_unpacks_and_verifies_swsbndl1() {
    let dir = TempDir::new("from-bundle");
    let bundle_path = dir.path().join("site.swsbndl");
    let index_html = b"<!doctype html><html lang=\"en\"><head><title>B</title></head><body><main><h1>Hello</h1></main></body></html>";
    let worker_js = b"export default { fetch() { return new Response('ok'); } };";
    let header_json = serde_json::json!({
        "revision_id": "rev-1",
        "revision_sha256": "0".repeat(64),
        "compiler": { "name": "solo", "version": env!("CARGO_PKG_VERSION") },
        "schema_level": 1,
        "worker": {
            "main_module": "index.js",
            "modules": [{ "name": "index.js", "content_type": "application/javascript+module", "size": worker_js.len() }]
        },
        "files": [{ "path": "index.html", "size": index_html.len() }]
    });
    let hdr_bytes = serde_json::to_vec(&header_json).unwrap();
    let mut raw = Vec::new();
    raw.extend_from_slice(b"SWSBNDL1");
    raw.extend_from_slice(&(hdr_bytes.len() as u32).to_be_bytes());
    raw.extend_from_slice(&hdr_bytes);
    raw.extend_from_slice(worker_js);
    raw.extend_from_slice(index_html);
    fs::write(&bundle_path, &raw).unwrap();

    let out_dir = dir.path().join("unpacked");
    crate::commands::cmd_export_from_bundle(&bundle_path, &out_dir, true)
        .expect("export --from-bundle --verify");
    assert!(out_dir.join("public/index.html").exists());
    assert!(out_dir.join("public/_headers").exists());
    assert!(out_dir.join("worker/index.js").exists());
    assert!(out_dir.join("solo-export.lock.json").exists());
}

#[test]
fn export_copies_only_used_bundled_fonts_and_verifies_them() {
    let dir = TempDir::new("bundled-fonts");
    let mut doc = crate::templates::starter_site_document();
    doc.tokens.fonts.body = "\"Liberation Sans\", system-ui, sans-serif".to_string();
    doc.forms.clear();
    doc.scripts.clear();
    doc.pages[0].scripts.clear();
    let ir_path = dir.path().join("site.ir.json");
    fs::write(&ir_path, serde_json::to_string_pretty(&doc).unwrap()).unwrap();

    let out_dir = dir.path().join("out");
    crate::commands::cmd_export_with_options(
        &ir_path,
        &out_dir,
        &crate::commands::ExportOptions {
            verify: true,
            static_only: true,
            ..Default::default()
        },
    )
    .expect("export with Liberation Sans");

    assert!(out_dir.join("public/fonts/liberation-sans-regular.woff2").is_file());
    assert!(out_dir.join("public/fonts/liberation-sans-bold.woff2").is_file());
    assert!(!out_dir.join("public/fonts/liberation-serif-regular.woff2").exists());
    assert!(!out_dir.join("public/fonts/liberation-mono-regular.woff2").exists());
}

#[test]
fn build_and_export_crop_and_resize_only_referenced_media_assets() {
    use image::{ImageBuffer, ImageFormat, Rgba};
    use sws_ir::{CropRect, FocalPoint, MediaAsset, Node};

    let dir = TempDir::new("media-resize");
    let assets_dir = dir.path().join("assets");
    fs::create_dir_all(&assets_dir).unwrap();

    // Write a 1200x600 RGBA PNG original and an unused 600x400 PNG.
    let img = ImageBuffer::from_pixel(1200, 600, Rgba([20u8, 60u8, 120u8, 255u8]));
    let hero_path = assets_dir.join("hero.png");
    img.save_with_format(&hero_path, ImageFormat::Png).unwrap();
    let hero_orig_bytes = fs::read(&hero_path).unwrap();

    let unused_img = ImageBuffer::from_pixel(600, 400, Rgba([200u8, 40u8, 40u8, 255u8]));
    let unused_path = assets_dir.join("unused.png");
    unused_img
        .save_with_format(&unused_path, ImageFormat::Png)
        .unwrap();

    let mut doc = crate::templates::starter_site_document();
    doc.forms.clear();
    doc.scripts.clear();
    doc.pages[0].scripts.clear();
    doc.media.insert(
        "hero".to_string(),
        MediaAsset {
            id: "hero".to_string(),
            src: "/assets/hero.png".to_string(),
            content_type: "image/png".to_string(),
            bytes: hero_orig_bytes.len() as u64,
            width: 1200,
            height: 600,
            alt: "Workshop bench".to_string(),
            decorative: false,
            focal_point: Some(FocalPoint { x: 0.25, y: 0.5 }),
            crop: Some(CropRect {
                x: 0.0,
                y: 0.0,
                width: 0.5,
                height: 1.0,
            }),
            sizes: None,
        },
    );
    doc.media.insert(
        "unused".to_string(),
        MediaAsset {
            id: "unused".to_string(),
            src: "/assets/unused.png".to_string(),
            content_type: "image/png".to_string(),
            bytes: fs::metadata(&unused_path).unwrap().len(),
            width: 600,
            height: 400,
            alt: "Unused photo".to_string(),
            decorative: false,
            focal_point: None,
            crop: None,
            sizes: None,
        },
    );

    if let Some(Node::Element { children, .. }) = doc
        .pages
        .get_mut(0)
        .and_then(|p| p.body.iter_mut().find(|n| matches!(n, Node::Element { tag, .. } if tag == "main")))
    {
        children.push(Node::Element {
            uid: None,
            id: None,
            tag: "img".to_string(),
            attrs: BTreeMap::from([("src".to_string(), "media:hero".to_string())]),
            classes: Vec::new(),
            style_refs: Vec::new(),
            children: Vec::new(),
        });
    }

    let ir_path = dir.path().join("site.ir.json");
    fs::write(&ir_path, serde_json::to_string_pretty(&doc).unwrap()).unwrap();

    let build_dir = dir.path().join("built");
    crate::commands::cmd_build(&ir_path, &build_dir, false).expect("build with media");
    assert!(build_dir.join("assets/hero-400w.png").is_file());
    assert!(!build_dir.join("assets/unused.png").exists());

    let out_dir = dir.path().join("exported");
    crate::commands::cmd_export_with_options(
        &ir_path,
        &out_dir,
        &crate::commands::ExportOptions {
            verify: true,
            static_only: true,
            ..Default::default()
        },
    )
    .expect("export with media asset");

    // Originals remain untouched; unreferenced asset excluded.
    assert_eq!(fs::read(&hero_path).unwrap(), hero_orig_bytes);
    assert!(!out_dir.join("public/assets/unused.png").exists());
    assert!(!out_dir.join("public/assets/unused-400w.png").exists());

    // Cropped region (50% of 1200x600 = 600x600) produces 400x400 and 600x600 variants.
    let v400 = image::open(out_dir.join("public/assets/hero-400w.png")).expect("open 400w");
    let v600 = image::open(out_dir.join("public/assets/hero-600w.png")).expect("open 600w");
    assert_eq!((v400.width(), v400.height()), (400, 400));
    assert_eq!((v600.width(), v600.height()), (600, 600));
}

#[test]
fn init_template_supports_all_ten_starters_and_auto_static_detection() {
    assert_eq!(sws_compiler::starters::STARTER_CATALOG.len(), 10);

    let dir = TempDir::new("init-template");
    let cafe_dir = dir.path().join("cafe");
    crate::commands::cmd_init_with_template(&cafe_dir, None, Some("cedar-roasters"), false, None)
        .expect("init cedar-roasters");
    let cafe_ir = cafe_dir.join("site.ir.json");
    assert!(cafe_ir.is_file());
    let cafe_out = dir.path().join("cafe-export");
    crate::commands::cmd_export_with_options(
        &cafe_ir,
        &cafe_out,
        &crate::commands::ExportOptions {
            verify: true,
            ..Default::default()
        },
    )
    .expect("cedar-roasters exports cleanly in auto-static mode");
    assert!(!cafe_out.join("Cargo.toml").exists());
    assert!(cafe_out.join("public/fonts/liberation-sans-regular.woff2").is_file());

    let bistro_dir = dir.path().join("bistro");
    crate::commands::cmd_init_with_template(&bistro_dir, None, Some("hearth-bistro"), false, None)
        .expect("init hearth-bistro");
    assert!(bistro_dir.join("site.ir.json").is_file());

    let err = crate::commands::cmd_init_with_template(
        &dir.path().join("bad"),
        None,
        Some("unknown-starter"),
        false,
        None,
    )
    .unwrap_err();
    assert!(err.contains("unknown template"), "{err}");
}

#[test]
fn export_mirrors_custom_form_schemas_into_wrangler_and_renders_accessible_forms() {
    use sws_ir::{FormFieldKind, FormFieldOption, FormFieldSchema, FormSchema, Node};

    let dir = TempDir::new("export-custom-forms");
    let mut doc = sws_compiler::starters::starter_document("cedar-roasters")
        .expect("cedar-roasters starter");
    doc.pages[0].title = "Starter Demo — Quotes & Newsletter".to_string();
    doc.pages[0].description = Some(
        "Demonstration site with a custom quote intake form and CAN-SPAM newsletter form."
            .to_string(),
    );
    doc.forms.clear();
    doc.forms.insert(
        "quote".to_string(),
        FormSchema {
            id: "quote".to_string(),
            action: "/api/forms/quote".to_string(),
            method: "POST".to_string(),
            turnstile_action: "quote".to_string(),
            fields: vec![
                FormFieldSchema {
                    name: "name".to_string(),
                    label: "Your name".to_string(),
                    kind: FormFieldKind::Text,
                    required: true,
                    placeholder: None,
                    help_text: Some("Full name for the quote response.".to_string()),
                    default_value: None,
                    options: Vec::new(),
                    max_chars: Some(120),
                    min: None,
                    max: None,
                    autocomplete: Some("name".to_string()),
                },
                FormFieldSchema {
                    name: "email".to_string(),
                    label: "Email".to_string(),
                    kind: FormFieldKind::Email,
                    required: true,
                    placeholder: None,
                    help_text: None,
                    default_value: None,
                    options: Vec::new(),
                    max_chars: Some(254),
                    min: None,
                    max: None,
                    autocomplete: Some("email".to_string()),
                },
                FormFieldSchema {
                    name: "package".to_string(),
                    label: "Package".to_string(),
                    kind: FormFieldKind::Select,
                    required: true,
                    placeholder: None,
                    help_text: None,
                    default_value: None,
                    options: vec![
                        FormFieldOption {
                            value: "basic".to_string(),
                            label: "Basic".to_string(),
                        },
                        FormFieldOption {
                            value: "pro".to_string(),
                            label: "Pro".to_string(),
                        },
                    ],
                    max_chars: None,
                    min: None,
                    max: None,
                    autocomplete: None,
                },
                FormFieldSchema {
                    name: "guests".to_string(),
                    label: "Guest count".to_string(),
                    kind: FormFieldKind::Integer,
                    required: true,
                    placeholder: None,
                    help_text: None,
                    default_value: None,
                    options: Vec::new(),
                    max_chars: None,
                    min: Some(1),
                    max: Some(50),
                    autocomplete: None,
                },
                FormFieldSchema {
                    name: "terms".to_string(),
                    label: "I understand this is a quote request.".to_string(),
                    kind: FormFieldKind::Checkbox,
                    required: true,
                    placeholder: None,
                    help_text: None,
                    default_value: None,
                    options: Vec::new(),
                    max_chars: None,
                    min: None,
                    max: None,
                    autocomplete: None,
                },
                FormFieldSchema {
                    name: "source_route".to_string(),
                    label: String::new(),
                    kind: FormFieldKind::Route,
                    required: false,
                    placeholder: None,
                    help_text: None,
                    default_value: None,
                    options: Vec::new(),
                    max_chars: None,
                    min: None,
                    max: None,
                    autocomplete: None,
                },
            ],
        },
    );
    doc.forms.insert(
        "newsletter".to_string(),
        FormSchema {
            id: "newsletter".to_string(),
            action: "/api/newsletter".to_string(),
            method: "POST".to_string(),
            turnstile_action: "newsletter".to_string(),
            fields: vec![
                FormFieldSchema {
                    name: "email".to_string(),
                    label: "Email".to_string(),
                    kind: FormFieldKind::Email,
                    required: true,
                    placeholder: None,
                    help_text: None,
                    default_value: None,
                    options: Vec::new(),
                    max_chars: Some(254),
                    min: None,
                    max: None,
                    autocomplete: Some("email".to_string()),
                },
                FormFieldSchema {
                    name: "consent".to_string(),
                    label: "I agree to receive email updates and can unsubscribe anytime."
                        .to_string(),
                    kind: FormFieldKind::Checkbox,
                    required: true,
                    placeholder: None,
                    help_text: None,
                    default_value: None,
                    options: Vec::new(),
                    max_chars: None,
                    min: None,
                    max: None,
                    autocomplete: None,
                },
                FormFieldSchema {
                    name: "source_route".to_string(),
                    label: String::new(),
                    kind: FormFieldKind::Route,
                    required: false,
                    placeholder: None,
                    help_text: None,
                    default_value: None,
                    options: Vec::new(),
                    max_chars: None,
                    min: None,
                    max: None,
                    autocomplete: None,
                },
            ],
        },
    );

    // Newsletter is handled separately from FORM_SCHEMAS_JSON.
    let worker_schemas_json = crate::templates::ir_forms_to_worker_schemas_json(&doc.forms)
        .expect("custom form schemas json");
    let worker_schemas: Value = serde_json::from_str(&worker_schemas_json).expect("valid json");
    assert!(worker_schemas.get("quote").is_some());
    assert!(worker_schemas.get("newsletter").is_none());
    assert_eq!(worker_schemas["quote"]["fields"][2]["kind"]["enum"][0], "basic");
    assert_eq!(worker_schemas["quote"]["fields"][3]["kind"]["integer"]["max"], 50);
    assert_eq!(worker_schemas["quote"]["fields"][4]["kind"], "checkbox");

    if let Some(Node::Element { children, .. }) = doc
        .pages
        .get_mut(0)
        .and_then(|p| p.body.iter_mut().find(|n| matches!(n, Node::Element { tag, .. } if tag == "main")))
    {
        children.push(Node::Element {
            uid: None,
            id: Some("quote-section".to_string()),
            tag: "section".to_string(),
            attrs: BTreeMap::new(),
            classes: vec!["card".to_string()],
            style_refs: Vec::new(),
            children: vec![Node::Element {
                uid: None,
                id: Some("quote-form".to_string()),
                tag: "form".to_string(),
                attrs: BTreeMap::from([("data-form-id".to_string(), "quote".to_string())]),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: Vec::new(),
            }],
        });
        children.push(Node::Element {
            uid: None,
            id: Some("newsletter-section".to_string()),
            tag: "section".to_string(),
            attrs: BTreeMap::new(),
            classes: vec!["card".to_string()],
            style_refs: Vec::new(),
            children: vec![Node::Element {
                uid: None,
                id: Some("newsletter-form".to_string()),
                tag: "form".to_string(),
                attrs: BTreeMap::from([("data-form-id".to_string(), "newsletter".to_string())]),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: Vec::new(),
            }],
        });
    }

    let ir_path = dir.path().join("site.ir.json");
    fs::write(&ir_path, serde_json::to_string_pretty(&doc).unwrap()).unwrap();

    let out_dir = dir.path().join("exported");
    crate::commands::cmd_export_with_options(
        &ir_path,
        &out_dir,
        &crate::commands::ExportOptions {
            verify: true,
            ..Default::default()
        },
    )
    .expect("export custom forms");

    let wrangler = fs::read_to_string(out_dir.join("wrangler.jsonc")).expect("read wrangler.jsonc");
    assert!(wrangler.contains("FORM_SCHEMAS_JSON"), "{wrangler}");
    assert!(wrangler.contains("quote"), "{wrangler}");

    let html = fs::read_to_string(out_dir.join("public/index.html")).expect("read index.html");
    assert!(
        html.contains(r#"<form id="quote-form" class="js-api-form sws-form" action="/api/forms/quote" data-form-id="quote""#),
        "{html}"
    );
    assert!(
        html.contains(r#"<form id="newsletter-form" class="js-api-form sws-form" action="/api/newsletter" data-form-id="newsletter""#),
        "{html}"
    );
    assert!(html.contains(r#"<label for="form-quote-package">"#), "{html}");
    assert!(html.contains(r#"class="cf-turnstile""#), "{html}");
    assert!(html.contains(r#"role="status""#), "{html}");
    assert!(html.contains(r#"aria-live="polite""#), "{html}");
    assert!(
        html.contains(r#"<input id="form-newsletter-consent" name="consent" required type="checkbox" value="yes">"#),
        "{html}"
    );
    assert!(!html.contains(" checked"), "consent must never be prechecked: {html}");
    assert!(html.contains(r#"src="/js/forms.js""#), "{html}");
    assert!(html.contains("https://challenges.cloudflare.com/turnstile/v0/api.js"), "{html}");
    assert!(!html.contains("data-sws-"), "{html}");
    assert!(out_dir.join("public/js/forms.js").is_file());
}

fn make_test_png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut encoded = Cursor::new(Vec::new());
    let rgb_img = image::RgbImage::from_fn(width, height, |_, _| image::Rgb(rgb));
    rgb_img.write_to(&mut encoded, image::ImageFormat::Png).unwrap();
    encoded.into_inner()
}

fn make_test_gif(width: u16, height: u16) -> Vec<u8> {
    let mut gif = Vec::new();
    gif.extend_from_slice(b"GIF89a");
    gif.extend_from_slice(&width.to_le_bytes());
    gif.extend_from_slice(&height.to_le_bytes());
    gif.extend_from_slice(&[0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF]);
    gif.push(0x2C);
    gif.extend_from_slice(&0u16.to_le_bytes());
    gif.extend_from_slice(&0u16.to_le_bytes());
    gif.extend_from_slice(&width.to_le_bytes());
    gif.extend_from_slice(&height.to_le_bytes());
    gif.extend_from_slice(&[0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3B]);
    gif
}

#[test]
fn static_folder_import_edit_delete_source_build_and_export_round_trip() {
    let dir = TempDir::new("import-cli-e2e");
    let src_dir = dir.path().join("harbor-roast");
    fs::create_dir_all(src_dir.join("images")).unwrap();

    let banner_png = make_test_png(16, 10, [40, 80, 120]);
    let swapped_png = make_test_png(20, 12, [150, 70, 30]);
    let badge_gif = make_test_gif(4, 4);
    let swapped_sha = sws_assets::hash::sha256_hex(&swapped_png);
    let badge_sha = sws_assets::hash::sha256_hex(&badge_gif);

    fs::write(
        src_dir.join("styles.css"),
        b"body { background: #ABCDEF; }\n",
    )
    .unwrap();
    fs::write(src_dir.join("images/banner.png"), &banner_png).unwrap();
    fs::write(src_dir.join("images/badge.gif"), &badge_gif).unwrap();
    fs::write(
        src_dir.join("index.html"),
        br#"<!doctype html><html lang="en-US"><head><title>Harbor Roast Coffee</title><meta name="description" content="Small-batch roasters on Harbor Way (fictional demo)."><link rel="stylesheet" href="styles.css"></head><body><header><nav aria-label="Primary"><ul><li><a href="index.html">Home</a></li><li><a href="about.html#story">About</a></li></ul></nav></header><main><h1>Harbor Roast Coffee</h1><p>Fresh morning pours.</p><img src="images/banner.png" alt="Roastery counter"></main><footer><p>Harbor Way</p></footer></body></html>"#,
    )
    .unwrap();
    fs::write(
        src_dir.join("about.html"),
        br#"<!doctype html><html lang="en-US"><head><title>About Harbor Roast</title><link rel="stylesheet" href="styles.css"></head><body><header><nav aria-label="Primary"><ul><li><a href="index.html">Home</a></li></ul></nav></header><main><section id="story"><h1>Our Roastery</h1><p>Roasted daily in Harbor Quarter.</p><img src="images/badge.gif" alt="Roastery seal"></section></main><footer><p>Harbor Way</p></footer></body></html>"#,
    )
    .unwrap();

    let project_dir = dir.path().join("project");
    assert!(
        crate::import_cmd::cmd_import(&src_dir, Some(&project_dir), false, false)
            .expect("cmd_import succeeds")
    );
    let project_ir = project_dir.join("site.ir.json");
    let doc: SiteDocument =
        serde_json::from_str(&fs::read_to_string(&project_ir).unwrap()).unwrap();

    // Locate the h1 text uid on page 0 and the existing media id.
    let mut h1_text_uid = None;
    let mut img_uid = None;
    let mut stack: Vec<&sws_ir::Node> = doc.pages[0].body.iter().collect();
    while let Some(node) = stack.pop() {
        if let sws_ir::Node::Element { tag, children, .. } = node {
            if tag == "h1" {
                for ch in children {
                    if let sws_ir::Node::Text { uid, .. } = ch {
                        h1_text_uid = uid.clone();
                    }
                }
            }
            if tag == "img" {
                img_uid = node.uid().map(str::to_string);
            }
            stack.extend(children.iter());
        }
    }
    let h1_text_uid = h1_text_uid.expect("h1 text uid");
    let img_uid = img_uid.expect("img uid");

    // Copy swapped image into project/assets and update IR via `solo edit apply`.
    let swapped_id = "imp-roast-swapped1";
    let swapped_rel = format!("assets/{swapped_id}.png");
    fs::write(project_dir.join(&swapped_rel), &swapped_png).unwrap();

    let batch_path = dir.path().join("edit.batch.json");
    fs::write(
        &batch_path,
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "commands": [
                { "op": "set_text", "uid": h1_text_uid, "value": "Harbor Roast & Bakery" },
                {
                    "op": "upsert_media_asset",
                    "asset": {
                        "id": swapped_id,
                        "src": format!("/{swapped_rel}"),
                        "content_type": "image/png",
                        "bytes": swapped_png.len(),
                        "width": 20,
                        "height": 12,
                        "alt": "Updated bakery counter photo",
                        "decorative": false
                    }
                },
                { "op": "set_attr", "uid": img_uid, "attr": "src", "value": format!("media:{swapped_id}") },
                { "op": "set_attr", "uid": img_uid, "attr": "alt", "value": "Updated bakery counter photo" }
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    crate::edit::cmd_edit_apply(&project_ir, &batch_path, &project_ir, None, false)
        .expect("apply edit batch");

    // F-05: build/export verify referenced assets against assets-manifest.json
    // and fail closed on missing entries, so register the editor-added swapped
    // image alongside the imported manifest entries.
    let manifest_path = project_dir.join("assets-manifest.json");
    let mut manifest: Value = serde_json::from_str(
        &fs::read_to_string(&manifest_path).expect("read assets-manifest.json"),
    )
    .expect("parse assets-manifest.json");
    let manifest_total = manifest["total_bytes"].as_u64().expect("total_bytes");
    manifest["entries"]
        .as_array_mut()
        .expect("entries array")
        .push(json!({
            "id": swapped_id,
            "src": format!("/{swapped_rel}"),
            "file": swapped_rel,
            "content_type": "image/png",
            "sha256": swapped_sha,
            "bytes": swapped_png.len() as u64,
            "width": 20,
            "height": 12,
            "source_paths": [],
        }));
    manifest["total_bytes"] = json!(manifest_total + swapped_png.len() as u64);
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).expect("serialize manifest"),
    )
    .expect("write assets-manifest.json");

    // Delete original source folder completely before build & export.
    fs::remove_dir_all(&src_dir).unwrap();
    assert!(!src_dir.exists());

    let built_dir = dir.path().join("built");
    cmd_build(&project_ir, &built_dir, false).expect("solo build after source deletion");
    assert!(built_dir.join("index.html").is_file());
    assert!(built_dir.join("about/index.html").is_file());

    let export_dir = dir.path().join("exported");
    crate::commands::cmd_export_with_options(
        &project_ir,
        &export_dir,
        &crate::commands::ExportOptions {
            verify: true,
            ..Default::default()
        },
    )
    .expect("solo export --verify succeeds");

    // Delete project_dir too and verify export_dir rebuilds standalone!
    fs::remove_dir_all(&project_dir).unwrap();
    let rebuild_dir = dir.path().join("rebuilt-from-export");
    cmd_build(&export_dir.join("site.ir.json"), &rebuild_dir, false)
        .expect("exported site.ir.json rebuilds without project_dir or source");

    let home_html = fs::read_to_string(export_dir.join("public/index.html")).unwrap();
    let about_html = fs::read_to_string(export_dir.join("public/about/index.html")).unwrap();
    let styles_css = fs::read_to_string(export_dir.join("public/styles.css")).unwrap();

    assert!(home_html.contains("Harbor Roast &amp; Bakery"), "{home_html}");
    assert!(home_html.contains("href=\"/about#story\""), "{home_html}");
    assert!(home_html.contains(swapped_id), "{home_html}");
    assert!(!home_html.contains("data-sws-"), "{home_html}");
    assert!(!styles_css.contains("#ABCDEF"), "{styles_css}");
    assert!(about_html.contains("Our Roastery"), "{about_html}");

    // Verify exact byte identity of copied PNG and GIF in exported public/assets.
    let exported_png = fs::read(export_dir.join(format!("public/{swapped_rel}"))).unwrap();
    assert_eq!(sws_assets::hash::sha256_hex(&exported_png), swapped_sha);
    let badge_asset = doc.media.values().find(|m| m.content_type == "image/gif").unwrap();
    let exported_gif = fs::read(export_dir.join("public").join(badge_asset.src.trim_start_matches('/'))).unwrap();
    assert_eq!(sws_assets::hash::sha256_hex(&exported_gif), badge_sha);
}

// ---------------------------------------------------------------------------
// F-05 — manifest verification: tampered assets, unsafe paths, bad manifests
// ---------------------------------------------------------------------------

/// Minimal static source folder: one page with a single PNG `<img>`.
///
/// `alt_attr` empty string → no `alt` attribute at all, so the importer keeps
/// the image as a direct `/assets/...` reference (with a `missing_image_alt`
/// warning); otherwise the image is promoted to a media asset.
fn importable_source_dir(parent: &Path, label: &str, alt_attr: &str) -> PathBuf {
    let src_dir = parent.join(label);
    fs::create_dir_all(src_dir.join("images")).expect("create source images dir");
    let banner_png = make_test_png(16, 10, [40, 80, 120]);
    fs::write(src_dir.join("images/banner.png"), &banner_png).expect("write banner.png");
    let img_tag = match alt_attr {
        "" => r#"<img src="images/banner.png">"#.to_string(),
        alt => format!(r#"<img src="images/banner.png" alt="{alt}">"#),
    };
    let html = format!(
        r#"<!doctype html><html lang="en"><head><title>Manifest Guard</title></head><body><header><nav aria-label="Primary"><ul><li><a href="index.html">Home</a></li></ul></nav></header><main><h1>Manifest Guard</h1><p>Fixture page.</p>{img_tag}</main></body></html>"#
    );
    fs::write(src_dir.join("index.html"), html).expect("write index.html");
    src_dir
}

/// First `<img>` `src` found in the document (depth-first).
fn first_img_src(doc: &SiteDocument) -> String {
    let mut stack: Vec<&sws_ir::Node> = doc.pages[0].body.iter().collect();
    while let Some(node) = stack.pop() {
        if let sws_ir::Node::Element {
            tag,
            attrs,
            children,
            ..
        } = node
        {
            if tag == "img"
                && let Some(src) = attrs.get("src")
            {
                return src.clone();
            }
            stack.extend(children.iter());
        }
    }
    panic!("no <img> element found in imported IR");
}

#[test]
fn import_tampered_media_asset_fails_build_and_export_verify() {
    let dir = TempDir::new("tamper-media");
    let src_dir = importable_source_dir(dir.path(), "src", "Roastery counter");
    let project_dir = dir.path().join("project");
    assert!(
        crate::import_cmd::cmd_import(&src_dir, Some(&project_dir), false, false)
            .expect("cmd_import succeeds"),
        "import with alt should succeed"
    );

    let ir_path = project_dir.join("site.ir.json");
    let manifest: Value = serde_json::from_str(
        &fs::read_to_string(project_dir.join("assets-manifest.json")).expect("read manifest"),
    )
    .expect("parse assets-manifest.json");
    let entry = &manifest["entries"][0];
    let entry_src = entry["src"].as_str().expect("entry src").to_string();
    let asset_path = project_dir.join(entry_src.trim_start_matches('/'));
    let original = fs::read(&asset_path).expect("read staged asset");
    assert_eq!(
        sws_assets::hash::sha256_hex(&original),
        entry["sha256"].as_str().expect("entry sha256")
    );

    // Clean round-trip: build + `export --verify` succeed and the exported
    // manifest carries the media entry.
    let built_dir = dir.path().join("built");
    cmd_build(&ir_path, &built_dir, false).expect("clean build");
    let export_dir = dir.path().join("exported");
    crate::commands::cmd_export_with_options(
        &ir_path,
        &export_dir,
        &crate::commands::ExportOptions {
            verify: true,
            static_only: true,
            ..Default::default()
        },
    )
    .expect("clean export --verify");
    let exported_manifest: Value = serde_json::from_str(
        &fs::read_to_string(export_dir.join("assets-manifest.json")).expect("read exported manifest"),
    )
    .expect("parse exported manifest");
    assert!(
        exported_manifest["entries"]
            .as_array()
            .expect("entries array")
            .iter()
            .any(|e| e["src"] == json!(entry_src)),
        "exported manifest must list the media asset: {exported_manifest}"
    );

    // Tamper the staged bytes while leaving the manifest intact → fail closed.
    let mut tampered = original.clone();
    tampered.push(b'T');
    fs::write(&asset_path, &tampered).expect("tamper asset bytes");

    let build_err = cmd_build(&ir_path, &built_dir, false).unwrap_err();
    assert!(build_err.contains("SHA-256 mismatch"), "{build_err}");

    let tampered_export = dir.path().join("exported-tampered");
    let export_err = crate::commands::cmd_export_with_options(
        &ir_path,
        &tampered_export,
        &crate::commands::ExportOptions {
            verify: true,
            static_only: true,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(export_err.contains("SHA-256 mismatch"), "{export_err}");

    // Restoring the original bytes makes the build pass again.
    fs::write(&asset_path, &original).expect("restore asset bytes");
    cmd_build(&ir_path, &built_dir, false).expect("build passes after restore");
}

#[test]
fn import_no_alt_direct_asset_is_verified_and_listed_in_export_manifest() {
    let dir = TempDir::new("tamper-direct");
    let src_dir = importable_source_dir(dir.path(), "src", "");
    let project_dir = dir.path().join("project");
    assert!(
        crate::import_cmd::cmd_import(&src_dir, Some(&project_dir), false, false)
            .expect("cmd_import succeeds despite missing-alt warning"),
        "missing alt is a warning; the import must still succeed"
    );

    let ir_path = project_dir.join("site.ir.json");
    let doc: SiteDocument =
        serde_json::from_str(&fs::read_to_string(&ir_path).expect("read ir")).expect("parse ir");
    assert!(doc.media.is_empty(), "no-alt image must stay a direct reference");

    // The compiler rejects visible <img> without alt (img_missing_alt error),
    // so repair the alt the way the import e2e does — the image stays a direct
    // `/assets/...` reference (media promotion only happens at import time).
    let img_uid = {
        let mut stack: Vec<&sws_ir::Node> = doc.pages[0].body.iter().collect();
        let mut found = None;
        while let Some(node) = stack.pop() {
            if let sws_ir::Node::Element { tag, children, .. } = node {
                if tag == "img" {
                    found = node.uid().map(str::to_string);
                    break;
                }
                stack.extend(children.iter());
            }
        }
        found.expect("imported img uid")
    };
    let batch_path = dir.path().join("edit.batch.json");
    fs::write(
        &batch_path,
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "commands": [
                { "op": "set_attr", "uid": img_uid, "attr": "alt", "value": "Fresh banner" }
            ]
        }))
        .expect("serialize batch"),
    )
    .expect("write batch");
    crate::edit::cmd_edit_apply(&ir_path, &batch_path, &ir_path, None, false)
        .expect("apply missing-alt repair");

    let doc: SiteDocument =
        serde_json::from_str(&fs::read_to_string(&ir_path).expect("read repaired ir")).expect("parse repaired ir");
    assert!(doc.media.is_empty(), "alt repair must not promote the direct reference to media");
    let direct_src = first_img_src(&doc);
    assert!(direct_src.starts_with("/assets/"), "{direct_src}");
    let direct_rel = direct_src.trim_start_matches('/').to_string();
    let asset_path = project_dir.join(&direct_rel);
    let original = fs::read(&asset_path).expect("read direct asset");

    // Clean build copies the direct asset into the output.
    let built_dir = dir.path().join("built");
    cmd_build(&ir_path, &built_dir, false).expect("clean build");
    assert!(
        built_dir.join(&direct_rel).is_file(),
        "direct asset must be copied into build output"
    );

    // Clean export: the exported assets-manifest.json must describe the direct
    // asset too (F-05 completeness), not only `doc.media` assets.
    let export_dir = dir.path().join("exported");
    crate::commands::cmd_export_with_options(
        &ir_path,
        &export_dir,
        &crate::commands::ExportOptions {
            verify: true,
            static_only: true,
            ..Default::default()
        },
    )
    .expect("clean export --verify");
    assert!(export_dir.join("public").join(&direct_rel).is_file());
    let exported_manifest: Value = serde_json::from_str(
        &fs::read_to_string(export_dir.join("assets-manifest.json"))
            .expect("exported manifest must exist for direct assets"),
    )
    .expect("parse exported manifest");
    let entry = exported_manifest["entries"]
        .as_array()
        .expect("entries array")
        .iter()
        .find(|e| e["src"] == json!(direct_src))
        .unwrap_or_else(|| panic!("exported manifest must list the direct asset: {exported_manifest}"));
    assert_eq!(entry["sha256"], json!(sws_assets::hash::sha256_hex(&original)));
    assert_eq!(entry["bytes"], json!(original.len() as u64));
    assert_eq!(entry["content_type"], json!("image/png"));

    // Tamper → build and export fail closed (previously: silent copy).
    let mut tampered = original.clone();
    tampered.push(b'X');
    fs::write(&asset_path, &tampered).expect("tamper direct asset");
    let build_err = cmd_build(&ir_path, &built_dir, false).unwrap_err();
    assert!(build_err.contains("SHA-256 mismatch"), "{build_err}");
    let tampered_export = dir.path().join("exported-tampered");
    let export_err = crate::commands::cmd_export_with_options(
        &ir_path,
        &tampered_export,
        &crate::commands::ExportOptions {
            verify: true,
            static_only: true,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(export_err.contains("SHA-256 mismatch"), "{export_err}");
}

/// Table-driven unsafe media src rejection, end-to-end through `solo build`.
///
/// `validate_ir` enforces the `/assets/...` media-src contract first (error
/// level `ir_invalid` diagnostic → "compilation failed" error), so the
/// build-level assertion is fail-closed rejection plus the validation error;
/// [`safe_rel_asset_rejects_unsafe_paths`] pins the `unsafe asset path` string
/// at the unit level for the same inputs.
#[test]
fn build_rejects_unsafe_media_src_paths_end_to_end() {
    for (idx, bad_src) in
        ["/../evil.png", "C:\\x.png", "..\\x.png", "/abs.png"].into_iter().enumerate()
    {
        let dir = TempDir::new(&format!("unsafe-media-src-{idx}"));
        let mut doc = crate::templates::starter_site_document();
        doc.forms.clear();
        doc.scripts.clear();
        doc.pages[0].scripts.clear();
        doc.media.insert(
            "bad1".to_string(),
            sws_ir::MediaAsset {
                id: "bad1".to_string(),
                src: bad_src.to_string(),
                content_type: "image/png".to_string(),
                bytes: 64,
                width: 4,
                height: 4,
                alt: "Unsafe reference".to_string(),
                decorative: false,
                focal_point: None,
                crop: None,
                sizes: None,
            },
        );
        if let Some(sws_ir::Node::Element { children, .. }) = doc
            .pages
            .get_mut(0)
            .and_then(|p| p.body.iter_mut().find(|n| matches!(n, sws_ir::Node::Element { tag, .. } if tag == "main")))
        {
            children.push(sws_ir::Node::Element {
                uid: None,
                id: None,
                tag: "img".to_string(),
                attrs: BTreeMap::from([("src".to_string(), "media:bad1".to_string())]),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: Vec::new(),
            });
        }
        let ir_path = dir.path().join("site.ir.json");
        fs::write(&ir_path, serde_json::to_string_pretty(&doc).expect("serialize")).expect("write ir");

        let err = cmd_build(&ir_path, &dir.path().join("out"), false).unwrap_err();
        assert!(err.contains("ir_invalid"), "{bad_src}: {err}");
        let errors = validate_ir(&doc);
        assert!(
            errors.iter().any(|e| e.path == "media.bad1.src"),
            "{bad_src}: validate_ir must flag the unsafe media src: {errors:?}"
        );
    }
}

#[test]
fn safe_rel_asset_rejects_unsafe_paths() {
    for bad in [
        "/../evil.png",
        "C:\\x.png",
        "..\\x.png",
        "/abs.png",
        "//abs.png",
        "assets/../../evil.png",
    ] {
        let err = crate::media::safe_rel_asset(bad).unwrap_err();
        assert!(err.contains("unsafe asset path"), "{bad}: {err}");
    }
    assert_eq!(
        crate::media::safe_rel_asset("assets/hero.png").expect("relative path"),
        PathBuf::from("assets/hero.png")
    );
    assert_eq!(
        crate::media::safe_rel_asset("/assets/hero.png").expect("absolute /assets/ path"),
        PathBuf::from("assets/hero.png")
    );
}

#[test]
fn build_rejects_duplicate_manifest_srcs_and_total_bytes_mismatch() {
    // A document with one direct /assets/ reference so the manifest is loaded.
    let write_direct_ir = |dir: &Path| {
        let mut doc = crate::templates::starter_site_document();
        doc.forms.clear();
        doc.scripts.clear();
        doc.pages[0].scripts.clear();
        if let Some(sws_ir::Node::Element { children, .. }) = doc
            .pages
            .get_mut(0)
            .and_then(|p| p.body.iter_mut().find(|n| matches!(n, sws_ir::Node::Element { tag, .. } if tag == "main")))
        {
            children.push(sws_ir::Node::Element {
                uid: None,
                id: None,
                tag: "img".to_string(),
                attrs: BTreeMap::from([
                    ("src".to_string(), "/assets/a.png".to_string()),
                    ("alt".to_string(), "Manifest fixture image".to_string()),
                ]),
                classes: Vec::new(),
                style_refs: Vec::new(),
                children: Vec::new(),
            });
        }
        let ir_path = dir.join("site.ir.json");
        fs::write(&ir_path, serde_json::to_string_pretty(&doc).expect("serialize")).expect("write ir");
        ir_path
    };

    // Duplicate src entries → deterministic error (previously: silent last-win).
    let dir = TempDir::new("manifest-dup-src");
    let ir_path = write_direct_ir(dir.path());
    let dup_manifest = json!({
        "format": "sws-asset-manifest-v1",
        "total_bytes": 20,
        "entries": [
            {
                "id": "dup1",
                "src": "/assets/a.png",
                "file": "assets/a.png",
                "content_type": "image/png",
                "sha256": "0".repeat(64),
                "bytes": 10,
                "width": 2,
                "height": 2,
                "source_paths": [],
            },
            {
                "id": "dup2",
                "src": "/assets/a.png",
                "file": "assets/a.png",
                "content_type": "image/png",
                "sha256": "1".repeat(64),
                "bytes": 10,
                "width": 2,
                "height": 2,
                "source_paths": [],
            },
        ],
    });
    fs::write(dir.path().join("assets-manifest.json"), dup_manifest.to_string()).expect("write dup manifest");
    let err = cmd_build(&ir_path, &dir.path().join("out"), false).unwrap_err();
    assert!(err.contains("duplicate asset src"), "{err}");

    // sum(entry.bytes) != total_bytes → error at load.
    let dir2 = TempDir::new("manifest-bad-total");
    let ir_path2 = write_direct_ir(dir2.path());
    let bad_total = json!({
        "format": "sws-asset-manifest-v1",
        "total_bytes": 99,
        "entries": [
            {
                "id": "only1",
                "src": "/assets/a.png",
                "file": "assets/a.png",
                "content_type": "image/png",
                "sha256": "0".repeat(64),
                "bytes": 10,
                "width": 2,
                "height": 2,
                "source_paths": [],
            },
        ],
    });
    fs::write(dir2.path().join("assets-manifest.json"), bad_total.to_string()).expect("write manifest");
    let err = cmd_build(&ir_path2, &dir2.path().join("out"), false).unwrap_err();
    assert!(err.contains("total_bytes"), "{err}");
}

// ---------------------------------------------------------------------------
// F-08 — `solo import` CLI wiring (ZIP source, --dry-run, --json, bad source)
// ---------------------------------------------------------------------------

/// Bitwise CRC-32 (IEEE, reflected polynomial 0xEDB88320) — must match
/// `sws_import::util::ieee_crc32` so stored ZIP entries pass validation.
fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Minimal ZIP writer for stored (method 0, uncompressed) entries — enough for
/// the bounded reader in `sws-import` without a compression dependency.
fn build_stored_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut archive = Vec::new();
    let mut cd = Vec::new();
    for (name, bytes) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(bytes);
        let local_offset = archive.len() as u32;
        let size = bytes.len() as u32;

        // Local file header.
        archive.extend_from_slice(b"PK\x03\x04");
        archive.extend_from_slice(&20u16.to_le_bytes()); // version needed
        archive.extend_from_slice(&0u16.to_le_bytes()); // flags
        archive.extend_from_slice(&0u16.to_le_bytes()); // method = stored
        archive.extend_from_slice(&0u16.to_le_bytes()); // mod time
        archive.extend_from_slice(&0u16.to_le_bytes()); // mod date
        archive.extend_from_slice(&crc.to_le_bytes());
        archive.extend_from_slice(&size.to_le_bytes()); // compressed size
        archive.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        archive.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes()); // extra length
        archive.extend_from_slice(name_bytes);
        archive.extend_from_slice(bytes);

        // Central directory record.
        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&20u16.to_le_bytes()); // version made by (DOS)
        cd.extend_from_slice(&20u16.to_le_bytes()); // version needed
        cd.extend_from_slice(&0u16.to_le_bytes()); // flags
        cd.extend_from_slice(&0u16.to_le_bytes()); // method
        cd.extend_from_slice(&0u16.to_le_bytes()); // mod time
        cd.extend_from_slice(&0u16.to_le_bytes()); // mod date
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&size.to_le_bytes()); // compressed size
        cd.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes()); // extra length
        cd.extend_from_slice(&0u16.to_le_bytes()); // comment length
        cd.extend_from_slice(&0u16.to_le_bytes()); // disk number
        cd.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        cd.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        cd.extend_from_slice(&local_offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }
    let cd_offset = archive.len() as u32;
    archive.extend_from_slice(&cd);

    // End of central directory record.
    let count = entries.len() as u16;
    archive.extend_from_slice(b"PK\x05\x06");
    archive.extend_from_slice(&0u16.to_le_bytes()); // disk number
    archive.extend_from_slice(&0u16.to_le_bytes()); // central directory start disk
    archive.extend_from_slice(&count.to_le_bytes()); // entries on this disk
    archive.extend_from_slice(&count.to_le_bytes()); // total entries
    archive.extend_from_slice(&(cd.len() as u32).to_le_bytes());
    archive.extend_from_slice(&cd_offset.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes()); // comment length
    archive
}

#[test]
fn import_cmd_zip_source_stages_project_and_lists_assets() {
    let dir = TempDir::new("import-zip");
    let banner_png = make_test_png(16, 10, [40, 80, 120]);
    let index_html = br#"<!doctype html><html lang="en"><head><title>Zip Import</title></head><body><header><nav aria-label="Primary"><ul><li><a href="index.html">Home</a></li></ul></nav></header><main><h1>Zip Import</h1><p>Fixture.</p><img src="images/banner.png" alt="Banner"></main></body></html>"#.to_vec();
    let zip_path = dir.path().join("site.zip");
    fs::write(
        &zip_path,
        build_stored_zip(&[
            ("index.html".to_string(), index_html),
            ("images/banner.png".to_string(), banner_png),
        ]),
    )
    .expect("write zip");

    let dest = dir.path().join("project");
    assert!(
        crate::import_cmd::cmd_import(&zip_path, Some(&dest), false, false)
            .expect("cmd_import on ZIP succeeds"),
        "zip import must report ok"
    );
    assert!(dest.join("site.ir.json").is_file());
    assert!(dest.join("import-report.json").is_file());
    let manifest: Value = serde_json::from_str(
        &fs::read_to_string(dest.join("assets-manifest.json")).expect("read manifest"),
    )
    .expect("parse manifest");
    assert_eq!(manifest["entries"].as_array().expect("entries").len(), 1);
    let doc: SiteDocument = serde_json::from_str(
        &fs::read_to_string(dest.join("site.ir.json")).expect("read ir"),
    )
    .expect("parse site.ir.json");
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.media.len(), 1);
}

#[test]
fn import_cmd_dry_run_reports_without_writing_dest() {
    let dir = TempDir::new("import-dry-run");
    let src_dir = importable_source_dir(dir.path(), "src", "Banner");
    let dest = dir.path().join("project");
    assert!(
        crate::import_cmd::cmd_import(&src_dir, Some(&dest), true, false)
            .expect("dry-run with dest succeeds"),
        "dry-run must report ok"
    );
    assert!(!dest.exists(), "--dry-run must not create the destination");
    assert!(
        crate::import_cmd::cmd_import(&src_dir, None, true, false)
            .expect("dry-run without dest succeeds"),
        "dry-run must not require a destination"
    );
    assert!(!dest.exists());
}

#[test]
fn import_cmd_bad_source_returns_false_without_writing_dest() {
    let dir = TempDir::new("import-bad-source");
    let missing = dir.path().join("missing.zip");
    let dest = dir.path().join("project");
    let ok = crate::import_cmd::cmd_import(&missing, Some(&dest), false, false)
        .expect("bad source yields Ok(false), not Err");
    assert!(!ok, "missing source must not import");
    assert!(!dest.exists(), "failed import must not create the destination");
}

/// Child-process helper for [`import_cmd_json_payload_reports_ok_and_routes`]:
/// runs the import with `--json` output only when the parent process sets
/// `SWS_CLI_TEST_IMPORT_SRC`; the pretty-printed report goes to stdout.
#[test]
fn import_cmd_json_report_child() {
    let Ok(source) = std::env::var("SWS_CLI_TEST_IMPORT_SRC") else {
        return; // Only meaningful as a child of the JSON wiring test.
    };
    let dir = TempDir::new("import-json-child");
    let dest = dir.path().join("project");
    assert!(
        crate::import_cmd::cmd_import(Path::new(&source), Some(&dest), false, true)
            .expect("child json import succeeds")
    );
}

#[test]
fn import_cmd_json_payload_reports_ok_and_routes() {
    let dir = TempDir::new("import-json");
    let src_dir = importable_source_dir(dir.path(), "src", "Banner");
    let exe = std::env::current_exe().expect("current test executable");
    let output = std::process::Command::new(exe)
        .arg("--exact")
        .arg("tests::import_cmd_json_report_child")
        .arg("--nocapture")
        .env("SWS_CLI_TEST_IMPORT_SRC", &src_dir)
        .output()
        .expect("spawn child test process");
    assert!(
        output.status.success(),
        "child import failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("child stdout utf8");
    let start = stdout.find('{').expect("json payload start");
    let end = stdout.rfind('}').expect("json payload end") + 1;
    let payload: Value = serde_json::from_str(&stdout[start..end]).expect("parse --json payload");
    assert_eq!(payload["ok"], json!(true));
    assert_eq!(payload["source_kind"], json!("folder"));
    assert_eq!(payload["blocking_errors"], json!(0));
    let routes = payload["routes"].as_array().expect("routes array");
    assert!(!routes.is_empty(), "imported site must report at least one route");
    assert!(routes[0]["route"].as_str().is_some());
    assert!(routes[0]["source_path"].as_str().is_some());
    assert!(payload["staged"].is_object(), "staged project summary must be present");
}
