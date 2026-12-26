//! Studio Cloudflare Web Analytics setup & traffic summary (`#120`).

pub mod html;
pub mod logic;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

pub const DEFAULT_SUMMARY_DAYS: u32 = 30;
pub const MAX_SUMMARY_DAYS: u32 = 90;
pub const MAX_SETUP_BODY: usize = 4 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnalyticsRoute {
    Setup {
        workspace_id: String,
        site_id: String,
    },
    Summary {
        workspace_id: String,
        site_id: String,
    },
    Sync {
        workspace_id: String,
        site_id: String,
    },
    Ui {
        workspace_id: String,
        site_id: String,
    },
}

impl AnalyticsRoute {
    #[must_use]
    pub fn ids(&self) -> (&str, &str) {
        match self {
            AnalyticsRoute::Setup {
                workspace_id,
                site_id,
            }
            | AnalyticsRoute::Summary {
                workspace_id,
                site_id,
            }
            | AnalyticsRoute::Sync {
                workspace_id,
                site_id,
            }
            | AnalyticsRoute::Ui {
                workspace_id,
                site_id,
            } => (workspace_id, site_id),
        }
    }

    #[must_use]
    pub fn allow(&self) -> &'static str {
        match self {
            AnalyticsRoute::Setup { .. } => "GET, PUT",
            AnalyticsRoute::Summary { .. } | AnalyticsRoute::Ui { .. } => "GET",
            AnalyticsRoute::Sync { .. } => "POST",
        }
    }
}

#[must_use]
pub fn method_not_allowed(route: &AnalyticsRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/sites/{ws}/{site}/analytics/{setup|summary|sync|ui}`.
#[must_use]
pub fn parse_route(path: &str) -> Option<AnalyticsRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let tail = parts.next()?;
    if tail != "analytics" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next()) {
        (Some("setup"), None) => Some(AnalyticsRoute::Setup {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("summary"), None) => Some(AnalyticsRoute::Summary {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("sync"), None) => Some(AnalyticsRoute::Sync {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("ui"), None) => Some(AnalyticsRoute::Ui {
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
    fn parses_valid_analytics_routes() {
        assert_eq!(
            parse_route("/api/sites/ws-1/site-a/analytics/setup"),
            Some(AnalyticsRoute::Setup {
                workspace_id: "ws-1".into(),
                site_id: "site-a".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-1/site-a/analytics/summary"),
            Some(AnalyticsRoute::Summary {
                workspace_id: "ws-1".into(),
                site_id: "site-a".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-1/site-a/analytics/sync"),
            Some(AnalyticsRoute::Sync {
                workspace_id: "ws-1".into(),
                site_id: "site-a".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-1/site-a/analytics/ui"),
            Some(AnalyticsRoute::Ui {
                workspace_id: "ws-1".into(),
                site_id: "site-a".into(),
            })
        );
    }

    #[test]
    fn rejects_invalid_analytics_routes() {
        assert_eq!(parse_route("/api/sites/ws-1/site-a/analytics"), None);
        assert_eq!(parse_route("/api/sites/ws-1/site-a/analytics/setup/extra"), None);
        assert_eq!(parse_route("/api/sites/ws-1/site-a/analytics/unknown"), None);
        assert_eq!(parse_route("/api/sites/BAD!/site-a/analytics/ui"), None);
    }
}
