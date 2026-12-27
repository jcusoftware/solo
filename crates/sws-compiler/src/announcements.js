(function () {
  'use strict';

  function readDismissed(key) {
    try {
      return window.sessionStorage && window.sessionStorage.getItem(key) === 'dismissed';
    } catch (_) {
      return false;
    }
  }

  function writeDismissed(key) {
    try {
      if (window.sessionStorage) {
        window.sessionStorage.setItem(key, 'dismissed');
      }
    } catch (_) {
      // Ignore storage errors in restricted browsing contexts.
    }
  }

  function moveFocusAfterDismiss(container) {
    if (!container || !document.activeElement || !container.contains(document.activeElement)) {
      return;
    }
    var target = document.querySelector('main, [role="main"], h1');
    if (target && typeof target.focus === 'function') {
      if (!target.hasAttribute('tabindex')) {
        target.setAttribute('tabindex', '-1');
      }
      target.focus();
    }
  }

  var bars = document.querySelectorAll('[data-sws-announcement]');
  for (var i = 0; i < bars.length; i++) {
    (function (bar) {
      var id = bar.getAttribute('data-sws-announcement');
      if (!id) return;
      var storageKey = 'sws_announcement_' + id;
      if (readDismissed(storageKey)) {
        bar.hidden = true;
        return;
      }
      var dismissBtn = bar.querySelector('[data-sws-announcement-dismiss]');
      if (dismissBtn) {
        dismissBtn.hidden = false;
        dismissBtn.addEventListener('click', function () {
          writeDismissed(storageKey);
          moveFocusAfterDismiss(bar);
          bar.hidden = true;
        });
      }
    })(bars[i]);
  }

  var triggers = document.querySelectorAll('[data-sws-popup-open]');
  for (var j = 0; j < triggers.length; j++) {
    (function (trigger) {
      var dialogId = trigger.getAttribute('data-sws-popup-open');
      if (!dialogId) return;
      var dialog = document.getElementById(dialogId);
      if (!dialog) return;

      trigger.hidden = false;
      var popupId = dialog.getAttribute('data-sws-popup-id') || dialogId;
      var storageKey = 'sws_popup_' + popupId;
      var lastFocused = null;

      function restoreFocus() {
        var target = lastFocused && typeof lastFocused.focus === 'function' ? lastFocused : trigger;
        if (target && typeof target.focus === 'function') {
          target.focus();
        }
        lastFocused = null;
      }

      function closeDialog() {
        writeDismissed(storageKey);
        if (typeof dialog.close === 'function') {
          if (dialog.open) {
            dialog.close();
          }
        } else {
          dialog.removeAttribute('open');
          restoreFocus();
        }
      }

      trigger.addEventListener('click', function () {
        lastFocused = document.activeElement || trigger;
        if (typeof dialog.showModal === 'function') {
          if (!dialog.open) {
            dialog.showModal();
          }
        } else {
          dialog.setAttribute('open', '');
        }
        var closeBtn = dialog.querySelector('[data-sws-popup-close]');
        if (closeBtn && typeof closeBtn.focus === 'function') {
          closeBtn.focus();
        }
      });

      var closeButtons = dialog.querySelectorAll('[data-sws-popup-close]');
      for (var k = 0; k < closeButtons.length; k++) {
        closeButtons[k].addEventListener('click', closeDialog);
      }

      dialog.addEventListener('close', function () {
        writeDismissed(storageKey);
        restoreFocus();
      });

      dialog.addEventListener('click', function (event) {
        if (event.target === dialog) {
          closeDialog();
        }
      });

      dialog.addEventListener('keydown', function (event) {
        if (event.key === 'Escape') {
          closeDialog();
        }
      });
    })(triggers[j]);
  }
})();
