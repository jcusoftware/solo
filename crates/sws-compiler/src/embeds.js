(function () {
  const ALLOWED_PREFIXES = [
    'https://www.youtube-nocookie.com/embed/',
    'https://player.vimeo.com/video/',
  ];

  function isSafeEmbedSrc(src, kind) {
    if (!src) return false;
    if (kind === 'iframe') {
      return ALLOWED_PREFIXES.some((prefix) => src.startsWith(prefix));
    }
    return src.startsWith('/') && !src.startsWith('//');
  }

  document.addEventListener('click', (e) => {
    const btn = e.target && e.target.closest ? e.target.closest('.sws-embed-trigger[data-embed-src]') : null;
    if (!btn) return;
    const figure = btn.closest('.sws-embed');
    if (!figure) return;

    const kind = btn.getAttribute('data-embed-kind') || 'iframe';
    const src = btn.getAttribute('data-embed-src') || '';
    const title = btn.getAttribute('data-embed-title') || 'Embedded media';
    if (!isSafeEmbedSrc(src, kind)) return;

    let player;
    if (kind === 'video') {
      player = document.createElement('video');
      player.controls = true;
      player.src = src;
      player.setAttribute('aria-label', title);
    } else if (kind === 'audio') {
      player = document.createElement('audio');
      player.controls = true;
      player.src = src;
      player.setAttribute('aria-label', title);
    } else {
      player = document.createElement('iframe');
      player.src = src;
      player.title = title;
      player.loading = 'lazy';
      player.setAttribute('referrerpolicy', 'strict-origin-when-cross-origin');
      player.setAttribute('allow', 'fullscreen; picture-in-picture');
      player.allowFullscreen = true;
    }
    player.className = 'sws-embed-player';

    const preview = figure.querySelector('.sws-embed-placeholder');
    if (preview) {
      preview.replaceWith(player);
    } else {
      btn.replaceWith(player);
    }
    player.focus?.();
  });
})();
