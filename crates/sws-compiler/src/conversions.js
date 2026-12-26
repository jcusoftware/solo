// Cookieless, PII-free client conversion event batcher (#121).
// Emitted at /js/conversions.js ONLY when analytics.track_conversions is true.
// Captures declarative [data-sws-track] clicks without cookies, visitor IDs,
// or query parameters, and flushes in small batches to POST /api/conversions.
(function () {
  'use strict';

  var ENDPOINT = '/api/conversions';
  var MAX_BATCH = 10;
  var FLUSH_MS = 2000;
  var ALLOWED = {
    cta_click: true,
    checkout_started: true,
    form_submit: true,
    booking_created: true,
    newsletter_signup: true
  };

  var queue = [];
  var timer = null;

  function currentRoute() {
    var path = (window.location && window.location.pathname) || '/';
    return path.slice(0, 200) || '/';
  }

  function flush(useBeacon) {
    if (timer !== null) {
      window.clearTimeout(timer);
      timer = null;
    }
    if (queue.length === 0) return;

    var batch = queue.splice(0, 25);
    var payload = JSON.stringify({ events: batch });

    if (useBeacon && navigator.sendBeacon) {
      try {
        var blob = new Blob([payload], { type: 'application/json' });
        if (navigator.sendBeacon(ENDPOINT, blob)) return;
      } catch (e) {
        // Fall through to fetch.
      }
    }

    if (window.fetch) {
      try {
        fetch(ENDPOINT, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: payload,
          credentials: 'omit',
          keepalive: true
        }).catch(function () {});
      } catch (e) {
        // Best-effort only.
      }
    }
  }

  function enqueue(eventType, eventKey) {
    if (!ALLOWED[eventType] || !eventKey) return;
    queue.push({
      event_type: eventType,
      event_key: String(eventKey).slice(0, 64),
      source_route: currentRoute(),
      count: 1
    });
    if (queue.length >= MAX_BATCH) {
      flush(false);
    } else if (timer === null) {
      timer = window.setTimeout(function () {
        flush(false);
      }, FLUSH_MS);
    }
  }

  document.addEventListener('click', function (event) {
    var target = event.target && event.target.closest
      ? event.target.closest('[data-sws-track]')
      : null;
    if (!target) return;
    var eventType = target.getAttribute('data-sws-track') || 'cta_click';
    var eventKey = target.getAttribute('data-sws-key') || target.id || 'cta';
    enqueue(eventType, eventKey);
  }, { passive: true });

  document.addEventListener('visibilitychange', function () {
    if (document.visibilityState === 'hidden') {
      flush(true);
    }
  });

  window.addEventListener('pagehide', function () {
    flush(true);
  });
})();
