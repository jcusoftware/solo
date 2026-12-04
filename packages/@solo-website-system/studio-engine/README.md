# @solo-website-system/studio-engine

Typed ESM wrapper and `MessagePort`/Web Worker adapter over the opaque Rust/Wasm editing session (`crates/sws-wasm::WasmEditingSession`). License: `MIT OR Apache-2.0`.

## Design contract (#70, #71)

- **Rust owns all canonical state:** IR parsing, lossless validation, command reduction, undo/redo history, contrast diagnostics, and incremental preview deltas execute inside Rust. This wrapper never mirrors canonical `SiteDocument` IR or duplicates validation in JavaScript.
- **Single-decode JSON results:** Every call crosses the Wasm boundary once and parses one JSON result object.
- **Batch coalescing:** `queueCommand()` coalesces sequential edits in the current microtask/tick into a single `CommandBatch` dispatched atomically via `flushQueue()`.
- **Frame-throttled ephemeral token scrub:** `scrubTokens()` coalesces rapid input events per animation frame and invokes `preview_tokens` (emitting `:root` CSS + Rust contrast diagnostics with 0 undo steps and 0 HTML recompiles). `commitTokenScrub()` commits the gesture as 1 undo step.
- **Optional Worker / `MessagePort` adapter:** `@solo-website-system/studio-engine/worker` exports `attachSessionHost(port, wasmModule)` and `createPortEngine(port)` so the Wasm isolate can run off the main thread.
