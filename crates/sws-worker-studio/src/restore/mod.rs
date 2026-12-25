//! Site-wide restore points over `#62` revision history (`#114`).

pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreRoute {
    Revisions { workspace_id: String, site_id: String },
    Restore { workspace_id: String, site_id: String },
    Audit { workspace_id: String, site_id: String },
}

impl RestoreRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            RestoreRoute::Revisions {
                workspace_id,
                site_id,
            }
            | RestoreRoute::Restore {
                workspace_id,
                site_id,
            }
            | RestoreRoute::Audit {
                workspace_id,
                site_id,
            } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            RestoreRoute::Revisions { .. } | RestoreRoute::Audit { .. } => "GET",
            RestoreRoute::Restore { .. } => "POST",
        }
    }
}

pub fn method_not_allowed(route: &RestoreRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/sites/{ws}/{site}/revisions`, `/restore`, or `/restore/audit`.
#[must_use]
pub fn parse_route(path: &str) -> Option<RestoreRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    if !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (Some("revisions"), None, None) => Some(RestoreRoute::Revisions {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("restore"), None, None) => Some(RestoreRoute::Restore {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("restore"), Some("audit"), None) => Some(RestoreRoute::Audit {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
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
            parse_route("/api/sites/ws-a/site_1/revisions"),
            Some(RestoreRoute::Revisions {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/restore"),
            Some(RestoreRoute::Restore {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/restore/audit"),
            Some(RestoreRoute::Audit {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(parse_route("/api/sites/ws-a/site_1/restore/other"), None);
    }
}
