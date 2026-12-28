//! Per-variant atomic inventory tracking and availability endpoint (`#131`).
//!
//! All D1 queries are tenant-scoped (`tenant_slug = ?1`) with bound parameters.
//! Stock decrements occur atomically only on verified payment webhooks via
//! [`wasm::decrement_on_verified_payment`].

use serde::{Deserialize, Serialize};

pub const MAX_QTY_PER_LINE: i64 = 999;
pub const LOW_STOCK_THRESHOLD: i64 = 5;

/// Validate a variant SKU against `^[A-Za-z0-9_-]{1,64}$`.
#[must_use]
pub fn is_valid_sku(sku: &str) -> bool {
    let bytes = sku.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecrementLine {
    pub sku: String,
    pub qty: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DecrementOutcome {
    Applied,
    AlreadyApplied,
    InsufficientStock { sku: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailabilityItem {
    pub sku: String,
    pub track_inventory: bool,
    pub in_stock: bool,
    pub low_stock: bool,
    pub stock_qty: i64,
}

/// Validate decrement lines before executing D1 mutations.
pub fn validate_decrement_lines(lines: &[DecrementLine]) -> bool {
    !lines.is_empty()
        && lines.len() <= 50
        && lines
            .iter()
            .all(|l| is_valid_sku(&l.sku) && (1..=MAX_QTY_PER_LINE).contains(&l.qty))
}

/// Tenant-scoped bound-parameter SQL for `migrations/0008_inventory.sql`.
pub mod sql {
    pub const UPSERT_STOCK: &str = "INSERT INTO variant_inventory \
(tenant_slug, variant_sku, stock_qty, track_inventory, updated_at) \
VALUES (?1, ?2, ?3, ?4, ?5) \
ON CONFLICT (tenant_slug, variant_sku) DO UPDATE SET \
stock_qty = excluded.stock_qty, \
track_inventory = excluded.track_inventory, \
updated_at = excluded.updated_at";

    pub const GET_AVAILABILITY_ALL: &str = "SELECT variant_sku, stock_qty, track_inventory \
FROM variant_inventory WHERE tenant_slug = ?1 ORDER BY variant_sku ASC";

    pub const GET_AVAILABILITY_BY_SKU: &str = "SELECT variant_sku, stock_qty, track_inventory \
FROM variant_inventory WHERE tenant_slug = ?1 AND variant_sku = ?2";

    pub const CHECK_LEDGER_IDEMPOTENCY: &str = "SELECT id FROM inventory_ledger \
WHERE tenant_slug = ?1 AND idempotency_key = ?2 AND variant_sku = ?3";

    pub const DECREMENT_ATOMIC: &str = "UPDATE variant_inventory \
SET stock_qty = stock_qty - ?3, updated_at = ?4 \
WHERE tenant_slug = ?1 AND variant_sku = ?2 AND track_inventory = 1 AND stock_qty >= ?3 \
RETURNING stock_qty";

    pub const INCREMENT_RESTOCK: &str = "UPDATE variant_inventory \
SET stock_qty = stock_qty + ?3, updated_at = ?4 \
WHERE tenant_slug = ?1 AND variant_sku = ?2 AND track_inventory = 1 \
RETURNING stock_qty";

    pub const INSERT_LEDGER: &str = "INSERT OR IGNORE INTO inventory_ledger \
(tenant_slug, variant_sku, delta, reason, idempotency_key, created_at) \
VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
RETURNING id";

    pub const DELETE_LEDGER_BY_ID: &str = "DELETE FROM inventory_ledger \
WHERE tenant_slug = ?1 AND id = ?2";

    pub const ALL: &[(&str, &str, bool)] = &[
        ("UPSERT_STOCK", UPSERT_STOCK, true),
        ("GET_AVAILABILITY_ALL", GET_AVAILABILITY_ALL, true),
        ("GET_AVAILABILITY_BY_SKU", GET_AVAILABILITY_BY_SKU, true),
        ("CHECK_LEDGER_IDEMPOTENCY", CHECK_LEDGER_IDEMPOTENCY, true),
        ("DECREMENT_ATOMIC", DECREMENT_ATOMIC, true),
        ("INCREMENT_RESTOCK", INCREMENT_RESTOCK, true),
        ("INSERT_LEDGER", INSERT_LEDGER, true),
        ("DELETE_LEDGER_BY_ID", DELETE_LEDGER_BY_ID, true),
    ];
}

#[cfg(target_arch = "wasm32")]
pub mod wasm {
    use serde::Deserialize;
    use serde_json::json;
    use sws_assets::time::utc_text;
    use sws_security::response::error_body;
    use sws_security::worker_utils::{json_response, var};
    use worker::wasm_bindgen::JsValue;
    use worker::{Date, Env, Request, Response, Result, console_error};

    use super::{
        AvailabilityItem, DecrementLine, DecrementOutcome, LOW_STOCK_THRESHOLD, is_valid_sku, sql,
        validate_decrement_lines,
    };

    #[derive(Deserialize)]
    struct StockRow {
        variant_sku: String,
        stock_qty: f64,
        track_inventory: f64,
    }

    #[derive(Deserialize)]
    struct StockQtyRow {
        #[allow(dead_code)]
        stock_qty: f64,
    }

    #[derive(Deserialize)]
    struct LedgerIdRow {
        #[allow(dead_code)]
        id: f64,
    }

    fn tenant_slug(env: &Env) -> String {
        var(env, "TENANT_SLUG")
            .filter(|s| crate::visitor_auth::policy::is_valid_tenant_slug(s))
            .unwrap_or_else(|| crate::visitor_auth::policy::DEFAULT_TENANT_SLUG.to_string())
    }

    fn now_text() -> String {
        utc_text(Date::now().as_millis() / 1000)
    }

    /// `GET /api/catalog/availability` (optional `?sku=...`).
    pub async fn handle_availability(req: &Request, env: &Env) -> Result<Response> {
        let url = req.url()?;
        let sku = url
            .query_pairs()
            .find(|(k, _)| k == "sku")
            .map(|(_, v)| v.into_owned());
        let tenant = tenant_slug(env);
        let db = env.d1("DB")?;

        let rows: Vec<StockRow> = match sku {
            Some(ref s) => {
                if !is_valid_sku(s) {
                    return json_response(400, &error_body("invalid_sku"));
                }
                db.prepare(sql::GET_AVAILABILITY_BY_SKU)
                    .bind(&[JsValue::from_str(&tenant), JsValue::from_str(s)])?
                    .all()
                    .await?
                    .results()?
            }
            None => db
                .prepare(sql::GET_AVAILABILITY_ALL)
                .bind(&[JsValue::from_str(&tenant)])?
                .all()
                .await?
                .results()?,
        };

        let items: Vec<AvailabilityItem> = rows
            .into_iter()
            .map(|r| {
                let qty = r.stock_qty as i64;
                let tracked = r.track_inventory as i64 != 0;
                AvailabilityItem {
                    sku: r.variant_sku,
                    track_inventory: tracked,
                    in_stock: !tracked || qty > 0,
                    low_stock: tracked && qty > 0 && qty <= LOW_STOCK_THRESHOLD,
                    stock_qty: qty,
                }
            })
            .collect();

        json_response(200, &json!({ "ok": true, "items": items }))
    }

    /// Atomically decrement inventory for a verified payment webhook.
    ///
    /// Idempotent per `(tenant_slug, idempotency_key, variant_sku)`. If any
    /// line fails with insufficient stock, previously decremented lines in this
    /// call are compensated to prevent partial oversell.
    pub async fn decrement_on_verified_payment(
        env: &Env,
        tenant_slug: &str,
        idempotency_key: &str,
        lines: &[DecrementLine],
    ) -> Result<DecrementOutcome> {
        if !validate_decrement_lines(lines)
            || idempotency_key.is_empty()
            || idempotency_key.len() > 128
        {
            return Err(worker::Error::RustError("invalid inventory decrement".into()));
        }
        let db = env.d1("DB")?;
        let now = now_text();
        let mut applied: Vec<(&DecrementLine, f64)> = Vec::new();
        let mut any_new = false;

        for line in lines {
            // Claim idempotency FIRST via UNIQUE(tenant_slug, idempotency_key, variant_sku)
            // so concurrent webhook deliveries cannot both pass a check-then-decrement TOCTOU.
            let claim = db
                .prepare(sql::INSERT_LEDGER)
                .bind(&[
                    JsValue::from_str(tenant_slug),
                    JsValue::from_str(&line.sku),
                    JsValue::from_f64(-(line.qty as f64)),
                    JsValue::from_str("payment_verified"),
                    JsValue::from_str(idempotency_key),
                    JsValue::from_str(&now),
                ])?
                .first::<LedgerIdRow>(None)
                .await?;
            let Some(ledger_row) = claim else {
                // Already claimed by a concurrent or replayed webhook.
                continue;
            };

            let updated = db
                .prepare(sql::DECREMENT_ATOMIC)
                .bind(&[
                    JsValue::from_str(tenant_slug),
                    JsValue::from_str(&line.sku),
                    JsValue::from_f64(line.qty as f64),
                    JsValue::from_str(&now),
                ])?
                .first::<StockQtyRow>(None)
                .await?;

            if updated.is_none() {
                // Release this line's claimed ledger row.
                if let Err(e) = db
                    .prepare(sql::DELETE_LEDGER_BY_ID)
                    .bind(&[
                        JsValue::from_str(tenant_slug),
                        JsValue::from_f64(ledger_row.id),
                    ])?
                    .run()
                    .await
                {
                    console_error!("inventory ledger rollback failed: {e}");
                }
                // Compensate earlier lines and remove their ledger claims.
                for (prev, prev_ledger_id) in applied.drain(..) {
                    let _ = db
                        .prepare(sql::INCREMENT_RESTOCK)
                        .bind(&[
                            JsValue::from_str(tenant_slug),
                            JsValue::from_str(&prev.sku),
                            JsValue::from_f64(prev.qty as f64),
                            JsValue::from_str(&now),
                        ])?
                        .run()
                        .await;
                    let _ = db
                        .prepare(sql::DELETE_LEDGER_BY_ID)
                        .bind(&[
                            JsValue::from_str(tenant_slug),
                            JsValue::from_f64(prev_ledger_id),
                        ])?
                        .run()
                        .await;
                }
                return Ok(DecrementOutcome::InsufficientStock {
                    sku: line.sku.clone(),
                });
            }

            applied.push((line, ledger_row.id));
            any_new = true;
        }

        if any_new {
            Ok(DecrementOutcome::Applied)
        } else {
            Ok(DecrementOutcome::AlreadyApplied)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sku_and_line_validation() {
        assert!(is_valid_sku("COFFEE-DARK-12OZ"));
        assert!(is_valid_sku("sku_01"));
        assert!(!is_valid_sku(""));
        assert!(!is_valid_sku("bad sku"));
        assert!(!is_valid_sku("a/b"));
        assert!(!is_valid_sku(&"X".repeat(65)));

        assert!(validate_decrement_lines(&[DecrementLine {
            sku: "SKU-1".into(),
            qty: 2,
        }]));
        assert!(!validate_decrement_lines(&[]));
        assert!(!validate_decrement_lines(&[DecrementLine {
            sku: "SKU-1".into(),
            qty: 0,
        }]));
    }

    #[test]
    fn all_sql_statements_are_tenant_scoped() {
        for (name, stmt, tenant) in sql::ALL {
            assert!(*tenant, "{name} must be tenant-scoped");
            assert!(
                stmt.contains("tenant_slug") && stmt.contains("?1"),
                "{name} must bind tenant_slug as ?1"
            );
        }
    }
}
