//! Cron Trigger driver for scheduled publishing (`#112`).

use serde_json::Value;
use sws_assets::time::utc_text;
use worker::{Env, Result};

use super::logic::{ScheduleWindow, classify_schedule, deterministic_job_id, parse_utc_secs};
use super::{MAX_SCHEDULES_PER_RUN, sql};
use crate::d1;
use crate::repo::{Param, Statement};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduleReport {
    pub inspected: u32,
    pub dispatched: u32,
    pub missed: u32,
}

impl std::fmt::Display for ScheduleReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "inspected={} dispatched={} missed={}",
            self.inspected, self.dispatched, self.missed
        )
    }
}

pub async fn run_due(env: &Env, now_secs: u64) -> Result<ScheduleReport> {
    let db = d1::database(env)?;
    let now_iso = utc_text(now_secs);
    let due_stmt = Statement {
        sql: sql::SCHEDULE_DUE,
        params: vec![
            Param::Text(now_iso.clone()),
            Param::Int(i64::from(MAX_SCHEDULES_PER_RUN)),
        ],
    };
    let rows = d1::all(&db, &due_stmt).await?;
    let mut report = ScheduleReport::default();

    for row in rows {
        report.inspected += 1;
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(ws) = row.get("workspace_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(site) = row.get("site_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(rev_id) = row.get("revision_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(scheduled_for) = row.get("scheduled_for").and_then(Value::as_str) else {
            continue;
        };
        let window_secs = row
            .get("window_secs")
            .and_then(Value::as_u64)
            .unwrap_or(super::DEFAULT_WINDOW_SECS);
        let origin = row.get("origin").and_then(Value::as_str).unwrap_or("cli");
        let created_by = row.get("created_by").and_then(Value::as_i64).unwrap_or(1);

        let Some(sched_secs) = parse_utc_secs(scheduled_for) else {
            continue;
        };
        match classify_schedule(sched_secs, window_secs, now_secs) {
            ScheduleWindow::NotDue => {}
            ScheduleWindow::Missed => {
                let mark_stmt = Statement {
                    sql: sql::SCHEDULE_MARK_MISSED,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(id.to_string()),
                        Param::Text(now_iso.clone()),
                    ],
                };
                if d1::run(&db, &mark_stmt).await? > 0 {
                    report.missed += 1;
                }
            }
            ScheduleWindow::Due => {
                let job_id = deterministic_job_id(id);
                let job_req_id = format!("sched-{id}");
                let enqueue_stmt = Statement {
                    sql: sql::SCHEDULE_ENQUEUE_JOB,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(site.to_string()),
                        Param::Text(job_id.clone()),
                        Param::Text(rev_id.to_string()),
                        Param::Text(job_req_id),
                        Param::Text(origin.to_string()),
                        Param::Text(now_iso.clone()),
                        Param::Int(created_by),
                    ],
                };
                d1::run(&db, &enqueue_stmt).await?;

                let mark_stmt = Statement {
                    sql: sql::SCHEDULE_MARK_DISPATCHED,
                    params: vec![
                        Param::Text(ws.to_string()),
                        Param::Text(id.to_string()),
                        Param::Text(job_id),
                        Param::Text(now_iso.clone()),
                    ],
                };
                if d1::run(&db, &mark_stmt).await? > 0 {
                    report.dispatched += 1;
                }
            }
        }
    }

    Ok(report)
}

#[cfg(feature = "insecure-dev-auth")]
pub async fn dev_drive(req: &worker::Request, env: &Env) -> Result<worker::Response> {
    let flag = sws_security::worker_utils::var(env, crate::session::devfence::FENCE_VAR);
    let host = req.headers().get("Host").ok().flatten();
    if !crate::session::devfence::open(flag.as_deref(), host.as_deref()) {
        return crate::session::http::to_response(crate::respond::json_error(
            404,
            "not_found",
            &[],
        ));
    }
    let url = req.url()?;
    let now_secs = url
        .query_pairs()
        .find(|(k, _)| k == "now")
        .and_then(|(_, v)| v.parse::<u64>().ok())
        .unwrap_or_else(crate::publish::drive::real_now);
    let report = run_due(env, now_secs).await?;
    crate::session::http::to_response(crate::publish::ok(
        200,
        serde_json::json!({
            "ok": true,
            "inspected": report.inspected,
            "dispatched": report.dispatched,
            "missed": report.missed,
        }),
    ))
}
