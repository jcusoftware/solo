// Parent-side isolated canvas host controller (#72).
// Manages the <iframe sandbox="allow-scripts" referrerpolicy="no-referrer"> and
// validated MessageChannel handshake without embedding site HTML in the parent DOM.

export const CANVAS_IFRAME_SANDBOX = 'allow-scripts';
export const CANVAS_REFERRER_POLICY = 'no-referrer';

export const CANVAS_HTML = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>SWS Isolated Canvas</title>
<script src="/canvas-bridge.js" defer></script>
</head>
<body>
<div id="sws-canvas-root"></div>
</body>
</html>
`;

export function generateNonce() {
  const bytes = new Uint8Array(16);
  globalThis.crypto.getRandomValues(bytes);
  let hex = '';
  for (let i = 0; i < bytes.length; i += 1) {
    hex += bytes[i].toString(16).padStart(2, '0');
  }
  return hex;
}

export class CanvasHost {
  #iframe = null;
  #port = null;
  #nonce = null;
  #seq = 1;
  #pending = new Map();
  #selectListeners = new Set();
  #geometryListeners = new Set();
  #windowListener = null;

  get isConnected() {
    return this.#port !== null;
  }

  get nonce() {
    return this.#nonce;
  }

  mount(iframe, canvasOrigin, timeoutMs = 10_000) {
    this.destroy();
    const originUrl = new URL(canvasOrigin);
    const cleanOrigin = originUrl.origin;
    const nonce = generateNonce();
    this.#iframe = iframe;
    this.#nonce = nonce;

    iframe.setAttribute('sandbox', CANVAS_IFRAME_SANDBOX);
    iframe.referrerPolicy = CANVAS_REFERRER_POLICY;

    return new Promise((resolve, reject) => {
      let settled = false;
      const timer = setTimeout(() => {
        if (!settled) {
          settled = true;
          this.destroy();
          reject(new Error('canvas_handshake_timeout: isolated canvas did not acknowledge handshake'));
        }
      }, timeoutMs);

      const fail = (err) => {
        if (!settled) {
          settled = true;
          clearTimeout(timer);
          this.destroy();
          reject(err);
        }
      };

      const onWindowMessage = (event) => {
        if (
          event.source !== iframe.contentWindow ||
          event.origin !== 'null' ||
          !event.data ||
          event.data.type !== 'sws:canvas:ready' ||
          event.data.nonce !== nonce
        ) {
          return;
        }
        window.removeEventListener('message', onWindowMessage);
        this.#windowListener = null;

        const channel = new MessageChannel();
        const port1 = channel.port1;
        this.#port = port1;

        port1.onmessage = (portEvent) => {
          const msg = portEvent.data;
          if (!msg || typeof msg !== 'object') return;
          if (msg.type === 'sws:canvas:ack') {
            if (msg.nonce === nonce && !settled) {
              settled = true;
              clearTimeout(timer);
              resolve();
            } else if (!settled) {
              fail(new Error('canvas_handshake_invalid: mismatched ack nonce'));
            }
            return;
          }
          if (msg.type === 'sws:canvas:select') {
            for (const cb of this.#selectListeners) cb(msg);
            return;
          }
          if (msg.type === 'sws:canvas:geometry') {
            if (typeof msg.seq === 'number' && this.#pending.has(msg.seq)) {
              const p = this.#pending.get(msg.seq);
              this.#pending.delete(msg.seq);
              p.resolve(msg);
            }
            for (const cb of this.#geometryListeners) cb(msg);
            return;
          }
          if (msg.type === 'sws:canvas:applied' && typeof msg.seq === 'number') {
            const p = this.#pending.get(msg.seq);
            if (p) {
              this.#pending.delete(msg.seq);
              p.resolve(msg);
            }
          }
        };
        port1.start();

        // Sandboxed iframe without `allow-same-origin` has an opaque ("null") origin,
        // so targetOrigin must be "*" while authenticity is enforced by the 128-bit nonce
        // and private MessageChannel port transfer.
        iframe.contentWindow.postMessage(
          { type: 'sws:canvas:init', nonce },
          '*',
          [channel.port2],
        );
      };

      this.#windowListener = onWindowMessage;
      window.addEventListener('message', onWindowMessage);

      const parentOrigin = encodeURIComponent(window.location.origin);
      iframe.src = `${cleanOrigin}/canvas.html#n=${nonce}&o=${parentOrigin}`;
    });
  }

  #send(payload) {
    if (!this.#port) {
      return Promise.reject(new Error('canvas_not_connected: mount() has not completed'));
    }
    const seq = this.#seq++;
    return new Promise((resolve, reject) => {
      this.#pending.set(seq, { resolve, reject });
      this.#port.postMessage({ ...payload, seq });
    });
  }

  mountPage(snapshot) {
    return this.#send({
      type: 'mount',
      page_id: snapshot.page_id,
      title: snapshot.title,
      lang: snapshot.lang,
      body_html: snapshot.body_html,
      base_css: snapshot.base_css,
      token_css: snapshot.token_css,
    });
  }

  applyDelta(delta) {
    return this.#send({
      type: 'delta',
      kind: delta.kind,
      page_id: delta.page_id,
      token_css: delta.token_css,
      base_css: delta.base_css,
      updated_sections: delta.updated_sections,
      removed_section_uids: delta.removed_section_uids,
      full_body_html: delta.full_body_html,
    });
  }

  applyTokenCss(tokenCss) {
    return this.#send({ type: 'tokens', token_css: tokenCss });
  }

  setSelection(uid) {
    return this.#send({ type: 'select', uid });
  }

  requestGeometry(uid = null) {
    return this.#send({ type: 'measure', uid });
  }

  onSelect(callback) {
    this.#selectListeners.add(callback);
    return () => this.#selectListeners.delete(callback);
  }

  onGeometry(callback) {
    this.#geometryListeners.add(callback);
    return () => this.#geometryListeners.delete(callback);
  }

  destroy() {
    if (this.#windowListener && typeof window !== 'undefined') {
      window.removeEventListener('message', this.#windowListener);
      this.#windowListener = null;
    }
    if (this.#port) {
      this.#port.close();
      this.#port = null;
    }
    for (const p of this.#pending.values()) {
      p.reject(new Error('canvas_destroyed: CanvasHost was destroyed'));
    }
    this.#pending.clear();
    this.#iframe = null;
    this.#nonce = null;
  }
}
