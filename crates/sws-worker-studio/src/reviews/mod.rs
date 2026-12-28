//! Studio product review moderation queue (`#144`).

pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewsRoute {
    Queue { workspace_id: String, site_id: String },
    Moderate { workspace_id: String, site_id: String, review_id: String },
}

impl ReviewsRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            Self::Queue { workspace_id, site_id }
            | Self::Moderate { workspace_id, site_id, .. } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            Self::Queue { .. } => "GET",
            Self::Moderate { .. } => "POST",
        }
    }
}

pub fn method_not_allowed(route: &ReviewsRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

#[must_use]
pub fn parse_route(path: &str) -> Option<ReviewsRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let section = parts.next()?;
    if section != "reviews" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => Some(ReviewsRoute::Queue {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some(id), Some("moderate"), None) if is_valid_id(id) => Some(ReviewsRoute::Moderate {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
            review_id: id.to_string(),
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
            parse_route("/api/sites/ws-a/site_1/reviews"),
            Some(ReviewsRoute::Queue { workspace_id: "ws-a".into(), site_id: "site_1".into() })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/reviews/rev_1/moderate"),
            Some(ReviewsRoute::Moderate {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                review_id: "rev_1".into(),
            })
        );
    }
}
