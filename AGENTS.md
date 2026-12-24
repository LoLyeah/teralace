# AGENTS.md - Teralace Development Guide

## Build Commands

### Tauri (React/Rust)
```bash
# Install dependencies (npm)
npm install

# Development mode (hot reload)
npm run tauri dev

# Build for production (output: src-tauri/target/release/)
npm run tauri build

# Run Vite dev server only (for frontend testing)
npm run dev

# Build Vite bundle only (runs tsc && vite build)
npm run build

# Run frontend unit tests (Node built-in test runner)
npm test
```

### Rust Backend
```bash
cd src-tauri

# Run unit tests
cargo test

# Fast type-check
cargo check

# Lint
cargo clippy --all-targets

# Build release
cargo build --release
```

## Architecture

### Technology Stack
- **Frontend**: React 18 + TypeScript + Vite + Tailwind CSS v3 + Radix UI
- **Backend**: Rust (Tauri v2)
- **Download Engine**: Embedded multi-stream HTTP range downloader (`src-tauri/src/downloader/`) with `.partN` chunk assembly, `.tlmeta` disk resume, pause/resume aborting open streams, and async token-bucket bandwidth throttling
- **Settings**: Single canonical Tauri plugin store (`settings.json` under `app_settings`), managed in `src-tauri/src/settings/` and wrapped by `src/lib/settings.ts`
- **TeraBox Resolver**: Load-balanced endpoint pool with circuit breaker + WAP / `/share/list` direct scraping fallback (`src-tauri/src/terabox/`)
- **Self-Hosted Worker**: Cloudflare Worker resolver with share metadata passthrough and pagination (`cloudflare-worker/worker.js`)

### Directory Structure
```
teralace/
├── cloudflare-worker/           # Self-hostable Cloudflare Worker resolver
├── public/                      # Static assets (logo, theme-init.js)
├── src/                         # React frontend
│   ├── components/
│   │   ├── dashboard-layout.tsx # Main layout orchestrating Explorer, Queue, and modals
│   │   ├── delete-confirm-modal.tsx
│   │   ├── file-list.tsx        # File browser with breadcrumbs & context menu
│   │   ├── log-viewer.tsx       # Diagnostics & live log panel
│   │   ├── media-preview-modal.tsx
│   │   ├── queue-panel.tsx      # Memoized download queue UI & per-item pause/resume
│   │   ├── settings-modal.tsx   # General, API Pool, Cookie, Logs, About tabs
│   │   ├── theme-provider.tsx
│   │   └── ui/
│   ├── hooks/
│   │   └── use-download-queue.ts # Event-driven queue state & persistence
│   └── lib/
│       ├── api.ts               # Tauri command wrapper
│       ├── clipboard.ts
│       ├── notifications.ts
│       ├── queue-helpers.ts     # Pure queue error/persistence helpers (unit tested)
│       ├── settings.ts          # Thin wrapper around Rust settings commands
│       ├── types.ts
│       └── utils.ts
└── src-tauri/src/
    ├── lib.rs                   # Tauri setup, commands, tray, update checker
    ├── fs_utils.rs              # Filename/subpath sanitization, unique paths, root checks
    ├── logging.rs               # Ring-buffer logger for diagnostics UI
    ├── downloader/
    │   ├── mod.rs
    │   ├── engine.rs            # Multi-chunk downloader, resume, 403 profile caching, events
    │   ├── throttle.rs          # Global & per-download async bandwidth limiter
    │   └── types.rs
    ├── settings/
    │   ├── mod.rs               # Single canonical Tauri store + legacy migration
    │   └── types.rs
    └── terabox/
        ├── mod.rs
        ├── api.rs               # High-level TeraboxApi facade
        ├── helpers.rs           # Shared cookie, JSON, WAP state, and file helpers
        ├── load_balancer.rs     # Round-robin balancer + circuit breaker
        ├── normalizer.rs        # Mirror domain & surl extraction
        ├── resolver.rs          # Endpoint pool, legacy worker, optional indexsubtitle
        ├── share_api.rs         # Paginated /share/list & sharedownload API
        ├── types.rs
        └── wap.rs               # WAP sharing page scraper
```

## Security Guidelines
- Keep `src-tauri/capabilities/default.json` restricted to `["main"]` — external login webviews (`terabox_login*`) must not receive Tauri IPC permissions.
- Always open local files/folders via `tauri_plugin_opener` (never shell out to `cmd /c start`).
- Restrict filesystem deletions (`delete_file_from_disk`) to canonicalized paths strictly inside allowed download directories.
- Never hardcode third-party API keys in source code (optional `indexsubtitle` resolver reads from `indexsubtitle_api_key` setting or `INDEXSUBTITLE_API_KEY` env var).
- Run `cargo test`, `cargo clippy --all-targets`, `npm run build`, and `npm test` before committing.
