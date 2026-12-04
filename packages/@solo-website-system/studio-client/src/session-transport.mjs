// WebSocket v1 + HTTP sync transport for Studio SiteSession (#75).
// Implements docs/STUDIO_SESSIONS.md protocol with deterministic idempotent
// op_id queuing across disconnects and explicit server conflict resolution.

const DEFAULT_RECONNECT_DELAYS_MS = [250, 750, 1500, 3000];

function randomHex(byteCount = 8) {
  const bytes = new Uint8Array(byteCount);
  if (typeof globalThis.crypto?.getRandomValues === 'function') {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < byteCount; i++) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

function normalizeWsUrl(baseUrl, workspace, site) {
  const url = new URL(`/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/session`, baseUrl);
  if (url.protocol === 'https:') url.protocol = 'wss:';
  else if (url.protocol === 'http:') url.protocol = 'ws:';
  return url.toString();
}

export class StudioSessionTransport {
  #url;
  #wsFactory;
  #state;
  #onMessage;
  #onConflict;
  #reconnectDelays;
  #ws = null;
  #closed = false;
  #reconnectAttempt = 0;
  #reconnectTimer = null;
  #pingTimer = null;
  #serverSeq = 0;
  #opCounter = 0;
  // Ordered queue of { opId, baseSeq, batch, sent, resolve, reject }
  #queue = [];
  #inflightOpId = null;

  constructor({
    baseUrl,
    workspace,
    site,
    wsUrl = null,
    WebSocketImpl = globalThis.WebSocket,
    stateMachine,
    onServerMessage = null,
    onConflict = null,
    reconnectDelaysMs = DEFAULT_RECONNECT_DELAYS_MS,
  }) {
    if (!stateMachine) {
      throw new TypeError('stateMachine is required');
    }
    this.#url = wsUrl || normalizeWsUrl(baseUrl, workspace, site);
    this.#wsFactory = WebSocketImpl;
    this.#state = stateMachine;
    this.#onMessage = onServerMessage;
    this.#onConflict = onConflict;
    this.#reconnectDelays = reconnectDelaysMs;
    this.#state.setMode('studio');
  }

  get serverSeq() {
    return this.#serverSeq;
  }

  get queuedOps() {
    return this.#queue.map((entry) => ({
      opId: entry.opId,
      baseSeq: entry.baseSeq,
      batch: entry.batch,
      sent: entry.sent,
    }));
  }

  connect() {
    if (this.#closed) {
      throw new Error('transport_closed: StudioSessionTransport is closed');
    }
    if (typeof this.#wsFactory !== 'function') {
      throw new Error('websocket_unavailable: WebSocket implementation missing');
    }
    if (this.#ws && (this.#ws.readyState === 0 || this.#ws.readyState === 1)) {
      return;
    }

    const ws = new this.#wsFactory(this.#url);
    this.#ws = ws;

    const handleOpen = () => {
      if (this.#closed || this.#ws !== ws) return;
      this.#reconnectAttempt = 0;
      this.#state.setConnected(true);
      this.#sendFrame({ type: 'sync', since_seq: this.#serverSeq });
      this.#flushNext();
    };

    const handleMessage = (event) => {
      if (this.#closed || this.#ws !== ws) return;
      let msg;
      try {
        msg = typeof event.data === 'string' ? JSON.parse(event.data) : event.data;
      } catch {
        return;
      }
      this.#handleServerFrame(msg);
    };

    const handleClose = () => {
      if (this.#ws !== ws) return;
      this.#ws = null;
      this.#inflightOpId = null;
      for (const item of this.#queue) {
        item.sent = false;
      }
      this.#state.setConnected(false);
      this.#state.setQueueDepth(this.#queue.length);
      if (!this.#closed) {
        this.#scheduleReconnect();
      }
    };

    const handleError = () => {
      this.#state.setConnected(false);
    };

    if (typeof ws.addEventListener === 'function') {
      ws.addEventListener('open', handleOpen);
      ws.addEventListener('message', handleMessage);
      ws.addEventListener('close', handleClose);
      ws.addEventListener('error', handleError);
    } else {
      ws.onopen = handleOpen;
      ws.onmessage = handleMessage;
      ws.onclose = handleClose;
      ws.onerror = handleError;
    }
  }

  /**
   * Queue an edit `CommandBatch` with a stable idempotent `op_id`.
   * Reconnects re-send the exact same `op_id`, preventing duplicate mutations.
   */
  enqueueBatch(batch, baseSeq = this.#serverSeq) {
    if (this.#closed) {
      return Promise.reject(new Error('transport_closed: StudioSessionTransport is closed'));
    }
    this.#opCounter += 1;
    const opId = `op-${this.#opCounter}-${randomHex(6)}`;
    this.#state.markDirty();

    return new Promise((resolve, reject) => {
      this.#queue.push({
        opId,
        baseSeq,
        batch,
        sent: false,
        resolve,
        reject,
      });
      this.#state.setQueueDepth(this.#queue.length);
      this.#flushNext();
    });
  }

  sendCheckpoint(reason = 'save', note = null) {
    return this.#sendFrame({
      type: 'checkpoint',
      reason,
      ...(note ? { note } : {}),
    });
  }

  sendSeed(irJson) {
    return this.#sendFrame({
      type: 'seed',
      doc: typeof irJson === 'string' ? JSON.parse(irJson) : irJson,
    });
  }

  resolveConflict({ action = 'rebase', newBaseSeq = this.#serverSeq } = {}) {
    this.#state.clearConflict();
    if (action === 'discard') {
      const dropped = this.#queue.splice(0);
      this.#inflightOpId = null;
      for (const item of dropped) {
        item.reject(new Error('conflict_discarded: local queued edit discarded in favor of server state'));
      }
      this.#state.markStudioSynced({ serverSeq: this.#serverSeq });
      return;
    }
    for (const item of this.#queue) {
      item.baseSeq = newBaseSeq;
      item.sent = false;
    }
    this.#inflightOpId = null;
    this.#state.setQueueDepth(this.#queue.length);
    this.#flushNext();
  }

  close() {
    this.#closed = true;
    if (this.#reconnectTimer) {
      clearTimeout(this.#reconnectTimer);
      this.#reconnectTimer = null;
    }
    if (this.#pingTimer) {
      clearInterval(this.#pingTimer);
      this.#pingTimer = null;
    }
    if (this.#ws) {
      try {
        this.#ws.close(1000, 'client_closed');
      } catch {
        // Ignore close errors.
      }
      this.#ws = null;
    }
    for (const item of this.#queue.splice(0)) {
      item.reject(new Error('transport_closed: StudioSessionTransport closed before ack'));
    }
    this.#inflightOpId = null;
  }

  #scheduleReconnect() {
    if (this.#reconnectTimer || this.#closed) return;
    const delay =
      this.#reconnectDelays[Math.min(this.#reconnectAttempt, this.#reconnectDelays.length - 1)] ?? 1000;
    this.#reconnectAttempt += 1;
    this.#reconnectTimer = setTimeout(() => {
      this.#reconnectTimer = null;
      if (!this.#closed) {
        this.connect();
      }
    }, delay);
  }

  #sendFrame(frame) {
    if (!this.#ws || this.#ws.readyState !== 1) {
      return false;
    }
    this.#ws.send(JSON.stringify(frame));
    return true;
  }

  #flushNext() {
    if (this.#closed || this.#inflightOpId !== null) return;
    if (!this.#ws || this.#ws.readyState !== 1) return;
    if (this.#state.snapshot().conflict) return;
    const next = this.#queue[0];
    if (!next || next.sent) return;

    next.sent = true;
    this.#inflightOpId = next.opId;
    const ok = this.#sendFrame({
      type: 'batch',
      op_id: next.opId,
      base_seq: next.baseSeq,
      commands: next.batch,
    });
    if (!ok) {
      next.sent = false;
      this.#inflightOpId = null;
    }
  }

  #handleServerFrame(msg) {
    if (!msg || typeof msg !== 'object') return;
    switch (msg.type) {
      case 'welcome':
      case 'state': {
        if (typeof msg.seq === 'number') {
          this.#serverSeq = msg.seq;
        }
        this.#state.setConnected(true);
        if (this.#queue.length === 0) {
          this.#state.markStudioSynced({ serverSeq: this.#serverSeq });
        } else {
          this.#flushNext();
        }
        break;
      }
      case 'replay': {
        const entries = Array.isArray(msg.entries) ? msg.entries : [];
        for (const entry of entries) {
          if (typeof entry.seq === 'number' && entry.seq > this.#serverSeq) {
            this.#serverSeq = entry.seq;
          }
          if (entry.op_id) {
            this.#resolveQueuedOp(entry.op_id, entry);
          }
        }
        if (this.#queue.length === 0) {
          this.#state.markStudioSynced({ serverSeq: this.#serverSeq });
        } else {
          this.#flushNext();
        }
        break;
      }
      case 'ack': {
        if (typeof msg.seq === 'number') {
          this.#serverSeq = Math.max(this.#serverSeq, msg.seq);
        }
        this.#resolveQueuedOp(msg.op_id, msg);
        if (this.#queue.length === 0) {
          this.#state.markStudioSynced({ serverSeq: this.#serverSeq });
        } else {
          this.#state.setQueueDepth(this.#queue.length);
          this.#flushNext();
        }
        break;
      }
      case 'conflict': {
        if (typeof msg.seq === 'number') {
          this.#serverSeq = Math.max(this.#serverSeq, msg.seq);
        }
        if (this.#queue[0]) {
          this.#queue[0].sent = false;
        }
        this.#inflightOpId = null;
        this.#state.markConflict(msg);
        if (typeof this.#onConflict === 'function') {
          this.#onConflict(msg, this);
        }
        break;
      }
      case 'error': {
        const front = this.#queue.find((q) => q.opId === msg.op_id);
        if (front) {
          const idx = this.#queue.indexOf(front);
          if (idx >= 0) this.#queue.splice(idx, 1);
          if (this.#inflightOpId === front.opId) this.#inflightOpId = null;
          front.reject(new Error(`${msg.code || 'session_error'}: ${msg.message || 'rejected'}`));
          this.#state.setQueueDepth(this.#queue.length);
        }
        this.#state.markError(msg.message || msg.code || 'Session error');
        break;
      }
      case 'revoked': {
        this.#state.markError('Session revoked — please re-authenticate');
        this.close();
        break;
      }
      default:
        break;
    }

    if (typeof this.#onMessage === 'function') {
      this.#onMessage(msg);
    }
  }

  #resolveQueuedOp(opId, payload) {
    const idx = this.#queue.findIndex((entry) => entry.opId === opId);
    if (idx === -1) return;
    const [removed] = this.#queue.splice(idx, 1);
    if (this.#inflightOpId === opId) {
      this.#inflightOpId = null;
    }
    this.#state.setQueueDepth(this.#queue.length);
    removed.resolve(payload);
  }
}
