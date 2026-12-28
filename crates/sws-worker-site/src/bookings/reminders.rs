//! Transactional booking reminders via BYO email provider (Resend), CAN-SPAM
//! unsubscribe suppression, self-serve cancel tokens, and BYO SMS webhook payloads (`#150`).

use serde_json::{Value, json};

use crate::visitor_auth::cookie::ct_eq;

/// Plan future reminder send timestamps (UTC epoch seconds), skipping offsets already in the past.
pub fn plan_reminders(start_utc_secs: i64, now_secs: i64, offsets_hours: &[u16]) -> Vec<(u16, i64)> {
    let mut out = Vec::new();
    for &h in offsets_hours {
        if !(1..=168).contains(&h) {
            continue;
        }
        let send_at = start_utc_secs - i64::from(h) * 3600;
        if send_at > now_secs {
            out.push((h, send_at));
        }
    }
    out
}

/// Normalize an email address for suppression-table lookups.
pub fn normalize_email(email: &str) -> String {
    email.trim().to_ascii_lowercase()
}

/// Generate a signed HMAC-SHA256 unsubscribe token for booking reminders.
pub fn sign_reminder_unsub_token(secret: &str, tenant_slug: &str, email_norm: &str) -> String {
    let msg = format!("booking-reminder-unsub\n{tenant_slug}\n{email_norm}");
    sws_assets::hash::hmac_sha256_hex(secret.as_bytes(), msg.as_bytes())
}

/// Constant-time verification of a booking reminder unsubscribe token.
pub fn verify_reminder_unsub_token(
    secret: &str,
    tenant_slug: &str,
    email_norm: &str,
    provided: &str,
) -> bool {
    if secret.is_empty() || provided.len() != 64 {
        return false;
    }
    let expected = sign_reminder_unsub_token(secret, tenant_slug, email_norm);
    ct_eq(
        expected.as_bytes(),
        provided.to_ascii_lowercase().as_bytes(),
    )
}

/// Generate a signed HMAC-SHA256 self-serve booking cancellation token.
pub fn sign_booking_cancel_token(secret: &str, tenant_slug: &str, booking_ref: &str) -> String {
    let msg = format!("booking-cancel\n{tenant_slug}\n{booking_ref}");
    sws_assets::hash::hmac_sha256_hex(secret.as_bytes(), msg.as_bytes())
}

/// Constant-time verification of a self-serve booking cancellation token.
pub fn verify_booking_cancel_token(
    secret: &str,
    tenant_slug: &str,
    booking_ref: &str,
    provided: &str,
) -> bool {
    if secret.is_empty() || provided.len() != 64 {
        return false;
    }
    let expected = sign_booking_cancel_token(secret, tenant_slug, booking_ref);
    ct_eq(
        expected.as_bytes(),
        provided.to_ascii_lowercase().as_bytes(),
    )
}

/// Pure send gate: reminders fire ONLY for `confirmed` bookings whose recipient
/// is neither in `booking_reminder_suppressions` nor marked `unsubscribed` in `newsletter_subscribers`.
pub fn is_reminder_allowed(
    booking_status: &str,
    suppressed: bool,
    newsletter_unsubscribed: bool,
) -> bool {
    booking_status == "confirmed" && !suppressed && !newsletter_unsubscribed
}

/// Build BYO Resend payload for a transactional booking reminder with `List-Unsubscribe`.
pub fn build_reminder_email_payload(
    from: &str,
    to: &str,
    title: &str,
    start_display: &str,
    join_url: Option<&str>,
    cancel_url: Option<&str>,
    unsub_url: &str,
) -> Value {
    let mut lines = vec![
        format!("Reminder: {title}"),
        format!("When: {start_display}"),
    ];
    if let Some(j) = join_url {
        lines.push(format!("Join link: {j}"));
    }
    if let Some(c) = cancel_url {
        lines.push(format!("Need to cancel? {c}"));
    }
    lines.push(format!("Unsubscribe from booking reminders: {unsub_url}"));
    json!({
        "from": from,
        "to": [to],
        "subject": format!("Reminder: {title}"),
        "text": lines.join("\n\n"),
        "headers": {
            "List-Unsubscribe": format!("<{unsub_url}>"),
        }
    })
}

/// Build outbound webhook JSON payload for BYO SMS providers (e.g. Twilio/Vonage bridge).
pub fn build_sms_webhook_payload(
    event_type: &str,
    tenant_slug: &str,
    booking_ref: &str,
    start_utc: &str,
    resource_id: &str,
) -> Value {
    json!({
        "event": event_type,
        "tenant": tenant_slug,
        "booking_ref": booking_ref,
        "start_utc": start_utc,
        "resource_id": resource_id,
    })
}

#[cfg(target_arch = "wasm32")]
pub mod wasm {
    use serde::Deserialize;
    use serde_json::json;
    use sws_security::response::error_body;
    use sws_security::validate::iso8601_utc;
    use sws_security::worker_utils::{json_response, read_fields, secret, var};
    use worker::{D1Database, Env, Fetch, Headers, Method, Request, RequestInit, Response, Result};
    use worker::wasm_bindgen::JsValue;

    use super::{
        build_reminder_email_payload, is_reminder_allowed, normalize_email, plan_reminders,
        sign_booking_cancel_token, sign_reminder_unsub_token, verify_booking_cancel_token,
        verify_reminder_unsub_token,
    };
    use crate::bookings::{sql, sync::next_backoff_secs};

    fn signing_secret(env: &Env) -> Option<String> {
        secret(env, "BOOKING_SIGNING_SECRET")
            .or_else(|| secret(env, "BOOKING_TOKEN_ENCRYPTION_KEY"))
            .or_else(|| secret(env, "VISITOR_SESSION_SECRET"))
    }

    pub async fn schedule_for_booking(
        db: &D1Database,
        tenant: &str,
        booking_id: i64,
        guest_email: &str,
        start_utc_secs: i64,
        now_secs: i64,
        offsets_hours: &[u16],
    ) -> Result<()> {
        let email_norm = normalize_email(guest_email);
        for (offset, send_at) in plan_reminders(start_utc_secs, now_secs, offsets_hours) {
            let send_iso = iso8601_utc(send_at.max(0) as u64 * 1000);
            db.prepare(
                "INSERT OR IGNORE INTO booking_reminders \
                 (tenant_slug, booking_id, offset_hours, recipient_email, send_after_utc, status, next_attempt_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?5)",
            )
            .bind(&[
                tenant.into(),
                JsValue::from_f64(booking_id as f64),
                f64::from(offset).into(),
                email_norm.as_str().into(),
                send_iso.as_str().into(),
            ])?
            .run()
            .await?;
        }
        Ok(())
    }

    pub async fn cancel_for_booking(db: &D1Database, tenant: &str, booking_id: i64) -> Result<()> {
        db.prepare(
            "UPDATE booking_reminders SET status = 'cancelled' \
             WHERE tenant_slug = ?1 AND booking_id = ?2 AND status = 'pending'",
        )
        .bind(&[tenant.into(), JsValue::from_f64(booking_id as f64)])?
        .run()
        .await?;
        Ok(())
    }

    #[derive(Deserialize)]
    struct CancelRow {
        id: i64,
        tenant_slug: String,
    }

    /// `POST /api/bookings/cancel` — self-serve cancellation with signed token.
    pub async fn handle_cancel(req: &mut Request, env: &Env) -> Result<Response> {
        let Some(sec) = signing_secret(env) else {
            return json_response(503, &error_body("booking_cancel_unavailable"));
        };
        let fields = match read_fields(req).await? {
            Ok(f) => f,
            Err(r) => return Ok(r),
        };
        let booking_ref = fields.get("booking_ref").map(|s| s.trim()).unwrap_or("");
        let token = fields.get("token").map(|s| s.trim()).unwrap_or("");
        let tenant = var(env, "SITE_SLUG").unwrap_or_default();
        if booking_ref.is_empty() || !verify_booking_cancel_token(&sec, &tenant, booking_ref, token)
        {
            return json_response(403, &error_body("invalid_cancel_token"));
        }
        let db = env.d1("DB")?;
        let Some(row) = db
            .prepare(
                "SELECT id, tenant_slug FROM bookings \
                 WHERE tenant_slug = ?1 AND (booking_ref = ?2 OR gcal_event_id = ?2) \
                   AND status IN ('held', 'pending', 'confirmed') LIMIT 1",
            )
            .bind(&[tenant.as_str().into(), booking_ref.into()])?
            .first::<CancelRow>(None)
            .await?
        else {
            return json_response(404, &error_body("booking_not_found"));
        };
        db.prepare(
            "UPDATE bookings SET status = 'cancelled' WHERE tenant_slug = ?1 AND id = ?2",
        )
        .bind(&[row.tenant_slug.as_str().into(), JsValue::from_f64(row.id as f64)])?
        .run()
        .await?;
        let _ = cancel_for_booking(&db, &row.tenant_slug, row.id).await;
        let _ = db
            .prepare(sql::SQL_ENQUEUE_SYNC_JOB)
            .bind(&[
                row.tenant_slug.as_str().into(),
                JsValue::from_f64(row.id as f64),
                "google_calendar".into(),
                "cancel".into(),
            ])?
            .run()
            .await;
        json_response(200, &json!({ "ok": true, "status": "cancelled" }))
    }

    /// `GET /api/bookings/reminders/unsubscribe` — CAN-SPAM suppression.
    pub async fn handle_unsubscribe(req: &Request, env: &Env) -> Result<Response> {
        let Some(sec) = signing_secret(env) else {
            return json_response(503, &error_body("unsubscribe_unavailable"));
        };
        let url = req.url()?;
        let mut email = String::new();
        let mut token = String::new();
        let mut tenant = var(env, "SITE_SLUG").unwrap_or_default();
        for (k, v) in url.query_pairs() {
            match k.as_ref() {
                "email" => email = normalize_email(&v),
                "token" => token = v.trim().to_string(),
                "tenant" if !v.trim().is_empty() => tenant = v.trim().to_string(),
                _ => {}
            }
        }
        if email.is_empty() || !verify_reminder_unsub_token(&sec, &tenant, &email, &token) {
            return json_response(403, &error_body("invalid_unsubscribe_token"));
        }
        let db = env.d1("DB")?;
        db.prepare(
            "INSERT OR IGNORE INTO booking_reminder_suppressions (tenant_slug, email_norm, source) \
             VALUES (?1, ?2, 'link')",
        )
        .bind(&[tenant.as_str().into(), email.as_str().into()])?
        .run()
        .await?;
        db.prepare(
            "UPDATE booking_reminders SET status = 'suppressed' \
             WHERE tenant_slug = ?1 AND recipient_email = ?2 AND status = 'pending'",
        )
        .bind(&[tenant.as_str().into(), email.as_str().into()])?
        .run()
        .await?;
        let html = "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
                    <title>Unsubscribed</title></head><body><main>\
                    <h1>Booking reminders unsubscribed</h1>\
                    <p>You will no longer receive booking reminder emails for this site.</p>\
                    </main></body></html>";
        let resp = Response::from_html(html)?;
        resp.headers().set("Cache-Control", "no-store")?;
        Ok(resp)
    }

    #[derive(Deserialize)]
    struct DueReminderRow {
        id: i64,
        tenant_slug: String,
        booking_id: i64,
        recipient_email: String,
        attempts: i64,
        max_attempts: i64,
        booking_status: String,
        start_utc: String,
        zoom_join_url: Option<String>,
        booking_ref: Option<String>,
        gcal_event_id: Option<String>,
    }

    /// Drive due transactional reminders via BYO Resend (inert when Resend secrets are unset).
    pub async fn run_due_reminders(env: &Env, now_secs: i64) -> Result<(u32, u32)> {
        let (Some(api_key), Some(from_addr)) = (secret(env, "RESEND_API_KEY"), secret(env, "RESEND_FROM"))
        else {
            return Ok((0, 0));
        };
        let sec = signing_secret(env).unwrap_or_default();
        let origin = var(env, "PUBLIC_ORIGIN").unwrap_or_default();
        let db = env.d1("DB")?;
        let rows = db
            .prepare(
                "SELECT r.id, r.tenant_slug, r.booking_id, r.recipient_email, r.attempts, r.max_attempts, \
                        b.status AS booking_status, b.start_utc, b.zoom_join_url, b.booking_ref, b.gcal_event_id \
                 FROM booking_reminders r \
                 JOIN bookings b ON b.id = r.booking_id AND b.tenant_slug = r.tenant_slug \
                 WHERE r.status = 'pending' AND unixepoch(r.next_attempt_at) <= ?1 \
                 ORDER BY r.next_attempt_at ASC LIMIT 25",
            )
            .bind(&[(now_secs as f64).into()])?
            .all()
            .await?
            .results::<DueReminderRow>()?;

        let mut sent = 0u32;
        let mut skipped_or_failed = 0u32;
        for row in rows {
            let suppressed = db
                .prepare(
                    "SELECT 1 AS hit FROM booking_reminder_suppressions \
                     WHERE tenant_slug = ?1 AND email_norm = ?2 LIMIT 1",
                )
                .bind(&[row.tenant_slug.as_str().into(), row.recipient_email.as_str().into()])?
                .first::<serde_json::Value>(None)
                .await?
                .is_some();
            let nl_unsub = db
                .prepare(
                    "SELECT 1 AS hit FROM newsletter_subscribers \
                     WHERE lower(email) = ?1 AND status = 'unsubscribed' LIMIT 1",
                )
                .bind(&[row.recipient_email.as_str().into()])?
                .first::<serde_json::Value>(None)
                .await?
                .is_some();

            if !is_reminder_allowed(&row.booking_status, suppressed, nl_unsub) {
                let next = if row.booking_status != "confirmed" {
                    "cancelled"
                } else {
                    "suppressed"
                };
                db.prepare("UPDATE booking_reminders SET status = ?2 WHERE id = ?1")
                    .bind(&[JsValue::from_f64(row.id as f64), next.into()])?
                    .run()
                    .await?;
                skipped_or_failed += 1;
                continue;
            }

            let unsub_tok = sign_reminder_unsub_token(&sec, &row.tenant_slug, &row.recipient_email);
            let unsub_url = format!(
                "{origin}/api/bookings/reminders/unsubscribe?tenant={}&email={}&token={unsub_tok}",
                row.tenant_slug, row.recipient_email
            );
            let cancel_ref = row.booking_ref.as_deref().or(row.gcal_event_id.as_deref());
            let cancel_url = cancel_ref.map(|r| {
                let tok = sign_booking_cancel_token(&sec, &row.tenant_slug, r);
                format!("{origin}/book?cancel={r}&token={tok}")
            });
            let payload = build_reminder_email_payload(
                &from_addr,
                &row.recipient_email,
                &format!("{} booking", row.tenant_slug),
                &row.start_utc,
                row.zoom_join_url.as_deref(),
                cancel_url.as_deref(),
                &unsub_url,
            );
            let headers = Headers::new();
            headers.set("Authorization", &format!("Bearer {api_key}"))?;
            headers.set("Content-Type", "application/json")?;
            let mut init = RequestInit::new();
            init.with_method(Method::Post)
                .with_headers(headers)
                .with_body(Some(JsValue::from_str(&payload.to_string())));
            let ok = match Request::new_with_init("https://api.resend.com/emails", &init) {
                Ok(req) => Fetch::Request(req)
                    .send()
                    .await
                    .is_ok_and(|r| (200..300).contains(&r.status_code())),
                Err(_) => false,
            };
            let _ = row.booking_id;
            if ok {
                let sent_iso = iso8601_utc(now_secs.max(0) as u64 * 1000);
                db.prepare(
                    "UPDATE booking_reminders SET status = 'sent', sent_at = ?2, last_error = NULL WHERE id = ?1",
                )
                .bind(&[JsValue::from_f64(row.id as f64), sent_iso.as_str().into()])?
                .run()
                .await?;
                sent += 1;
            } else {
                let attempts = row.attempts + 1;
                let status = if attempts >= row.max_attempts {
                    "failed"
                } else {
                    "pending"
                };
                let next_at = iso8601_utc((now_secs + next_backoff_secs(attempts)).max(0) as u64 * 1000);
                db.prepare(
                    "UPDATE booking_reminders SET status = ?2, attempts = ?3, next_attempt_at = ?4, last_error = 'resend_failed' WHERE id = ?1",
                )
                .bind(&[
                    JsValue::from_f64(row.id as f64),
                    status.into(),
                    JsValue::from_f64(attempts as f64),
                    next_at.as_str().into(),
                ])?
                .run()
                .await?;
                skipped_or_failed += 1;
            }
        }
        Ok((sent, skipped_or_failed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_future_reminders_and_skips_past() {
        assert_eq!(plan_reminders(100_000, 0, &[24, 2, 0, 200]), vec![(24, 100_000 - 86_400), (2, 100_000 - 7_200)]);
        assert_eq!(plan_reminders(10_000, 5_000, &[24, 1]), vec![(1, 6_400)]);
    }

    #[test]
    fn tokens_suppression_and_payloads() {
        let u = sign_reminder_unsub_token("sec", "acme", "guest@example.test");
        assert!(verify_reminder_unsub_token("sec", "acme", "guest@example.test", &u));
        assert!(!verify_reminder_unsub_token("sec", "other", "guest@example.test", &u));

        let c = sign_booking_cancel_token("sec", "acme", "bk_123");
        assert!(verify_booking_cancel_token("sec", "acme", "bk_123", &c));
        assert!(!verify_booking_cancel_token("sec", "acme", "bk_999", &c));

        assert!(is_reminder_allowed("confirmed", false, false));
        assert!(!is_reminder_allowed("cancelled", false, false));
        assert!(!is_reminder_allowed("confirmed", true, false));
        assert!(!is_reminder_allowed("confirmed", false, true));

        let payload = build_reminder_email_payload(
            "noreply@acme.example",
            "guest@example.test",
            "Consult",
            "2026-12-30T15:00:00Z",
            Some("https://zoom.us/j/123"),
            Some("https://acme.example/book?cancel=bk_123"),
            "https://acme.example/api/bookings/reminders/unsubscribe?x=1",
        );
        assert_eq!(payload["headers"]["List-Unsubscribe"], json!("<https://acme.example/api/bookings/reminders/unsubscribe?x=1>"));
        let sms = build_sms_webhook_payload("booking.reminder_due", "acme", "bk_123", "2026-12-30T15:00:00Z", "staff-1");
        assert_eq!(sms["event"], json!("booking.reminder_due"));
    }
}
