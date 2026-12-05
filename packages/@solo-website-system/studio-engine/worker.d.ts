// Types for the optional MessagePort / Web Worker adapter exposed at the
// `@solo-website-system/studio-engine/worker` subpath (runtime:
// src/worker-adapter.mjs). The root export (index.d.ts) does NOT declare these
// functions because the root runtime module does not export them.
import type { UpgradeReport } from '@solo-website-system/ir-types';
import type {
  BundledFontFamily,
  Command,
  CommandBatch,
  CommitTokenScrubOptions,
  CompileProductionResult,
  DiagnosticsProjection,
  DispatchResult,
  FormsProjection,
  MediaProjection,
  OpenOptions,
  OutlineProjection,
  PackDescriptor,
  PackQuickFix,
  PreviewPageSnapshot,
  QueueCommandOptions,
  SeoProjection,
  SelectionProjection,
  StateSummary,
  StepResult,
  StarterMeta,
  SwsWasmModule,
  TokenOverrides,
  TokenPreviewResult,
  TokensProjection,
} from './index';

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

/**
 * Attach a Wasm-backed StudioEngine host to `port` (a `MessagePort` or Web
 * Worker scope). Returns a teardown function that detaches listeners and
 * closes any active session.
 */
export declare function attachSessionHost(
  port: MessagePort,
  wasm: SwsWasmModule,
): () => void;

/**
 * Create a typed async client proxy speaking to `attachSessionHost` over
 * `port`.
 */
export declare function createPortEngine(port: MessagePort): PortStudioEngine;