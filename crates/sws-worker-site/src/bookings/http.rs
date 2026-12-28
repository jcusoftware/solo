//! Worker HTTP handlers for core bookings (`GET /api/bookings/resources`,
//! `GET /api/bookings/slots`, `POST /api/bookings`).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sws_security::response::error_body;
use sws_security::validate::{self, iso8601_utc};
use sws_security::worker_utils::{read_fields, verify_turnstile};
use worker::{
    D1Database, Env, Error, Headers, Method, Request, Response, Result, Url,
    js_sys::{Array, Date as JsDate, Function, Reflect, global},
    wasm_bindgen::{JsCast, JsValue},
    web_sys::WorkerGlobalScope,
};

use super::{
    DEFAULT_RESOURCE_ID, Interval, SLOTS_LIMIT_BINDING, capacity_allows, is_valid_booking_id,
    overlaps, parse_party_size, slot_at, slots_limit_rejection, sql, subtract_blackouts,
    sync::{GOOGLE_MINIMAL_SCOPES, booking_event_summary},
};
use crate::google_auth::wasm::{access_token, fetch_json};
use crate::timestamp::google_datetime_seconds;
use crate::zoom::wasm as zoom;

const DAY: i64 = 86_400;
const WEEKDAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BookingWindowCfg {
    pub weekday: u8,
    pub start_time: String,
    pub end_time: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ResourceCfg {
    pub id: String,
    pub name: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub capacity: Option<u16>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub windows: Vec<BookingWindowCfg>,
    #[serde(default)]
    pub calendar_id: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
}

fn default_kind() -> String {
    "generic".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DepositCfg {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub amount_cents: u64,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default = "default_hold")]
    pub hold_minutes: u16,
}

fn default_currency() -> String {
    "USD".to_string()
}

fn default_provider() -> String {
    "stripe".to_string()
}

fn default_hold() -> u16 {
    15
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReminderCfg {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub offsets_hours: Vec<u16>,
    #[serde(default = "default_true")]
    pub include_cancel_link: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServiceCfg {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub duration_minutes: u16,
    #[serde(default)]
    pub buffer_minutes: u16,
    #[serde(default)]
    pub min_party_size: Option<u16>,
    #[serde(default)]
    pub max_party_size: Option<u16>,
    #[serde(default)]
    pub resource_ids: Vec<String>,
    #[serde(default)]
    pub auto_video: bool,
    #[serde(default)]
    pub deposit: Option<DepositCfg>,
}

#[derive(Deserialize)]
struct Config {
    enabled: bool,
    tenant: String,
    timezone: String,
    slot_duration_minutes: u16,
    buffer_minutes: u16,
    working_hours: BTreeMap<Weekday, [String; 2]>,
    auto_zoom: bool,
    #[serde(default = "default_lookahead")]
    lookahead_days: u16,
    #[serde(default)]
    services: Vec<ServiceCfg>,
    #[serde(default)]
    resources: Vec<ResourceCfg>,
    #[serde(default)]
    deposit: Option<DepositCfg>,
    #[serde(default)]
    reminders: Option<ReminderCfg>,
}

fn default_lookahead() -> u16 {
    60
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Weekday {
    Sun,
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
}

impl Config {
    fn effective_duration_secs(&self, svc: Option<&ServiceCfg>) -> i64 {
        i64::from(svc.map_or(self.slot_duration_minutes, |s| s.duration_minutes)) * 60
    }
    fn effective_buffer_mins(&self, svc: Option<&ServiceCfg>) -> u16 {
        svc.map_or(self.buffer_minutes, |s| s.buffer_minutes)
    }
    fn effective_buffer_secs(&self, svc: Option<&ServiceCfg>) -> i64 {
        i64::from(self.effective_buffer_mins(svc)) * 60
    }
    fn effective_auto_zoom(&self, svc: Option<&ServiceCfg>) -> bool {
        svc.map_or(self.auto_zoom, |s| s.auto_video || self.auto_zoom)
    }
}

fn unavailable() -> Error {
    Error::RustError("Booking service unavailable".into())
}

fn timestamp(sec: i64) -> String {
    iso8601_utc(sec.max(0) as u64 * 1000)
}

fn response(status: u16, body: &Value) -> Result<Response> {
    let resp = Response::from_json(body)?.with_status(status);
    resp.headers().set("Cache-Control", "no-store")?;
    Ok(resp)
}

fn reject(status: u16, code: &str) -> Result<Response> {
    response(status, &error_body(code))
}

async fn load_config(env: &Env, url: &Url) -> Result<Option<Config>> {
    let asset = format!("{}/booking-config.json", url.origin().ascii_serialization());
    let mut response = env
        .assets("ASSETS")?
        .fetch_request(Request::new(&asset, Method::Get)?)
        .await?;
    if response.status_code() != 200 {
        return Ok(None);
    }
    let cfg: Config = response.json().await.map_err(|_| unavailable())?;
    if !cfg.enabled {
        return Ok(None);
    }
    if cfg.tenant.is_empty()
        || !(5..=480).contains(&cfg.slot_duration_minutes)
        || cfg.buffer_minutes > 1440
        || !(1..=365).contains(&cfg.lookahead_days)
    {
        return Err(unavailable());
    }
    if cfg.working_hours.is_empty() && cfg.resources.iter().all(|r| r.windows.is_empty()) {
        return Err(unavailable());
    }
    Ok(Some(cfg))
}

#[derive(Deserialize)]
struct DbResourceRow {
    id: String,
    name: String,
    kind: String,
    capacity: u16,
    timezone: String,
    schedule_json: String,
    calendar_id: Option<String>,
}

async fn load_resources(db: &D1Database, cfg: &Config) -> Vec<ResourceCfg> {
    let mut map: BTreeMap<String, ResourceCfg> = BTreeMap::new();
    for r in &cfg.resources {
        if r.active {
            map.insert(r.id.clone(), r.clone());
        }
    }
    if let Ok(stmt) = db
        .prepare(sql::SQL_LIST_ACTIVE_RESOURCES)
        .bind(&[cfg.tenant.as_str().into()])
        && let Ok(res) = stmt.all().await
        && let Ok(rows) = res.results::<DbResourceRow>()
    {
        for row in rows {
            let windows: Vec<BookingWindowCfg> =
                serde_json::from_str(&row.schedule_json).unwrap_or_default();
            map.insert(
                row.id.clone(),
                ResourceCfg {
                    id: row.id,
                    name: row.name,
                    kind: row.kind,
                    capacity: Some(row.capacity),
                    timezone: Some(row.timezone),
                    windows,
                    calendar_id: row.calendar_id,
                    active: true,
                },
            );
        }
    }
    map.into_values().collect()
}

fn working_hours_for(cfg: &Config, resource: Option<&ResourceCfg>) -> BTreeMap<Weekday, [String; 2]> {
    if let Some(res) = resource
        && !res.windows.is_empty()
    {
        let mut map = BTreeMap::new();
        for w in &res.windows {
            if let Some(name) = WEEKDAY_NAMES.get(usize::from(w.weekday)) {
                let wd = match *name {
                    "sun" => Weekday::Sun,
                    "mon" => Weekday::Mon,
                    "tue" => Weekday::Tue,
                    "wed" => Weekday::Wed,
                    "thu" => Weekday::Thu,
                    "fri" => Weekday::Fri,
                    _ => Weekday::Sat,
                };
                map.insert(wd, [w.start_time.clone(), w.end_time.clone()]);
            }
        }
        if !map.is_empty() {
            return map;
        }
    }
    cfg.working_hours.clone()
}

/// Use the runtime's IANA time-zone rules, not an assumed numeric offset.
struct LocalClock {
    formatter: JsValue,
    parts: Function,
}

impl LocalClock {
    fn new(zone: &str) -> Result<Self> {
        let get = |v: &JsValue, key| {
            Reflect::get(v, &JsValue::from_str(key)).map_err(|_| unavailable())
        };
        let intl = get(&global(), "Intl")?;
        let ctor: Function = get(&intl, "DateTimeFormat")?
            .dyn_into()
            .map_err(|_| unavailable())?;
        let opts = worker::js_sys::Object::new();
        for (key, val) in [
            ("timeZone", zone),
            ("year", "numeric"),
            ("month", "2-digit"),
            ("day", "2-digit"),
            ("hour", "2-digit"),
            ("minute", "2-digit"),
            ("second", "2-digit"),
            ("hourCycle", "h23"),
        ] {
            Reflect::set(&opts, &key.into(), &val.into()).map_err(|_| unavailable())?;
        }
        let formatter = Reflect::construct(&ctor, &Array::of2(&"en-US".into(), &opts))
            .map_err(|_| unavailable())?;
        let parts = get(&formatter, "formatToParts")?
            .dyn_into()
            .map_err(|_| unavailable())?;
        Ok(Self { formatter, parts })
    }

    fn wall(&self, utc: i64) -> Result<i64> {
        let date = JsDate::new(&JsValue::from_f64((utc * 1000) as f64));
        let parts: Array = self
            .parts
            .call1(&self.formatter, date.as_ref())
            .map_err(|_| unavailable())?
            .dyn_into()
            .map_err(|_| unavailable())?;
        let mut values = [
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ];
        for part in parts.iter() {
            let get = |k| {
                Reflect::get(&part, &JsValue::from_str(k))
                    .ok()
                    .and_then(|v| v.as_string())
            };
            if let Some(i) = ["year", "month", "day", "hour", "minute", "second"]
                .iter()
                .position(|k| Some(*k) == get("type").as_deref())
            {
                values[i] = get("value").ok_or_else(unavailable)?;
            }
        }
        let [y, mo, d, h, mi, s] = values;
        google_datetime_seconds(&format!("{y}-{mo}-{d}T{h}:{mi}:{s}Z")).ok_or_else(unavailable)
    }
}

fn compute_window(
    hours: &BTreeMap<Weekday, [String; 2]>,
    duration: i64,
    buffer: i64,
    lookahead_days: i64,
    local: &LocalClock,
    day: i64,
    now: i64,
) -> Result<Option<Vec<Interval>>> {
    let today = local.wall(now)?.div_euclid(DAY) * DAY;
    if !(today..today + lookahead_days * DAY).contains(&day) {
        return Ok(None);
    }
    let weekdays = [
        Weekday::Sun,
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
    ];
    let weekday = &weekdays[(day.div_euclid(DAY) + 4).rem_euclid(7) as usize];
    let Some([open, close]) = hours.get(weekday) else {
        return Ok(Some(Vec::new()));
    };
    let parse = |time: &str| {
        google_datetime_seconds(&format!("2000-01-01T{time}:00Z"))
            .filter(|_| time.len() == 5)
            .map(|sec| sec.rem_euclid(DAY))
            .ok_or_else(unavailable)
    };
    let (mut from, to) = (day + parse(open)?, day + parse(close)?);
    if to <= from {
        return Err(unavailable());
    }
    let mut offsets = BTreeSet::new();
    for h in (-24..=48).step_by(3) {
        let sample = day + h * 3600;
        offsets.insert(local.wall(sample)? - sample);
    }
    let mut slots = Vec::new();
    while from + duration <= to {
        for &offset in &offsets {
            if let Some(slot) = slot_at(from, duration, offset, now, |t| local.wall(t))? {
                slots.push(slot);
            }
        }
        from += duration + buffer;
    }
    slots.sort_by_key(|slot| slot.start);
    Ok(Some(slots))
}

#[derive(Deserialize)]
struct Conflict {
    start: i64,
    end: i64,
    buffer_minutes: i64,
}

#[derive(Deserialize)]
struct BlackoutRow {
    start: i64,
    end: i64,
}

async fn conflicts(
    db: &D1Database,
    tenant: &str,
    resource_id: &str,
    range: Interval,
    buffer: i64,
) -> Result<Vec<Conflict>> {
    let rows = db
        .prepare(sql::SQL_CONFLICTS_FOR_RESOURCE)
        .bind(&[
            tenant.into(),
            resource_id.into(),
            (range.start as f64).into(),
            (range.end as f64).into(),
            (buffer as f64).into(),
        ])?
        .all()
        .await?
        .results::<Conflict>()?;
    if rows.len() > 500 {
        return Err(unavailable());
    }
    Ok(rows)
}

async fn blackouts(
    db: &D1Database,
    tenant: &str,
    resource_id: &str,
    range: Interval,
) -> Result<Vec<Interval>> {
    let rows = db
        .prepare(sql::SQL_BLACKOUTS_FOR_RESOURCE)
        .bind(&[
            tenant.into(),
            resource_id.into(),
            (range.start as f64).into(),
            (range.end as f64).into(),
        ])?
        .all()
        .await?
        .results::<BlackoutRow>()?;
    Ok(rows
        .into_iter()
        .map(|r| Interval {
            start: r.start,
            end: r.end,
        })
        .collect())
}

#[derive(Deserialize)]
struct BusyResponse {
    calendars: HashMap<String, CalendarBusy>,
}
#[derive(Deserialize)]
struct CalendarBusy {
    #[serde(default)]
    errors: Vec<Value>,
    busy: Vec<BusyPeriod>,
}
#[derive(Deserialize)]
struct BusyPeriod {
    start: String,
    end: String,
}

fn default_calendar(env: &Env) -> Option<String> {
    let calendar = env
        .secret("GOOGLE_BOOKING_CALENDAR_ID")
        .ok()?
        .to_string()
        .trim()
        .to_owned();
    validate::is_valid_email(&calendar).then_some(calendar)
}

fn google_headers(bearer: &str) -> Result<Headers> {
    let headers = Headers::new();
    headers.set("Authorization", &format!("Bearer {bearer}"))?;
    headers.set("Content-Type", "application/json")?;
    Ok(headers)
}

async fn busy(
    calendar: &str,
    bearer: &str,
    range: Interval,
    buffer: i64,
) -> Result<Vec<Interval>> {
    let body = json!({
        "timeMin": timestamp(range.start - buffer),
        "timeMax": timestamp(range.end + buffer),
        "items": [{ "id": calendar }]
    })
    .to_string();
    let mut response: BusyResponse = fetch_json(
        "https://www.googleapis.com/calendar/v3/freeBusy",
        Method::Post,
        google_headers(bearer)?,
        Some(&body),
        128 * 1024,
    )
    .await?;
    let cal = response
        .calendars
        .remove(calendar)
        .ok_or_else(unavailable)?;
    if !cal.errors.is_empty() {
        return Err(unavailable());
    }
    cal.busy
        .into_iter()
        .map(|b| {
            let start = google_datetime_seconds(&b.start).ok_or_else(unavailable)?;
            let end = google_datetime_seconds(&b.end).ok_or_else(unavailable)?;
            let fractional = b.end.split_once('.').is_some_and(|(_, s)| {
                s.bytes().take_while(u8::is_ascii_digit).any(|b| b != b'0')
            });
            let end = end + i64::from(fractional);
            if start >= end {
                return Err(unavailable());
            }
            Ok(Interval { start, end })
        })
        .collect()
}

async fn update_one(db: &D1Database, stmt_sql: &str, args: &[JsValue]) -> Result<()> {
    let result = db.prepare(stmt_sql).bind(args)?.run().await?;
    if !result.success() || result.meta()?.and_then(|meta| meta.changes) != Some(1) {
        return Err(unavailable());
    }
    Ok(())
}

#[derive(Deserialize)]
struct CalendarInsert {
    id: String,
}

async fn write_calendar(
    calendar: &str,
    bearer: &str,
    reference: &str,
    summary: &str,
    email: &str,
    dates: [&str; 2],
    link: Option<&str>,
) -> Result<()> {
    let mut url = Url::parse("https://www.googleapis.com/calendar/v3/calendars/")
        .map_err(|_| unavailable())?;
    url.path_segments_mut()
        .map_err(|_| unavailable())?
        .pop_if_empty()
        .push(calendar)
        .push("events");
    url.query_pairs_mut()
        .append_pair("sendUpdates", "all")
        .append_pair("fields", "id");
    let [start, end] = dates;
    let mut body = json!({
        "id": reference,
        "summary": summary,
        "visibility": "private",
        "start": { "dateTime": start },
        "end": { "dateTime": end },
        "attendees": [{ "email": email }]
    });
    if let Some(link) = link {
        body["location"] = json!(link);
        body["description"] = json!(format!("Join the scheduled booking: {link}"));
    }
    let inserted: CalendarInsert = fetch_json(
        url.as_str(),
        Method::Post,
        google_headers(bearer)?,
        Some(&body.to_string()),
        64 * 1024,
    )
    .await?;
    if inserted.id != reference {
        return Err(unavailable());
    }
    Ok(())
}

async fn expire_holds_quietly(db: &D1Database, tenant: &str, now: i64) {
    if let Ok(stmt) = db
        .prepare(sql::SQL_EXPIRE_STALE_HOLDS)
        .bind(&[tenant.into(), (now as f64).into()])
    {
        let _ = stmt.run().await;
    }
}

async fn resources_handler(cfg: &Config, env: &Env) -> Result<Response> {
    let db = env.d1("DB")?;
    let resources = load_resources(&db, cfg).await;
    let public_resources: Vec<Value> = resources
        .into_iter()
        .map(|r| {
            json!({
                "id": r.id,
                "name": r.name,
                "kind": r.kind,
                "capacity": r.capacity,
                "timezone": r.timezone.unwrap_or_else(|| cfg.timezone.clone()),
            })
        })
        .collect();
    let public_services: Vec<Value> = cfg
        .services
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "name": s.name,
                "description": s.description,
                "duration_minutes": s.duration_minutes,
                "buffer_minutes": s.buffer_minutes,
                "min_party_size": s.min_party_size,
                "max_party_size": s.max_party_size,
                "resource_ids": s.resource_ids,
                "deposit_required": s.deposit.as_ref().or(cfg.deposit.as_ref()).is_some_and(|d| d.enabled && d.amount_cents > 0),
            })
        })
        .collect();
    response(
        200,
        &json!({
            "timezone": cfg.timezone,
            "lookahead_days": cfg.lookahead_days,
            "resources": public_resources,
            "services": public_services,
        }),
    )
}

async fn resolve_target<'a>(
    cfg: &'a Config,
    resources: &'a [ResourceCfg],
    resource_id_raw: Option<&str>,
    service_id_raw: Option<&str>,
    party_size_raw: Option<&str>,
) -> std::result::Result<(String, Option<&'a ResourceCfg>, Option<&'a ServiceCfg>, u16), (u16, &'static str)> {
    let party_size = parse_party_size(party_size_raw).ok_or((400, "invalid_party_size"))?;
    let svc = match service_id_raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => cfg.services.first(),
        Some(sid) => {
            if !is_valid_booking_id(sid) {
                return Err((400, "invalid_service"));
            }
            Some(cfg.services.iter().find(|s| s.id == sid).ok_or((404, "service_not_found"))?)
        }
    };
    if let Some(s) = svc {
        if let Some(min_p) = s.min_party_size
            && party_size < min_p
        {
            return Err((400, "invalid_party_size"));
        }
        if let Some(max_p) = s.max_party_size
            && party_size > max_p
        {
            return Err((400, "invalid_party_size"));
        }
    }
    let res = match resource_id_raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => {
            if let Some(s) = svc
                && !s.resource_ids.is_empty()
            {
                resources
                    .iter()
                    .find(|r| s.resource_ids.contains(&r.id) && capacity_allows(r.capacity, party_size))
            } else {
                resources.iter().find(|r| capacity_allows(r.capacity, party_size))
            }
        }
        Some(rid) => {
            if !is_valid_booking_id(rid) {
                return Err((400, "invalid_resource"));
            }
            if rid == DEFAULT_RESOURCE_ID && resources.is_empty() {
                None
            } else {
                let found = resources.iter().find(|r| r.id == rid).ok_or((404, "resource_not_found"))?;
                if !capacity_allows(found.capacity, party_size) {
                    return Err((400, "party_size_exceeds_capacity"));
                }
                Some(found)
            }
        }
    };
    let effective_rid = res
        .map(|r| r.id.clone())
        .unwrap_or_else(|| DEFAULT_RESOURCE_ID.to_string());
    Ok((effective_rid, res, svc, party_size))
}

async fn slots_handler(cfg: &Config, env: &Env, url: &Url, now: i64) -> Result<Response> {
    let query_map: BTreeMap<String, String> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let date_count = url.query_pairs().filter(|(k, _)| k == "date").count();
    let Some(date) = query_map.get("date").filter(|_| date_count == 1) else {
        return reject(400, "invalid_date");
    };
    if !validate::is_valid_date(date) {
        return reject(400, "invalid_date");
    }
    let db = env.d1("DB")?;
    expire_holds_quietly(&db, &cfg.tenant, now).await;

    let resources = load_resources(&db, cfg).await;
    let (resource_id, resource_opt, service_opt, _party_size) = match resolve_target(
        cfg,
        &resources,
        query_map.get("resource_id").map(String::as_str),
        query_map.get("service_id").map(String::as_str),
        query_map.get("party_size").map(String::as_str),
    )
    .await
    {
        Ok(v) => v,
        Err((status, code)) => return reject(status, code),
    };

    let tz = resource_opt
        .and_then(|r| r.timezone.as_deref())
        .unwrap_or(&cfg.timezone);
    let clock = LocalClock::new(tz)?;
    let hours = working_hours_for(cfg, resource_opt);
    let duration = cfg.effective_duration_secs(service_opt);
    let buffer = cfg.effective_buffer_secs(service_opt);

    let day = google_datetime_seconds(&format!("{date}T00:00:00Z")).ok_or_else(unavailable)?;
    let Some(mut slots) = compute_window(
        &hours,
        duration,
        buffer,
        i64::from(cfg.lookahead_days),
        &clock,
        day,
        now,
    )?
    else {
        return reject(400, "date_outside_booking_horizon");
    };
    if let (Some(first), Some(last)) = (slots.first(), slots.last()) {
        let range = Interval {
            start: first.start,
            end: last.end,
        };
        let claims = conflicts(&db, &cfg.tenant, &resource_id, range, buffer).await?;
        let bo = blackouts(&db, &cfg.tenant, &resource_id, range).await?;
        subtract_blackouts(&mut slots, &bo);

        let gcal_cred = crate::bookings::sync::wasm::load_credential(
            env,
            &db,
            &cfg.tenant,
            "google_calendar",
            &resource_id,
        )
        .await
        .ok()
        .flatten();
        let gcal_id = gcal_cred
            .as_ref()
            .and_then(|c| c.calendar_id.clone())
            .or_else(|| resource_opt.and_then(|r| r.calendar_id.clone()))
            .or_else(|| default_calendar(env));
        let busy_blocks = if let Some(cal_id) = gcal_id {
            if let Some(cred) = gcal_cred {
                busy(&cal_id, &cred.token, range, buffer).await?
            } else if let Ok(bearer) = access_token(env, &cfg.tenant, &cal_id, GOOGLE_MINIMAL_SCOPES).await
            {
                busy(&cal_id, &bearer, range, buffer).await?
            } else if default_calendar(env).is_some() {
                return Err(unavailable());
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        slots.retain(|slot| {
            claims.iter().all(|c| {
                !overlaps(
                    *slot,
                    Interval {
                        start: c.start,
                        end: c.end,
                    },
                    buffer.max(c.buffer_minutes * 60),
                )
            }) && busy_blocks.iter().all(|b| !overlaps(*slot, *b, buffer))
        });
    }
    let slots: Vec<_> = slots
        .into_iter()
        .map(|slot| json!({"start_utc":timestamp(slot.start), "end_utc":timestamp(slot.end)}))
        .collect();
    response(
        200,
        &json!({"slots": slots, "resource_id": resource_id, "timezone": tz}),
    )
}

async fn book_handler(cfg: &Config, env: &Env, req: &mut Request, now: i64) -> Result<Response> {
    let fields = match read_fields(req).await? {
        Ok(fields) => fields,
        Err(resp) => return Ok(resp),
    };
    let field = |key| fields.get(key).map_or("", |s| s.trim());
    let (name, email, notes, start) = (
        field("guest_name"),
        field("guest_email"),
        field("guest_notes"),
        field("start_utc"),
    );
    let invalid = |text: &str, max, multiline| {
        text.chars().count() > max
            || text
                .chars()
                .any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')))
    };
    if name.is_empty()
        || invalid(name, 100, false)
        || !validate::is_valid_email(email)
        || invalid(notes, 4000, true)
    {
        return reject(400, "invalid_guest_details");
    }
    let Some(start_sec) = google_datetime_seconds(start).filter(|s| timestamp(*s) == start) else {
        return reject(400, "invalid_slot");
    };
    let db = env.d1("DB")?;
    expire_holds_quietly(&db, &cfg.tenant, now).await;

    let resources = load_resources(&db, cfg).await;
    let (resource_id, resource_opt, service_opt, party_size) = match resolve_target(
        cfg,
        &resources,
        fields.get("resource_id").map(String::as_str),
        fields.get("service_id").map(String::as_str),
        fields.get("party_size").map(String::as_str),
    )
    .await
    {
        Ok(v) => v,
        Err((status, code)) => return reject(status, code),
    };

    let tz = resource_opt
        .and_then(|r| r.timezone.as_deref())
        .unwrap_or(&cfg.timezone);
    let clock = LocalClock::new(tz)?;
    let hours = working_hours_for(cfg, resource_opt);
    let duration = cfg.effective_duration_secs(service_opt);
    let buffer_mins = cfg.effective_buffer_mins(service_opt);
    let buffer = i64::from(buffer_mins) * 60;

    if start_sec <= now || start_sec > now + (i64::from(cfg.lookahead_days) + 1) * DAY {
        return reject(409, "slot_unavailable");
    }
    let day = clock.wall(start_sec)?.div_euclid(DAY) * DAY;
    let Some(slot) = compute_window(
        &hours,
        duration,
        buffer,
        i64::from(cfg.lookahead_days),
        &clock,
        day,
        now,
    )?
    .and_then(|slots| slots.into_iter().find(|slot| slot.start == start_sec)) else {
        return reject(409, "slot_unavailable");
    };

    let bo = blackouts(&db, &cfg.tenant, &resource_id, slot).await?;
    if bo.iter().any(|b| overlaps(slot, *b, 0)) {
        return reject(409, "slot_unavailable");
    }

    let token = fields
        .get("cf-turnstile-response")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && s.len() <= 2048);
    if let Some(resp) = verify_turnstile(env, req, token, "booking").await? {
        resp.headers().set("Cache-Control", "no-store")?;
        return Ok(resp);
    }

    let gcal_cred = crate::bookings::sync::wasm::load_credential(
        env,
        &db,
        &cfg.tenant,
        "google_calendar",
        &resource_id,
    )
    .await
    .ok()
    .flatten();
    let gcal_id = gcal_cred
        .as_ref()
        .and_then(|c| c.calendar_id.clone())
        .or_else(|| resource_opt.and_then(|r| r.calendar_id.clone()))
        .or_else(|| default_calendar(env));
    let gcal_bearer = if let Some(ref cal_id) = gcal_id {
        if let Some(cred) = gcal_cred {
            if busy(cal_id, &cred.token, slot, buffer)
                .await?
                .iter()
                .any(|b| overlaps(slot, *b, buffer))
            {
                return reject(409, "slot_unavailable");
            }
            Some((cal_id.clone(), cred.token))
        } else {
            match access_token(env, &cfg.tenant, cal_id, GOOGLE_MINIMAL_SCOPES).await {
                Ok(bearer) => {
                    if busy(cal_id, &bearer, slot, buffer)
                        .await?
                        .iter()
                        .any(|b| overlaps(slot, *b, buffer))
                    {
                        return reject(409, "slot_unavailable");
                    }
                    Some((cal_id.clone(), bearer))
                }
                Err(_) if default_calendar(env).is_some() => return Err(unavailable()),
                Err(_) => None,
            }
        }
    } else {
        None
    };

    let zoom_host = if cfg.effective_auto_zoom(service_opt) {
        let zoom_cred = crate::bookings::sync::wasm::load_credential(
            env,
            &db,
            &cfg.tenant,
            "zoom",
            &resource_id,
        )
        .await
        .ok()
        .flatten();
        let token = match zoom_cred {
            Some(c) => c.token,
            None => zoom::access_token(env, &cfg.tenant).await?,
        };
        Some((zoom::meetings_url(env)?, token))
    } else {
        None
    };
    if slot.start <= (worker::Date::now().as_millis() / 1000) as i64 {
        return reject(409, "slot_unavailable");
    }

    let scope: WorkerGlobalScope = global().unchecked_into();
    let reference = format!(
        "b{}",
        scope
            .crypto()
            .map_err(|_| unavailable())?
            .random_uuid()
            .replace('-', "")
    );
    let end = timestamp(slot.end);
    let service_id_val = service_opt
        .map(|s| JsValue::from_str(&s.id))
        .unwrap_or(JsValue::NULL);

    // Resolve deposit policy (service override takes precedence over site default).
    let deposit_cfg = service_opt.and_then(|s| s.deposit.as_ref()).or(cfg.deposit.as_ref());
    let deposit_decision = match deposit_cfg {
        Some(dep) => crate::bookings::payments::resolve_deposit(
            dep.enabled,
            dep.amount_cents,
            &dep.currency,
            &dep.provider,
            dep.hold_minutes,
        ),
        None => Some(crate::bookings::payments::DepositDecision::Free),
    };
    let Some(deposit_decision) = deposit_decision else {
        return reject(503, "invalid_deposit_config");
    };

    if let crate::bookings::payments::DepositDecision::DepositRequired {
        amount_cents,
        currency,
        provider,
        hold_minutes,
    } = deposit_decision
    {
        let booking_ref = format!("bk_{}", &reference[1..]);
        let hold_expires_at = timestamp(now + i64::from(hold_minutes) * 60);
        let id = db
            .prepare(
                "INSERT INTO bookings \
                   (tenant_slug, resource_id, service_id, party_size, timezone, guest_name, guest_email, guest_notes, \
                    start_utc, end_utc, buffer_minutes, gcal_event_id, status, booking_ref, payment_provider, \
                    payment_status, deposit_cents, currency, hold_expires_at) \
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 'held', ?13, ?14, 'pending', ?15, ?16, ?17 \
                 WHERE NOT EXISTS ( \
                   SELECT 1 FROM bookings \
                   WHERE tenant_slug = ?1 \
                     AND resource_id = ?2 \
                     AND status IN ('held', 'pending', 'uncertain', 'confirmed') \
                     AND unixepoch(?9) < unixepoch(end_utc) + 60 * max(?11, buffer_minutes) \
                     AND unixepoch(start_utc) < unixepoch(?10) + 60 * max(?11, buffer_minutes) \
                 ) \
                 RETURNING id",
            )
            .bind(&[
                cfg.tenant.as_str().into(),
                resource_id.as_str().into(),
                service_id_val,
                f64::from(party_size).into(),
                tz.into(),
                name.into(),
                email.into(),
                if notes.is_empty() {
                    JsValue::NULL
                } else {
                    notes.into()
                },
                start.into(),
                end.as_str().into(),
                f64::from(buffer_mins).into(),
                reference.as_str().into(),
                booking_ref.as_str().into(),
                provider.as_str().into(),
                (amount_cents as f64).into(),
                currency.as_str().into(),
                hold_expires_at.as_str().into(),
            ])?
            .first::<f64>(Some("id"))
            .await?;
        let Some(id_num) = id else {
            return reject(409, "slot_unavailable");
        };
        let origin = req.url()?.origin().ascii_serialization();
        match crate::bookings::payments::wasm::create_deposit_checkout(
            env,
            crate::bookings::payments::wasm::DepositCheckoutReq {
                tenant: &cfg.tenant,
                booking_ref: &booking_ref,
                guest_email: email,
                amount_cents,
                currency: &currency,
                provider,
                origin: &origin,
            },
        )
        .await
        {
            Ok((session_id, checkout_url)) => {
                let _ = db
                    .prepare(
                        "UPDATE bookings SET payment_session_id = ?2 WHERE id = ?1 AND status = 'held'",
                    )
                    .bind(&[JsValue::from_f64(id_num), session_id.as_str().into()])?
                    .run()
                    .await;
                return response(
                    202,
                    &json!({
                        "ok": true,
                        "status": "payment_required",
                        "booking_ref": booking_ref,
                        "checkout_url": checkout_url,
                        "hold_expires_at": hold_expires_at,
                    }),
                );
            }
            Err(code) => {
                // Immediately release the held slot if provider session creation fails.
                let _ = db
                    .prepare(
                        "UPDATE bookings SET status = 'expired', payment_status = 'failed' \
                         WHERE id = ?1 AND status = 'held'",
                    )
                    .bind(&[JsValue::from_f64(id_num)])?
                    .run()
                    .await;
                return reject(503, code);
            }
        }
    }

    let id = db
        .prepare(sql::SQL_INSERT_ATOMIC_BOOKING)
        .bind(&[
            cfg.tenant.as_str().into(),
            resource_id.as_str().into(),
            service_id_val,
            f64::from(party_size).into(),
            tz.into(),
            name.into(),
            email.into(),
            if notes.is_empty() {
                JsValue::NULL
            } else {
                notes.into()
            },
            start.into(),
            end.as_str().into(),
            f64::from(buffer_mins).into(),
            reference.as_str().into(),
            "pending".into(),
        ])?
        .first::<f64>(Some("id"))
        .await?;
    let Some(id_num) = id else {
        return reject(409, "slot_unavailable");
    };
    let id = JsValue::from_f64(id_num);

    let summary = booking_event_summary(
        &cfg.tenant,
        service_opt.map(|s| s.name.as_str()),
        resource_opt.map(|r| r.name.as_str()),
    );
    let duration_mins = (duration / 60) as u16;

    let external = async {
        let mut zoom_link = None;
        if let Some((url, token)) = zoom_host {
            let meeting = zoom::create(&url, &token, &summary, &reference, start, duration_mins).await?;
            update_one(
                &db,
                "UPDATE bookings SET zoom_meeting_id=?2, zoom_join_url=?3 WHERE id=?1 AND status='pending'",
                &[id.clone(), meeting.id.to_string().into(), meeting.join_url.as_str().into()],
            )
            .await?;
            zoom_link = Some(meeting.join_url);
        }
        if let Some((cal_id, bearer)) = gcal_bearer {
            write_calendar(
                &cal_id,
                &bearer,
                &reference,
                &summary,
                email,
                [start, &end],
                zoom_link.as_deref(),
            )
            .await?;
        }
        update_one(
            &db,
            "UPDATE bookings SET status='confirmed' WHERE id=?1 AND status='pending'",
            std::slice::from_ref(&id),
        )
        .await
    }
    .await;

    if external.is_err() {
        let _ = update_one(
            &db,
            "UPDATE bookings SET status='uncertain' WHERE id=?1 AND status='pending'",
            std::slice::from_ref(&id),
        )
        .await;
        // Record visible sync failure for operator retry/reconciliation (#148).
        let _ = db
            .prepare(sql::SQL_ENQUEUE_SYNC_JOB)
            .bind(&[
                cfg.tenant.as_str().into(),
                id,
                "google_calendar".into(),
                "create".into(),
            ])?
            .run()
            .await;
        worker::console_error!("Booking requires reconciliation: {reference}");
        return response(
            503,
            &json!({ "ok": false, "error": "booking_pending_review", "reference": reference }),
        );
    }

    if let Some(rem) = cfg.reminders.as_ref().filter(|r| r.enabled && !r.offsets_hours.is_empty()) {
        let _ = crate::bookings::reminders::wasm::schedule_for_booking(
            &db,
            &cfg.tenant,
            id_num as i64,
            email,
            slot.start,
            now,
            &rem.offsets_hours,
        )
        .await;
    }

    response(
        201,
        &json!({
            "ok": true,
            "status": "confirmed",
            "reference": reference,
            "resource_id": resource_id,
            "start_utc": start,
            "end_utc": end,
            "calendar_invitation": true,
        }),
    )
}

pub async fn handle_resources(req: &mut Request, env: &Env) -> Result<Response> {
    let url = req.url()?;
    let Some(cfg) = load_config(env, &url).await? else {
        return reject(404, "not_found");
    };
    if req.method() != Method::Get {
        let resp = reject(405, "method_not_allowed")?;
        resp.headers().set("Allow", "GET")?;
        return Ok(resp);
    }
    resources_handler(&cfg, env).await
}

pub async fn handle(req: &mut Request, env: &Env, is_slots: bool) -> Result<Response> {
    let result = async {
        let url = req.url()?;
        let Some(cfg) = load_config(env, &url).await? else {
            return reject(404, "not_found");
        };
        let (method, allow) = if is_slots {
            (Method::Get, "GET")
        } else {
            (Method::Post, "POST")
        };
        if req.method() != method {
            let resp = reject(405, "method_not_allowed")?;
            resp.headers().set("Allow", allow)?;
            return Ok(resp);
        }
        let now = (worker::Date::now().as_millis() / 1000) as i64;
        if is_slots {
            let ip = req.headers().get("CF-Connecting-IP")?;
            let key = format!("{}:{}", cfg.tenant, ip.as_deref().unwrap_or("unknown"));
            let check = match env.rate_limiter(SLOTS_LIMIT_BINDING) {
                Ok(limiter) => limiter.limit(key).await.ok().map(|outcome| outcome.success),
                Err(_) => None,
            };
            if let Some((status, code)) = slots_limit_rejection(check) {
                let response = reject(status, code)?;
                if check.is_none() {
                    worker::console_error!("{SLOTS_LIMIT_BINDING} rate limiter unavailable");
                } else {
                    response.headers().set("Retry-After", "60")?;
                }
                return Ok(response);
            }
            slots_handler(&cfg, env, &url, now).await
        } else {
            book_handler(&cfg, env, req, now).await
        }
    }
    .await;
    match result {
        Ok(resp) => Ok(resp),
        Err(_) => {
            worker::console_error!("Booking request failed before confirmation");
            reject(503, "booking_unavailable")
        }
    }
}
