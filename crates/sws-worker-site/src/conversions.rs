//! Cookieless, PII-free conversion event aggregation for `sws-worker-site` (#121).
//!
//! Pure validation, sanitization, and batch coalescing live outside
//! `#[cfg(target_arch = "wasm32")]` so `cargo test` exercises them on the host.
//! No IP addresses, user agents, cookies, or visitor identifiers are ever
//! parsed or persisted.

use std::collections::BTreeMap;

use serde::Deserialize;
use sws_security::validate::iso8601_utc;

pub const MAX_EVENTS_PER_BATCH: usize = 25;
pub const MAX_CONVERSIONS_BODY: usize = 4096;
pub const MAX_EVENT_KEY_LEN: usize = 64;
pub const MAX_ROUTE_LEN: usize = 200;
pub const MAX_SINGLE_EVENT_COUNT: u32 = 100;

pub const ALLOWED_EVENT_TYPES: &[&str] = &[
    "form_submit",
    "cta_click",
    "booking_created",
    "newsletter_signup",
    "checkout_started",
];

pub const UPSERT_DAILY_COUNT_SQL: &str = "INSERT INTO conversion_daily_counts \
(day_utc, event_type, event_key, source_route, count, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
ON CONFLICT (day_utc, event_type, event_key, source_route) \
DO UPDATE SET count = count + ?5, updated_at = ?6";

#[derive(Debug, Clone, Deserialize)]
pub struct RawConversionEvent {
    pub event_type: String,
    pub event_key: String,
    #[serde(default)]
    pub source_route: String,
    #[serde(default)]
    pub count: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BatchConversionRequest {
    pub events: Vec<RawConversionEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoalescedConversion {
    pub day_utc: String,
    pub event_type: String,
    pub event_key: String,
    pub source_route: String,
    pub count: u64,
    pub updated_at: String,
}

#[must_use]
pub fn is_valid_event_type(s: &str) -> bool {
    ALLOWED_EVENT_TYPES.contains(&s)
}

/// Sanitize an event key (`[a-zA-Z0-9_.:-]`, 1..=64 chars).
#[must_use]
pub fn sanitize_event_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_EVENT_KEY_LEN {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|b| matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-' | b'.' | b':'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Strip query strings and fragments from a route so no sensitive tokens or
/// PII query parameters are ever persisted.
#[must_use]
pub fn sanitize_source_route(raw: &str) -> String {
    let trimmed = raw.trim();
    let base = trimmed.split(['?', '#']).next().unwrap_or("/").trim();
    if base.is_empty() {
        return "/".to_string();
    }
    let prefixed = if base.starts_with('/') {
        base.to_string()
    } else {
        format!("/{base}")
    };
    prefixed.chars().take(MAX_ROUTE_LEN).collect()
}

/// Format `(day_utc, updated_at)` from Unix epoch milliseconds.
#[must_use]
pub fn utc_day_and_timestamp(now_ms: u64) -> (String, String) {
    let iso = iso8601_utc(now_ms);
    let day = iso.get(..10).unwrap_or("1970-01-01").to_string();
    let ts = if iso.len() >= 19 {
        format!("{}Z", &iso[..19])
    } else {
        "1970-01-01T00:00:00Z".to_string()
    };
    (day, ts)
}

/// Parse, validate, and coalesce a `POST /api/conversions` JSON payload.
pub fn parse_and_coalesce(
    body: &[u8],
    now_ms: u64,
) -> Result<Vec<CoalescedConversion>, &'static str> {
    if body.len() > MAX_CONVERSIONS_BODY {
        return Err("payload_too_large");
    }
    let parsed: BatchConversionRequest =
        serde_json::from_slice(body).map_err(|_| "invalid_json")?;
    if parsed.events.is_empty() {
        return Err("empty_events");
    }
    if parsed.events.len() > MAX_EVENTS_PER_BATCH {
        return Err("too_many_events");
    }

    let (day_utc, updated_at) = utc_day_and_timestamp(now_ms);
    let mut buckets: BTreeMap<(String, String, String), u64> = BTreeMap::new();

    for ev in parsed.events {
        let event_type = ev.event_type.trim();
        if !is_valid_event_type(event_type) {
            return Err("invalid_event_type");
        }
        let Some(event_key) = sanitize_event_key(&ev.event_key) else {
            return Err("invalid_event_key");
        };
        let count = ev.count.unwrap_or(1);
        if count == 0 || count > MAX_SINGLE_EVENT_COUNT {
            return Err("invalid_event_count");
        }
        let source_route = sanitize_source_route(&ev.source_route);
        let key = (event_type.to_string(), event_key, source_route);
        let entry = buckets.entry(key).or_insert(0);
        *entry = entry.saturating_add(u64::from(count));
    }

    Ok(buckets
        .into_iter()
        .map(
            |((event_type, event_key, source_route), count)| CoalescedConversion {
                day_utc: day_utc.clone(),
                event_type,
                event_key,
                source_route,
                count,
                updated_at: updated_at.clone(),
            },
        )
        .collect())
}

/// Build a single coalesced conversion row for server-side event hooks
/// (`form_submit`, `booking_created`, `newsletter_signup`).
#[must_use]
pub fn build_server_event(
    event_type: &str,
    event_key: &str,
    source_route: &str,
    now_ms: u64,
) -> Option<CoalescedConversion> {
    if !is_valid_event_type(event_type) {
        return None;
    }
    let event_key = sanitize_event_key(event_key)?;
    let source_route = sanitize_source_route(source_route);
    let (day_utc, updated_at) = utc_day_and_timestamp(now_ms);
    Some(CoalescedConversion {
        day_utc,
        event_type: event_type.to_string(),
        event_key,
        source_route,
        count: 1,
        updated_at,
    })
}

#[cfg(target_arch = "wasm32")]
pub mod wasm {
    use sws_security::response::error_body;
    use sws_security::validate::{BodyError, parse_content_type};
    use sws_security::worker_utils::json_response;
    use worker::wasm_bindgen::{JsCast, JsValue};
    use worker::wasm_bindgen_futures::JsFuture;
    use worker::{Env, Request, Response, Result, console_warn, js_sys, web_sys};

    use super::{
        MAX_CONVERSIONS_BODY, UPSERT_DAILY_COUNT_SQL, build_server_event, parse_and_coalesce,
    };

    async fn read_capped_json_body(
        req: &mut Request,
    ) -> Result<std::result::Result<Vec<u8>, Response>> {
        let content_type = req.headers().get("Content-Type")?;
        if parse_content_type(content_type.as_deref())
            != Some(sws_security::validate::MediaType::Json)
        {
            return Ok(Err(json_response(
                415,
                &error_body(BodyError::UnsupportedMediaType.code()),
            )?));
        }
        if let Some(len) = req
            .headers()
            .get("Content-Length")?
            .and_then(|v| v.trim().parse::<usize>().ok())
            && len > MAX_CONVERSIONS_BODY
        {
            return Ok(Err(json_response(
                413,
                &error_body(BodyError::TooLarge.code()),
            )?));
        }
        let body = match req.inner().body() {
            None => Vec::new(),
            Some(stream) => {
                let Ok(reader) = stream
                    .get_reader()
                    .dyn_into::<web_sys::ReadableStreamDefaultReader>()
                else {
                    return Ok(Err(json_response(
                        400,
                        &error_body(BodyError::Malformed.code()),
                    )?));
                };
                let mut buf = Vec::new();
                loop {
                    let chunk_js = match JsFuture::from(reader.read()).await {
                        Ok(v) => v,
                        Err(_) => {
                            return Ok(Err(json_response(
                                400,
                                &error_body(BodyError::Malformed.code()),
                            )?));
                        }
                    };
                    let done = js_sys::Reflect::get(&chunk_js, &JsValue::from_str("done"))
                        .ok()
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true);
                    if done {
                        break;
                    }
                    let val = js_sys::Reflect::get(&chunk_js, &JsValue::from_str("value"))
                        .unwrap_or(JsValue::UNDEFINED);
                    let chunk = js_sys::Uint8Array::new(&val).to_vec();
                    if buf.len().saturating_add(chunk.len()) > MAX_CONVERSIONS_BODY {
                        return Ok(Err(json_response(
                            413,
                            &error_body(BodyError::TooLarge.code()),
                        )?));
                    }
                    buf.extend_from_slice(&chunk);
                }
                buf
            }
        };
        Ok(Ok(body))
    }

    /// `POST /api/conversions` — batch upsert daily conversion aggregates.
    pub async fn handle(req: &mut Request, env: &Env) -> Result<Response> {
        let body = match read_capped_json_body(req).await? {
            Ok(b) => b,
            Err(resp) => return Ok(resp),
        };
        let now_ms = worker::Date::now().as_millis();
        let events = match parse_and_coalesce(&body, now_ms) {
            Ok(ev) => ev,
            Err(code) => return json_response(400, &error_body(code)),
        };
        let db = env.d1("DB")?;
        let mut stmts = Vec::with_capacity(events.len());
        for ev in &events {
            let stmt = db.prepare(UPSERT_DAILY_COUNT_SQL).bind(&[
                JsValue::from_str(&ev.day_utc),
                JsValue::from_str(&ev.event_type),
                JsValue::from_str(&ev.event_key),
                JsValue::from_str(&ev.source_route),
                JsValue::from_f64(ev.count as f64),
                JsValue::from_str(&ev.updated_at),
            ])?;
            stmts.push(stmt);
        }
        if let Err(e) = db.batch(stmts).await {
            console_warn!("conversion batch upsert failed: {e}");
            return json_response(500, &error_body("storage_failed"));
        }
        json_response(
            202,
            &serde_json::json!({ "ok": true, "recorded": events.len() }),
        )
    }

    /// Best-effort server-side increment for `form_submit`, `booking_created`,
    /// and `newsletter_signup` via `ctx.wait_until(...)`.
    pub async fn record_server_event(
        env: &Env,
        event_type: &str,
        event_key: &str,
        source_route: &str,
    ) {
        let now_ms = worker::Date::now().as_millis();
        let Some(ev) = build_server_event(event_type, event_key, source_route, now_ms) else {
            return;
        };
        let Ok(db) = env.d1("DB") else {
            return;
        };
        let Ok(stmt) = db.prepare(UPSERT_DAILY_COUNT_SQL).bind(&[
            JsValue::from_str(&ev.day_utc),
            JsValue::from_str(&ev.event_type),
            JsValue::from_str(&ev.event_key),
            JsValue::from_str(&ev.source_route),
            JsValue::from_f64(ev.count as f64),
            JsValue::from_str(&ev.updated_at),
        ]) else {
            return;
        };
        if let Err(e) = stmt.run().await {
            console_warn!("conversion hook failed for {event_type}: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_identical_events_and_strips_query_strings() {
        let payload = br#"{
            "events": [
                {"event_type": "cta_click", "event_key": "reserve-table", "source_route": "/menu?token=secret#top"},
                {"event_type": "cta_click", "event_key": "reserve-table", "source_route": "/menu", "count": 2},
                {"event_type": "checkout_started", "event_key": "gift-card", "source_route": "shop"}
            ]
        }"#;
        // 2026-12-01T12:00:00Z in ms
        let now_ms = 1_796_126_400_000;
        let out = parse_and_coalesce(payload, now_ms).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].event_type, "checkout_started");
        assert_eq!(out[0].source_route, "/shop");
        assert_eq!(out[0].count, 1);
        assert_eq!(out[1].event_type, "cta_click");
        assert_eq!(out[1].event_key, "reserve-table");
        assert_eq!(out[1].source_route, "/menu");
        assert_eq!(out[1].count, 3);
        assert_eq!(out[1].day_utc, "2026-12-01");
        assert_eq!(out[1].updated_at, "2026-12-01T12:00:00Z");
    }

    #[test]
    fn rejects_invalid_event_type_or_key_or_empty_batch() {
        let now_ms = 1_796_126_400_000;
        assert_eq!(
            parse_and_coalesce(br#"{"events":[]}"#, now_ms),
            Err("empty_events")
        );
        assert_eq!(
            parse_and_coalesce(
                br#"{"events":[{"event_type":"page_view","event_key":"x","source_route":"/"}]}"#,
                now_ms
            ),
            Err("invalid_event_type")
        );
        assert_eq!(
            parse_and_coalesce(
                br#"{"events":[{"event_type":"cta_click","event_key":"bad key!","source_route":"/"}]}"#,
                now_ms
            ),
            Err("invalid_event_key")
        );
        assert_eq!(
            parse_and_coalesce(
                br#"{"events":[{"event_type":"cta_click","event_key":"ok","source_route":"/","count":0}]}"#,
                now_ms
            ),
            Err("invalid_event_count")
        );
    }

    #[test]
    fn rejects_oversized_batch() {
        let now_ms = 1_796_126_400_000;
        let items: Vec<String> = (0..=MAX_EVENTS_PER_BATCH)
            .map(|i| format!(r#"{{"event_type":"cta_click","event_key":"k{i}","source_route":"/"}}"#))
            .collect();
        let body = format!(r#"{{"events":[{}]}}"#, items.join(","));
        assert_eq!(
            parse_and_coalesce(body.as_bytes(), now_ms),
            Err("too_many_events")
        );
    }

    #[test]
    fn upsert_sql_has_increment_conflict_and_no_pii_columns() {
        let lower = UPSERT_DAILY_COUNT_SQL.to_lowercase();
        assert!(lower.contains("on conflict"));
        assert!(lower.contains("count = count + ?5"));
        for pii in ["ip", "user_agent", "cookie", "email", "visitor"] {
            assert!(!lower.contains(pii), "must not mention {pii}");
        }
    }
}
