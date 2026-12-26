//! Lightweight contacts, tags, notes, and CSV export/import (`#118`).

pub mod logic;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

use crate::respond::{self, Resp};
use crate::session::is_valid_id;

pub const MAX_IMPORT_BYTES: usize = 256 * 1024;
pub const MAX_IMPORT_ROWS: usize = 500;
pub const MAX_EXPORT_ROWS: usize = 5000;
pub const MAX_TAGS_PER_CONTACT: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContactsRoute {
    ListCreate {
        workspace_id: String,
        site_id: String,
    },
    Item {
        workspace_id: String,
        site_id: String,
        contact_id: String,
    },
    Tags {
        workspace_id: String,
        site_id: String,
        contact_id: String,
    },
    Merge {
        workspace_id: String,
        site_id: String,
    },
    Export {
        workspace_id: String,
        site_id: String,
    },
    Import {
        workspace_id: String,
        site_id: String,
    },
}

impl ContactsRoute {
    pub fn ids(&self) -> (&str, &str) {
        match self {
            ContactsRoute::ListCreate {
                workspace_id,
                site_id,
            }
            | ContactsRoute::Item {
                workspace_id,
                site_id,
                ..
            }
            | ContactsRoute::Tags {
                workspace_id,
                site_id,
                ..
            }
            | ContactsRoute::Merge {
                workspace_id,
                site_id,
            }
            | ContactsRoute::Export {
                workspace_id,
                site_id,
            }
            | ContactsRoute::Import {
                workspace_id,
                site_id,
            } => (workspace_id, site_id),
        }
    }

    pub fn allow(&self) -> &'static str {
        match self {
            ContactsRoute::ListCreate { .. } => "GET, POST",
            ContactsRoute::Item { .. } => "GET, PATCH, DELETE",
            ContactsRoute::Tags { .. } => "PUT",
            ContactsRoute::Merge { .. } => "POST",
            ContactsRoute::Export { .. } => "GET",
            ContactsRoute::Import { .. } => "POST",
        }
    }
}

pub fn method_not_allowed(route: &ContactsRoute) -> Resp {
    respond::json_error(405, "method_not_allowed", &[("Allow", route.allow())])
}

/// Parse `/api/sites/{ws}/{site}/contacts[/{id}|/{id}/tags|/merge|/export|/import]`.
#[must_use]
pub fn parse_route(path: &str) -> Option<ContactsRoute> {
    let rest = path.strip_prefix("/api/sites/")?;
    let mut parts = rest.split('/');
    let ws = parts.next()?;
    let site = parts.next()?;
    let tail = parts.next()?;
    if tail != "contacts" || !is_valid_id(ws) || !is_valid_id(site) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => Some(ContactsRoute::ListCreate {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("merge"), None, None) => Some(ContactsRoute::Merge {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("export"), None, None) => Some(ContactsRoute::Export {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some("import"), None, None) => Some(ContactsRoute::Import {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
        }),
        (Some(id), None, None) if is_valid_id(id) => Some(ContactsRoute::Item {
            workspace_id: ws.to_string(),
            site_id: site.to_string(),
            contact_id: id.to_string(),
        }),
        (Some(id), Some("tags"), None)
            if !matches!(id, "merge" | "export" | "import") && is_valid_id(id) =>
        {
            Some(ContactsRoute::Tags {
                workspace_id: ws.to_string(),
                site_id: site.to_string(),
                contact_id: id.to_string(),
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
            parse_route("/api/sites/ws-a/site_1/contacts"),
            Some(ContactsRoute::ListCreate {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/contacts/cnt-1"),
            Some(ContactsRoute::Item {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                contact_id: "cnt-1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/contacts/cnt-1/tags"),
            Some(ContactsRoute::Tags {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
                contact_id: "cnt-1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/contacts/merge"),
            Some(ContactsRoute::Merge {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/contacts/export"),
            Some(ContactsRoute::Export {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/contacts/import"),
            Some(ContactsRoute::Import {
                workspace_id: "ws-a".into(),
                site_id: "site_1".into(),
            })
        );
        // Reserved subroutes must not be treated as contact_id for /tags.
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/contacts/merge/tags"),
            None
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/contacts/export/tags"),
            None
        );
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/contacts/import/tags"),
            None
        );
        // Invalid IDs and extra segments.
        assert_eq!(parse_route("/api/sites/ws-a/site_1/contacts/BAD"), None);
        assert_eq!(
            parse_route("/api/sites/ws-a/site_1/contacts/cnt-1/other"),
            None
        );
        assert_eq!(parse_route("/api/sites/ws-a/site_1/contacts/"), None);
    }
}
