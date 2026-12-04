// Explicit persistence and sync state machine for @solo-website-system/studio-client (#75).
// Enforces honest distinction between local file writes (`Saved to file`),
// remote Studio server acknowledgments (`Synced to Studio`), and queued edits.

export const PERSISTENCE_LABELS = Object.freeze({
  'local-clean': 'Saved to file',
  'local-dirty': 'Unsaved local changes',
  'studio-synced': 'Synced to Studio',
  'studio-queued': 'Queued for Studio sync',
  'studio-offline': 'Offline — queued locally',
  'studio-conflict': 'Sync conflict — review required',
  error: 'Error',
});

/**
 * Create a reactive persistence/sync state tracker.
 * Guarantee:
 * - `Saved to file` occurs only when `markFileSaved()` succeeds.
 * - `Synced to Studio` occurs only when `markStudioSynced()` is called with 0 queued ops.
 * - Any queued/offline/conflict/error state sets both `isSavedToFile` and `isSyncedToStudio` to false.
 */
export function createPersistenceStateMachine(initialMode = 'local') {
  const listeners = new Set();
  const state = {
    mode: initialMode === 'studio' ? 'studio' : 'local',
    status: initialMode === 'studio' ? 'studio-offline' : 'local-clean',
    connected: false,
    dirtyLocal: false,
    queuedCount: 0,
    serverSeq: null,
    fileName: null,
    lastSavedAt: null,
    lastSyncedAt: null,
    conflict: null,
    errorMessage: null,
  };

  function recomputeStatus() {
    if (state.errorMessage) {
      state.status = 'error';
      return;
    }
    if (state.conflict) {
      state.status = 'studio-conflict';
      return;
    }
    if (state.mode === 'studio') {
      if (!state.connected) {
        state.status = 'studio-offline';
      } else if (state.queuedCount > 0 || state.dirtyLocal) {
        state.status = 'studio-queued';
      } else {
        state.status = 'studio-synced';
      }
      return;
    }
    state.status = state.dirtyLocal ? 'local-dirty' : 'local-clean';
  }

  function snapshot() {
    const label = PERSISTENCE_LABELS[state.status] || state.status;
    return Object.freeze({
      mode: state.mode,
      status: state.status,
      label,
      isSavedToFile: state.status === 'local-clean',
      isSyncedToStudio: state.status === 'studio-synced',
      isDirty: state.status !== 'local-clean' && state.status !== 'studio-synced',
      connected: state.connected,
      queuedCount: state.queuedCount,
      serverSeq: state.serverSeq,
      fileName: state.fileName,
      lastSavedAt: state.lastSavedAt,
      lastSyncedAt: state.lastSyncedAt,
      conflict: state.conflict,
      errorMessage: state.errorMessage,
    });
  }

  function emit() {
    recomputeStatus();
    const snap = snapshot();
    for (const fn of listeners) {
      fn(snap);
    }
    return snap;
  }

  return {
    snapshot,
    subscribe(listener) {
      if (typeof listener !== 'function') {
        throw new TypeError('listener must be a function');
      }
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    setMode(mode) {
      state.mode = mode === 'studio' ? 'studio' : 'local';
      return emit();
    },
    setFileName(fileName) {
      state.fileName = fileName || null;
      return emit();
    },
    markLocalOpened({ fileName = null, dirty = false } = {}) {
      state.mode = 'local';
      state.fileName = fileName;
      state.dirtyLocal = Boolean(dirty);
      state.queuedCount = 0;
      state.conflict = null;
      state.errorMessage = null;
      if (!dirty) {
        state.lastSavedAt = new Date().toISOString();
      }
      return emit();
    },
    markDirty() {
      state.dirtyLocal = true;
      state.errorMessage = null;
      return emit();
    },
    markFileSaved({ fileName = state.fileName } = {}) {
      state.mode = 'local';
      state.fileName = fileName || null;
      state.dirtyLocal = false;
      state.errorMessage = null;
      state.lastSavedAt = new Date().toISOString();
      return emit();
    },
    setConnected(connected) {
      state.connected = Boolean(connected);
      if (connected) {
        state.errorMessage = null;
      }
      return emit();
    },
    setQueueDepth(count) {
      state.queuedCount = Math.max(0, Number(count) || 0);
      return emit();
    },
    markStudioSynced({ serverSeq = state.serverSeq } = {}) {
      state.mode = 'studio';
      state.connected = true;
      state.dirtyLocal = false;
      state.queuedCount = 0;
      state.serverSeq = serverSeq ?? state.serverSeq;
      state.conflict = null;
      state.errorMessage = null;
      state.lastSyncedAt = new Date().toISOString();
      return emit();
    },
    markConflict(conflict) {
      state.conflict = conflict || { message: 'Remote revision diverged' };
      return emit();
    },
    clearConflict() {
      state.conflict = null;
      return emit();
    },
    markError(message) {
      state.errorMessage = message ? String(message) : 'Unknown error';
      return emit();
    },
    clearError() {
      state.errorMessage = null;
      return emit();
    },
  };
}
