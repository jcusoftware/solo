# `@solo-website-system/studio-client`

Studio transport (`SiteSession` WebSocket v1 JSON frames + HTTP `/sync` + R2 asset streaming + async publish polling) and offline-first local IR file adapter for Solo Website System.

## Persistence & Sync Status Invariant

- **`Saved to file`** (`local-clean`) is reported **only** after an explicit file write commits cleanly.
- **`Synced to Studio`** (`studio-synced`) is reported **only** after the remote `SiteSession` acknowledges the latest queued `op_id`.
- **`Queued for Studio sync`** (`studio-queued`) / **`Offline — queued locally`** (`studio-offline`) explicitly report both `isSavedToFile === false` and `isSyncedToStudio === false`.
