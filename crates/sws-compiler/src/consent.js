(function () {
  'use strict';

  var STORAGE_KEY = 'sws_consent_v1';
  var banner = document.getElementById('sws-consent-banner');
  var configEl = document.getElementById('sws-consent-config');
  if (!banner || !configEl) return;

  var config;
  try {
    config = JSON.parse(configEl.textContent || '{}');
  } catch (_) {
    return;
  }

  var tools = Array.isArray(config.tools) ? config.tools : [];
  if (tools.length === 0) return;

  var acceptBtn = banner.querySelector('[data-consent-accept]');
  var rejectBtn = banner.querySelector('[data-consent-reject]');
  var manageBtn = document.querySelector('[data-consent-manage]');

  function readState() {
    try {
      var raw = window.localStorage.getItem(STORAGE_KEY);
      if (!raw) return null;
      var parsed = JSON.parse(raw);
      if (parsed && (parsed.status === 'accepted' || parsed.status === 'rejected')) {
        return parsed;
      }
      return null;
    } catch (_) {
      return null;
    }
  }

  function writeState(status) {
    try {
      window.localStorage.setItem(
        STORAGE_KEY,
        JSON.stringify({ status: status, updatedAt: new Date().toISOString() }),
      );
    } catch (_) {
      // Ignore storage errors in restricted browsing contexts.
    }
  }

  function isSafeHttpsUrl(src) {
    return typeof src === 'string' && src.indexOf('https://') === 0 && !/\s/.test(src);
  }

  function loadTools() {
    for (var i = 0; i < tools.length; i++) {
      var tool = tools[i];
      if (!tool || !tool.id || !isSafeHttpsUrl(tool.script_src)) continue;
      if (document.querySelector('script[data-sws-consent-tool="' + CSS.escape(String(tool.id)) + '"]')) {
        continue;
      }
      var script = document.createElement('script');
      script.src = tool.script_src;
      script.async = Boolean(tool.async_load);
      script.defer = Boolean(tool.defer);
      script.setAttribute('data-sws-consent-tool', String(tool.id));
      document.head.appendChild(script);
    }
  }

  function removeTools() {
    var nodes = document.querySelectorAll('script[data-sws-consent-tool]');
    for (var i = 0; i < nodes.length; i++) {
      if (nodes[i].parentNode) {
        nodes[i].parentNode.removeChild(nodes[i]);
      }
    }
  }

  function setBannerVisible(visible, moveFocus) {
    banner.hidden = !visible;
    if (manageBtn) {
      manageBtn.setAttribute('aria-expanded', visible ? 'true' : 'false');
    }
    if (moveFocus) {
      if (visible && acceptBtn) {
        acceptBtn.focus();
      } else if (!visible && manageBtn) {
        manageBtn.focus();
      }
    }
  }

  var initial = readState();
  if (initial && initial.status === 'accepted') {
    setBannerVisible(false, false);
    loadTools();
  } else if (initial && initial.status === 'rejected') {
    setBannerVisible(false, false);
  } else {
    setBannerVisible(true, false);
  }

  if (acceptBtn) {
    acceptBtn.addEventListener('click', function () {
      writeState('accepted');
      loadTools();
      setBannerVisible(false, true);
    });
  }

  if (rejectBtn) {
    rejectBtn.addEventListener('click', function () {
      writeState('rejected');
      removeTools();
      setBannerVisible(false, true);
    });
  }

  if (manageBtn) {
    manageBtn.addEventListener('click', function () {
      setBannerVisible(true, true);
    });
  }
})();
