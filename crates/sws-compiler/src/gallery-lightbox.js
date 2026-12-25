(function () {
  const links = Array.from(document.querySelectorAll('.sws-gallery-link[data-lightbox-src]'));
  if (!links.length || typeof HTMLDialogElement === 'undefined') return;

  let dialog = null;
  let img = null;
  let caption = null;
  let counter = null;
  let status = null;
  let closeBtn = null;
  let prevBtn = null;
  let nextBtn = null;
  let currentIndex = 0;
  let lastFocused = null;

  function ensureDialog() {
    if (dialog) return;
    dialog = document.createElement('dialog');
    dialog.className = 'sws-lightbox';
    dialog.setAttribute('aria-modal', 'true');
    dialog.setAttribute('aria-label', 'Image viewer');

    const bar = document.createElement('div');
    bar.className = 'sws-lightbox-controls';

    counter = document.createElement('span');
    counter.className = 'sws-lightbox-counter';

    prevBtn = document.createElement('button');
    prevBtn.type = 'button';
    prevBtn.textContent = 'Previous';
    prevBtn.setAttribute('aria-label', 'Previous image');

    nextBtn = document.createElement('button');
    nextBtn.type = 'button';
    nextBtn.textContent = 'Next';
    nextBtn.setAttribute('aria-label', 'Next image');

    closeBtn = document.createElement('button');
    closeBtn.type = 'button';
    closeBtn.textContent = 'Close';
    closeBtn.setAttribute('aria-label', 'Close image viewer');

    bar.append(counter, prevBtn, nextBtn, closeBtn);

    const fig = document.createElement('figure');
    img = document.createElement('img');
    img.decoding = 'async';
    caption = document.createElement('figcaption');
    fig.append(img, caption);

    status = document.createElement('p');
    status.className = 'sws-lightbox-status';
    status.setAttribute('role', 'status');
    status.setAttribute('aria-live', 'polite');

    dialog.append(bar, fig, status);
    document.body.append(dialog);

    prevBtn.addEventListener('click', () => showIndex(currentIndex - 1));
    nextBtn.addEventListener('click', () => showIndex(currentIndex + 1));
    closeBtn.addEventListener('click', closeLightbox);

    dialog.addEventListener('click', (e) => {
      if (e.target === dialog) closeLightbox();
    });

    dialog.addEventListener('cancel', (e) => {
      e.preventDefault();
      closeLightbox();
    });

    dialog.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeLightbox();
      } else if (e.key === 'ArrowLeft') {
        e.preventDefault();
        showIndex(currentIndex - 1);
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        showIndex(currentIndex + 1);
      } else if (e.key === 'Tab') {
        const focusables = [prevBtn, nextBtn, closeBtn].filter((el) => !el.disabled);
        if (!focusables.length) return;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    });
  }

  function showIndex(idx) {
    if (!links.length) return;
    currentIndex = ((idx % links.length) + links.length) % links.length;
    const target = links[currentIndex];
    const src = target.getAttribute('data-lightbox-src') || '';
    const alt = target.getAttribute('data-lightbox-alt') || '';
    const cap = target.getAttribute('data-lightbox-caption') || alt;
    img.src = src;
    img.alt = alt;
    caption.textContent = cap;
    const label = `Image ${currentIndex + 1} of ${links.length}`;
    counter.textContent = label;
    status.textContent = `${label}: ${cap || alt}`;
    prevBtn.disabled = links.length <= 1;
    nextBtn.disabled = links.length <= 1;
  }

  function openLightbox(idx, trigger) {
    ensureDialog();
    lastFocused = trigger || document.activeElement;
    showIndex(idx);
    if (!dialog.open) dialog.showModal();
    closeBtn.focus();
  }

  function closeLightbox() {
    if (dialog && dialog.open) dialog.close();
    if (lastFocused && typeof lastFocused.focus === 'function') {
      lastFocused.focus();
    }
    lastFocused = null;
  }

  links.forEach((link, idx) => {
    link.addEventListener('click', (e) => {
      if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
      e.preventDefault();
      openLightbox(idx, link);
    });
  });
})();
