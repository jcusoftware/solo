//! Pure, host-tested scheduling window classification and UTC parsing (`#112`).

use crate::session::sha256::sha256_hex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleWindow {
    NotDue,
    Due,
    Missed,
}

/// Classify a schedule against `now_secs`:
/// - `now_secs < scheduled_for_secs` -> `NotDue`
/// - `scheduled_for_secs <= now_secs <= scheduled_for_secs + window_secs` -> `Due`
/// - `now_secs > scheduled_for_secs + window_secs` -> `Missed`
#[must_use]
pub fn classify_schedule(scheduled_for_secs: u64, window_secs: u64, now_secs: u64) -> ScheduleWindow {
    if now_secs < scheduled_for_secs {
        ScheduleWindow::NotDue
    } else if now_secs <= scheduled_for_secs.saturating_add(window_secs) {
        ScheduleWindow::Due
    } else {
        ScheduleWindow::Missed
    }
}

/// Parse a canonical UTC timestamp `YYYY-MM-DDTHH:MM:SSZ` into Unix seconds.
#[must_use]
pub fn parse_utc_secs(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let hour: u64 = s[11..13].parse().ok()?;
    let min: u64 = s[14..16].parse().ok()?;
    let sec: u64 = s[17..19].parse().ok()?;
    if year < 1970 || !(1..=12).contains(&month) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
            if leap { 29 } else { 28 }
        }
        _ => return None,
    };
    if !(1..=max_day).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    if days < 0 {
        return None;
    }
    Some((days as u64) * 86400 + hour * 3600 + min * 60 + sec)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Deterministic schedule id from `(workspace_id, site_id, request_id)`.
#[must_use]
pub fn deterministic_schedule_id(ws: &str, site: &str, request_id: &str) -> String {
    let input = format!("{ws}\0{site}\0{request_id}");
    let hex = sha256_hex(input.as_bytes());
    format!("sch-{}", &hex[..24])
}

/// Deterministic `publish_jobs` id for a schedule, preventing double-publishing on retry.
#[must_use]
pub fn deterministic_job_id(schedule_id: &str) -> String {
    let input = format!("sched-job\0{schedule_id}");
    let hex = sha256_hex(input.as_bytes());
    format!("sjob-{}", &hex[..24])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_classification_is_exact() {
        assert_eq!(classify_schedule(1000, 900, 999), ScheduleWindow::NotDue);
        assert_eq!(classify_schedule(1000, 900, 1000), ScheduleWindow::Due);
        assert_eq!(classify_schedule(1000, 900, 1900), ScheduleWindow::Due);
        assert_eq!(classify_schedule(1000, 900, 1901), ScheduleWindow::Missed);
    }

    #[test]
    fn utc_timestamp_parsing() {
        assert_eq!(parse_utc_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc_secs("2026-11-27T12:30:00Z"), Some(1795782600));
        assert_eq!(parse_utc_secs("2026-02-29T00:00:00Z"), None);
        assert_eq!(parse_utc_secs("2024-02-29T00:00:00Z"), Some(1709164800));
        assert_eq!(parse_utc_secs("bad"), None);
    }
}
