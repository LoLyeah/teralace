# Changelog

All notable changes to the **Teralace** project will be documented in this file.

## [1.3.1] - 2026-12-24

### 🐛 Bug Fixes
* fix(ui,settings): hide Android notification banner on desktop and prune dead default endpoints ([40aef14](https://github.com/LoLyeah/teralace/commit/40aef1437fbef161695d62fa3ac457f2c97eb37b))

## [1.3.0] - 2026-12-24

### 🚀 Features & Improvements
* feat(ui,queue): add event-driven queue, per-item pause/resume, and modular components ([153691e](https://github.com/LoLyeah/teralace/commit/153691e511fa939f31db279dee49744747213c20))
* feat(downloader): add disk resume, bandwidth throttling, progress events, and 403 profile caching ([8e68c64](https://github.com/LoLyeah/teralace/commit/8e68c6403ca30f7bd39beb0d77127bfaed5ffab3))
* feat(terabox,worker): preserve share metadata, paginate worker, and modularize client ([80c9936](https://github.com/LoLyeah/teralace/commit/80c99367d87149162bf7fe34d1309003a983928e))

### 🐛 Bug Fixes
* fix(security): lock down login webview capabilities, add CSP, and harden file ops ([66add60](https://github.com/LoLyeah/teralace/commit/66add609d8b9f1747905961a6f6739be03aeed54))
* fix(api,downloader): probe newly added endpoints and retry failed range chunks ([76fc9f3](https://github.com/LoLyeah/teralace/commit/76fc9f36722193cab35536079a55c8d285705f24))

### 🛠️ Build, CI & Platform Packaging
* chore(ci,test,docs): run tests and clippy in CI, add unit tests, and update AGENTS.md ([7ed4301](https://github.com/LoLyeah/teralace/commit/7ed430118e34fd11f517a4eab72d0a3d24a56057))
* refactor(settings,backend): unify settings store, remove legacy aria2 stubs, and fix semver check ([e11a72e](https://github.com/LoLyeah/teralace/commit/e11a72e391bb68fb330ab3bb16f103bbb5f401c8))

## [1.2.9] - 2026-11-24

### 🚀 Features & Improvements
* feat(queue): 403 auto-refetch, streamlined notifications, and persistent queue (fixes [#4](https://github.com/LoLyeah/teralace/issues/4)) ([841011d](https://github.com/LoLyeah/teralace/commit/841011dcad8a6e85b307cca7e33578a40dc7c7b0)) Thanks to hariimurti

### 🛠️ Build, CI & Platform Packaging
* chore(ci): make changelog generator stderr redirection cross-platform ([d1b9063](https://github.com/LoLyeah/teralace/commit/d1b9063a84c91995e4ab2f7f71a2a05b8d4cf377))

## [1.2.8] - 2026-11-20

### 🐛 Bug Fixes
* fix: context menu clipping and preserve download folder hierarchy (fixes [#3](https://github.com/LoLyeah/teralace/issues/3)) ([7ae5541](https://github.com/LoLyeah/teralace/commit/7ae55416b4217d11d31b431de0d01ee7de849a24))
