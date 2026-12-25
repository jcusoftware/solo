// Progressive-enhancement client for moderated, Turnstile-protected comments (#113).
// Renders approved comments using DOM textContent (never innerHTML) and submits
// new comments via POST /api/comments.
(function () {
  'use strict';

  function loadApproved(listEl) {
    var slug = listEl.getAttribute('data-post-slug');
    if (!slug) return;
    fetch('/api/comments?post=' + encodeURIComponent(slug), { headers: { Accept: 'application/json' } })
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        if (!data || !Array.isArray(data.comments)) return;
        while (listEl.firstChild) listEl.removeChild(listEl.firstChild);
        if (data.comments.length === 0) {
          var empty = document.createElement('li');
          empty.textContent = 'No approved comments yet.';
          listEl.appendChild(empty);
          return;
        }
        for (var i = 0; i < data.comments.length; i++) {
          var c = data.comments[i];
          var li = document.createElement('li');
          var meta = document.createElement('p');
          var strong = document.createElement('strong');
          strong.textContent = c.author_name || 'Anonymous';
          meta.appendChild(strong);
          if (c.created_at) {
            meta.appendChild(document.createTextNode(' — ' + c.created_at));
          }
          var body = document.createElement('p');
          body.textContent = c.body || '';
          li.appendChild(meta);
          li.appendChild(body);
          listEl.appendChild(li);
        }
      })
      .catch(function () {});
  }

  function enhanceForm(form) {
    var status = form.querySelector('[role="status"]');
    var submit = form.querySelector('button[type="submit"]');
    var inFlight = false;
    function say(msg) {
      if (status) status.textContent = msg;
    }
    form.addEventListener('submit', function (ev) {
      ev.preventDefault();
      if (inFlight) return;
      inFlight = true;
      if (submit) submit.disabled = true;
      say('Submitting comment…');
      var body = new URLSearchParams(new FormData(form));
      fetch(form.getAttribute('action') || '/api/comments', {
        method: 'POST',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded', Accept: 'application/json' },
        body: body.toString()
      })
        .then(function (resp) {
          return resp.json().catch(function () { return {}; }).then(function (data) {
            return { ok: resp.ok, data: data };
          });
        })
        .then(function (res) {
          if (res.ok) {
            say('Comment submitted and awaiting moderation.');
            form.reset();
          } else {
            var code = (res.data && res.data.error) || 'submission_failed';
            say(code === 'turnstile_required'
              ? 'Please complete the security check before submitting.'
              : 'Could not submit comment (' + code + ').');
          }
        })
        .catch(function () {
          say('Network error while submitting comment.');
        })
        .finally(function () {
          inFlight = false;
          if (submit) submit.disabled = false;
          if (window.turnstile && typeof window.turnstile.reset === 'function') {
            try { window.turnstile.reset(); } catch (e) {}
          }
        });
    });
  }

  function init() {
    var lists = document.querySelectorAll('#comments-list[data-post-slug]');
    for (var i = 0; i < lists.length; i++) loadApproved(lists[i]);
    var forms = document.querySelectorAll('form[data-sws-comment-form]');
    for (var j = 0; j < forms.length; j++) enhanceForm(forms[j]);
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
