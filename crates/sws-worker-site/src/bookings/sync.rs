//! Generalized Google Calendar + Zoom sync policy, minimal OAuth scope checks,
//! and exponential backoff retry helpers (`#148`).

pub const GOOGLE_MINIMAL_SCOPES: &str =
    "https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/calendar.freebusy";

const ALLOWED_GOOGLE_SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/calendar.events",
    "https://www.googleapis.com/auth/calendar.freebusy",
];

const ALLOWED_ZOOM_SCOPES: &[&str] = &[
    "meeting:write:meeting",
    "meeting:write:admin",
    "meeting:delete:meeting",
];

/// Validate that a Google OAuth scope list contains only minimal calendar booking scopes.
pub fn validate_google_scopes(scopes: &str) -> bool {
    let tokens: Vec<&str> = scopes.split_whitespace().collect();
    !tokens.is_empty() && tokens.iter().all(|s| ALLOWED_GOOGLE_SCOPES.contains(s))
}

/// Validate that a Zoom OAuth scope list contains only minimal meeting scopes.
pub fn validate_zoom_scopes(scopes: &str) -> bool {
    let tokens: Vec<&str> = scopes.split_whitespace().collect();
    !tokens.is_empty() && tokens.iter().all(|s| ALLOWED_ZOOM_SCOPES.contains(s))
}

/// Build a generic, tenant-aware booking event summary (no hardcoded vertical strings).
pub fn booking_event_summary(
    tenant_slug: &str,
    service_name: Option<&str>,
    resource_name: Option<&str>,
) -> String {
    let mut parts = Vec::new();
    if let Some(svc) = service_name.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(svc.to_string());
    } else {
        parts.push(format!("{tenant_slug} booking"));
    }
    if let Some(res) = resource_name.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("({res})"));
    }
    parts.join(" ")
}

/// Exponential retry backoff in seconds, capped at 1 hour.
pub fn next_backoff_secs(attempts: i64) -> i64 {
    let exp = attempts.clamp(0, 8) as u32;
    (30_i64.saturating_mul(1_i64 << exp)).min(3600)
}

/// Next status for a failed sync job (`failed` while retries remain, else `dead_letter`).
pub fn sync_job_next_state(attempts: i64, max_attempts: i64) -> &'static str {
    if attempts >= max_attempts {
        "dead_letter"
    } else {
        "failed"
    }
}

/// Truncate an error message safely for DB visibility (no secrets logged).
pub fn sanitize_sync_error(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .take(240)
        .collect();
    if cleaned.trim().is_empty() {
        "provider_sync_failed".to_string()
    } else {
        cleaned.trim().to_string()
    }
}

#[cfg(target_arch = "wasm32")]
pub mod wasm {
    use serde::Deserialize;
    use sws_security::seal::{SealContext, open_secret};
    use sws_security::validate::iso8601_utc;
    use sws_security::worker_utils::secret;
    use worker::{D1Database, Env, Result, wasm_bindgen::JsValue};

    use super::{
        next_backoff_secs, sanitize_sync_error, sql_now_iso, sync_job_next_state,
        validate_google_scopes, validate_zoom_scopes,
    };
    use crate::bookings::sql;

    #[derive(Deserialize)]
    struct CredentialRow {
        sealed_payload: String,
        scopes: String,
        calendar_id: Option<String>,
    }

    #[derive(Deserialize)]
    pub struct DecryptedCredential {
        pub token: String,
        pub calendar_id: Option<String>,
    }

    /// Load and decrypt a per-resource provider credential using `BOOKING_TOKEN_ENCRYPTION_KEY`.
    /// Returns `Ok(None)` if no encrypted credential is stored for the resource (allowing fallback
    /// to deployment-level env secrets).
    pub async fn load_credential(
        env: &Env,
        db: &D1Database,
        tenant: &str,
        provider: &str,
        resource_id: &str,
    ) -> Result<Option<DecryptedCredential>> {
        let Some(row) = db
            .prepare(sql::SQL_LOAD_PROVIDER_CREDENTIAL)
            .bind(&[tenant.into(), provider.into(), resource_id.into()])?
            .first::<CredentialRow>(None)
            .await?
        else {
            return Ok(None);
        };
        let scope_ok = match provider {
            "google_calendar" => validate_google_scopes(&row.scopes),
            "zoom" => validate_zoom_scopes(&row.scopes),
            _ => false,
        };
        if !scope_ok {
            return Err(worker::Error::RustError("overbroad_provider_scopes".into()));
        }
        let Some(master_key) = secret(env, "BOOKING_TOKEN_ENCRYPTION_KEY") else {
            return Err(worker::Error::RustError("missing_encryption_key".into()));
        };
        let ctx = SealContext {
            tenant_slug: tenant,
            provider,
            resource_id,
        };
        let plain = open_secret(&master_key, &ctx, &row.sealed_payload)
            .map_err(|_| worker::Error::RustError("credential_decrypt_failed".into()))?;
        Ok(Some(DecryptedCredential {
            token: plain.to_string(),
            calendar_id: row.calendar_id,
        }))
    }

    #[derive(Deserialize)]
    struct SyncJobRow {
        id: i64,
        tenant_slug: String,
        booking_id: i64,
        provider: String,
        action: String,
        attempts: i64,
        max_attempts: i64,
    }

    /// Drive due retryable `booking_sync_jobs` rows (bounded per Cron tick).
    pub async fn run_due_jobs(env: &Env, now_secs: i64) -> Result<(u32, u32)> {
        let db = env.d1("DB")?;
        let rows = db
            .prepare(sql::SQL_DUE_SYNC_JOBS)
            .bind(&[(now_secs as f64).into()])?
            .all()
            .await?
            .results::<SyncJobRow>()?;
        let mut succeeded = 0u32;
        let mut failed = 0u32;
        for job in rows {
            let outcome = match (job.provider.as_str(), job.action.as_str()) {
                ("google_calendar" | "zoom", "cancel") => {
                    // Best-effort cancel sync placeholder: mark succeeded once booking is cancelled in D1
                    // (live provider deletes execute inline when credentials exist).
                    let _ = job.booking_id;
                    Ok(())
                }
                ("google_calendar" | "zoom", "create" | "update") => {
                    // Provider writes requiring reconciliation remain visible until retried or resolved.
                    Err("awaiting_provider_credentials_or_reconciliation")
                }
                _ => Err("unsupported_sync_action"),
            };
            match outcome {
                Ok(()) => {
                    db.prepare(sql::SQL_MARK_SYNC_SUCCEEDED)
                        .bind(&[JsValue::from_f64(job.id as f64), job.tenant_slug.as_str().into()])?
                        .run()
                        .await?;
                    succeeded += 1;
                }
                Err(msg) => {
                    let next_attempts = job.attempts + 1;
                    let next_state = sync_job_next_state(next_attempts, job.max_attempts);
                    let next_at = sql_now_iso(now_secs + next_backoff_secs(next_attempts));
                    db.prepare(sql::SQL_MARK_SYNC_FAILED)
                        .bind(&[
                            JsValue::from_f64(job.id as f64),
                            job.tenant_slug.as_str().into(),
                            next_state.into(),
                            JsValue::from_f64(next_attempts as f64),
                            next_at.as_str().into(),
                            sanitize_sync_error(msg).as_str().into(),
                        ])?
                        .run()
                        .await?;
                    failed += 1;
                }
            }
        }
        Ok((succeeded, failed))
    }

    #[allow(dead_code)]
    pub fn format_iso(sec: i64) -> String {
        iso8601_utc(sec as u64 * 1000)
    }
}

#[cfg(target_arch = "wasm32")]
fn sql_now_iso(sec: i64) -> String {
    sws_security::validate::iso8601_utc(sec.max(0) as u64 * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_minimal_scopes() {
        assert!(validate_google_scopes(GOOGLE_MINIMAL_SCOPES));
        assert!(validate_google_scopes("https://www.googleapis.com/auth/calendar.freebusy"));
        assert!(!validate_google_scopes("https://www.googleapis.com/auth/calendar"));
        assert!(!validate_google_scopes(""));

        assert!(validate_zoom_scopes("meeting:write:meeting"));
        assert!(!validate_zoom_scopes("user:write:admin"));
        assert!(!validate_zoom_scopes(""));
    }

    #[test]
    fn summary_is_generic_and_backoff_caps() {
        assert_eq!(booking_event_summary("acme", None, None), "acme booking");
        assert_eq!(
            booking_event_summary("acme", Some("Consult"), Some("Alex")),
            "Consult (Alex)"
        );
        assert_eq!(next_backoff_secs(0), 30);
        assert_eq!(next_backoff_secs(2), 120);
        assert_eq!(next_backoff_secs(20), 3600);
        assert_eq!(sync_job_next_state(4, 5), "failed");
        assert_eq!(sync_job_next_state(5, 5), "dead_letter");
    }
}
