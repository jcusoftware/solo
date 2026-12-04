# @solo-website-system/canvas-bridge

Isolated, script-free sandboxed canvas bridge and Idiomorph DOM morpher for Solo Website System (SWS). License: `MIT OR Apache-2.0`.

## Security & isolation contract (#72)

- **Opaque sandboxed iframe:** Rendered inside `<iframe sandbox="allow-scripts" referrerpolicy="no-referrer">` (no `allow-same-origin`) served with `HeaderProfile::Canvas` (`CANVAS_HEADERS`: `default-src 'none'`, `script-src 'self'`, `style-src 'self'`, `connect-src 'none'`, `frame-ancestors <studio-origin>`).
- **Validated `MessageChannel` handshake:** Parent generates a 128-bit cryptographic nonce passed via `#n=<nonce>&o=<parentOrigin>`. Only the matching `event.source === window.parent && event.origin === parentOrigin && event.data.nonce === nonce` init message transfers a private `MessagePort`; the global `message` listener detaches immediately.
- **Constructable Stylesheets:** Uses `new CSSStyleSheet()` + `replaceSync()` + `document.adoptedStyleSheets` — zero `<style>` tags and zero inline `style=""` attributes under `style-src 'self'`.
- **Script-free markup boundary:** Strips any disallowed tags/attributes/URL schemes inside an inert `<template>` before Idiomorph morphing, prevents link navigation and form submission, preserves focus and scroll across deltas, and relays selection bounding boxes to the parent shell.
- **Bundle budget:** `dist/canvas-bridge.js` (bundled with `idiomorph`, `0BSD`) stays under `10 KB` gzipped (`< 10240` bytes) and `16 KB` raw minified (`npm run check:canvas-bridge`).
