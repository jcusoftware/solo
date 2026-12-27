import type { VNode } from 'preact';
import type {
  BundledFontFamily,
  CompilerDiagnostic,
  ContrastCheckResult,
  DesignTokens,
  FormBlockPlacement,
  FormsProjection,
  ImportStaticResult,
  MediaAsset,
  OutlineProjection,
  PackDescriptor,
  PackQuickFix,
  PageOpenGraph,
  PageSeoSummary,
  PluginDiagnostic,
  SeoMeta,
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

export declare function PagesNavPanel(props: {
  pages?: PageSeoSummary[];
  activePageId?: string;
  diagnostics?: CompilerDiagnostic[];
  onSelectPage?: (pageId: string) => void | Promise<void>;
  onCreatePage?: (input: { id: string; title: string; path: string }) => void | Promise<void>;
  onRenamePage?: (input: { id: string; new_id: string; title: string; path: string }) => void | Promise<void>;
  onMovePage?: (id: string, toIndex: number) => void | Promise<void>;
  onRemovePage?: (id: string) => void | Promise<void>;
  onAddNavLink?: (input: { headerUid?: string | null; navUid?: string | null; label: string; href: string }) => void | Promise<void>;
  onUpdateNavLink?: (input: { link: { uid: string; text_uid?: string | null }; label: string; href: string }) => void | Promise<void>;
  onRemoveNavLink?: (uid: string) => void | Promise<void>;
}): VNode;

export declare function SeoPanel(props: {
  page?: PageSeoSummary | null;
  pages?: PageSeoSummary[];
  activePageId?: string;
  seo?: SeoMeta | null;
  media?: Record<string, MediaAsset>;
  diagnostics?: CompilerDiagnostic[];
  onSetPageSeo?: (input: {
    id: string;
    title: string;
    description: string | null;
    canonical: string | null;
    noindex: boolean;
    open_graph: PageOpenGraph | null;
  }) => void | Promise<void>;
  onSetSiteSeo?: (seo: SeoMeta) => void | Promise<void>;
  onSelectPage?: (pageId: string) => void | Promise<void>;
  onFocusFix?: (
    target: { tab: string; fieldId: string; label: string },
    meta?: { pageId?: string | null; diagnostic?: CompilerDiagnostic },
  ) => void;
}): VNode;

export declare function SeoChecklistPanel(props: {
  pages?: PageSeoSummary[];
  activePageId?: string;
  diagnostics?: CompilerDiagnostic[];
  onSelectPage?: ((pageId: string) => void | Promise<void>) | null;
  onFocusFix?: ((
    target: { tab: string; fieldId: string; label: string },
    meta?: { pageId?: string | null; diagnostic?: CompilerDiagnostic },
  ) => void) | null;
}): VNode;

export declare function FormBuilderPanel(props: {
  forms?: FormsProjection['forms'];
  placements?: FormBlockPlacement[];
  maxFields?: number;
  maxBodyBytes?: number;
  diagnostics?: CompilerDiagnostic[];
  onUpsertForm?: (form: FormsProjection['forms'][string]) => void | Promise<void>;
  onRemoveForm?: (id: string) => void | Promise<void>;
  onInsertFormBlock?: (formId: string) => void | Promise<void>;
}): VNode;

export declare function ImportReviewPanel(props: {
  importResult?: ImportStaticResult | null;
  draftPreviews?: Record<string, string>;
  busy?: boolean;
  /** Clean message for a failed import attempt (v0.4.1 F-02); rendered in an
   *  accessible `role="alert"` region above the file pickers. */
  importError?: string | null;
  onSelectFolder?: (fileList: FileList) => void | Promise<void>;
  onSelectZip?: (file: File) => void | Promise<void>;
  onOpenInBuilder?: () => void | Promise<void>;
  onSaveProject?: () => void | Promise<void>;
  onClose?: () => void;
}): VNode;
