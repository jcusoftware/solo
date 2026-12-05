import type {
  Command,
  CommandBatch,
  ContainerRef,
  DesignTokens,
  FormSchema,
  MediaAsset,
  PageOpenGraph,
  RoutePattern,
  SeoMeta,
  Transaction,
  UpgradeReport,
} from '@solo-website-system/ir-types';

export interface HistorySummary {
  can_undo: boolean;
  can_redo: boolean;
  undo_depth: number;
  redo_depth: number;
}

export interface StateSummary {
  revision: number;
  slug: string;
  name: string;
  locale: string;
  base_url: string;
  active_page_id: string;
  selected_uid: string | null;
  history: HistorySummary;
  page_count: number;
  has_ephemeral_tokens: boolean;
}

export interface PageSummary {
  id: string;
  title: string;
  route: RoutePattern;
  is_not_found: boolean;
  node_count: number;
}

export interface OutlineNode {
  uid: string;
  kind: 'element' | 'text' | 'slot_ref' | 'component_instance' | 'conditional' | 'loop';
  tag?: string;
  id?: string | null;
  classes?: string[];
  label: string;
  child_count: number;
  children?: OutlineNode[];
}

export interface OutlineProjection {
  pages: PageSummary[];
  active_page_id: string;
  nodes: OutlineNode[];
}

export interface SelectionDetail {
  uid: string;
  page_id: string | null;
  component: string | null;
  parent_uid: string | null;
  container: ContainerRef | null;
  index: number;
  sibling_count: number;
  kind: OutlineNode['kind'];
  tag?: string | null;
  id?: string | null;
  classes: string[];
  style_refs: string[];
  attrs: Record<string, string>;
  text?: string | null;
}

export interface SelectionProjection {
  selected_uid: string | null;
  node: SelectionDetail | null;
}

export interface CompilerDiagnostic {
  level: 'error' | 'warning';
  code: string;
  path: string;
  message: string;
}

export interface ContrastCheckResult {
  foreground: string;
  background: string;
  foreground_hex: string | null;
  background_hex: string | null;
  ratio: number | null;
  required_ratio: number;
  passes: boolean;
  usage: string | null;
}

export interface BundledFontFace {
  weight: string;
  style: string;
  file: string;
  path: string;
  bytes: number;
}

export interface BundledFontFamily {
  id: string;
  name: string;
  family: string;
  category: string;
  css_stack: string;
  license: string;
  license_file: string | null;
  copyright: string;
  faces: BundledFontFace[];
}

export interface StarterMeta {
  id: string;
  name: string;
  category: string;
  description: string;
  has_form: boolean;
}

export interface MediaProjection {
  media: Record<string, MediaAsset>;
  total_bytes: number;
  max_asset_bytes: number;
  max_site_bytes: number;
}

export interface NavLinkSummary {
  uid: string;
  text_uid?: string | null;
  label: string;
  href: string;
  container_uid: string;
}

export interface PageSeoSummary {
  id: string;
  title: string;
  route: RoutePattern;
  description?: string | null;
  canonical?: string | null;
  noindex: boolean;
  is_not_found: boolean;
  open_graph?: PageOpenGraph | null;
  header_uid?: string | null;
  nav_uid?: string | null;
  nav_links: NavLinkSummary[];
}

export interface SeoProjection {
  seo: SeoMeta;
  pages: PageSeoSummary[];
}

export interface FormBlockPlacement {
  page_id: string;
  uid: string;
  form_id: string;
}

export interface FormsProjection {
  forms: Record<string, FormSchema>;
  placements: FormBlockPlacement[];
  max_fields: number;
  max_body_bytes: number;
  max_field_chars: number;
}

export interface TokensProjection {
  tokens: DesignTokens;
  contrast: ContrastCheckResult[];
  diagnostics: CompilerDiagnostic[];
  has_ephemeral_tokens: boolean;
}

export type PackFieldWidget =
  | 'text'
  | 'textarea'
  | 'number'
  | 'toggle'
  | 'select'
  | 'color'
  | 'collection'
  | 'schedule'
  | 'url'
  | 'json';

export interface PackSelectOption {
  value: string;
  label: string;
  description?: string | null;
}

export interface PackUiSection {
  id: string;
  title: string;
  description?: string | null;
  data_key?: string | null;
  order?: number;
}

export interface PackUiFieldHint {
  path: string;
  section_id: string;
  label: string;
  widget: PackFieldWidget;
  help_text?: string | null;
  placeholder?: string | null;
  read_only?: boolean;
  order?: number;
  options?: PackSelectOption[];
  add_label?: string | null;
  item_label_field?: string | null;
}

export interface PackQuickFix {
  id: string;
  title: string;
  commands: CommandBatch;
}

export interface PackRouteDescriptor {
  path: string;
  page_id: string;
  title: string;
  description?: string | null;
  editable?: boolean;
}

export interface PackMigrationDescriptor {
  from_version: number;
  to_version: number;
  description: string;
  breaking?: boolean;
}

export interface PackDescriptor {
  id: string;
  name: string;
  version: string;
  abi_version: number;
  schema?: Record<string, unknown> | null;
  sections?: PackUiSection[];
  ui_hints?: PackUiFieldHint[];
  routes?: PackRouteDescriptor[];
  migrations?: PackMigrationDescriptor[];
}

export interface PluginDiagnostic {
  plugin_id: string;
  rule: string;
  severity: 'error' | 'warning' | 'advisory';
  path: string;
  message: string;
  citation?: string | null;
  quick_fixes?: PackQuickFix[];
}

export interface DiagnosticsProjection {
  valid: boolean;
  ir_errors: Array<{ path: string; message: string }>;
  diagnostics: CompilerDiagnostic[];
  plugin_diagnostics?: PluginDiagnostic[];
  contrast: ContrastCheckResult[];
}

export interface PreviewPageSnapshot {
  page_id: string;
  title: string;
  lang: string;
  body_html: string;
  base_css: string;
  token_css: string;
  section_uids: string[];
}

export interface SectionPatch {
  uid: string;
  html: string;
}

export interface PreviewDelta {
  kind: 'none' | 'tokens_only' | 'sections' | 'full_page';
  page_id: string;
  token_css?: string;
  base_css?: string;
  updated_sections?: SectionPatch[];
  removed_section_uids?: string[];
  full_body_html?: string;
  recompiled_section_count: number;
}

export interface DispatchResult {
  revision: number;
  transaction: Transaction;
  history: HistorySummary;
  preview_delta: PreviewDelta;
  diagnostics: CompilerDiagnostic[];
  plugin_diagnostics?: PluginDiagnostic[];
  contrast: ContrastCheckResult[];
}

export interface StepResult {
  changed: boolean;
  revision: number;
  transaction: Transaction | null;
  history: HistorySummary;
  preview_delta: PreviewDelta | null;
  diagnostics: CompilerDiagnostic[];
  plugin_diagnostics?: PluginDiagnostic[];
  contrast: ContrastCheckResult[];
}

export interface TokenOverrides {
  colors?: Record<string, string>;
  fonts?: {
    body?: string;
    heading?: string | null;
    mono?: string | null;
  };
  spacing?: Record<string, string>;
  radii?: Record<string, string>;
}

export interface TokenPreviewResult {
  token_css: string;
  diagnostics: CompilerDiagnostic[];
  contrast: ContrastCheckResult[];
  undo_depth: number;
  revision: number;
}

export interface CompileProductionResult {
  files: Record<string, string>;
  diagnostics: CompilerDiagnostic[];
  index_html_bytes: number;
  styles_css_bytes: number;
}

export interface WasmEditingSessionHandle {
  close(): void;
  is_closed(): boolean;
  get_state_summary(): string;
  get_outline(page_id?: string | null): string;
  get_selection(uid?: string | null): string;
  clear_selection(): string;
  get_tokens(): string;
  get_bundled_fonts?(): string;
  get_media?(): string;
  get_seo?(): string;
  get_forms?(): string;
  get_starters?(): string;
  get_starter_ir?(id: string): string;
  get_diagnostics(): string;
  get_pack_descriptors?(): string;
  get_data?(): string;
  render_preview_page(page_id?: string | null): string;
  dispatch_batch(batch_json: string): string;
  undo(): string;
  redo(): string;
  preview_tokens(overrides_json: string): string;
  cancel_token_preview(): string;
  commit_token_preview(options_json?: string | null): string;
  export_ir(): string;
  compile_production(): string;
}

export interface SwsWasmModule {
  WasmEditingSession: new (irJson: string) => WasmEditingSessionHandle;
  upgrade_stable_ids(irJson: string): string;
  import_static_files?(payloadJson: string): string;
  import_static_zip?(sourceName: string, zipBytes: Uint8Array): string;
}

export interface ImportDiagnostic {
  severity: 'error' | 'warning' | 'info';
  code: string;
  path: string;
  route?: string | null;
  message: string;
}

export interface ImportRouteSummary {
  source_path: string;
  page_id: string;
  route: string;
  is_not_found: boolean;
  url_changed: boolean;
  title: string;
  blocking_errors: number;
  warnings: number;
}

export interface ImportUrlRewrite {
  source_page: string;
  original_href: string;
  rewritten_href: string;
  target_route: string;
}

export interface ImportAssetManifestEntry {
  id: string;
  src: string;
  file: string;
  content_type: string;
  sha256: string;
  bytes: number;
  width: number;
  height: number;
  source_paths: string[];
}

export interface ImportAssetManifest {
  format: string;
  total_bytes: number;
  entries: ImportAssetManifestEntry[];
}

export interface ImportAssetPayload {
  id: string;
  src: string;
  file: string;
  content_type: string;
  sha256: string;
  bytes: number;
  width: number;
  height: number;
  source_paths: string[];
  bytes_base64: string;
}

export interface ImportReferencePreview {
  source_path: string;
  route: string;
  srcdoc_html: string;
  css_bytes_used: number;
  css_truncated: boolean;
  omitted_items: string[];
}

export interface ImportStaticResult {
  source_kind: 'folder' | 'zip';
  source_name: string;
  ok: boolean;
  blocking_errors: number;
  warning_count: number;
  info_count: number;
  ir_json: string | null;
  routes: ImportRouteSummary[];
  url_rewrites: ImportUrlRewrite[];
  asset_manifest: ImportAssetManifest;
  assets: ImportAssetPayload[];
  diagnostics: ImportDiagnostic[];
  reference_previews: ImportReferencePreview[];
}

export interface ImportStaticFileInput {
  path: string;
  bytes?: Uint8Array | ArrayBuffer | ArrayBufferView | string;
  bytes_base64?: string;
}

export interface OpenOptions {
  autoUpgrade?: boolean;
}

export interface QueueCommandOptions {
  label?: string;
  coalesceKey?: string;
}

export interface CommitTokenScrubOptions {
  label?: string;
  coalesce_key?: string;
}

export declare class StudioEngine {
  readonly upgradeReport: UpgradeReport | null;
  readonly isClosed: boolean;

  private constructor(
    handle: WasmEditingSessionHandle,
    upgradeReport: UpgradeReport | null,
  );

  static open(
    wasm: SwsWasmModule,
    irJson: string,
    options?: OpenOptions,
  ): StudioEngine;

  static importStaticFiles(
    wasm: SwsWasmModule,
    opts?: { sourceName?: string; files?: ImportStaticFileInput[] },
  ): ImportStaticResult;

  static importStaticZip(
    wasm: SwsWasmModule,
    sourceName: string,
    zipBytes: Uint8Array | ArrayBuffer | ArrayBufferView,
  ): ImportStaticResult;

  getStateSummary(): StateSummary;
  getOutline(pageId?: string | null): OutlineProjection;
  select(uid: string): SelectionProjection;
  getSelection(): SelectionProjection;
  clearSelection(): SelectionProjection;
  getTokens(): TokensProjection;
  getBundledFonts(): BundledFontFamily[];
  getMedia(): MediaProjection;
  getSeo(): SeoProjection;
  getForms(): FormsProjection;
  listStarters(): StarterMeta[];
  getStarterIr(id: string): string;
  getDiagnostics(): DiagnosticsProjection;
  getPackDescriptors(): PackDescriptor[];
  getData(): Record<string, unknown>;
  applyQuickFix(quickFix: PackQuickFix): DispatchResult;
  renderPreviewPage(pageId?: string | null): PreviewPageSnapshot;
  dispatchBatch(batch: CommandBatch): DispatchResult;
  queueCommand(command: Command, options?: QueueCommandOptions): Promise<DispatchResult>;
  flushQueue(): DispatchResult | null;
  scrubTokens(
    overrides: TokenOverrides,
    onResult?: (result: TokenPreviewResult) => void,
  ): Promise<TokenPreviewResult>;
  commitTokenScrub(options?: CommitTokenScrubOptions): Promise<StepResult>;
  cancelTokenScrub(): TokenPreviewResult;
  undo(): StepResult;
  redo(): StepResult;
  exportIr(): string;
  compileProduction(): CompileProductionResult;
  close(): void;
}

export interface PortStudioEngine {
  open(irJson: string, options?: OpenOptions): Promise<{ upgradeReport: UpgradeReport | null; summary: StateSummary }>;
  getStateSummary(): Promise<StateSummary>;
  getOutline(pageId?: string | null): Promise<OutlineProjection>;
  select(uid: string): Promise<SelectionProjection>;
  getSelection(): Promise<SelectionProjection>;
  clearSelection(): Promise<SelectionProjection>;
  getTokens(): Promise<TokensProjection>;
  getBundledFonts(): Promise<BundledFontFamily[]>;
  getMedia(): Promise<MediaProjection>;
  getSeo(): Promise<SeoProjection>;
  getForms(): Promise<FormsProjection>;
  listStarters(): Promise<StarterMeta[]>;
  getStarterIr(id: string): Promise<string>;
  getDiagnostics(): Promise<DiagnosticsProjection>;
  getPackDescriptors(): Promise<PackDescriptor[]>;
  getData(): Promise<Record<string, unknown>>;
  applyQuickFix(quickFix: PackQuickFix): Promise<DispatchResult>;
  renderPreviewPage(pageId?: string | null): Promise<PreviewPageSnapshot>;
  dispatchBatch(batch: CommandBatch): Promise<DispatchResult>;
  queueCommand(command: Command, options?: QueueCommandOptions): Promise<DispatchResult>;
  flushQueue(): Promise<DispatchResult | null>;
  scrubTokens(overrides: TokenOverrides): Promise<TokenPreviewResult>;
  commitTokenScrub(options?: CommitTokenScrubOptions): Promise<StepResult>;
  cancelTokenScrub(): Promise<TokenPreviewResult>;
  undo(): Promise<StepResult>;
  redo(): Promise<StepResult>;
  exportIr(): Promise<string>;
  compileProduction(): Promise<CompileProductionResult>;
  close(): Promise<void>;
}

export declare function attachSessionHost(
  port: MessagePort,
  wasm: SwsWasmModule,
): () => void;

export declare function createPortEngine(port: MessagePort): PortStudioEngine;
