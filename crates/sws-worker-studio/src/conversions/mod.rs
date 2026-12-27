//! Studio aggregated conversion analytics (`#121`).
//!
//! Stores and visualizes daily conversion counts per site without any
//! visitor PII (no IPs, user agents, cookies, or visitor identifiers).

pub mod html;
pub mod logic;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

pub const DEFAULT_SUMMARY_DAYS: u32 = 30;
pub const MAX_SUMMARY_DAYS: u32 = 90;
pub const MAX_INGEST_BODY: usize = 32 * 1024;
pub const MAX_INGEST_ITEMS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversionsRoute {
    Ingest {
        workspace_id: String,
        site_id: String,
    },
    Summary {
        workspace_id: String,
        site_id: String,
    },
    Ui {
        workspace_id: String,
        site_id: String,
    },
}

impl ConversionsRoute {
    #[must_use]
    pub fn ids(&self) -> (&str, &str) {
        match self {
            ConversionsRoute::Ingest {
                workspace_id,
                site_id,
            }
            | ConversionsRoute::Summary {
                workspace_id,
                site_id,
            }
            | ConversionsRoute::Ui {
                workspace_id,
                site_id,
            } => (workspace_id, site_id),
        }
    }

    #[must_use]
    pub fn allow(&self) -> &'static str {
        match self {
            ConversionsRoute::Ingest { .. } => "POST",
            ConversionsRoute::Summary { .. } | ConversionsRoute::Ui { .. } => "GET",
        }
    }
}

#[must_use]
pub fn method_not_allowed(route: &ConversionsRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/sites/{ws}/{site}/conversions[/ingest|/ui]`.
#[must_use]
pub fn parse_route(path: &str) -> Option<ConversionsRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let tail = parts.next()?;
    if tail != "conversions" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next()) {
        (None, None) => Some(ConversionsRoute::Summary {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("ingest"), None) => Some(ConversionsRoute::Ingest {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("ui"), None) => Some(ConversionsRoute::Ui {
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
    fn parses_valid_conversions_routes() {
        assert_eq!(
            parse_route("/api/sites/ws-1/site-a/conversions"),
            Some(ConversionsRoute::Summary {
                workspace_id: "ws-1".into(),
                site_id: "site-a".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-1/site-a/conversions/ingest"),
            Some(ConversionsRoute::Ingest {
                workspace_id: "ws-1".into(),
                site_id: "site-a".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-1/site-a/conversions/ui"),
            Some(ConversionsRoute::Ui {
                workspace_id: "ws-1".into(),
                site_id: "site-a".into(),
            })
        );
    }

    #[test]
    fn rejects_invalid_conversions_routes() {
        assert_eq!(
            parse_route("/api/sites/ws-1/site-a/conversions/unknown"),
            None
        );
        assert_eq!(
            parse_route("/api/sites/ws-1/site-a/conversions/ui/extra"),
            None
        );
        assert_eq!(parse_route("/api/sites/BAD!/site-a/conversions"), None);
    }
}
