//! Signed outbound webhooks with safe retries (`#119`).

pub mod signing;
pub mod sql;
pub mod ssrf;

#[cfg(target_arch = "wasm32")]
pub mod drive;
#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

pub const MAX_ENDPOINTS_PER_SITE: usize = 10;
pub const MAX_ATTEMPTS: u32 = 5;
pub const DELIVERY_TIMEOUT_MS: u64 = 5000;
pub const REPLAY_WINDOW_SECS: u64 = 300;
pub const MAX_DELIVERIES_PER_RUN: u32 = 25;
pub const WEBHOOK_KEY_SECRET: &str = "WEBHOOK_SECRET_KEY";

pub const SUPPORTED_EVENTS: &[&str] = &["form.submitted", "order.paid", "booking.created"];

pub fn is_supported_event(event_type: &str) -> bool {
    SUPPORTED_EVENTS.contains(&event_type)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookRoute {
    Endpoints {
        workspace_id: String,
        site_id: String,
    },
    EndpointItem {
        workspace_id: String,
        site_id: String,
        endpoint_id: String,
    },
    Deliveries {
        workspace_id: String,
        site_id: String,
    },
    Dispatch {
        workspace_id: String,
        site_id: String,
    },
}

impl WebhookRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            WebhookRoute::Endpoints {
                workspace_id,
                site_id,
            }
            | WebhookRoute::EndpointItem {
                workspace_id,
                site_id,
                ..
            }
            | WebhookRoute::Deliveries {
                workspace_id,
                site_id,
            }
            | WebhookRoute::Dispatch {
                workspace_id,
                site_id,
            } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            WebhookRoute::Endpoints { .. } => "GET, POST",
            WebhookRoute::EndpointItem { .. } => "PATCH, DELETE",
            WebhookRoute::Deliveries { .. } => "GET",
            WebhookRoute::Dispatch { .. } => "POST",
        }
    }
}

pub fn method_not_allowed(route: &WebhookRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/sites/{ws}/{site}/webhooks[/{id}|/deliveries|/dispatch]`.
#[must_use]
pub fn parse_route(path: &str) -> Option<WebhookRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let tail = parts.next()?;
    if tail != "webhooks" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next()) {
        (None, _) => Some(WebhookRoute::Endpoints {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("deliveries"), None) => Some(WebhookRoute::Deliveries {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("dispatch"), None) => Some(WebhookRoute::Dispatch {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some(id), None)
            if !matches!(id, "deliveries" | "dispatch") && is_valid_id(id) =>
        {
            Some(WebhookRoute::EndpointItem {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                endpoint_id: id.to_string(),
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
            parse_route("/api/sites/ws-a/site_1/webhooks"),
            Some(WebhookRoute::Endpoints {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/webhooks/deliveries"),
            Some(WebhookRoute::Deliveries {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/webhooks/dispatch"),
            Some(WebhookRoute::Dispatch {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/webhooks/wh-1"),
            Some(WebhookRoute::EndpointItem {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                endpoint_id: "wh-1".into(),
            })
        );
        assert_eq!(parse_route("/api/sites/ws-a/site_1/webhooks/"), None);
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/webhooks/deliveries/extra"),
            None
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/webhooks/dispatch/extra"),
            None
        );
        assert_eq!(parse_route("/api/sites/WS/site_1/webhooks"), None);
        assert_eq!(parse_route("/api/sites/ws-a/site_1/webhooks/BAD_ID"), None);
    }
}
