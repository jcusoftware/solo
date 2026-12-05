export type PersistenceMode = 'local' | 'studio';

export type PersistenceStatus =
  | 'local-clean'
  | 'local-dirty'
  | 'studio-synced'
  | 'studio-queued'
  | 'studio-offline'
  | 'studio-conflict'
  | 'error';

export interface PersistenceSnapshot {
  readonly mode: PersistenceMode;
  readonly status: PersistenceStatus;
  readonly label: string;
  readonly isSavedToFile: boolean;
  readonly isSyncedToStudio: boolean;
  readonly isDirty: boolean;
  readonly connected: boolean;
  readonly queuedCount: number;
  readonly serverSeq: number | null;
  readonly fileName: string | null;
  readonly lastSavedAt: string | null;
  readonly lastSyncedAt: string | null;
  readonly conflict: Record<string, unknown> | null;
  readonly errorMessage: string | null;
}

export interface PersistenceStateMachine {
  snapshot(): PersistenceSnapshot;
  subscribe(listener: (snap: PersistenceSnapshot) => void): () => void;
  setMode(mode: PersistenceMode): PersistenceSnapshot;
  setFileName(fileName: string | null): PersistenceSnapshot;
  markLocalOpened(opts?: { fileName?: string | null; dirty?: boolean }): PersistenceSnapshot;
  markDirty(): PersistenceSnapshot;
  markFileSaved(opts?: { fileName?: string | null }): PersistenceSnapshot;
  setConnected(connected: boolean): PersistenceSnapshot;
  setQueueDepth(count: number): PersistenceSnapshot;
  markStudioSynced(opts?: { serverSeq?: number | null }): PersistenceSnapshot;
  markConflict(conflict: Record<string, unknown>): PersistenceSnapshot;
  clearConflict(): PersistenceSnapshot;
  markError(message: string): PersistenceSnapshot;
  clearError(): PersistenceSnapshot;
}

export declare function createPersistenceStateMachine(
  initialMode?: PersistenceMode,
): PersistenceStateMachine;

export declare class StudioSessionTransport {
  constructor(opts: {
    baseUrl?: string;
    workspace: string;
    site: string;
    wsUrl?: string | null;
    WebSocketImpl?: typeof WebSocket;
    stateMachine: PersistenceStateMachine;
    onServerMessage?: ((msg: Record<string, unknown>) => void) | null;
    onConflict?: ((msg: Record<string, unknown>, transport: StudioSessionTransport) => void) | null;
    reconnectDelaysMs?: number[];
  });
  readonly serverSeq: number;
  readonly queuedOps: Array<{ opId: string; baseSeq: number; batch: unknown; sent: boolean }>;
  connect(): void;
  enqueueBatch(batch: unknown, baseSeq?: number): Promise<Record<string, unknown>>;
  sendCheckpoint(reason?: 'save' | 'auto' | 'publish', note?: string | null): boolean;
  sendSeed(irJson: string | Record<string, unknown>): boolean;
  resolveConflict(opts?: { action?: 'rebase' | 'discard'; newBaseSeq?: number }): void;
  close(): void;
}

export declare class StudioApiClient {
  constructor(opts?: {
    baseUrl?: string;
    fetchImpl?: typeof fetch;
    getHeaders?: (() => Promise<Record<string, string>> | Record<string, string>) | null;
  });
  health(): Promise<Record<string, unknown>>;
  getAuthSession(): Promise<Record<string, unknown>>;
  listAssets(workspace: string, site: string): Promise<Record<string, unknown>>;
  uploadAsset(
    workspace: string,
    site: string,
    sha256: string,
    body: BodyInit,
    opts?: { contentType?: string; signal?: AbortSignal },
  ): Promise<Record<string, unknown>>;
  streamAsset(
    workspace: string,
    site: string,
    sha256: string,
    opts?: { signal?: AbortSignal },
  ): Promise<{ response: Response; stream: ReadableStream<Uint8Array> | null }>;
  deleteAsset(workspace: string, site: string, sha256: string): Promise<Record<string, unknown>>;
  syncHttp(workspace: string, site: string, payload: Record<string, unknown>): Promise<Record<string, unknown>>;
  getSyncState(workspace: string, site: string, sinceSeq?: number): Promise<Record<string, unknown>>;
  createPublishJob(workspace: string, site: string, manifest: Record<string, unknown>): Promise<Record<string, unknown>>;
  listPublishJobs(workspace: string, site: string): Promise<Record<string, unknown>>;
  getPublishStatus(workspace: string, site: string, jobId: string): Promise<Record<string, unknown>>;
  downloadPublishArtifact(
    workspace: string,
    site: string,
    jobId: string,
    opts?: { signal?: AbortSignal },
  ): Promise<{
    response: Response;
    bytes: Uint8Array;
    revisionId: string | null;
    manifestSha256: string | null;
  }>;
}

export declare const LOCAL_PROJECT_FORMAT = 'sws-local-project-v1';

export interface LocalProjectBundle {
  format: string;
  irJson: string;
  assetManifest: Record<string, unknown> | null;
  assets: Array<Record<string, unknown>>;
}

export declare function serializeLocalProject(opts: {
  irJson: string | Record<string, unknown>;
  assetManifest?: Record<string, unknown> | null;
  assets?: Array<Record<string, unknown>>;
}): string;

export declare function parseLocalProject(text: string): Promise<LocalProjectBundle>;

export declare function saveProjectDirectory(opts: {
  irJson: string | Record<string, unknown>;
  assetManifest?: Record<string, unknown> | null;
  assets?: Array<Record<string, unknown>>;
  suggestedName?: string;
  directoryPicker?: (() => Promise<FileSystemDirectoryHandle>) | null;
  fallbackSave?: ((bundleJson: string, suggestedName: string) => Promise<string | void> | string | void) | null;
}): Promise<{ ok: true; mode: 'directory' | 'bundle'; fileName: string }>;

export declare class LocalFileAdapter {
  constructor(opts: { stateMachine: PersistenceStateMachine });
  readonly fileName: string | null;
  readonly hasFileHandle: boolean;
  openText(irJson: string, opts?: { fileName?: string; handle?: unknown; dirty?: boolean }): { irJson: string; fileName: string };
  openFileObject(file: { text(): Promise<string>; name?: string }): Promise<{ irJson: string; fileName: string }>;
  openWithPicker(opts?: { windowObj?: unknown }): Promise<{ irJson: string; fileName: string }>;
  save(
    irJson: string,
    opts?: {
      handle?: unknown;
      suggestedName?: string;
      savePicker?: unknown;
      fallbackSave?: ((irJson: string, suggestedName: string) => Promise<string | void> | string | void) | null;
      saveAs?: boolean;
    },
  ): Promise<{ ok: true; fileName: string; snapshot: PersistenceSnapshot }>;
}
