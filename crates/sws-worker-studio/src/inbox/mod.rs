//! Studio Form-Submission Inbox (`#117`).

pub mod html;
pub mod logic;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

pub const MAX_PAGE_LIMIT: usize = 100;
pub const DEFAULT_PAGE_LIMIT: usize = 25;
pub const MAX_EXPORT_ROWS: usize = 5000;
pub const DEFAULT_RETENTION_DAYS: u32 = 90;
pub const MAX_SUBMISSION_BODY: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboxRoute {
    ListCreate {
        workspace_id: String,
        site_id: String,
    },
    Item {
        workspace_id: String,
        site_id: String,
        submission_id: String,
    },
    Export {
        workspace_id: String,
        site_id: String,
    },
    Settings {
        workspace_id: String,
        site_id: String,
    },
    Ui {
        workspace_id: String,
        site_id: String,
    },
    Purge {
        workspace_id: String,
        site_id: String,
    },
}

impl InboxRoute {
    #[must_use]
    pub fn ids(&self) -> (&str, &str) {
        match self {
            InboxRoute::ListCreate {
                workspace_id,
                site_id,
            }
            | InboxRoute::Item {
                workspace_id,
                site_id,
                ..
            }
            | InboxRoute::Export {
                workspace_id,
                site_id,
            }
            | InboxRoute::Settings {
                workspace_id,
                site_id,
            }
            | InboxRoute::Ui {
                workspace_id,
                site_id,
            }
            | InboxRoute::Purge {
                workspace_id,
                site_id,
            } => (workspace_id, site_id),
        }
    }

    #[must_use]
    pub fn allow(&self) -> &'static str {
        match self {
            InboxRoute::ListCreate { .. } => "GET, POST",
            InboxRoute::Item { .. } => "GET, PATCH, DELETE",
            InboxRoute::Export { .. } | InboxRoute::Ui { .. } => "GET",
            InboxRoute::Settings { .. } => "GET, PUT",
            InboxRoute::Purge { .. } => "POST",
        }
    }
}

#[must_use]
pub fn method_not_allowed(route: &InboxRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/sites/{ws}/{site}/inbox[/{id}|/export|/settings|/ui|/purge]`.
#[must_use]
pub fn parse_route(path: &str) -> Option<InboxRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let tail = parts.next()?;
    if tail != "inbox" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next()) {
        (None, None) => Some(InboxRoute::ListCreate {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("export"), None) => Some(InboxRoute::Export {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("settings"), None) => Some(InboxRoute::Settings {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("ui"), None) => Some(InboxRoute::Ui {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("purge"), None) => Some(InboxRoute::Purge {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some(id), None) if is_valid_id(id) => Some(InboxRoute::Item {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
            submission_id: id.to_string(),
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
            parse_route("/api/sites/ws-a/site_1/inbox"),
            Some(InboxRoute::ListCreate {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/inbox/sub-123"),
            Some(InboxRoute::Item {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                submission_id: "sub-123".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/inbox/export"),
            Some(InboxRoute::Export {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/inbox/settings"),
            Some(InboxRoute::Settings {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/inbox/ui"),
            Some(InboxRoute::Ui {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/inbox/purge"),
            Some(InboxRoute::Purge {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(parse_route("/api/sites/ws-a/site_1/inbox/sub-1/extra"), None);
        assert_eq!(parse_route("/api/sites/INVALID!/site_1/inbox"), None);
        assert_eq!(parse_route("/api/sites/ws-a/site_1/inbox/BAD!ID"), None);
    }
}
