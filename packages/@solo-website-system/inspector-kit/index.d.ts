import type { VNode } from 'preact';
import type {
  BundledFontFamily,
  CompilerDiagnostic,
  ContrastCheckResult,
  DesignTokens,
  MediaAsset,
  OutlineProjection,
  PackDescriptor,
  PackQuickFix,
  PluginDiagnostic,
  TokenOverrides,
} from '@solo-website-system/studio-engine';

export declare function getByPath(root: Record<string, unknown>, path: string): unknown;
export declare function setByPath(
  root: Record<string, unknown>,
  path: string,
  value: unknown,
): { rootKey: string; rootValue: unknown; nextRoot: Record<string, unknown> };
export declare function reorderArray<T>(list: readonly T[], fromIndex: number, toIndex: number): T[];
export declare function resolveSchemaAtPath(
  schema: Record<string, unknown> | null | undefined,
  path: string,
): Record<string, unknown> | null;
export declare function defaultValueFromSchema(itemSchema: Record<string, unknown> | null | undefined): unknown;

export declare function SchemaForm(props: {
  descriptors: PackDescriptor[];
  data: Record<string, unknown>;
  diagnostics?: PluginDiagnostic[];
  onSetData: (key: string, value: unknown) => void;
  onApplyQuickFix?: ((fix: PackQuickFix) => void) | null;
}): VNode;

export declare function CollectionWidget(props: {
  idPrefix?: string;
  label?: string;
  items?: unknown[];
  itemSchema?: Record<string, unknown> | null;
  addLabel?: string;
  itemLabelField?: string | null;
  onChange: (nextItems: unknown[]) => void;
  depth?: number;
}): VNode;

export declare function ScheduleWidget(props: {
  idPrefix?: string;
  value?: Record<string, { opens?: string; closes?: string; closed?: boolean }>;
  onChange: (nextValue: Record<string, unknown>) => void;
  days?: string[];
}): VNode;

export declare function TokenEditor(props: {
  tokens: DesignTokens;
  contrast?: ContrastCheckResult[];
  diagnostics?: CompilerDiagnostic[];
  bundledFonts?: BundledFontFamily[];
  hasEphemeral?: boolean;
  onScrubTokens?: (overrides: TokenOverrides) => void;
  onCommitTokens?: () => void;
  onCancelTokens?: () => void;
  onSetFontToken?: (slot: 'body' | 'heading' | 'mono', stack: string) => void;
}): VNode;

export declare function LayerTree(props: {
  outline: OutlineProjection | null;
  selectedUid?: string | null;
  onSelectPage?: (pageId: string) => void;
  onSelectNode?: (uid: string) => void;
  onMoveNode?: (move: {
    uid: string;
    pageId: string;
    parentUid: string | null;
    fromIndex: number;
    toIndex: number;
  }) => void;
}): VNode;

export declare function DiagnosticsPanel(props: {
  valid?: boolean;
  irErrors?: Array<{ path: string; message: string }>;
  compilerDiagnostics?: CompilerDiagnostic[];
  pluginDiagnostics?: PluginDiagnostic[];
  onApplyQuickFix?: ((fix: PackQuickFix) => void) | null;
}): VNode;

export declare function MediaLibraryPanel(props: {
  media?: Record<string, MediaAsset>;
  totalBytes?: number;
  maxAssetBytes?: number;
  maxSiteBytes?: number;
  onUpsertAsset?: (asset: MediaAsset) => void;
  onRemoveAsset?: (id: string) => void;
  onInsertAsset?: (asset: MediaAsset) => void;
}): VNode;
