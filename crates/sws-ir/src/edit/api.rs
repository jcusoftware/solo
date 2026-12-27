//! String-in/string-out entry points shared by the CLI and the Wasm bridge.
//!
//! No file or network I/O happens here: callers read the inputs and decide
//! where (and whether) to write the returned document.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::command::{CommandBatch, CommandError, ErrorCode, Transaction};
use super::ids::{UpgradeReport, assign_stable_ids};
use super::lossless::{lossy_error, lossy_paths, lossy_value_paths, source_issues};
use super::reducer::{apply_batch, apply_undo};
use crate::types::SiteDocument;

/// Options for the JSON entry points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditOptions {
    /// Proceed even when saving would drop unsupported fields; the dropped
    /// paths are then reported in the output instead of failing.
    pub allow_lossy: bool,
}

/// Output of [`apply_batch_json`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditOutput {
    /// Canonical document JSON (pretty, trailing newline).
    pub document: String,
    pub transaction: Transaction,
    /// Fields dropped on save (only non-empty with `allow_lossy`).
    pub dropped_paths: Vec<String>,
}

/// Output of [`upgrade_json`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpgradeOutput {
    pub document: String,
    pub report: UpgradeReport,
    pub dropped_paths: Vec<String>,
}

/// Canonical on-disk form of a document: pretty JSON with a trailing newline.
#[must_use]
pub fn canonical_json(doc: &SiteDocument) -> String {
    let mut text = crate::json_util::pretty_print_compact_json(
        &serde_json::to_string(doc).unwrap_or_default(),
    );
    text.push('\n');
    text
}

fn parse_source(ir_json: &str) -> Result<(Value, SiteDocument), CommandError> {
    let raw: Value = serde_json::from_str(ir_json)
        .map_err(|e| CommandError::new(ErrorCode::InvalidJson, format!("invalid IR JSON: {e}")))?;
    let doc: SiteDocument = serde_json::from_str(ir_json).map_err(|e| {
        CommandError::new(
            ErrorCode::InvalidJson,
            format!("invalid SiteDocument JSON: {e}"),
        )
    })?;
    Ok((raw, doc))
}

fn lossless_gate(
    text: &str,
    raw: &Value,
    doc: &SiteDocument,
    options: EditOptions,
) -> Result<Vec<String>, CommandError> {
    let mut paths = lossy_paths(raw, doc);
    paths.extend(source_issues(text));
    if options.allow_lossy {
        Ok(paths)
    } else {
        lossy_error(paths).map(|()| Vec::new())
    }
}

/// Parse the batch JSON. Strict at every depth: unknown fields anywhere,
/// including inside embedded `Node`/`Page`/style-rule payloads, duplicate
/// keys and numbers that would lose precision are rejected (`invalid_json`
/// listing the paths) instead of being silently dropped.
pub fn parse_batch(batch_json: &str) -> Result<CommandBatch, CommandError> {
    let invalid = |e: serde_json::Error| {
        CommandError::new(
            ErrorCode::InvalidJson,
            format!("invalid command batch: {e}"),
        )
    };
    let raw: Value = serde_json::from_str(batch_json).map_err(invalid)?;
    let batch: CommandBatch = serde_json::from_str(batch_json).map_err(invalid)?;
    let output = crate::json_util::to_value_via_str(&batch).map_err(invalid)?;
    let mut paths = lossy_value_paths(&raw, &output, &|candidate| {
        crate::json_util::from_value_via_str::<CommandBatch>(candidate)
            .ok()
            .and_then(|b| crate::json_util::to_value_via_str(&b).ok())
    });
    paths.extend(source_issues(batch_json));
    if paths.is_empty() {
        return Ok(batch);
    }
    Err(CommandError::new(
        ErrorCode::InvalidJson,
        format!(
            "invalid command batch: {} unknown, duplicate or imprecise field(s)",
            paths.len()
        ),
    )
    .with_paths(paths))
}

/// Parse a recorded transaction JSON (the `transaction` of an [`EditOutput`] or
/// the file `solo edit apply --transaction` writes) with the same strictness as
/// [`parse_batch`].
pub fn parse_transaction(transaction_json: &str) -> Result<Transaction, CommandError> {
    let invalid = |e: serde_json::Error| {
        CommandError::new(ErrorCode::InvalidJson, format!("invalid transaction: {e}"))
    };
    let raw: Value = serde_json::from_str(transaction_json).map_err(invalid)?;
    let tx: Transaction = serde_json::from_str(transaction_json).map_err(invalid)?;
    let output = crate::json_util::to_value_via_str(&tx).map_err(invalid)?;
    let mut paths = lossy_value_paths(&raw, &output, &|candidate| {
        crate::json_util::from_value_via_str::<Transaction>(candidate)
            .ok()
            .and_then(|t| crate::json_util::to_value_via_str(&t).ok())
    });
    paths.extend(source_issues(transaction_json));
    if paths.is_empty() {
        return Ok(tx);
    }
    Err(CommandError::new(
        ErrorCode::InvalidJson,
        format!(
            "invalid transaction: {} unknown, duplicate or imprecise field(s)",
            paths.len()
        ),
    )
    .with_paths(paths))
}

/// Parse a `SiteDocument` from IR JSON and enforce the lossless gate.
///
/// Reused by both the string-in/string-out entry points and the stateful
/// browser Wasm editing session.
pub fn parse_and_validate_lossless(
    ir_json: &str,
    options: EditOptions,
) -> Result<(SiteDocument, Vec<String>), CommandError> {
    let (raw, doc) = parse_source(ir_json)?;
    let dropped_paths = lossless_gate(ir_json, &raw, &doc, options)?;
    Ok((doc, dropped_paths))
}

/// Serialize `doc` canonically and prove the text parses again as a
/// `SiteDocument` (the `serde_json` recursion limit is the usual reason it
/// would not). Never returns text that cannot be reopened.
pub fn checked_output(doc: &SiteDocument) -> Result<String, CommandError> {
    let text = canonical_json(doc);
    match serde_json::from_str::<SiteDocument>(&text) {
        Ok(back) if back == *doc => Ok(text),
        Ok(_) => Err(CommandError::new(
            ErrorCode::InvalidDocument,
            "saved document does not round-trip; refusing to write it",
        )),
        Err(e) => Err(CommandError::new(
            ErrorCode::InvalidDocument,
            format!("saved document could not be parsed again ({e}); refusing to write it"),
        )),
    }
}

/// Parse a document, refuse lossy sources, apply one batch atomically and
/// return the canonical document plus the transaction.
pub fn apply_batch_json(
    ir_json: &str,
    batch_json: &str,
    options: EditOptions,
) -> Result<EditOutput, CommandError> {
    let batch = parse_batch(batch_json)?;
    let (raw, doc) = parse_source(ir_json)?;
    let dropped_paths = lossless_gate(ir_json, &raw, &doc, options)?;
    let (next, transaction) = apply_batch(&doc, &batch)?;
    Ok(EditOutput {
        document: checked_output(&next)?,
        transaction,
        dropped_paths,
    })
}

/// Parse a document, refuse lossy sources and run the explicit stable-ID upgrade.
pub fn upgrade_json(ir_json: &str, options: EditOptions) -> Result<UpgradeOutput, CommandError> {
    let (raw, doc) = parse_source(ir_json)?;
    let dropped_paths = lossless_gate(ir_json, &raw, &doc, options)?;
    let (next, report) = assign_stable_ids(&doc)?;
    Ok(UpgradeOutput {
        document: checked_output(&next)?,
        report,
        dropped_paths,
    })
}

/// Undo a recorded transaction (restore mode, see [`apply_undo`]) against the
/// document it produced. Same document gate and output shape as
/// [`apply_batch_json`]; `transaction` of the output is the undo step.
pub fn apply_undo_json(
    ir_json: &str,
    transaction_json: &str,
    options: EditOptions,
) -> Result<EditOutput, CommandError> {
    let tx = parse_transaction(transaction_json)?;
    let (raw, doc) = parse_source(ir_json)?;
    let dropped_paths = lossless_gate(ir_json, &raw, &doc, options)?;
    let (next, transaction) = apply_undo(&doc, &tx)?;
    Ok(EditOutput {
        document: checked_output(&next)?,
        transaction,
        dropped_paths,
    })
}
