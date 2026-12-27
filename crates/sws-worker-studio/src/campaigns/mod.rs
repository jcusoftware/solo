//! BYO email campaigns, automations, CAN-SPAM unsubscribe, and bounce/complaint suppression (`#124`).

pub mod logic;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod drive;
#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

pub const EMAIL_PROVIDER_API_KEY_SECRET: &str = "EMAIL_PROVIDER_API_KEY";
pub const EMAIL_UNSUBSCRIBE_SECRET: &str = "EMAIL_UNSUBSCRIBE_SECRET";

pub const MAX_SENDS_PER_RUN: u32 = 25;
pub const MAX_ATTEMPTS: u32 = 5;
pub const DELIVERY_TIMEOUT_MS: u64 = 5000;
pub const UNSUBSCRIBE_TOKEN_TTL_SECS: u64 = 90 * 86_400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CampaignRoute {
    Provider {
        workspace_id: String,
        site_id: String,
    },
    Campaigns {
        workspace_id: String,
        site_id: String,
    },
    CampaignItem {
        workspace_id: String,
        site_id: String,
        campaign_id: String,
    },
    CampaignSend {
        workspace_id: String,
        site_id: String,
        campaign_id: String,
    },
    WebhookBounce {
        workspace_id: String,
        site_id: String,
    },
    Automations {
        workspace_id: String,
        site_id: String,
    },
    AutomationItem {
        workspace_id: String,
        site_id: String,
        automation_id: String,
    },
    Suppressions {
        workspace_id: String,
        site_id: String,
    },
    PublicUnsubscribe,
}

impl CampaignRoute {
    pub fn ids(&self) -> Option<(&str, &str)> {
        match self {
            CampaignRoute::Provider {
                workspace_id,
                site_id,
            }
            | CampaignRoute::Campaigns {
                workspace_id,
                site_id,
            }
            | CampaignRoute::CampaignItem {
                workspace_id,
                site_id,
                ..
            }
            | CampaignRoute::CampaignSend {
                workspace_id,
                site_id,
                ..
            }
            | CampaignRoute::WebhookBounce {
                workspace_id,
                site_id,
            }
            | CampaignRoute::Automations {
                workspace_id,
                site_id,
            }
            | CampaignRoute::AutomationItem {
                workspace_id,
                site_id,
                ..
            }
            | CampaignRoute::Suppressions {
                workspace_id,
                site_id,
            } => Some((workspace_id, site_id)),
            CampaignRoute::PublicUnsubscribe => None,
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            CampaignRoute::Provider { .. } => "GET, PUT",
            CampaignRoute::Campaigns { .. } => "GET, POST",
            CampaignRoute::CampaignItem { .. } => "GET, PATCH, DELETE",
            CampaignRoute::CampaignSend { .. } | CampaignRoute::WebhookBounce { .. } => "POST",
            CampaignRoute::Automations { .. } => "GET, POST",
            CampaignRoute::AutomationItem { .. } => "PATCH, DELETE",
            CampaignRoute::Suppressions { .. } => "GET, POST",
            CampaignRoute::PublicUnsubscribe => "GET, POST",
        }
    }
}

pub fn method_not_allowed(route: &CampaignRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/public/unsubscribe` or `/api/sites/{ws}/{site}/(email-provider|campaigns|automations|suppressions)...`.
#[must_use]
pub fn parse_route(path: &str) -> Option<CampaignRoute> {
    if path == "/api/public/unsubscribe" {
        return Some(CampaignRoute::PublicUnsubscribe);
    }

    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let tail = parts.next()?;
    if !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }

    match (tail, parts.next(), parts.next(), parts.next()) {
        ("email-provider", None, _, _) => Some(CampaignRoute::Provider {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        ("campaigns", None, _, _) => Some(CampaignRoute::Campaigns {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        ("campaigns", Some("webhook-bounce"), None, _) => Some(CampaignRoute::WebhookBounce {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        ("campaigns", Some(id), None, _) if is_valid_id(id) => Some(CampaignRoute::CampaignItem {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
            campaign_id: id.to_string(),
        }),
        ("campaigns", Some(id), Some("send"), None)
            if id != "webhook-bounce" && is_valid_id(id) =>
        {
            Some(CampaignRoute::CampaignSend {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                campaign_id: id.to_string(),
            })
        }
        ("automations", None, _, _) => Some(CampaignRoute::Automations {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        ("automations", Some(id), None, _) if is_valid_id(id) => {
            Some(CampaignRoute::AutomationItem {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                automation_id: id.to_string(),
            })
        }
        ("suppressions", None, _, _) => Some(CampaignRoute::Suppressions {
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
            parse_route("/api/public/unsubscribe"),
            Some(CampaignRoute::PublicUnsubscribe)
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/email-provider"),
            Some(CampaignRoute::Provider {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/campaigns"),
            Some(CampaignRoute::Campaigns {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/campaigns/camp-1"),
            Some(CampaignRoute::CampaignItem {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                campaign_id: "camp-1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/campaigns/camp-1/send"),
            Some(CampaignRoute::CampaignSend {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                campaign_id: "camp-1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/campaigns/webhook-bounce"),
            Some(CampaignRoute::WebhookBounce {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/campaigns/webhook-bounce/send"),
            None
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/automations"),
            Some(CampaignRoute::Automations {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/automations/auto-1"),
            Some(CampaignRoute::AutomationItem {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                automation_id: "auto-1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/suppressions"),
            Some(CampaignRoute::Suppressions {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(parse_route("/api/sites/WS/site_1/campaigns"), None);
        assert_eq!(parse_route("/api/sites/ws-a/site_1/campaigns/BAD_ID"), None);
    }
}
