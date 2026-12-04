// Trusted isolated canvas bridge executed inside <iframe sandbox="allow-scripts" referrerpolicy="no-referrer">.
// Served under HeaderProfile::Canvas (script-src 'self'; style-src 'self'; connect-src 'none').

import { Idiomorph } from 'idiomorph';

const BANNED_TAGS = new Set([
  'script', 'style', 'iframe', 'object', 'embed', 'applet', 'base', 'meta', 'link',
  'frame', 'frameset', 'animate', 'animatemotion', 'animatetransform', 'set',
  'foreignobject', 'handler', 'listener', 'maction', 'head', 'html', 'body', 'title',
  'xmp', 'plaintext', 'noembed', 'noframes', 'portal', 'fencedframe',
]);

const URL_ATTRS = new Set([
  'href', 'src', 'action', 'formaction', 'poster', 'cite', 'data',
  'xlink:href', 'background', 'longdesc', 'usemap', 'dynsrc', 'lowsrc',
]);

const URL_LIST_ATTRS = new Set(['srcset', 'imagesrcset', 'ping']);

function isSafeUrl(attr, val, tag) {
  if (!val) return true;
  for (let i = 0; i < val.length; i += 1) {
    if (val.charCodeAt(i) < 0x20 || val.charCodeAt(i) === 0x7f) return false;
  }
  const t = val.trim();
  if (!t) return true;
  if (t.startsWith('//') || t.includes('\\')) return false;
  if (t[0] === '#' || t[0] === '/' || t[0] === '?') return true;
  const low = t.toLowerCase();
  if (low.startsWith('https://') || low.startsWith('http://')) {
    const rest = low.slice(low.indexOf('://') + 3);
    const auth = rest.split(/[/?#]/)[0];
    return Boolean(auth) && !/\s/.test(t);
  }
  if (attr === 'href' && (low.startsWith('mailto:') || low.startsWith('tel:'))) {
    return true;
  }
  if (tag === 'img' && attr === 'src' && /^data:image\/(?:png|jpeg|gif|webp|avif);/i.test(low)) {
    return true;
  }
  const beforeDelim = t.split(/[/?#]/)[0];
  return !beforeDelim.includes(':');
}

function isSafeUrlList(attr, val, tag) {
  const t = val.trim();
  if (!t) return true;
  if (attr === 'ping') {
    return t.split(/\s+/).every((tok) => isSafeUrl('src', tok, tag));
  }
  return t.split(',').every((cand) => {
    const tok = cand.trim().split(/\s+/)[0];
    return Boolean(tok) && isSafeUrl('src', tok, tag);
  });
}

function sanitizeNodeTree(root) {
  const els = root.querySelectorAll('*');
  for (let i = els.length - 1; i >= 0; i -= 1) {
    const el = els[i];
    const tag = el.tagName.toLowerCase();
    if (BANNED_TAGS.has(tag)) {
      el.remove();
      continue;
    }
    const attrs = el.attributes;
    for (let j = attrs.length - 1; j >= 0; j -= 1) {
      const name = attrs[j].name.toLowerCase();
      const value = attrs[j].value;
      if (name === 'style' || name === 'srcdoc' || /^on[a-z]/i.test(name)) {
        el.removeAttribute(attrs[j].name);
      } else if (URL_ATTRS.has(name) && !isSafeUrl(name, value, tag)) {
        el.removeAttribute(attrs[j].name);
      } else if (URL_LIST_ATTRS.has(name) && !isSafeUrlList(name, value, tag)) {
        el.removeAttribute(attrs[j].name);
      }
    }
  }
}

function sanitizeHtml(html) {
  const tpl = document.createElement('template');
  tpl.innerHTML = String(html ?? '');
  sanitizeNodeTree(tpl.content);
  return tpl.content;
}

function parseHashHandshake() {
  const hash = location.hash.startsWith('#') ? location.hash.slice(1) : '';
  const params = new URLSearchParams(hash);
  const nonce = params.get('n') || '';
  const parentOrigin = params.get('o') || '';
  if (!/^[0-9a-f]{32}$/.test(nonce)) return null;
  if (
    !/^https:\/\/[a-z0-9.-]+(:\d+)?$/i.test(parentOrigin) &&
    !/^http:\/\/(localhost|127\.0\.0\.1)(:\d+)?$/i.test(parentOrigin)
  ) {
    return null;
  }
  return { nonce, parentOrigin };
}

(function initCanvasBridge() {
  const handshake = parseHashHandshake();
  if (!handshake) return;
  const { nonce, parentOrigin } = handshake;

  const baseSheet = new CSSStyleSheet();
  const tokenSheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [baseSheet, tokenSheet];

  let root = document.getElementById('sws-canvas-root');
  if (!root) {
    root = document.createElement('div');
    root.id = 'sws-canvas-root';
    document.body.appendChild(root);
  }

  let port = null;
  let selectedUid = null;
  let geomRaf = 0;

  function findByUid(uid) {
    if (!uid) return null;
    return root.querySelector(`[data-sws-uid="${CSS.escape(uid)}"]`);
  }

  function measure(uid) {
    const el = findByUid(uid);
    const scroll = { x: window.scrollX, y: window.scrollY };
    const viewport = { width: window.innerWidth, height: window.innerHeight };
    if (!el) {
      return { uid: uid ?? null, found: false, rect: null, scroll, viewport };
    }
    const r = el.getBoundingClientRect();
    return {
      uid,
      found: true,
      rect: { x: r.left, y: r.top, width: r.width, height: r.height },
      scroll,
      viewport,
    };
  }

  function captureState() {
    const active = document.activeElement;
    let focusInfo = null;
    if (active && active !== document.body && root.contains(active)) {
      focusInfo = {
        uid: active.getAttribute('data-sws-uid'),
        id: active.id || null,
        selStart: typeof active.selectionStart === 'number' ? active.selectionStart : null,
        selEnd: typeof active.selectionEnd === 'number' ? active.selectionEnd : null,
      };
    }
    return { scrollX: window.scrollX, scrollY: window.scrollY, focusInfo };
  }

  function restoreState(saved) {
    if (saved.focusInfo) {
      let target = saved.focusInfo.uid ? findByUid(saved.focusInfo.uid) : null;
      if (!target && saved.focusInfo.id) {
        target = root.querySelector(`#${CSS.escape(saved.focusInfo.id)}`);
      }
      if (target && document.activeElement !== target && typeof target.focus === 'function') {
        target.focus({ preventScroll: true });
        if (saved.focusInfo.selStart !== null && typeof target.setSelectionRange === 'function') {
          try {
            target.setSelectionRange(saved.focusInfo.selStart, saved.focusInfo.selEnd ?? saved.focusInfo.selStart);
          } catch {
            // input type may not support selection range
          }
        }
      }
    }
    window.scrollTo(saved.scrollX, saved.scrollY);
  }

  function scheduleGeometryRelay() {
    if (!port || !selectedUid || geomRaf) return;
    geomRaf = requestAnimationFrame(() => {
      geomRaf = 0;
      if (port && selectedUid) {
        port.postMessage({ type: 'sws:canvas:geometry', ...measure(selectedUid) });
      }
    });
  }

  root.addEventListener(
    'click',
    (e) => {
      const target = e.target instanceof Element ? e.target : null;
      if (!target) return;
      if (target.closest('a[href]') || target.closest('button[type="submit"], input[type="submit"]')) {
        e.preventDefault();
      }
      const keyed = target.closest('[data-sws-uid]');
      if (!keyed || !port) return;
      selectedUid = keyed.getAttribute('data-sws-uid');
      port.postMessage({ type: 'sws:canvas:select', ...measure(selectedUid) });
    },
    true,
  );

  root.addEventListener('submit', (e) => e.preventDefault(), true);
  window.addEventListener('scroll', scheduleGeometryRelay, { passive: true });
  window.addEventListener('resize', scheduleGeometryRelay, { passive: true });

  function handlePortMessage(event) {
    const msg = event.data;
    if (!msg || typeof msg !== 'object') return;
    const seq = msg.seq;

    if (msg.type === 'mount') {
      const saved = captureState();
      if (typeof msg.lang === 'string' && msg.lang) document.documentElement.lang = msg.lang;
      if (typeof msg.title === 'string') document.title = msg.title;
      baseSheet.replaceSync(String(msg.base_css ?? ''));
      tokenSheet.replaceSync(String(msg.token_css ?? ''));
      Idiomorph.morph(root, sanitizeHtml(msg.body_html), { morphStyle: 'innerHTML', ignoreActiveValue: true });
      restoreState(saved);
      port.postMessage({ type: 'sws:canvas:applied', seq, kind: 'mount' });
      if (selectedUid) {
        port.postMessage({ type: 'sws:canvas:geometry', ...measure(selectedUid) });
      }
      return;
    }

    if (msg.type === 'delta') {
      if (typeof msg.token_css === 'string') tokenSheet.replaceSync(msg.token_css);
      if (typeof msg.base_css === 'string') baseSheet.replaceSync(msg.base_css);

      if (msg.kind === 'tokens_only' || msg.kind === 'none') {
        port.postMessage({ type: 'sws:canvas:applied', seq, kind: msg.kind });
        return;
      }

      const saved = captureState();
      if (msg.kind === 'full_page' && typeof msg.full_body_html === 'string') {
        Idiomorph.morph(root, sanitizeHtml(msg.full_body_html), { morphStyle: 'innerHTML', ignoreActiveValue: true });
      } else if (msg.kind === 'sections') {
        for (const patch of msg.updated_sections || []) {
          const target = findByUid(patch.uid);
          const frag = sanitizeHtml(patch.html);
          const nextEl = frag.firstElementChild;
          if (target && nextEl) {
            Idiomorph.morph(target, nextEl, { morphStyle: 'outerHTML', ignoreActiveValue: true });
          }
        }
        for (const remUid of msg.removed_section_uids || []) {
          const remEl = findByUid(remUid);
          if (remEl) remEl.remove();
        }
      }
      restoreState(saved);
      port.postMessage({ type: 'sws:canvas:applied', seq, kind: msg.kind });
      if (selectedUid) {
        port.postMessage({ type: 'sws:canvas:geometry', ...measure(selectedUid) });
      }
      return;
    }

    if (msg.type === 'tokens') {
      tokenSheet.replaceSync(String(msg.token_css ?? ''));
      port.postMessage({ type: 'sws:canvas:applied', seq, kind: 'tokens_only' });
      return;
    }

    if (msg.type === 'select') {
      selectedUid = msg.uid ?? null;
      port.postMessage({ type: 'sws:canvas:geometry', seq, ...measure(selectedUid) });
      return;
    }

    if (msg.type === 'measure') {
      port.postMessage({ type: 'sws:canvas:geometry', seq, ...measure(msg.uid ?? selectedUid) });
    }
  }

  function onHandshake(event) {
    if (
      event.source !== window.parent ||
      event.origin !== parentOrigin ||
      !event.data ||
      event.data.type !== 'sws:canvas:init' ||
      event.data.nonce !== nonce ||
      !event.ports ||
      !event.ports[0]
    ) {
      return;
    }
    window.removeEventListener('message', onHandshake);
    port = event.ports[0];
    port.onmessage = handlePortMessage;
    port.start();
    port.postMessage({ type: 'sws:canvas:ack', nonce });
  }

  window.addEventListener('message', onHandshake);
  window.parent.postMessage({ type: 'sws:canvas:ready', nonce }, parentOrigin);
})();
