# Changelog

All notable changes to Koosuto are documented in this file.
For earlier Tauri v1.x releases (`v1.0.0`–`v1.6.3`), see [GitHub Releases](https://github.com/29380482390/koosuto/releases).

## [v2.0.1] — 2027-01-02

Performance, GPU VRAM, high-refresh scroll pacing, and Tailscale / remote Suwayomi responsiveness update for Koosuto v2 ([#9](https://github.com/29380482390/koosuto/pull/9)).

### GPU VRAM & Idle GPU Usage
- **Shared GPUI Atlas Packing (`<= 512px`):** Capped library, browse, and custom cover thumbnails to `<= 512px` in both dimensions (`240px` Compact/List, `320px` Comfortable/Poster/Detailed, `340px` Large) so covers pack into GPUI's shared `1024×1024` `WgpuAtlas` instead of allocating dedicated per-card Vulkan textures.
- **Static Thumbnail Flattening (GIF & WebP):** Animated GIF and WebP covers are now flattened to static single-frame JPEGs across both desktop and standalone `koosuto-core` / Android builds (with explicit `image/gif` codec support), preventing multi-frame VRAM blowups and 240 Hz idle animation redraws.
- **Strict Thumbnail Cache Hygiene:** Stopped `CacheManager::cached_remote_path` from falling back to raw un-downscaled `.bin` originals or downgrading larger layouts to smaller cached thumbnails; persisted already-small covers into `thumbs/`; added downscaling for local custom covers (`local_thumb_path`).
- **Unified Cover GPU Cache & Reader VRAM Reclaim:** Removed `BrowseView`'s redundant second `CoverImageCache` so Library, Browse, Detail Modal, and Command Palette share one dual-budget LRU (`200` covers / `26M` px ≈ `104 MiB` with multi-frame pixel accounting). Opening the Reader reclaims cover atlas VRAM (`trim_vram(0)`), pauses cover downloads, and forces an `Opaque` swapchain while reading.
- **Bounded Reader Page Pipeline:** Tightened `PagePipeline` to `10` pages / `28M` px (`~112 MiB`), clamped ultra-wide/AI-upscaled spreads to `<= 4096px` width with accurate post-clamp VRAM pixel accounting, anchored eviction on `current_page`, gated non-visible preload spawns on projected pixel budget, and checked `generation` after semaphore acquire to eliminate decode → upload → evict thrashing.
- **Zero Idle GPU Wakeups:** Added `CursorBlink::with_idle_timeout(10s)` to stop continuous 2 Hz full-window redraws on focused inputs; moved Linux's 2s GTK/Matugen scan to `spawn_blocking` and suppressed no-op theme broadcasts.

### Frame Pacing, Scroll Smoothness & UI Responsiveness
- **Deferred Reader GPU Evictions:** Buffered evicted `Arc<RenderImage>` tiles into `pending_drops` and flushed on scroll settle (or at most 1 tile/frame if backlog exceeds 12), eliminating mid-scroll Vulkan `device.poll()` stalls.
- **Leaner Reader Render Loop:** Gated `schedule_page_window` on `(current_page, visible_bounds, generation)`, cached double-page spreads, snapped strip coordinates in physical device pixels for HiDPI, and fixed smooth-scroll boundary spin, stop threshold (`15 px/s`), and first-frame `dt`.
- **Smooth Library Scrolling & Lower Per-Frame Overhead:**
  - Added frame-rate-independent smooth mouse-wheel inertia for discrete wheels via an in-list `UniformListDecoration` overlay and float scroll accumulator (preventing double-scroll jumps and 180–240 Hz sub-pixel stalls while leaving precision touchpads and `Ctrl+Wheel` 1:1).
  - Cached `LibrarySummary` (eliminating per-frame full-library scans and RFC3339 parses), coalesced cover batches (48 ms), ignored `UniformList` `0..1` layout measurement probes, and kept Continue Reading shelf covers active across tab/viewport changes.
  - Eliminated per-frame `AppSettings::clone()` and eager popover list clones, switched card IDs to zero-alloc tuples, cached Detail Modal chapter filtering/scanlators (with full invalidation on unbind), wrapped active section views in `.cached(...)` behind modals, cached `AppSettings` in `Database` behind an `RwLock`, removed UI-thread `stat()` calls on remote URLs, and made `open_detail_modal` fallback async.
- **Faster `crisp()` Sharpening Filter:** Rewrote unsharp sharpening over flat `&[u8]` row slices using fixed-point integer math.

### Tailscale & Remote Suwayomi Latency
- **HTTP Connection Reuse & Lock Contention Fixes:** Enabled TCP keepalive (30 s), connection pooling (45 s idle, 12 idle/host), and connect timeout (8 s) on `CacheManager` and `Connection`; switched `Connection::tokens` to `tokio::sync::RwLock`; hoisted `engine.connection().await` out of loops; released `EngineManager::inner` before filesystem `inspect_assets`.
- **Cancel-Safe In-Flight Transfer Deduplication:** Coalesced concurrent `CacheManager::remote_path` requests via `Mutex + watch::Sender + Drop` guard with bounded follower re-election so identical Tailscale transfers never duplicate and cancelled tasks never leak or deadlock.
- **Viewport-Prioritized Non-Poisoning Cover Loader:** Added 3-state `CoverOutcome { Ready, Cancelled, Failed }` and active visible tracking so fast scrolling yields bandwidth without poisoning `failed` or cancelling visible Continue Reading covers.
- **Leaner Sync & Debounced Remote Progress:** Doubled `suwayomi::pull()` page size (`25 -> 50`), dropped unused chapter fields, released `library_sync` before AniList profile fetches, debounced remote `suwayomi::save_page` mutations to 12 s while keeping 2 s local SQLite saves (flushing immediately on completion, chapter switch, or close only when progress actually changed), honored `auto_preload_next_chapters == 0` with a 2 s delay and cancellation on switch/close, split Settings remote FlareSolverr refresh from local status, and eliminated N+1 SQL in `reading::library()` (`1+2N -> 2` queries) and `list_downloaded_cbz()`.

### Developer Tooling
- Added `scripts/seed-perf-profile.py` to generate an isolated 150-title + 24-page `1600×2400` local `.cbz` profile for repeatable performance benchmarking without touching user data.

### Notes & Tradeoffs
- Animated GIF/WebP covers are flattened to static JPEGs (`<= 512px`) for VRAM and idle-GPU stability; existing cached `360`/`480` thumbnails in `./data/cache/thumbs/` are re-downscaled once locally from cached `.bin` files when present.
- `auto_preload_next_chapters == 0` is now honored (previously forced to `1`); bump it to `>= 1` in Settings if you want background next-chapter warming.

---

## [v2.0.0] — 2027-01-02

- **Native Rust + GPUI Desktop Rewrite:** Replaced Tauri/WebKitGTK/WebView2 with native GPUI (`wgpu`/Vulkan on Linux, DirectX 11 on Windows) for native fractional scaling, high-refresh scrolling, bounded GPU VRAM, and 0% idle GPU.
- **Shared Core (`koosuto-core`) & Portable Compatibility:** Extracted the pure-Rust backend with drop-in compatibility for existing v1.6.x `./data/app.db` (schema v11) portable libraries.
- **Desktop Foundations:** Library (6 layouts, Continue Reading, Smart Collections, Command Palette, Setup Wizard), Manga Detail modal, Auto-Matcher, Retrack, Bulk Migrate, Browse, Extensions Manager, Native GPU Manga Reader, Downloads & Local `.cbz` manager, Activity & Stats drawer, and 5-section Settings.
- **Android Foundation (`koosuto-uniffi` & `android/`):** UniFFI Kotlin bindings and Jetpack Compose starter scaffold verified in CI with 16 KB ELF alignment.

[v2.0.1]: https://github.com/29380482390/koosuto/compare/v2.0.0...v2.0.1
[v2.0.0]: https://github.com/29380482390/koosuto/compare/v1.6.3...v2.0.0
