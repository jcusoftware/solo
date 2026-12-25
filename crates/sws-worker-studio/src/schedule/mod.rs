//! Scheduled publishing through Cron Triggers (`#112`).

pub mod logic;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod drive;
#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

/// Maximum schedules inspected per Cron Trigger invocation.
pub const MAX_SCHEDULES_PER_RUN: u32 = 25;

/// Default execution window (seconds) after `scheduled_for` before a schedule
/// is marked `missed`.
pub const DEFAULT_WINDOW_SECS: u64 = 900;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScheduleRoute {
    ListCreate {
        workspace_id: String,
        site_id: String,
    },
    Item {
        workspace_id: String,
        site_id: String,
        schedule_id: String,
    },
}

impl ScheduleRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            ScheduleRoute::ListCreate {
                workspace_id,
                site_id,
            }
            | ScheduleRoute::Item {
                workspace_id,
                site_id,
                ..
            } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            ScheduleRoute::ListCreate { .. } => "GET, POST",
            ScheduleRoute::Item { .. } => "GET, DELETE",
        }
    }
}

pub fn method_not_allowed(route: &ScheduleRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/sites/{ws}/{site}/schedules[/{schedule_id}]`.
#[must_use]
pub fn parse_route(path: &str) -> Option<ScheduleRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let tail = parts.next()?;
    if tail != "schedules" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match parts.next() {
        None => Some(ScheduleRoute::ListCreate {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        Some(id) if parts.next().is_none() && is_valid_id(id) => Some(ScheduleRoute::Item {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
            schedule_id: id.to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_parsing() {
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/schedules"),
            Some(ScheduleRoute::ListCreate {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/schedules/sched-1"),
            Some(ScheduleRoute::Item {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                schedule_id: "sched-1".into(),
            })
        );
        assert_eq!(parse_route("/api/sites/ws-a/site_1/schedules/"), None);
        assert_eq!(parse_route("/api/sites/WS/site_1/schedules"), None);
    }
}
