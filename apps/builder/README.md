# `@solo-website-system/builder`

Visual editor shell and accessible selection overlay for Solo Website System (`v0.3.0-beta.1`, `#77`).

- Runs locally against an opaque `sws-wasm` `WasmEditingSession` with zero Studio account required.
- Keeps rendered site markup isolated inside `<iframe sandbox="allow-scripts" referrerpolicy="no-referrer">` via `@solo-website-system/canvas-bridge`.
- Renders schema/UI-hint-driven inspector forms, collections, weekly schedules, token contrast checks, and pack advisory quick-fixes generically via `@solo-website-system/inspector-kit`.
- Builds cleanly with `npm run build:builder` and verifies deterministic bundle output via `npm run check:builder`.
