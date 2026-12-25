//! Studio comment moderation queue (`#113`).

pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommentRoute {
    Queue {
        workspace_id: String,
        site_id: String,
    },
    Moderate {
        workspace_id: String,
        site_id: String,
        comment_id: String,
    },
}

impl CommentRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            CommentRoute::Queue {
                workspace_id,
                site_id,
            }
            | CommentRoute::Moderate {
                workspace_id,
                site_id,
                ..
            } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            CommentRoute::Queue { .. } => "GET, POST",
            CommentRoute::Moderate { .. } => "POST",
        }
    }
}

pub fn method_not_allowed(route: &CommentRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/sites/{ws}/{site}/comments` or `/comments/{id}/moderate`.
#[must_use]
pub fn parse_route(path: &str) -> Option<CommentRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let tail = parts.next()?;
    if tail != "comments" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => Some(CommentRoute::Queue {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some(id), Some("moderate"), None) if is_valid_id(id) => Some(CommentRoute::Moderate {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
            comment_id: id.to_string(),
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
            parse_route("/api/sites/ws-a/site_1/comments"),
            Some(CommentRoute::Queue {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/comments/cmt-1/moderate"),
            Some(CommentRoute::Moderate {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                comment_id: "cmt-1".into(),
            })
        );
        assert_eq!(parse_route("/api/sites/ws-a/site_1/comments/cmt-1"), None);
    }
}
