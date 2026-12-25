//! Stateful, Rust-owned opaque editing session for browser and Worker hosts (#70).
//!
//! Canonical IR, command reduction, undo/redo history, projections, preview
//! deltas, and validation live exclusively in Rust (`sws_ir::edit::History` and
//! `sws_compiler::preview`). JavaScript holds only an opaque handle and decodes
//! single JSON result payloads on demand.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sws_compiler::preview::{
    PreviewDelta, PreviewDeltaKind, PreviewSessionCache, TokenOverrides, apply_token_overrides,
    compute_preview_delta, emit_token_css, render_preview_page,
};
use sws_compiler::{
    CompileOptions, CompilerDiagnostic, ContrastCheckResult, DiagnosticLevel,
    check_site_diagnostics, check_token_diagnostics, evaluate_contrast_pairs,
};
use sws_ir::edit::ids::child_lists;
use sws_ir::edit::{
    COMMAND_BATCH_VERSION, Command, CommandBatch, ContainerRef, EditOptions, History, Transaction,
    checked_output, parse_and_validate_lossless, parse_batch,
};
use sws_ir::{
    CollectionDef, DesignTokens, FormSchema, MAX_FORM_BODY_BYTES, MAX_FORM_FIELD_CHARS,
    MAX_FORM_FIELDS, Node, Page, PageOpenGraph, RoutePattern, SeoMeta, SiteDocument, validate_ir,
};
use sws_plugin::{PluginDiagnostic, PluginRegistry};

#[derive(Debug, Serialize)]
struct HistorySummary {
    can_undo: bool,
    can_redo: bool,
    undo_depth: usize,
    redo_depth: usize,
}

#[derive(Debug, Serialize)]
struct StateSummaryOutput {
    revision: u64,
    slug: String,
    name: String,
    locale: String,
    base_url: String,
    active_page_id: String,
    selected_uid: Option<String>,
    history: HistorySummary,
    page_count: usize,
    has_ephemeral_tokens: bool,
}

#[derive(Debug, Serialize)]
struct PageSummary {
    id: String,
    title: String,
    route: RoutePattern,
    is_not_found: bool,
    node_count: usize,
}

#[derive(Debug, Serialize)]
struct OutlineNode {
    uid: String,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    classes: Vec<String>,
    label: String,
    child_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<OutlineNode>,
}

#[derive(Debug, Serialize)]
struct OutlineOutput {
    pages: Vec<PageSummary>,
    active_page_id: String,
    nodes: Vec<OutlineNode>,
}

#[derive(Debug, Serialize)]
struct SelectionDetail {
    uid: String,
    page_id: Option<String>,
    component: Option<String>,
    parent_uid: Option<String>,
    container: Option<ContainerRef>,
    index: usize,
    sibling_count: usize,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    classes: Vec<String>,
    style_refs: Vec<String>,
    attrs: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

#[derive(Debug, Serialize)]
struct SelectionOutput {
    selected_uid: Option<String>,
    node: Option<SelectionDetail>,
}

#[derive(Debug, Serialize)]
struct TokensOutput {
    tokens: DesignTokens,
    contrast: Vec<ContrastCheckResult>,
    diagnostics: Vec<CompilerDiagnostic>,
    has_ephemeral_tokens: bool,
}

#[derive(Debug, Serialize)]
struct SerializableIrError {
    path: String,
    message: String,
}

#[derive(Debug, Serialize)]
struct DiagnosticsOutput {
    valid: bool,
    ir_errors: Vec<SerializableIrError>,
    diagnostics: Vec<CompilerDiagnostic>,
    plugin_diagnostics: Vec<PluginDiagnostic>,
    contrast: Vec<ContrastCheckResult>,
}

#[derive(Debug, Serialize)]
struct DispatchOutput {
    revision: u64,
    transaction: Transaction,
    history: HistorySummary,
    preview_delta: PreviewDelta,
    diagnostics: Vec<CompilerDiagnostic>,
    plugin_diagnostics: Vec<PluginDiagnostic>,
    contrast: Vec<ContrastCheckResult>,
}

#[derive(Debug, Serialize)]
struct StepOutput {
    changed: bool,
    revision: u64,
    transaction: Option<Transaction>,
    history: HistorySummary,
    preview_delta: Option<PreviewDelta>,
    diagnostics: Vec<CompilerDiagnostic>,
    plugin_diagnostics: Vec<PluginDiagnostic>,
    contrast: Vec<ContrastCheckResult>,
}

#[derive(Debug, Serialize)]
struct TokenPreviewOutput {
    token_css: String,
    diagnostics: Vec<CompilerDiagnostic>,
    contrast: Vec<ContrastCheckResult>,
    undo_depth: usize,
    revision: u64,
}

#[derive(Debug, Serialize)]
struct CompileProductionOutput {
    files: BTreeMap<String, String>,
    diagnostics: Vec<CompilerDiagnostic>,
    index_html_bytes: usize,
    styles_css_bytes: usize,
}

#[derive(Debug, Serialize)]
struct NavLinkSummary {
    uid: String,
    text_uid: Option<String>,
    label: String,
    href: String,
    container_uid: String,
}

#[derive(Debug, Serialize)]
struct PageSeoSummary {
    id: String,
    title: String,
    route: RoutePattern,
    description: Option<String>,
    canonical: Option<String>,
    noindex: bool,
    is_not_found: bool,
    open_graph: Option<PageOpenGraph>,
    header_uid: Option<String>,
    nav_uid: Option<String>,
    nav_links: Vec<NavLinkSummary>,
}

#[derive(Debug, Serialize)]
struct SeoProjectionOutput {
    seo: SeoMeta,
    pages: Vec<PageSeoSummary>,
}

#[derive(Debug, Serialize)]
struct FormBlockPlacement {
    page_id: String,
    uid: String,
    form_id: String,
}

#[derive(Debug, Serialize)]
struct FormsProjectionOutput {
    forms: BTreeMap<String, FormSchema>,
    placements: Vec<FormBlockPlacement>,
    max_fields: usize,
    max_body_bytes: usize,
    max_field_chars: usize,
}

#[derive(Debug, Serialize)]
struct CollectionsProjectionOutput {
    collections: Vec<CollectionDef>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CommitTokenPreviewOptions {
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    coalesce_key: Option<String>,
}

/// Pure, host-testable core of `WasmEditingSession`.
pub struct EditingSessionCore {
    history: History,
    active_page_id: String,
    selected_uid: Option<String>,
    revision: u64,
    ephemeral_tokens: Option<TokenOverrides>,
    preview_cache: PreviewSessionCache,
    registry: PluginRegistry,
}

fn default_registry() -> Result<PluginRegistry, String> {
    #[allow(unused_mut)]
    let mut registry = PluginRegistry::new();
    #[cfg(feature = "pack-hospitality")]
    registry
        .register(Box::new(sws_pack_hospitality::compiler::HospitalityPlugin))
        .map_err(|e| format!("plugin_init: {e}"))?;
    Ok(registry)
}

impl EditingSessionCore {
    /// Parse `ir_json` once, run the lossless and editability gates, and
    /// initialize an opaque Rust editing session.
    pub fn open(ir_json: &str) -> Result<Self, String> {
        let (doc, _dropped) =
            parse_and_validate_lossless(ir_json, EditOptions::default()).map_err(|e| e.to_string())?;
        let active_page_id = doc
            .pages
            .first()
            .map(|p| p.id.clone())
            .ok_or_else(|| "invalid_document: document has no pages".to_string())?;
        let history = History::new(doc).map_err(|e| e.to_string())?;
        let registry = default_registry()?;
        Ok(Self {
            history,
            active_page_id,
            selected_uid: None,
            revision: 0,
            ephemeral_tokens: None,
            preview_cache: PreviewSessionCache::default(),
            registry,
        })
    }

    fn doc(&self) -> &SiteDocument {
        self.history.document()
    }

    /// Return a cloned working document with registered pack IR transforms
    /// applied (so live preview and production compile reflect pack `doc.data`
    /// edits without mutating undo/redo snapshots).
    fn effective_doc(&self) -> Result<SiteDocument, String> {
        let mut doc = self.doc().clone();
        if !self.registry.list().is_empty() {
            self.registry
                .apply_transforms(&mut doc)
                .map_err(|e| format!("plugin_transform: {e}"))?;
        }
        Ok(doc)
    }

    /// Serializable capability descriptors for all statically linked packs.
    pub fn pack_descriptors_json(&self) -> Result<String, String> {
        serialize(&self.registry.descriptors())
    }

    /// Current `doc.data` map edited by pack/schema-driven inspector fields.
    pub fn get_data_json(&self) -> Result<String, String> {
        serialize(&self.doc().data)
    }

    fn history_summary(&self) -> HistorySummary {
        HistorySummary {
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            undo_depth: self.history.undo_depth(),
            redo_depth: self.history.redo_depth(),
        }
    }

    fn effective_tokens(&self) -> DesignTokens {
        match &self.ephemeral_tokens {
            Some(overrides) => apply_token_overrides(&self.doc().tokens, overrides),
            None => self.doc().tokens.clone(),
        }
    }

    /// Summary projection of session metadata, selection, and undo/redo state.
    pub fn state_summary_json(&self) -> Result<String, String> {
        let doc = self.doc();
        let out = StateSummaryOutput {
            revision: self.revision,
            slug: doc.slug.clone(),
            name: doc.name.clone(),
            locale: doc.locale.clone(),
            base_url: doc.base_url.clone(),
            active_page_id: self.active_page_id.clone(),
            selected_uid: self.selected_uid.clone(),
            history: self.history_summary(),
            page_count: doc.pages.len(),
            has_ephemeral_tokens: self.ephemeral_tokens.is_some(),
        };
        serialize(&out)
    }

    /// Outline projection for the page/layer tree (without cloning canonical IR).
    pub fn outline_json(&self, page_id: Option<&str>) -> Result<String, String> {
        let doc = self.doc();
        let target_id = page_id.unwrap_or(&self.active_page_id);
        let page = find_page(doc, target_id)?;
        let pages = doc
            .pages
            .iter()
            .map(|p| PageSummary {
                id: p.id.clone(),
                title: p.title.clone(),
                route: p.route.clone(),
                is_not_found: p.is_not_found,
                node_count: count_nodes(&p.body),
            })
            .collect();
        let nodes = page.body.iter().map(build_outline_node).collect();
        serialize(&OutlineOutput {
            pages,
            active_page_id: page.id.clone(),
            nodes,
        })
    }

    /// Select `uid` (if provided) and return the selected node's inspector projection.
    pub fn selection_json(&mut self, uid: Option<&str>) -> Result<String, String> {
        if let Some(target_uid) = uid {
            let detail = find_selection_detail(self.doc(), target_uid).ok_or_else(|| {
                format!("not_found: node '{target_uid}' not found")
            })?;
            if let Some(pid) = &detail.page_id {
                self.active_page_id = pid.clone();
            }
            self.selected_uid = Some(target_uid.to_string());
            return serialize(&SelectionOutput {
                selected_uid: self.selected_uid.clone(),
                node: Some(detail),
            });
        }
        let node = self
            .selected_uid
            .as_deref()
            .and_then(|u| find_selection_detail(self.doc(), u));
        if node.is_none() {
            self.selected_uid = None;
        }
        serialize(&SelectionOutput {
            selected_uid: self.selected_uid.clone(),
            node,
        })
    }

    /// Clear the current node selection.
    pub fn clear_selection_json(&mut self) -> Result<String, String> {
        self.selected_uid = None;
        serialize(&SelectionOutput {
            selected_uid: None,
            node: None,
        })
    }

    /// Current design tokens (including ephemeral scrub overrides if active)
    /// plus evaluated contrast ratios and token diagnostics.
    pub fn tokens_json(&self) -> Result<String, String> {
        let tokens = self.effective_tokens();
        let contrast = evaluate_contrast_pairs(&tokens);
        let diagnostics = check_token_diagnostics(&tokens);
        serialize(&TokensOutput {
            tokens,
            contrast,
            diagnostics,
            has_ephemeral_tokens: self.ephemeral_tokens.is_some(),
        })
    }

    /// Return committed `SiteDocument::media` map plus `#63` bounds summary (`#99`).
    pub fn media_json(&self) -> Result<String, String> {
        let doc = self.doc();
        let total_bytes: u64 = doc.media.values().map(|a| a.bytes).sum();
        serialize(&serde_json::json!({
            "media": &doc.media,
            "total_bytes": total_bytes,
            "max_asset_bytes": 1_048_576u64,
            "max_site_bytes": 52_428_800u64,
        }))
    }

    /// Return site-wide SEO/robots/redirects plus per-page SEO and `<nav>` link summary (`#100`, `#101`, `#102`).
    pub fn seo_json(&self) -> Result<String, String> {
        let doc = self.doc();
        let pages = doc
            .pages
            .iter()
            .map(|p| {
                let (header_uid, nav_uid, nav_links) = extract_page_nav_summary(&p.body);
                PageSeoSummary {
                    id: p.id.clone(),
                    title: p.title.clone(),
                    route: p.route.clone(),
                    description: p.description.clone(),
                    canonical: p.canonical.clone(),
                    noindex: p.noindex,
                    is_not_found: p.is_not_found,
                    open_graph: p.open_graph.clone(),
                    header_uid,
                    nav_uid,
                    nav_links,
                }
            })
            .collect();
        serialize(&SeoProjectionOutput {
            seo: doc.seo.clone(),
            pages,
        })
    }

    /// Return `SiteDocument::forms` plus placed `<form data-form-id="...">` blocks and caps (#103).
    pub fn forms_json(&self) -> Result<String, String> {
        let doc = self.doc();
        let mut placements = Vec::new();
        for page in &doc.pages {
            collect_form_placements(&page.id, &page.body, &mut placements);
        }
        serialize(&FormsProjectionOutput {
            forms: doc.forms.clone(),
            placements,
            max_fields: MAX_FORM_FIELDS,
            max_body_bytes: MAX_FORM_BODY_BYTES,
            max_field_chars: MAX_FORM_FIELD_CHARS,
        })
    }

    /// Return `SiteDocument::collections` (#106).
    pub fn collections_json(&self) -> Result<String, String> {
        serialize(&CollectionsProjectionOutput {
            collections: self.doc().collections.clone(),
        })
    }

    /// Full IR + WCAG 2.2 AA + pack diagnostics and contrast results for the committed document.
    pub fn diagnostics_json(&self) -> Result<String, String> {
        let doc = self.effective_doc()?;
        let ir_errors: Vec<SerializableIrError> = validate_ir(&doc)
            .into_iter()
            .map(|e| SerializableIrError {
                path: e.path,
                message: e.message,
            })
            .collect();
        let diagnostics = check_site_diagnostics(
            &doc,
            None,
            Some(&self.registry),
            &CompileOptions::default(),
        );
        let plugin_diagnostics = self.registry.collect_diagnostics(&doc, None);
        let contrast = evaluate_contrast_pairs(&doc.tokens);
        let has_error = diagnostics
            .iter()
            .any(|d| matches!(d.level, DiagnosticLevel::Error));
        serialize(&DiagnosticsOutput {
            valid: ir_errors.is_empty() && !has_error,
            ir_errors,
            diagnostics,
            plugin_diagnostics,
            contrast,
        })
    }

    /// Render the active (or requested) page into a preview snapshot and prime
    /// the incremental delta cache.
    pub fn render_preview_page_json(&mut self, page_id: Option<&str>) -> Result<String, String> {
        let target_id = page_id.unwrap_or(&self.active_page_id).to_string();
        let doc = self.effective_doc()?;
        let _ = find_page(&doc, &target_id)?;
        self.active_page_id = target_id.clone();
        let snap = render_preview_page(&doc, &target_id, &mut self.preview_cache)?;
        serialize(&snap)
    }

    /// Parse and apply one `CommandBatch` atomically through `History`, update
    /// preview deltas, and return a single-decode JSON envelope.
    pub fn dispatch_batch_json(&mut self, batch_json: &str) -> Result<String, String> {
        let batch = parse_batch(batch_json).map_err(|e| e.to_string())?;
        let out = self.apply_batch_internal(&batch)?;
        serialize(&out)
    }

    fn apply_batch_internal(&mut self, batch: &CommandBatch) -> Result<DispatchOutput, String> {
        let tx = self.history.apply(batch).map_err(|e| e.to_string())?;
        self.ephemeral_tokens = None;
        self.revision += 1;
        self.follow_renamed_active_page(&batch.commands);
        self.ensure_valid_active_page();
        self.reconcile_selection();
        let eff_doc = self.effective_doc()?;
        let preview_delta = compute_preview_delta(
            &eff_doc,
            &self.active_page_id,
            &tx.touched,
            &mut self.preview_cache,
        )?;
        let (diagnostics, plugin_diagnostics, contrast) =
            self.diagnostics_after_delta(&eff_doc, &preview_delta);
        Ok(DispatchOutput {
            revision: self.revision,
            transaction: tx,
            history: self.history_summary(),
            preview_delta,
            diagnostics,
            plugin_diagnostics,
            contrast,
        })
    }

    /// Revert the latest undo step and emit the corresponding preview delta.
    pub fn undo_json(&mut self) -> Result<String, String> {
        let Some(tx) = self.history.undo().map_err(|e| e.to_string())? else {
            let eff_doc = self.effective_doc()?;
            return serialize(&StepOutput {
                changed: false,
                revision: self.revision,
                transaction: None,
                history: self.history_summary(),
                preview_delta: None,
                diagnostics: check_site_diagnostics(
                    &eff_doc,
                    None,
                    Some(&self.registry),
                    &CompileOptions::default(),
                ),
                plugin_diagnostics: self.registry.collect_diagnostics(&eff_doc, None),
                contrast: evaluate_contrast_pairs(&eff_doc.tokens),
            });
        };
        self.ephemeral_tokens = None;
        self.revision += 1;
        self.follow_renamed_active_page(&tx.inverse_batch().commands);
        self.ensure_valid_active_page();
        self.reconcile_selection();
        let eff_doc = self.effective_doc()?;
        let preview_delta = compute_preview_delta(
            &eff_doc,
            &self.active_page_id,
            &tx.touched,
            &mut self.preview_cache,
        )?;
        let (diagnostics, plugin_diagnostics, contrast) =
            self.diagnostics_after_delta(&eff_doc, &preview_delta);
        serialize(&StepOutput {
            changed: true,
            revision: self.revision,
            transaction: Some(tx),
            history: self.history_summary(),
            preview_delta: Some(preview_delta),
            diagnostics,
            plugin_diagnostics,
            contrast,
        })
    }

    /// Re-apply the latest undone step and emit the corresponding preview delta.
    pub fn redo_json(&mut self) -> Result<String, String> {
        let Some(tx) = self.history.redo().map_err(|e| e.to_string())? else {
            let eff_doc = self.effective_doc()?;
            return serialize(&StepOutput {
                changed: false,
                revision: self.revision,
                transaction: None,
                history: self.history_summary(),
                preview_delta: None,
                diagnostics: check_site_diagnostics(
                    &eff_doc,
                    None,
                    Some(&self.registry),
                    &CompileOptions::default(),
                ),
                plugin_diagnostics: self.registry.collect_diagnostics(&eff_doc, None),
                contrast: evaluate_contrast_pairs(&eff_doc.tokens),
            });
        };
        self.ephemeral_tokens = None;
        self.revision += 1;
        self.follow_renamed_active_page(&tx.forward_batch().commands);
        self.ensure_valid_active_page();
        self.reconcile_selection();
        let eff_doc = self.effective_doc()?;
        let preview_delta = compute_preview_delta(
            &eff_doc,
            &self.active_page_id,
            &tx.touched,
            &mut self.preview_cache,
        )?;
        let (diagnostics, plugin_diagnostics, contrast) =
            self.diagnostics_after_delta(&eff_doc, &preview_delta);
        serialize(&StepOutput {
            changed: true,
            revision: self.revision,
            transaction: Some(tx),
            history: self.history_summary(),
            preview_delta: Some(preview_delta),
            diagnostics,
            plugin_diagnostics,
            contrast,
        })
    }

    /// Apply ephemeral token overrides for live scrubbing: emits ONLY `:root`
    /// token CSS + Rust contrast diagnostics with ZERO HTML recompilation and
    /// ZERO undo steps.
    pub fn preview_tokens_json(&mut self, overrides_json: &str) -> Result<String, String> {
        let overrides: TokenOverrides = serde_json::from_str(overrides_json)
            .map_err(|e| format!("invalid_json: invalid token overrides: {e}"))?;
        let merged = apply_token_overrides(&self.doc().tokens, &overrides);
        let token_css = emit_token_css(&merged)?;
        let diagnostics = check_token_diagnostics(&merged);
        let contrast = evaluate_contrast_pairs(&merged);
        self.ephemeral_tokens = Some(overrides);
        serialize(&TokenPreviewOutput {
            token_css,
            diagnostics,
            contrast,
            undo_depth: self.history.undo_depth(),
            revision: self.revision,
        })
    }

    /// Discard active ephemeral token overrides and emit the committed token CSS.
    pub fn cancel_token_preview_json(&mut self) -> Result<String, String> {
        self.ephemeral_tokens = None;
        let tokens = &self.doc().tokens;
        let token_css = emit_token_css(tokens)?;
        let diagnostics = check_token_diagnostics(tokens);
        let contrast = evaluate_contrast_pairs(tokens);
        serialize(&TokenPreviewOutput {
            token_css,
            diagnostics,
            contrast,
            undo_depth: self.history.undo_depth(),
            revision: self.revision,
        })
    }

    /// Commit active ephemeral token overrides as a single `CommandBatch` (1 undo step).
    pub fn commit_token_preview_json(&mut self, options_json: Option<&str>) -> Result<String, String> {
        let opts = match options_json {
            Some(raw) if !raw.trim().is_empty() => serde_json::from_str::<CommitTokenPreviewOptions>(raw)
                .map_err(|e| format!("invalid_json: invalid commit options: {e}"))?,
            _ => CommitTokenPreviewOptions {
                label: None,
                coalesce_key: None,
            },
        };
        let Some(overrides) = self.ephemeral_tokens.take() else {
            return serialize(&StepOutput {
                changed: false,
                revision: self.revision,
                transaction: None,
                history: self.history_summary(),
                preview_delta: None,
                diagnostics: check_token_diagnostics(&self.doc().tokens),
                plugin_diagnostics: Vec::new(),
                contrast: evaluate_contrast_pairs(&self.doc().tokens),
            });
        };

        let current = &self.doc().tokens;
        let mut commands = Vec::new();
        for (key, hex) in &overrides.colors {
            if current.colors.get(key) != Some(hex) {
                commands.push(Command::SetColorToken {
                    key: key.clone(),
                    hex: hex.clone(),
                });
            }
        }
        if let Some(fonts) = &overrides.fonts {
            if let Some(body) = &fonts.body
                && &current.fonts.body != body
            {
                commands.push(Command::SetFontToken {
                    slot: "body".to_string(),
                    stack: body.clone(),
                });
            }
            if let Some(heading) = &fonts.heading
                && &current.fonts.heading != heading
            {
                match heading {
                    Some(stack) => commands.push(Command::SetFontToken {
                        slot: "heading".to_string(),
                        stack: stack.clone(),
                    }),
                    None => commands.push(Command::ClearFontToken {
                        slot: "heading".to_string(),
                    }),
                }
            }
            if let Some(mono) = &fonts.mono
                && &current.fonts.mono != mono
            {
                match mono {
                    Some(stack) => commands.push(Command::SetFontToken {
                        slot: "mono".to_string(),
                        stack: stack.clone(),
                    }),
                    None => commands.push(Command::ClearFontToken {
                        slot: "mono".to_string(),
                    }),
                }
            }
        }

        if commands.is_empty() {
            return serialize(&StepOutput {
                changed: false,
                revision: self.revision,
                transaction: None,
                history: self.history_summary(),
                preview_delta: None,
                diagnostics: check_token_diagnostics(&self.doc().tokens),
                plugin_diagnostics: Vec::new(),
                contrast: evaluate_contrast_pairs(&self.doc().tokens),
            });
        }

        let batch = CommandBatch {
            version: COMMAND_BATCH_VERSION,
            label: opts.label.or_else(|| Some("Update design tokens".to_string())),
            coalesce_key: opts.coalesce_key,
            commands,
        };
        let out = self.apply_batch_internal(&batch)?;
        serialize(&StepOutput {
            changed: true,
            revision: out.revision,
            transaction: Some(out.transaction),
            history: out.history,
            preview_delta: Some(out.preview_delta),
            diagnostics: out.diagnostics,
            plugin_diagnostics: out.plugin_diagnostics,
            contrast: out.contrast,
        })
    }

    /// Export canonical verified IR JSON of the committed document (excluding
    /// any un-committed ephemeral token scrub overrides).
    pub fn export_ir_json(&self) -> Result<String, String> {
        checked_output(self.doc()).map_err(|e| e.to_string())
    }

    /// Compile the committed document to production static files (zero `uid`
    /// or `data-sws-*` preview instrumentation).
    pub fn compile_production_json(&self) -> Result<String, String> {
        let eff_doc = self.effective_doc()?;
        let compiled = sws_compiler::compile_site(
            &eff_doc,
            Some(&self.registry),
            &CompileOptions::default(),
        )
        .map_err(|e| format!("compilation failed: {e}"))?;
        serialize(&CompileProductionOutput {
            files: compiled.files,
            diagnostics: compiled.diagnostics,
            index_html_bytes: compiled.index_html_bytes,
            styles_css_bytes: compiled.styles_css_bytes,
        })
    }

    fn follow_renamed_active_page(&mut self, commands: &[Command]) {
        for cmd in commands {
            if let Command::RenamePage { id, new_id, .. } = cmd
                && self.active_page_id == *id
            {
                self.active_page_id = new_id.clone();
            }
        }
    }

    fn ensure_valid_active_page(&mut self) {
        if !self.doc().pages.iter().any(|p| p.id == self.active_page_id)
            && let Some(first) = self.doc().pages.first()
        {
            self.active_page_id = first.id.clone();
        }
    }

    fn reconcile_selection(&mut self) {
        if let Some(uid) = &self.selected_uid
            && find_selection_detail(self.doc(), uid).is_none()
        {
            self.selected_uid = None;
        }
    }

    fn diagnostics_after_delta(
        &self,
        eff_doc: &SiteDocument,
        delta: &PreviewDelta,
    ) -> (
        Vec<CompilerDiagnostic>,
        Vec<PluginDiagnostic>,
        Vec<ContrastCheckResult>,
    ) {
        let contrast = evaluate_contrast_pairs(&eff_doc.tokens);
        if matches!(delta.kind, PreviewDeltaKind::TokensOnly) && delta.token_css.is_some() {
            return (
                check_token_diagnostics(&eff_doc.tokens),
                Vec::new(),
                contrast,
            );
        }
        let diagnostics = check_site_diagnostics(
            eff_doc,
            None,
            Some(&self.registry),
            &CompileOptions::default(),
        );
        let plugin_diagnostics = self.registry.collect_diagnostics(eff_doc, None);
        (diagnostics, plugin_diagnostics, contrast)
    }
}

fn serialize<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| format!("serialization failed: {e}"))
}

fn find_page<'a>(doc: &'a SiteDocument, page_id: &str) -> Result<&'a Page, String> {
    doc.pages
        .iter()
        .find(|p| p.id == page_id)
        .ok_or_else(|| format!("not_found: page '{page_id}' not found"))
}

fn collect_nav_links_in_subtree(
    nodes: &[Node],
    in_nav: bool,
    container_uid: Option<&str>,
    header_uid: &mut Option<String>,
    nav_uid: &mut Option<String>,
    links: &mut Vec<NavLinkSummary>,
) {
    for node in nodes {
        let Node::Element {
            uid,
            tag,
            attrs,
            children,
            ..
        } = node
        else {
            continue;
        };
        let lower = tag.to_ascii_lowercase();
        let node_uid = uid.as_deref();
        if lower == "header" && header_uid.is_none() {
            *header_uid = node_uid.map(str::to_string);
        }
        let now_in_nav = if lower == "nav" {
            if nav_uid.is_none() {
                *nav_uid = node_uid.map(str::to_string);
            }
            true
        } else {
            in_nav
        };
        if now_in_nav
            && lower == "a"
            && let (Some(a_uid), Some(c_uid)) = (node_uid, container_uid)
        {
            let href = attrs.get("href").cloned().unwrap_or_default();
            let (text_uid, label) = collect_plain_text_and_uid(children);
            links.push(NavLinkSummary {
                uid: a_uid.to_string(),
                text_uid,
                label,
                href,
                container_uid: c_uid.to_string(),
            });
            continue;
        }
        let next_container = if lower == "nav" || now_in_nav {
            node_uid.or(container_uid)
        } else {
            container_uid
        };
        collect_nav_links_in_subtree(
            children,
            now_in_nav,
            next_container,
            header_uid,
            nav_uid,
            links,
        );
    }
}

fn collect_plain_text_and_uid(nodes: &[Node]) -> (Option<String>, String) {
    let mut text_uid = None;
    let mut out = String::new();
    for n in nodes {
        match n {
            Node::Text { uid, value } => {
                if text_uid.is_none() {
                    text_uid = uid.clone();
                }
                out.push_str(value);
            }
            Node::Element { children, .. } => {
                let (cu, cs) = collect_plain_text_and_uid(children);
                if text_uid.is_none() {
                    text_uid = cu;
                }
                out.push_str(&cs);
            }
            _ => {}
        }
    }
    (text_uid, out.trim().to_string())
}

fn extract_page_nav_summary(nodes: &[Node]) -> (Option<String>, Option<String>, Vec<NavLinkSummary>) {
    let mut header_uid = None;
    let mut nav_uid = None;
    let mut links = Vec::new();
    collect_nav_links_in_subtree(nodes, false, None, &mut header_uid, &mut nav_uid, &mut links);
    (header_uid, nav_uid, links)
}

fn collect_form_placements(
    page_id: &str,
    nodes: &[Node],
    out: &mut Vec<FormBlockPlacement>,
) {
    for node in nodes {
        if let Node::Element {
            tag, attrs, uid, ..
        } = node
            && tag == "form"
            && let Some(form_id) = attrs.get("data-form-id").or_else(|| attrs.get("data-sws-form"))
        {
            out.push(FormBlockPlacement {
                page_id: page_id.to_string(),
                uid: uid.clone().unwrap_or_default(),
                form_id: form_id.clone(),
            });
        }
        for (_, list) in child_lists(node) {
            collect_form_placements(page_id, list, out);
        }
    }
}

fn count_nodes(nodes: &[Node]) -> usize {
    let mut total = 0usize;
    for node in nodes {
        total += 1;
        for (_, list) in child_lists(node) {
            total += count_nodes(list);
        }
    }
    total
}

fn node_kind_label(node: &Node) -> &'static str {
    match node {
        Node::Element { .. } => "element",
        Node::Text { .. } => "text",
        Node::SlotRef { .. } => "slot_ref",
        Node::ComponentInstance { .. } => "component_instance",
        Node::Conditional { .. } => "conditional",
        Node::Loop { .. } => "loop",
    }
}

fn build_outline_node(node: &Node) -> OutlineNode {
    let uid = node.uid().unwrap_or_default().to_string();
    let kind = node_kind_label(node);
    let (tag, id, classes, label) = match node {
        Node::Element {
            tag, id, classes, ..
        } => {
            let lbl = if let Some(id_val) = id.as_deref().filter(|s| !s.is_empty()) {
                format!("{tag}#{id_val}")
            } else if let Some(cls) = classes.first() {
                format!("{tag}.{cls}")
            } else {
                tag.clone()
            };
            (Some(tag.clone()), id.clone(), classes.clone(), lbl)
        }
        Node::Text { value, .. } => {
            let snippet: String = value.trim().chars().take(32).collect();
            let lbl = if snippet.is_empty() {
                "text".to_string()
            } else {
                format!("\"{snippet}\"")
            };
            (None, None, Vec::new(), lbl)
        }
        Node::SlotRef { name, .. } => (None, None, Vec::new(), format!("slot:{name}")),
        Node::ComponentInstance { component, .. } => {
            (None, None, Vec::new(), format!("<{component}>"))
        }
        Node::Conditional { expr, .. } => (None, None, Vec::new(), format!("if {expr}")),
        Node::Loop {
            item_var,
            collection_expr,
            ..
        } => (
            None,
            None,
            Vec::new(),
            format!("for {item_var} in {collection_expr}"),
        ),
    };
    let mut children = Vec::new();
    for (_, list) in child_lists(node) {
        children.extend(list.iter().map(build_outline_node));
    }
    let child_count = children.len();
    OutlineNode {
        uid,
        kind,
        tag,
        id,
        classes,
        label,
        child_count,
        children,
    }
}

fn find_selection_detail(doc: &SiteDocument, target_uid: &str) -> Option<SelectionDetail> {
    for page in &doc.pages {
        let container = ContainerRef::PageBody {
            page_id: page.id.clone(),
        };
        if let Some(detail) =
            find_in_list(&page.body, target_uid, Some(&page.id), None, None, &container)
        {
            return Some(detail);
        }
    }
    for (name, comp) in &doc.components {
        let container = ContainerRef::ComponentTemplate { name: name.clone() };
        if let Some(detail) = find_in_list(
            &comp.template,
            target_uid,
            None,
            Some(name),
            None,
            &container,
        ) {
            return Some(detail);
        }
    }
    None
}

fn find_in_list(
    nodes: &[Node],
    target_uid: &str,
    page_id: Option<&str>,
    component: Option<&str>,
    parent_uid: Option<&str>,
    container: &ContainerRef,
) -> Option<SelectionDetail> {
    let sibling_count = nodes.len();
    for (index, node) in nodes.iter().enumerate() {
        if node.uid() == Some(target_uid) {
            let (tag, id, classes, style_refs, attrs, text) = match node {
                Node::Element {
                    tag,
                    id,
                    classes,
                    style_refs,
                    attrs,
                    ..
                } => (
                    Some(tag.clone()),
                    id.clone(),
                    classes.clone(),
                    style_refs.clone(),
                    attrs.clone(),
                    None,
                ),
                Node::Text { value, .. } => (
                    None,
                    None,
                    Vec::new(),
                    Vec::new(),
                    BTreeMap::new(),
                    Some(value.clone()),
                ),
                _ => (None, None, Vec::new(), Vec::new(), BTreeMap::new(), None),
            };
            return Some(SelectionDetail {
                uid: target_uid.to_string(),
                page_id: page_id.map(str::to_string),
                component: component.map(str::to_string),
                parent_uid: parent_uid.map(str::to_string),
                container: Some(container.clone()),
                index,
                sibling_count,
                kind: node_kind_label(node),
                tag,
                id,
                classes,
                style_refs,
                attrs,
                text,
            });
        }
        if let Some(node_uid) = node.uid() {
            for (slot, list) in child_lists(node) {
                let child_container = ContainerRef::Node {
                    uid: node_uid.to_string(),
                    slot: Some(slot),
                };
                if let Some(found) = find_in_list(
                    list,
                    target_uid,
                    page_id,
                    component,
                    Some(node_uid),
                    &child_container,
                ) {
                    return Some(found);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::upgrade_stable_ids_inner;

    fn upgraded_minimal_ir() -> String {
        let raw = json!({
            "schema_version": 1,
            "slug": "acme-session-demo",
            "name": "Acme Session",
            "locale": "en-US",
            "base_url": "https://acme.example",
            "tokens": {
                "colors": {
                    "text": "#1A1A1A",
                    "bg": "#FFFFFF",
                    "accent": "#8A2B2B"
                },
                "fonts": {
                    "body": "system-ui, sans-serif"
                },
                "contrast_pairs": [
                    {
                        "foreground": "text",
                        "background": "bg",
                        "min_ratio": 4.5,
                        "usage": "body"
                    }
                ]
            },
            "pages": [
                {
                    "id": "home",
                    "route": { "kind": "static", "path": "/" },
                    "title": "Home",
                    "body": [
                        {
                            "type": "element",
                            "tag": "a",
                            "classes": ["skip-link"],
                            "attrs": { "href": "#main" },
                            "children": [{ "type": "text", "value": "Skip" }]
                        },
                        {
                            "type": "element",
                            "tag": "header",
                            "children": [{ "type": "text", "value": "Acme" }]
                        },
                        {
                            "type": "element",
                            "tag": "main",
                            "attrs": { "id": "main", "tabindex": "-1" },
                            "children": [
                                {
                                    "type": "element",
                                    "tag": "section",
                                    "children": [
                                        {
                                            "type": "element",
                                            "tag": "h1",
                                            "children": [{ "type": "text", "value": "Welcome" }]
                                        }
                                    ]
                                },
                                {
                                    "type": "element",
                                    "tag": "section",
                                    "children": [
                                        {
                                            "type": "element",
                                            "tag": "h2",
                                            "children": [{ "type": "text", "value": "Menu" }]
                                        }
                                    ]
                                }
                            ]
                        },
                        {
                            "type": "element",
                            "tag": "footer",
                            "children": [{ "type": "text", "value": "Footer" }]
                        }
                    ]
                }
            ]
        })
        .to_string();
        let up: Value = serde_json::from_str(&upgrade_stable_ids_inner(&raw).unwrap()).unwrap();
        up["document"].as_str().unwrap().to_string()
    }

    #[test]
    fn session_rejects_unupgraded_or_lossy_ir() {
        assert!(EditingSessionCore::open("{bad").is_err());
        let unupgraded = json!({
            "schema_version": 1,
            "slug": "x",
            "name": "X",
            "base_url": "https://x.example",
            "pages": []
        })
        .to_string();
        let err = EditingSessionCore::open(&unupgraded).err().unwrap();
        assert!(err.contains("document has no pages") || err.contains("not_upgraded"), "{err}");
    }

    #[test]
    fn session_projections_scrub_commit_undo_redo_and_production_parity() {
        let base_ir = upgraded_minimal_ir();
        let mut session = EditingSessionCore::open(&base_ir).expect("open");

        let summary: Value = serde_json::from_str(&session.state_summary_json().unwrap()).unwrap();
        assert_eq!(summary["revision"], 0);
        assert_eq!(summary["history"]["undo_depth"], 0);

        let outline: Value = serde_json::from_str(&session.outline_json(None).unwrap()).unwrap();
        assert_eq!(outline["active_page_id"], "home");
        let main_node = outline["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["tag"] == "main")
            .unwrap();
        let menu_sec_uid = main_node["children"][1]["uid"].as_str().unwrap().to_string();
        let menu_text_uid = main_node["children"][1]["children"][0]["children"][0]["uid"]
            .as_str()
            .unwrap()
            .to_string();

        let sel: Value =
            serde_json::from_str(&session.selection_json(Some(&menu_sec_uid)).unwrap()).unwrap();
        assert_eq!(sel["selected_uid"], menu_sec_uid);
        assert_eq!(sel["node"]["tag"], "section");

        let snap: Value =
            serde_json::from_str(&session.render_preview_page_json(None).unwrap()).unwrap();
        assert!(snap["body_html"].as_str().unwrap().contains("data-sws-section="));

        // Sustained ephemeral token scrub: 0 undo steps, 0 HTML recompiles, live contrast error.
        let scrub1: Value = serde_json::from_str(
            &session
                .preview_tokens_json(
                    &json!({ "colors": { "text": "#777777", "bg": "#888888" } }).to_string(),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(scrub1["undo_depth"], 0);
        assert_eq!(scrub1["revision"], 0);
        assert!(scrub1["token_css"].as_str().unwrap().contains("--text: #777777;"));
        assert!(!scrub1["contrast"][0]["passes"].as_bool().unwrap());
        assert!(scrub1["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "contrast_ratio_too_low"));
        assert_eq!(session.export_ir_json().unwrap(), base_ir);

        // Commit a WCAG AA-passing scrub -> exactly 1 undo step.
        let _ = session
            .preview_tokens_json(
                &json!({ "colors": { "text": "#111111", "bg": "#FAF8F5" } }).to_string(),
            )
            .unwrap();
        let committed: Value = serde_json::from_str(
            &session
                .commit_token_preview_json(Some(r#"{"label":"Scrub palette"}"#))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(committed["changed"], true);
        assert_eq!(committed["history"]["undo_depth"], 1);
        assert_eq!(committed["preview_delta"]["kind"], "tokens_only");
        assert_eq!(committed["preview_delta"]["recompiled_section_count"], 0);

        // Edit text in section 2 -> recompiles only section 2.
        let batch = json!({
            "version": 1,
            "commands": [{ "op": "set_text", "uid": menu_text_uid, "value": "Updated Menu" }]
        })
        .to_string();
        let dispatched: Value =
            serde_json::from_str(&session.dispatch_batch_json(&batch).unwrap()).unwrap();
        assert_eq!(dispatched["history"]["undo_depth"], 2);
        assert_eq!(dispatched["preview_delta"]["kind"], "sections");
        assert_eq!(dispatched["preview_delta"]["recompiled_section_count"], 1);
        assert_eq!(
            dispatched["preview_delta"]["updated_sections"][0]["uid"],
            menu_sec_uid
        );

        // Production compile never emits preview hooks or uids.
        let prod: Value =
            serde_json::from_str(&session.compile_production_json().unwrap()).unwrap();
        let prod_html = prod["files"]["index.html"].as_str().unwrap();
        assert!(!prod_html.contains("data-sws-"));
        assert!(!prod_html.contains(&menu_sec_uid));

        // Undo twice restores exact base IR.
        let _ = session.undo_json().unwrap();
        let _ = session.undo_json().unwrap();
        assert_eq!(session.export_ir_json().unwrap(), base_ir);
        let redo_res: Value = serde_json::from_str(&session.redo_json().unwrap()).unwrap();
        assert_eq!(redo_res["changed"], true);
    }

    #[cfg(feature = "pack-hospitality")]
    #[test]
    fn hospitality_pack_session_syncs_menu_and_applies_quick_fixes() {
        use sws_ir::edit::{EditOptions, upgrade_json};
        use sws_plugin::SwsPlugin;

        let raw: Value = serde_json::from_str(include_str!(
            "../../../packs/hospitality/demo/venue.json"
        ))
        .unwrap();
        let plugin = sws_pack_hospitality::compiler::HospitalityPlugin;
        let doc = plugin.transform_input(&raw).unwrap();
        let doc_json = serde_json::to_string(&doc).unwrap();
        let upgraded = upgrade_json(&doc_json, EditOptions::default()).unwrap();

        let mut session = EditingSessionCore::open(&upgraded.document).unwrap();
        let descriptors: Value =
            serde_json::from_str(&session.pack_descriptors_json().unwrap()).unwrap();
        assert_eq!(descriptors.as_array().unwrap().len(), 1);
        assert_eq!(descriptors[0]["id"], "hospitality");

        let data: Value = serde_json::from_str(&session.get_data_json().unwrap()).unwrap();
        let mut menu = data["hospitality_menu"].clone();
        menu["name"] = json!("Hearth Seasonal Menu");
        let mut hh = data["hospitality_happy_hour"].clone();
        hh["end"] = json!("22:30");

        let batch = json!({
            "version": 1,
            "commands": [
                { "op": "set_data_value", "key": "hospitality_menu", "value": menu },
                { "op": "set_data_value", "key": "hospitality_happy_hour", "value": hh }
            ]
        })
        .to_string();
        let dispatched: Value =
            serde_json::from_str(&session.dispatch_batch_json(&batch).unwrap()).unwrap();
        assert!(
            dispatched["preview_delta"]["full_body_html"]
                .as_str()
                .unwrap()
                .contains("Hearth Seasonal Menu")
        );

        let late_diag = dispatched["plugin_diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["rule"] == "happy_hour_late_end")
            .expect("expected happy_hour_late_end advisory diagnostic");
        let fix_batch = late_diag["quick_fixes"][0]["commands"].to_string();
        let fixed: Value =
            serde_json::from_str(&session.dispatch_batch_json(&fix_batch).unwrap()).unwrap();
        assert!(
            !fixed["plugin_diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["rule"] == "happy_hour_late_end")
        );

        let prod: Value =
            serde_json::from_str(&session.compile_production_json().unwrap()).unwrap();
        let html = prod["files"]["index.html"].as_str().unwrap();
        assert!(html.contains("Hearth Seasonal Menu"));
        assert!(!html.contains("data-sws-"));

        // Undo quick fix restores 22:30 diagnostic cleanly.
        let undone: Value = serde_json::from_str(&session.undo_json().unwrap()).unwrap();
        assert!(
            undone["plugin_diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["rule"] == "happy_hour_late_end")
        );
    }

    #[test]
    fn pages_rename_nav_seo_and_redirects_projection_round_trips() {
        let base_ir = upgraded_minimal_ir();
        let mut session = EditingSessionCore::open(&base_ir).unwrap();

        let outline_before: Value = serde_json::from_str(&session.outline_json(None).unwrap()).unwrap();
        let orig_first_uid = outline_before["nodes"][0]["uid"].as_str().unwrap().to_string();

        // Rename active page in place and check uid stability + active_page_id tracking.
        let rename_batch = json!({
            "version": 1,
            "commands": [
                {
                    "op": "rename_page",
                    "id": "home",
                    "new_id": "welcome",
                    "title": "Acme Welcome Page",
                    "route": { "kind": "static", "path": "/welcome" }
                },
                {
                    "op": "set_page_seo",
                    "id": "welcome",
                    "title": "Acme Welcome Page",
                    "description": "Accessible starter studio website with Open Graph tags.",
                    "canonical": "https://acme.example/welcome",
                    "noindex": false,
                    "open_graph": {
                        "title": "Acme Welcome OG",
                        "og_type": "website",
                        "twitter_card": "summary"
                    }
                }
            ]
        })
        .to_string();
        let _ = session.dispatch_batch_json(&rename_batch).unwrap();
        let seo_proj: Value = serde_json::from_str(&session.seo_json().unwrap()).unwrap();
        assert_eq!(seo_proj["pages"][0]["id"], "welcome");
        assert_eq!(seo_proj["pages"][0]["open_graph"]["title"], "Acme Welcome OG");

        let outline_after: Value = serde_json::from_str(&session.outline_json(None).unwrap()).unwrap();
        assert_eq!(outline_after["active_page_id"], "welcome");
        assert_eq!(outline_after["nodes"][0]["uid"], orig_first_uid);

        let prod: Value = serde_json::from_str(&session.compile_production_json().unwrap()).unwrap();
        assert!(prod["files"]["welcome/index.html"]
            .as_str()
            .unwrap()
            .contains("<meta property=\"og:title\" content=\"Acme Welcome OG\">"));

        let _ = session.undo_json().unwrap();
        let summary_undone: Value =
            serde_json::from_str(&session.state_summary_json().unwrap()).unwrap();
        assert_eq!(summary_undone["active_page_id"], "home");
    }

    #[test]
    fn forms_projection_upsert_insert_preview_production_and_undo_work() {
        let base_ir = upgraded_minimal_ir();
        let mut session = EditingSessionCore::open(&base_ir).unwrap();

        let initial_forms: Value = serde_json::from_str(&session.forms_json().unwrap()).unwrap();
        assert_eq!(initial_forms["max_fields"], MAX_FORM_FIELDS);
        assert_eq!(initial_forms["max_body_bytes"], MAX_FORM_BODY_BYTES);
        assert_eq!(initial_forms["max_field_chars"], MAX_FORM_FIELD_CHARS);

        let outline: Value = serde_json::from_str(&session.outline_json(None).unwrap()).unwrap();
        let main_uid = outline["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["tag"] == "main")
            .unwrap()["uid"]
            .as_str()
            .unwrap()
            .to_string();

        let upsert_batch = json!({
            "version": 1,
            "commands": [
                {
                    "op": "upsert_form_schema",
                    "form": {
                        "id": "quote",
                        "action": "/api/forms/quote",
                        "method": "POST",
                        "turnstile_action": "quote",
                        "fields": [
                            {
                                "name": "email",
                                "label": "Work email",
                                "kind": "email",
                                "required": true,
                                "autocomplete": "email",
                                "max_chars": 254
                            },
                            {
                                "name": "package",
                                "label": "Package",
                                "kind": "select",
                                "required": true,
                                "options": [
                                    { "value": "basic", "label": "Basic" },
                                    { "value": "pro", "label": "Pro" }
                                ]
                            },
                            {
                                "name": "source_route",
                                "label": "",
                                "kind": "route",
                                "required": false
                            }
                        ]
                    }
                },
                {
                    "op": "insert_node",
                    "container": { "kind": "node", "uid": main_uid },
                    "node": {
                        "uid": "quote-section-1",
                        "type": "element",
                        "tag": "section",
                        "id": "form-quote",
                        "attrs": { "aria-labelledby": "form-quote-heading" },
                        "classes": ["card"],
                        "children": [
                            {
                                "uid": "quote-heading-1",
                                "type": "element",
                                "tag": "h2",
                                "id": "form-quote-heading",
                                "children": [
                                    { "uid": "quote-heading-text-1", "type": "text", "value": "Request a Quote" }
                                ]
                            },
                            {
                                "uid": "quote-form-1",
                                "type": "element",
                                "tag": "form",
                                "id": "quote-form",
                                "attrs": { "data-form-id": "quote" },
                                "children": []
                            }
                        ]
                    }
                }
            ]
        })
        .to_string();
        let dispatched: Value =
            serde_json::from_str(&session.dispatch_batch_json(&upsert_batch).unwrap()).unwrap();
        assert_eq!(dispatched["history"]["undo_depth"], 1);

        let forms_after: Value = serde_json::from_str(&session.forms_json().unwrap()).unwrap();
        assert_eq!(forms_after["forms"]["quote"]["action"], "/api/forms/quote");
        assert_eq!(forms_after["placements"].as_array().unwrap().len(), 1);
        assert_eq!(forms_after["placements"][0]["uid"], "quote-form-1");
        assert_eq!(forms_after["placements"][0]["form_id"], "quote");

        let preview: Value =
            serde_json::from_str(&session.render_preview_page_json(None).unwrap()).unwrap();
        let preview_html = preview["body_html"].as_str().unwrap();
        assert!(preview_html.contains("data-form-id=\"quote\""), "{preview_html}");
        assert!(preview_html.contains("class=\"cf-turnstile\""), "{preview_html}");
        assert!(preview_html.contains("aria-live=\"polite\""), "{preview_html}");

        let prod: Value =
            serde_json::from_str(&session.compile_production_json().unwrap()).unwrap();
        assert!(prod["files"].get("js/forms.js").is_some());
        let prod_html = prod["files"]["index.html"].as_str().unwrap();
        assert!(!prod_html.contains("data-sws-"));
        assert!(!prod_html.contains("quote-form-1"));
        assert!(prod_html.contains("<script src=\"/js/forms.js\" defer></script>"));
        assert!(prod_html.contains("https://challenges.cloudflare.com/turnstile/v0/api.js"));
        assert!(prod_html.contains("<label for=\"form-quote-email\">Work email</label>"));

        let _ = session.undo_json().unwrap();
        let forms_undone: Value = serde_json::from_str(&session.forms_json().unwrap()).unwrap();
        assert!(forms_undone["forms"].get("quote").is_none());
        assert!(forms_undone["placements"].as_array().unwrap().is_empty());
    }
}
