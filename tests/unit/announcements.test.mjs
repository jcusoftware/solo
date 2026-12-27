import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import vm from 'node:vm';

const ROOT = resolve(import.meta.dirname, '..', '..');
const RS_PATH = resolve(ROOT, 'crates/sws-compiler/src/announcements.rs');
const JS_PATH = resolve(ROOT, 'crates/sws-compiler/src/announcements.js');

function createMockElement({ id = null, attrs = {}, children = [] } = {}) {
  const listeners = new Map();
  const el = {
    id,
    hidden: Object.prototype.hasOwnProperty.call(attrs, 'hidden'),
    open: Object.prototype.hasOwnProperty.call(attrs, 'open'),
    attrs: { ...attrs },
    children,
    focused: false,
    showModalCalled: false,
    closeCalled: false,
    getAttribute(name) {
      return Object.prototype.hasOwnProperty.call(this.attrs, name) ? this.attrs[name] : null;
    },
    setAttribute(name, val) {
      this.attrs[name] = String(val);
      if (name === 'open') this.open = true;
    },
    removeAttribute(name) {
      delete this.attrs[name];
      if (name === 'open') this.open = false;
    },
    hasAttribute(name) {
      return Object.prototype.hasOwnProperty.call(this.attrs, name);
    },
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, []);
      listeners.get(type).push(fn);
    },
    dispatchEvent(event) {
      for (const fn of listeners.get(event.type) || []) {
        fn(event);
      }
    },
    querySelector(selector) {
      const attr = selector.slice(1, -1);
      return this.children.find((c) => c.hasAttribute(attr)) || null;
    },
    querySelectorAll(selector) {
      const attr = selector.slice(1, -1);
      return this.children.filter((c) => c.hasAttribute(attr));
    },
    contains(target) {
      return target === this || this.children.includes(target);
    },
  };
  return el;
}

describe('accessible announcement bars & opt-in pop-ups (#125)', () => {
  it('enforces flow layout, focus-visible, reduced-motion, and zero-cookie contracts in announcements.rs', () => {
    const rs = readFileSync(RS_PATH, 'utf8');
    assert.match(rs, /position:\s*static;/);
    assert.match(rs, /scroll-padding-top:\s*4rem;/);
    assert.match(rs, /:focus-visible/);
    assert.match(rs, /min-width:\s*24px;/);
    assert.match(rs, /@media\s*\(prefers-reduced-motion:\s*reduce\)/);
    assert.match(rs, /role=\\"region\\"/);
    assert.match(rs, /aria-label=\\"Announcement\\"/);
    assert.match(rs, /<dialog id=\\"\{dialog_id\}\\" class=\\"sws-popup\\"/);
    assert.match(rs, /<noscript>/);
    assert.doesNotMatch(rs, /document\.cookie/);
  });

  it('announcements.js dismisses bars via sessionStorage, restores pop-up focus, and sets zero cookies', () => {
    const js = readFileSync(JS_PATH, 'utf8');
    assert.doesNotMatch(js, /cookie/i);
    assert.doesNotMatch(js, /localStorage/);

    const storage = new Map();
    const sessionStorage = {
      getItem: (k) => (storage.has(k) ? storage.get(k) : null),
      setItem: (k, v) => storage.set(k, String(v)),
    };

    const runScript = (doc) => {
      const context = {
        window: { sessionStorage },
        document: doc,
      };
      vm.runInNewContext(js, context);
    };

    // 1. Test announcement bar dismissal + focus safety
    const dismissBtn = createMockElement({
      attrs: { 'data-sws-announcement-dismiss': '', hidden: '' },
    });
    const bar = createMockElement({
      id: 'sws-announcement-spring',
      attrs: { 'data-sws-announcement': 'spring' },
      children: [dismissBtn],
    });
    const main = createMockElement({ id: 'main' });

    // 2. Test opt-in pop-up open/close + focus restoration
    const closeBtn = createMockElement({ attrs: { 'data-sws-popup-close': '' } });
    const dialog = createMockElement({
      id: 'sws-popup-hours',
      attrs: { 'data-sws-popup-id': 'hours' },
      children: [closeBtn],
    });
    const triggerBtn = createMockElement({
      attrs: { 'data-sws-popup-open': 'sws-popup-hours', hidden: '' },
    });

    const doc = {
      activeElement: null,
      querySelectorAll(selector) {
        if (selector === '[data-sws-announcement]') return [bar];
        if (selector === '[data-sws-popup-open]') return [triggerBtn];
        return [];
      },
      querySelector(selector) {
        if (selector.includes('main')) return main;
        return null;
      },
      getElementById(id) {
        return id === 'sws-popup-hours' ? dialog : null;
      },
    };

    for (const el of [dismissBtn, main, closeBtn, triggerBtn]) {
      el.focus = () => {
        el.focused = true;
        doc.activeElement = el;
      };
    }

    dialog.showModal = () => {
      dialog.showModalCalled = true;
      dialog.open = true;
    };
    dialog.close = () => {
      dialog.closeCalled = true;
      dialog.open = false;
      dialog.dispatchEvent({ type: 'close' });
    };

    runScript(doc);

    // JS unhides dismiss button and popup trigger
    assert.equal(dismissBtn.hidden, false);
    assert.equal(triggerBtn.hidden, false);
    assert.equal(bar.hidden, false);

    // Focus inside bar -> click dismiss -> bar hidden, sessionStorage set, focus moved to <main>
    dismissBtn.focus();
    dismissBtn.dispatchEvent({ type: 'click' });
    assert.equal(bar.hidden, true);
    assert.equal(storage.get('sws_announcement_spring'), 'dismissed');
    assert.equal(doc.activeElement, main);
    assert.equal(main.getAttribute('tabindex'), '-1');

    // Click opt-in trigger -> dialog opens, focus moves to closeBtn
    triggerBtn.focus();
    triggerBtn.dispatchEvent({ type: 'click' });
    assert.equal(dialog.showModalCalled, true);
    assert.equal(dialog.open, true);
    assert.equal(doc.activeElement, closeBtn);

    // Press Escape -> dialog closes, sessionStorage set, focus restored to triggerBtn
    dialog.dispatchEvent({ type: 'keydown', key: 'Escape' });
    assert.equal(dialog.closeCalled, true);
    assert.equal(dialog.open, false);
    assert.equal(storage.get('sws_popup_hours'), 'dismissed');
    assert.equal(doc.activeElement, triggerBtn);

    // Re-running on a new page load keeps previously dismissed bar hidden
    const bar2 = createMockElement({
      id: 'sws-announcement-spring',
      attrs: { 'data-sws-announcement': 'spring' },
      children: [createMockElement({ attrs: { 'data-sws-announcement-dismiss': '', hidden: '' } })],
    });
    const doc2 = {
      activeElement: null,
      querySelectorAll: (s) => (s === '[data-sws-announcement]' ? [bar2] : []),
      querySelector: () => null,
      getElementById: () => null,
    };
    runScript(doc2);
    assert.equal(bar2.hidden, true);
  });
});
