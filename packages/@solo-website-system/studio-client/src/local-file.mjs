// Local file adapter for zero-Studio-account IR open, save, and static export (#75).
// Browser draft recovery is deliberately deferred; `Saved to file` is emitted
// only after an explicit file write commits cleanly.

export class LocalFileAdapter {
  #state;
  #currentHandle = null;
  #currentName = null;

  constructor({ stateMachine }) {
    if (!stateMachine) {
      throw new TypeError('stateMachine is required');
    }
    this.#state = stateMachine;
  }

  get fileName() {
    return this.#currentName;
  }

  get hasFileHandle() {
    return this.#currentHandle !== null;
  }

  /**
   * Open an IR document directly from text (or `<input type="file">`), resetting
   * state to `Saved to file` because the file was just loaded from disk.
   */
  openText(irJson, { fileName = 'site.sws.json', handle = null, dirty = false } = {}) {
    if (typeof irJson !== 'string' || !irJson.trim()) {
      throw new Error('invalid_file: IR file contents must be non-empty JSON text');
    }
    this.#currentHandle = handle;
    this.#currentName = fileName;
    this.#state.markLocalOpened({ fileName, dirty });
    return { irJson, fileName };
  }

  async openFileObject(file) {
    if (!file || typeof file.text !== 'function') {
      throw new TypeError('file must implement .text()');
    }
    const text = await file.text();
    return this.openText(text, { fileName: file.name || 'site.sws.json', handle: null });
  }

  async openWithPicker({ windowObj = globalThis.window } = {}) {
    if (!windowObj || typeof windowObj.showOpenFilePicker !== 'function') {
      throw new Error('file_picker_unsupported: browser File System Access API unavailable');
    }
    const [handle] = await windowObj.showOpenFilePicker({
      multiple: false,
      types: [
        {
          description: 'Solo Website System IR JSON',
          accept: { 'application/json': ['.json', '.sws.json'] },
        },
      ],
    });
    const file = await handle.getFile();
    const text = await file.text();
    return this.openText(text, {
      fileName: file.name || handle.name || 'site.sws.json',
      handle,
    });
  }

  /**
   * Explicitly persist IR JSON to disk.
   * Transitions state to `Saved to file` ONLY when the write commits cleanly.
   * User cancellation (`AbortError`) or write failure leaves state unchanged.
   */
  async save(irJson, {
    handle = this.#currentHandle,
    suggestedName = this.#currentName || 'site.sws.json',
    savePicker = globalThis.window?.showSaveFilePicker?.bind(globalThis.window),
    fallbackSave = null,
    saveAs = false,
  } = {}) {
    let targetHandle = saveAs ? null : handle;

    if (!targetHandle && typeof savePicker === 'function') {
      targetHandle = await savePicker({
        suggestedName,
        types: [
          {
            description: 'Solo Website System IR JSON',
            accept: { 'application/json': ['.json', '.sws.json'] },
          },
        ],
      });
    }

    if (targetHandle && typeof targetHandle.createWritable === 'function') {
      const writable = await targetHandle.createWritable();
      try {
        await writable.write(irJson);
        await writable.close();
      } catch (err) {
        if (typeof writable.abort === 'function') {
          await writable.abort().catch(() => {});
        }
        throw err;
      }
      this.#currentHandle = targetHandle;
      this.#currentName = targetHandle.name || suggestedName;
      this.#state.markFileSaved({ fileName: this.#currentName });
      return {
        ok: true,
        fileName: this.#currentName,
        snapshot: this.#state.snapshot(),
      };
    }

    if (typeof fallbackSave === 'function') {
      const outName = await fallbackSave(irJson, suggestedName);
      this.#currentName = typeof outName === 'string' && outName ? outName : suggestedName;
      this.#state.markFileSaved({ fileName: this.#currentName });
      return {
        ok: true,
        fileName: this.#currentName,
        snapshot: this.#state.snapshot(),
      };
    }

    throw new Error('save_unavailable: no writable file handle or save adapter provided');
  }
}
