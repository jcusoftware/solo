//! Moderated, Turnstile-protected blog comments (`#113`).

use std::collections::BTreeMap;

use sws_security::validate::{FieldErrors, ValidationError};

pub const MAX_COMMENT_AUTHOR_CHARS: usize = 100;
pub const MAX_COMMENT_BODY_CHARS: usize = 2000;
pub const MAX_COMMENT_EMAIL_CHARS: usize = 254;
pub const MAX_COMMENTS_PER_POST: i64 = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedComment {
    pub post_slug: String,
    pub author_name: String,
    pub author_email: Option<String>,
    pub body: String,
    pub source_route: String,
    pub turnstile_token: Option<String>,
}

/// Validate a blog post slug (`^[a-z0-9]+(?:-[a-z0-9]+)*$`, 1..=120 chars).
#[must_use]
pub fn is_valid_post_slug(slug: &str) -> bool {
    let bytes = slug.as_bytes();
    if bytes.is_empty() || bytes.len() > 120 {
        return false;
    }
    if !matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9')
        || !matches!(bytes[bytes.len() - 1], b'a'..=b'z' | b'0'..=b'9')
    {
        return false;
    }
    let mut prev_hyphen = false;
    for &b in bytes {
        if b == b'-' {
            if prev_hyphen {
                return false;
            }
            prev_hyphen = true;
        } else if matches!(b, b'a'..=b'z' | b'0'..=b'9') {
            prev_hyphen = false;
        } else {
            return false;
        }
    }
    true
}

/// Escape HTML metacharacters in comment text.
#[must_use]
pub fn escape_comment_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn has_disallowed_control(s: &str, allow_newlines: bool) -> bool {
    s.chars().any(|c| {
        if allow_newlines && matches!(c, '\n' | '\r' | '\t') {
            return false;
        }
        c.is_control()
    })
}

/// Validate and normalize a comment submission (`POST /api/comments`).
pub fn validate_comment_submission(
    fields: &BTreeMap<String, String>,
) -> Result<ValidatedComment, ValidationError> {
    if fields
        .get("website")
        .is_some_and(|v| !v.trim().is_empty())
    {
        return Err(ValidationError::Honeypot);
    }

    let mut errors = FieldErrors::new();

    let post_slug = fields
        .get("post_slug")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if post_slug.is_empty() {
        errors.push(("post_slug".to_string(), "required"));
    } else if !is_valid_post_slug(&post_slug) {
        errors.push(("post_slug".to_string(), "invalid"));
    }

    let author_name = fields
        .get("author_name")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if author_name.is_empty() {
        errors.push(("author_name".to_string(), "required"));
    } else if author_name.chars().count() > MAX_COMMENT_AUTHOR_CHARS {
        errors.push(("author_name".to_string(), "too_long"));
    } else if has_disallowed_control(&author_name, false) {
        errors.push(("author_name".to_string(), "invalid_characters"));
    }

    let author_email = match fields
        .get("author_email")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        Some(email) => {
            if email.len() > MAX_COMMENT_EMAIL_CHARS {
                errors.push(("author_email".to_string(), "too_long"));
                None
            } else if !email.contains('@') || email.contains(char::is_whitespace) {
                errors.push(("author_email".to_string(), "invalid"));
                None
            } else {
                Some(email.to_string())
            }
        }
        None => None,
    };

    let body = fields
        .get("body")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if body.is_empty() {
        errors.push(("body".to_string(), "required"));
    } else if body.chars().count() > MAX_COMMENT_BODY_CHARS {
        errors.push(("body".to_string(), "too_long"));
    } else if has_disallowed_control(&body, true) {
        errors.push(("body".to_string(), "invalid_characters"));
    }

    let source_route = fields
        .get("source_route")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("/blog/{post_slug}"));
    if !source_route.starts_with('/') || source_route.len() > 200 {
        errors.push(("source_route".to_string(), "invalid"));
    }

    if !errors.is_empty() {
        return Err(ValidationError::Fields(errors));
    }

    let turnstile_token = fields
        .get("cf-turnstile-response")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(ValidatedComment {
        post_slug,
        author_name,
        author_email,
        body,
        source_route,
        turnstile_token,
    })
}

#[cfg(target_arch = "wasm32")]
pub mod wasm {
    use serde::Deserialize;
    use serde_json::json;
    use worker::wasm_bindgen::JsValue;
    use worker::{Env, Request, Response, Result, console_error};

    use sws_security::response::{error_body, validation_error_body};
    use sws_security::validate::ValidationError;
    use sws_security::worker_utils::{json_response, read_fields, verify_turnstile};

    use super::{
        MAX_COMMENTS_PER_POST, escape_comment_html, is_valid_post_slug,
        validate_comment_submission,
    };

    #[derive(Deserialize)]
    struct ApprovedRow {
        id: i64,
        post_slug: String,
        author_name: String,
        body: String,
        created_at: String,
    }

    pub async fn handle_get(req: &Request, env: &Env) -> Result<Response> {
        let url = req.url()?;
        let post_slug = url
            .query_pairs()
            .find(|(k, _)| k == "post")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default();
        if !is_valid_post_slug(&post_slug) {
            return json_response(400, &error_body("invalid_post_slug"));
        }

        let stmt = env
            .d1("DB")?
            .prepare(
                "SELECT id, post_slug, author_name, body, created_at \
                 FROM comments \
                 WHERE post_slug = ?1 AND status = 'approved' \
                 ORDER BY created_at ASC, id ASC LIMIT ?2",
            )
            .bind(&[
                JsValue::from_str(&post_slug),
                JsValue::from_f64(MAX_COMMENTS_PER_POST as f64),
            ])?;
        let rows: Vec<ApprovedRow> = match stmt.all().await {
            Ok(res) => res.results()?,
            Err(e) => {
                console_error!("comments query failed: {e}");
                return json_response(500, &error_body("storage_failed"));
            }
        };

        let comments: Vec<_> = rows
            .into_iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "post_slug": r.post_slug,
                    "author_name": escape_comment_html(&r.author_name),
                    "body": escape_comment_html(&r.body),
                    "created_at": r.created_at,
                })
            })
            .collect();

        json_response(
            200,
            &json!({
                "ok": true,
                "post_slug": post_slug,
                "comments": comments,
            }),
        )
    }

    pub async fn handle_post(req: &mut Request, env: &Env) -> Result<Response> {
        let fields = match read_fields(req).await? {
            Ok(f) => f,
            Err(resp) => return Ok(resp),
        };
        let sub = match validate_comment_submission(&fields) {
            Ok(s) => s,
            Err(ValidationError::Honeypot) => {
                return json_response(400, &error_body("submission_rejected"));
            }
            Err(ValidationError::Fields(errs)) => {
                return json_response(400, &validation_error_body(&errs));
            }
        };

        if let Some(resp) =
            verify_turnstile(env, req, sub.turnstile_token.as_deref(), "comment").await?
        {
            return Ok(resp);
        }

        let email_val = match &sub.author_email {
            Some(e) => JsValue::from_str(e),
            None => JsValue::NULL,
        };
        let stmt = env
            .d1("DB")?
            .prepare(
                "INSERT INTO comments (post_slug, author_name, author_email, body, status, source_route) \
                 VALUES (?1, ?2, ?3, ?4, 'pending', ?5) RETURNING id",
            )
            .bind(&[
                JsValue::from_str(&sub.post_slug),
                JsValue::from_str(&sub.author_name),
                email_val,
                JsValue::from_str(&sub.body),
                JsValue::from_str(&sub.source_route),
            ])?;
        let id = match stmt.first::<f64>(Some("id")).await {
            Ok(Some(id)) => id as i64,
            Ok(None) => return json_response(500, &error_body("storage_failed")),
            Err(e) => {
                console_error!("comment insert failed: {e}");
                return json_response(500, &error_body("storage_failed"));
            }
        };

        json_response(
            201,
            &json!({
                "ok": true,
                "id": id,
                "status": "pending",
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_escapes_comments() {
        let mut fields = BTreeMap::new();
        fields.insert("post_slug".into(), "autumn-roast".into());
        fields.insert("author_name".into(), "Jordan".into());
        fields.insert("body".into(), "Great sourdough notes!".into());
        let sub = validate_comment_submission(&fields).expect("valid");
        assert_eq!(sub.post_slug, "autumn-roast");
        assert_eq!(sub.source_route, "/blog/autumn-roast");

        fields.insert("body".into(), "x".repeat(MAX_COMMENT_BODY_CHARS + 1));
        assert!(matches!(
            validate_comment_submission(&fields),
            Err(ValidationError::Fields(_))
        ));

        fields.insert("body".into(), "ok".into());
        fields.insert("website".into(), "https://spam.example".into());
        assert!(matches!(
            validate_comment_submission(&fields),
            Err(ValidationError::Honeypot)
        ));

        assert_eq!(
            escape_comment_html("<script>\"hi\"</script>"),
            "&lt;script&gt;&quot;hi&quot;&lt;/script&gt;"
        );
    }
}
