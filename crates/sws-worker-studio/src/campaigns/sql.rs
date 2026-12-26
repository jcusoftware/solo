//! Bound-parameter SQL for BYO email campaigns & automations (`migrations/0015_email_campaigns.sql`).

pub const PROVIDER_UPSERT: &str = "INSERT INTO email_provider_settings \
(workspace_id, site_id, provider_kind, from_email, from_name, reply_to, api_base_url, rate_limit_per_min, enabled, updated_by, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
ON CONFLICT(workspace_id, site_id) DO UPDATE SET \
provider_kind = excluded.provider_kind, \
from_email = excluded.from_email, \
from_name = excluded.from_name, \
reply_to = excluded.reply_to, \
api_base_url = excluded.api_base_url, \
rate_limit_per_min = excluded.rate_limit_per_min, \
enabled = excluded.enabled, \
updated_by = excluded.updated_by, \
updated_at = excluded.updated_at";

pub const PROVIDER_GET: &str = "SELECT workspace_id, site_id, provider_kind, from_email, \
from_name, reply_to, api_base_url, rate_limit_per_min, enabled, updated_by, updated_at \
FROM email_provider_settings WHERE workspace_id = ?1 AND site_id = ?2";

pub const CAMPAIGN_INSERT: &str = "INSERT INTO email_campaigns \
(id, workspace_id, site_id, name, subject, body_html, body_text, segment_tag, status, scheduled_at, created_by, created_at, updated_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)";

pub const CAMPAIGN_LIST: &str = "SELECT id, workspace_id, site_id, name, subject, segment_tag, \
status, scheduled_at, created_by, created_at, updated_at \
FROM email_campaigns WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY updated_at DESC, id DESC LIMIT ?3";

pub const CAMPAIGN_GET: &str = "SELECT id, workspace_id, site_id, name, subject, body_html, \
body_text, segment_tag, status, scheduled_at, created_by, created_at, updated_at \
FROM email_campaigns WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const CAMPAIGN_UPDATE: &str = "UPDATE email_campaigns \
SET name = ?4, subject = ?5, body_html = ?6, body_text = ?7, segment_tag = ?8, status = ?9, scheduled_at = ?10, updated_at = ?11 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const CAMPAIGN_SET_STATUS: &str = "UPDATE email_campaigns \
SET status = ?4, updated_at = ?5 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const CAMPAIGN_DELETE: &str = "DELETE FROM email_campaigns \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

/// Enqueue eligible subscribed, non-suppressed contacts for a campaign (idempotent on `(workspace_id, campaign_id, contact_id)`).
pub const CAMPAIGN_ENQUEUE_ELIGIBLE: &str = "INSERT OR IGNORE INTO email_send_queue \
(id, workspace_id, site_id, campaign_id, automation_id, contact_id, recipient_email, status, attempt_count, next_attempt_at, created_at, updated_at) \
SELECT lower(hex(randomblob(16))), c.workspace_id, c.site_id, ?3, NULL, c.id, c.email_normalized, 'pending', 0, ?5, ?5, ?5 \
FROM site_contacts c \
WHERE c.workspace_id = ?1 AND c.site_id = ?2 \
  AND c.marketing_status = 'subscribed' \
  AND NOT EXISTS ( \
      SELECT 1 FROM email_suppressions s \
      WHERE s.workspace_id = c.workspace_id AND s.site_id = c.site_id AND s.email_normalized = c.email_normalized \
  ) \
  AND (?4 IS NULL OR EXISTS ( \
      SELECT 1 FROM site_contact_tags t \
      WHERE t.workspace_id = c.workspace_id AND t.site_id = c.site_id AND t.contact_id = c.id AND t.tag = ?4 \
  ))";

pub const AUTOMATION_INSERT: &str = "INSERT INTO email_automations \
(id, workspace_id, site_id, trigger_event, delay_minutes, subject, body_html, body_text, enabled, created_at, updated_at) \
VALUES (?2, ?1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)";

pub const AUTOMATION_LIST: &str = "SELECT id, workspace_id, site_id, trigger_event, delay_minutes, \
subject, enabled, created_at, updated_at \
FROM email_automations WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC, id DESC LIMIT ?3";

pub const AUTOMATION_GET: &str = "SELECT id, workspace_id, site_id, trigger_event, delay_minutes, \
subject, body_html, body_text, enabled, created_at, updated_at \
FROM email_automations WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const AUTOMATION_UPDATE: &str = "UPDATE email_automations \
SET trigger_event = ?4, delay_minutes = ?5, subject = ?6, body_html = ?7, body_text = ?8, enabled = ?9, updated_at = ?10 \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const AUTOMATION_DELETE: &str = "DELETE FROM email_automations \
WHERE workspace_id = ?1 AND site_id = ?2 AND id = ?3";

pub const QUEUE_ENQUEUE_AUTOMATION: &str = "INSERT INTO email_send_queue \
(id, workspace_id, site_id, campaign_id, automation_id, contact_id, recipient_email, status, attempt_count, next_attempt_at, created_at, updated_at) \
SELECT ?2, c.workspace_id, c.site_id, NULL, ?4, c.id, c.email_normalized, 'pending', 0, ?5, ?6, ?6 \
FROM site_contacts c \
WHERE c.workspace_id = ?1 AND c.site_id = ?3 AND c.id = ?7 \
  AND c.marketing_status = 'subscribed' \
  AND NOT EXISTS ( \
      SELECT 1 FROM email_suppressions s \
      WHERE s.workspace_id = c.workspace_id AND s.site_id = c.site_id AND s.email_normalized = c.email_normalized \
  )";

pub const QUEUE_DUE: &str = "SELECT q.id, q.workspace_id, q.site_id, q.campaign_id, q.automation_id, \
q.contact_id, q.recipient_email, q.attempt_count, \
COALESCE(camp.subject, auto.subject) AS subject, \
COALESCE(camp.body_html, auto.body_html) AS body_html, \
COALESCE(camp.body_text, auto.body_text) AS body_text, \
p.provider_kind, p.from_email, p.from_name, p.reply_to, p.api_base_url, p.rate_limit_per_min, p.enabled AS provider_enabled, \
c.marketing_status, \
EXISTS(SELECT 1 FROM email_suppressions s WHERE s.workspace_id = q.workspace_id AND s.site_id = q.site_id AND s.email_normalized = q.recipient_email) AS is_suppressed \
FROM email_send_queue q \
JOIN email_provider_settings p ON p.workspace_id = q.workspace_id AND p.site_id = q.site_id \
JOIN site_contacts c ON c.workspace_id = q.workspace_id AND c.site_id = q.site_id AND c.id = q.contact_id \
LEFT JOIN email_campaigns camp ON camp.id = q.campaign_id AND camp.workspace_id = q.workspace_id \
LEFT JOIN email_automations auto ON auto.id = q.automation_id AND auto.workspace_id = q.workspace_id \
WHERE q.status IN ('pending', 'failed') AND q.next_attempt_at <= ?1 \
ORDER BY q.next_attempt_at ASC, q.id ASC LIMIT ?2";

pub const QUEUE_COUNT_SENT_SINCE: &str = "SELECT COUNT(*) AS cnt FROM email_send_queue \
WHERE workspace_id = ?1 AND site_id = ?2 AND status = 'sent' AND updated_at >= ?3";

pub const QUEUE_MARK_SENT: &str = "UPDATE email_send_queue \
SET status = 'sent', attempt_count = ?3, provider_message_id = ?4, last_error = NULL, updated_at = ?5 \
WHERE workspace_id = ?1 AND id = ?2 AND status IN ('pending', 'failed')";

pub const QUEUE_MARK_SUPPRESSED: &str = "UPDATE email_send_queue \
SET status = 'suppressed', last_error = ?3, updated_at = ?4 \
WHERE workspace_id = ?1 AND id = ?2 AND status IN ('pending', 'failed')";

pub const QUEUE_MARK_RETRY_OR_DEAD: &str = "UPDATE email_send_queue \
SET status = ?3, attempt_count = ?4, next_attempt_at = ?5, last_error = ?6, updated_at = ?7 \
WHERE workspace_id = ?1 AND id = ?2 AND status IN ('pending', 'failed')";

pub const SUPPRESSION_UPSERT: &str = "INSERT INTO email_suppressions \
(workspace_id, site_id, email_normalized, reason, source, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
ON CONFLICT(workspace_id, site_id, email_normalized) DO UPDATE SET \
reason = excluded.reason, source = excluded.source, created_at = excluded.created_at";

pub const SUPPRESSION_LIST: &str = "SELECT email_normalized, reason, source, created_at \
FROM email_suppressions WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY created_at DESC, email_normalized ASC LIMIT ?3";

pub const SUPPRESSION_CHECK: &str = "SELECT reason, source, created_at \
FROM email_suppressions WHERE workspace_id = ?1 AND site_id = ?2 AND email_normalized = ?3";

pub const CONTACT_MARK_UNSUBSCRIBED_OR_BOUNCED: &str = "UPDATE site_contacts \
SET marketing_status = ?4, updated_at = ?5 \
WHERE workspace_id = ?1 AND site_id = ?2 AND email_normalized = ?3";

pub const EMAIL_EVENT_INSERT: &str = "INSERT INTO email_events \
(workspace_id, site_id, event_type, email_normalized, campaign_id, automation_id, details_json, at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";

pub const EMAIL_EVENT_LIST: &str = "SELECT id, event_type, email_normalized, campaign_id, automation_id, details_json, at \
FROM email_events WHERE workspace_id = ?1 AND site_id = ?2 \
ORDER BY id DESC LIMIT ?3";

pub const ALL: &[(&str, &str, bool)] = &[
    ("PROVIDER_UPSERT", PROVIDER_UPSERT, true),
    ("PROVIDER_GET", PROVIDER_GET, true),
    ("CAMPAIGN_INSERT", CAMPAIGN_INSERT, true),
    ("CAMPAIGN_LIST", CAMPAIGN_LIST, true),
    ("CAMPAIGN_GET", CAMPAIGN_GET, true),
    ("CAMPAIGN_UPDATE", CAMPAIGN_UPDATE, true),
    ("CAMPAIGN_SET_STATUS", CAMPAIGN_SET_STATUS, true),
    ("CAMPAIGN_DELETE", CAMPAIGN_DELETE, true),
    ("CAMPAIGN_ENQUEUE_ELIGIBLE", CAMPAIGN_ENQUEUE_ELIGIBLE, true),
    ("AUTOMATION_INSERT", AUTOMATION_INSERT, true),
    ("AUTOMATION_LIST", AUTOMATION_LIST, true),
    ("AUTOMATION_GET", AUTOMATION_GET, true),
    ("AUTOMATION_UPDATE", AUTOMATION_UPDATE, true),
    ("AUTOMATION_DELETE", AUTOMATION_DELETE, true),
    ("QUEUE_ENQUEUE_AUTOMATION", QUEUE_ENQUEUE_AUTOMATION, true),
    ("QUEUE_DUE", QUEUE_DUE, false),
    ("QUEUE_COUNT_SENT_SINCE", QUEUE_COUNT_SENT_SINCE, true),
    ("QUEUE_MARK_SENT", QUEUE_MARK_SENT, true),
    ("QUEUE_MARK_SUPPRESSED", QUEUE_MARK_SUPPRESSED, true),
    ("QUEUE_MARK_RETRY_OR_DEAD", QUEUE_MARK_RETRY_OR_DEAD, true),
    ("SUPPRESSION_UPSERT", SUPPRESSION_UPSERT, true),
    ("SUPPRESSION_LIST", SUPPRESSION_LIST, true),
    ("SUPPRESSION_CHECK", SUPPRESSION_CHECK, true),
    (
        "CONTACT_MARK_UNSUBSCRIBED_OR_BOUNCED",
        CONTACT_MARK_UNSUBSCRIBED_OR_BOUNCED,
        true,
    ),
    ("EMAIL_EVENT_INSERT", EMAIL_EVENT_INSERT, true),
    ("EMAIL_EVENT_LIST", EMAIL_EVENT_LIST, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_scoped_statements_bind_workspace_as_first_param() {
        for (name, sql, tenant) in ALL {
            assert!(sql.contains("?1"), "{name} must bind ?1");
            if *tenant {
                assert!(
                    sql.contains("workspace_id"),
                    "{name} is tenant-scoped and must reference workspace_id"
                );
            }
        }
    }
}
