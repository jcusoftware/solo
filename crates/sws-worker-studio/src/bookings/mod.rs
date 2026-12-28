//! Studio bookings management, staff/resource calendars, encrypted provider
//! credentials, and sync-failure visibility (`#146`, `#147`, `#148`).
//!
//! All routes are tenant-scoped by `(workspace_id, site_id)` with `#65` RBAC:
//! - `GET /api/sites/{ws}/{site}/bookings` — Editor+ (`Permission::Read`, JSON or WCAG 2.2 AA HTML)
//! - `POST /api/sites/{ws}/{site}/bookings/{id}/status` — Publisher/Owner (`Permission::Publish`)
//! - `GET|POST /api/sites/{ws}/{site}/bookings/resources` — Read / Publish
//! - `PUT|DELETE /api/sites/{ws}/{site}/bookings/resources/{resource_id}` — Publish
//! - `GET|POST /api/sites/{ws}/{site}/bookings/blackouts` — Read / Publish
//! - `DELETE /api/sites/{ws}/{site}/bookings/blackouts/{blackout_id}` — Publish
//! - `GET|PUT|DELETE /api/sites/{ws}/{site}/bookings/integrations/{provider}` — Read / Publish
//!   (`GET` returns metadata + scopes + status only; NEVER exposes secrets)
//! - `GET /api/sites/{ws}/{site}/bookings/sync-failures` — Read
//! - `POST /api/sites/{ws}/{site}/bookings/sync-failures/{job_id}/retry` — Publish

pub mod logic;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookingsRoute {
    List { workspace_id: String, site_id: String },
    Status { workspace_id: String, site_id: String, booking_id: String },
    Resources { workspace_id: String, site_id: String },
    ResourceItem { workspace_id: String, site_id: String, resource_id: String },
    Blackouts { workspace_id: String, site_id: String },
    BlackoutItem { workspace_id: String, site_id: String, blackout_id: String },
    Integration { workspace_id: String, site_id: String, provider: String },
    SyncFailures { workspace_id: String, site_id: String },
    SyncRetry { workspace_id: String, site_id: String, job_id: String },
}

impl BookingsRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            Self::List { workspace_id, site_id }
            | Self::Status { workspace_id, site_id, .. }
            | Self::Resources { workspace_id, site_id }
            | Self::ResourceItem { workspace_id, site_id, .. }
            | Self::Blackouts { workspace_id, site_id }
            | Self::BlackoutItem { workspace_id, site_id, .. }
            | Self::Integration { workspace_id, site_id, .. }
            | Self::SyncFailures { workspace_id, site_id }
            | Self::SyncRetry { workspace_id, site_id, .. } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            Self::List { .. } | Self::SyncFailures { .. } => "GET",
            Self::Status { .. } | Self::SyncRetry { .. } => "POST",
            Self::Resources { .. } | Self::Blackouts { .. } => "GET, POST",
            Self::ResourceItem { .. } => "PUT, DELETE",
            Self::BlackoutItem { .. } => "DELETE",
            Self::Integration { .. } => "GET, PUT, DELETE",
        }
    }
}

pub fn method_not_allowed(route: &BookingsRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

#[must_use]
pub fn parse_route(path: &str) -> Option<BookingsRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    if parts.next()? != "bookings" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (None, None, None, None) => Some(BookingsRoute::List {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("resources"), None, None, None) => Some(BookingsRoute::Resources {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("resources"), Some(rid), None, None) if is_valid_id(rid) => {
            Some(BookingsRoute::ResourceItem {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                resource_id: rid.to_string(),
            })
        }
        (Some("blackouts"), None, None, None) => Some(BookingsRoute::Blackouts {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("blackouts"), Some(bid), None, None) if is_valid_id(bid) => {
            Some(BookingsRoute::BlackoutItem {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                blackout_id: bid.to_string(),
            })
        }
        (Some("integrations"), Some(prov), None, None)
            if matches!(prov, "google_calendar" | "zoom") =>
        {
            Some(BookingsRoute::Integration {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                provider: prov.to_string(),
            })
        }
        (Some("sync-failures"), None, None, None) => Some(BookingsRoute::SyncFailures {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("sync-failures"), Some(jid), Some("retry"), None) if is_valid_id(jid) => {
            Some(BookingsRoute::SyncRetry {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                job_id: jid.to_string(),
            })
        }
        (Some(bid), Some("status"), None, None) if is_valid_id(bid) => {
            Some(BookingsRoute::Status {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                booking_id: bid.to_string(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_parsing() {
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/bookings"),
            Some(BookingsRoute::List { workspace_id: "ws-a".into(), site_id: "site_1".into() })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/bookings/bk_1/status"),
            Some(BookingsRoute::Status {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                booking_id: "bk_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/bookings/integrations/google_calendar"),
            Some(BookingsRoute::Integration {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                provider: "google_calendar".into(),
            })
        );
        assert!(parse_route("/api/sites/ws-a/site_1/bookings/integrations/other").is_none());
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/bookings/sync-failures/job_1/retry"),
            Some(BookingsRoute::SyncRetry {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                job_id: "job_1".into(),
            })
        );
    }
}
