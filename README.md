<div align="center">
  <img src="docs/logo.svg" alt="Koosuto Logo" width="96" height="96" />
  <h1>Koosuto</h1>
  <p><strong>A fast, 100% portable, AniList-first desktop manga reader for Linux &amp; Windows.</strong></p>
  <p>
    <a href="https://github.com/29380482390/koosuto/releases"><img src="https://img.shields.io/badge/version-2.0.1-d4845a?style=flat-square" alt="Version 2.0.1" /></a>
    <img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows-1f1b18?style=flat-square" alt="Linux & Windows" />
    <img src="https://img.shields.io/badge/stack-Rust%20%C2%B7%20GPUI-322c26?style=flat-square" alt="Rust and GPUI" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-6fa87a?style=flat-square" alt="MIT License" /></a>
  </p>
</div>

---

## Koosuto v2.0.0 — Pure Rust Native GPUI Desktop & Android UniFFI Engine

Koosuto v2 replaces the legacy Tauri/WebKitGTK WebView with a **100% native Rust + GPUI (`wgpu`/Vulkan on Linux, DirectX 11 on Windows)** desktop engine backed by **`crates/koosuto-core`** — delivering native fractional scaling, **240 Hz** virtualized library & reader scrolling, bounded sliding-window GPU VRAM, and **0% idle GPU**, while preserving **100% drop-in compatibility** with existing v1.6.x `./data/app.db` (schema v11) portable libraries.

### Build & Run from Source

Use a recent stable Rust compiler. On Linux, install the Wayland, X11/XCB, xkbcommon, fontconfig, and Vulkan development packages listed in [CI](.github/workflows/ci.yml).

```bash
cargo build --locked --release -p koosuto-desktop
./target/release/koosuto-desktop --data-dir "$(mktemp -d)" --offline
```

Verification & development commands:

```bash
cargo fmt --all --check
cargo test --locked --workspace
cargo check --locked -p koosuto-core --no-default-features
cargo clippy --locked --workspace --all-targets -- -D warnings
```

`--offline` skips server and sidecar startup. `--non-portable` selects the OS data directory. With no override, release builds use `data/` beside the executable and debug builds use the workspace `data/`. Built-in telemetry flags (`--fullscreen --bench-exit` and `--fullscreen --bench-reader PATH --bench-reader-exit`) measure 4K frame times and VRAM reclamation.

On Wayland, keep the default `windowOpacity` of `1.0` (Opaque) and native titlebar for the lowest GPU usage (`~5–6%` active 4K 240 Hz scroll, `0%` idle).

### Android (`crates/koosuto-uniffi` & `android/`)

Generate the Kotlin bindings on Linux with only Rust:

```bash
cargo build --locked -p koosuto-uniffi --lib
cargo run --locked -p koosuto-uniffi --bin uniffi-bindgen -- generate \
  --library target/debug/libkoosuto_uniffi.so --language kotlin --no-format \
  --out-dir android/app/src/main/java
```

To build the Android APK locally, install JDK 17, Android SDK 35, NDK r28, `cargo-ndk`, and the `aarch64-linux-android` and `x86_64-linux-android` Rust targets. Run `android/scripts/build-rust-android.sh` from the repository root, then `android/gradlew -p android :app:assembleDebug`.

---

## Highlights & Themes

Koosuto syncs natively with your **Linux GTK / Matugen** palette (with optional compositor transparency) and ships with handcrafted **Warm Espresso**, **Warm Paper**, **Pure Black (AMOLED)**, and **Custom Color Wheel** themes.

### Warm Dark (Warm Espresso)
![Koosuto Warm Dark Theme](docs/screenshots/warm-dark.png)

### Pure Black (AMOLED)
![Koosuto AMOLED Theme](docs/screenshots/amoled.png)

### Warm Light (Warm Paper — Wide Cards Layout)
![Koosuto Warm Light Theme](docs/screenshots/warm-light.png)

---

## Features

- **Library badges:** Open **Badges** beside **Filter library** to show or hide unread counts, the 18+ label, country of origin, **Animated thumbnails**, and the **+1** shortcut. The shortcut marks the next chapter read and is hidden by default. You can also right-click a manga to mark the next chapter read.
- **100% Portable & Cloud-Sync Friendly:** Drop the executable anywhere — everything lives inside `./data/` beside the binary. Includes a 1-click **Syncthing `.stignore` generator** (syncs only `app.db` ~1–2 MB across Linux & Windows) and an automatic **Conflict DB Merger** if cloud sync creates a conflicted copy.
- **AniList-First + Secondary Trackers:** 1-click AniList OAuth2 browser sign-in (with optional custom Client ID / token fallback, custom lists, scores, start/finish dates, and offline SQLite sync queue), automatic AniList profile/avatar/stats detection when linked via a remote Suwayomi server, bulk & per-manga **Retrack** for untracked remote Suwayomi manga (with alternate-name / URL search and *Not on AniList* skip failsafe), plus optional **MyAnimeList** & **MangaUpdates** progress mirroring, global **Incognito**, and per-manga **Private / Do Not Sync** controls.
- **Cross-Extension Matcher & Source Resilience:** Managed portable **Suwayomi-Server** sidecar (or remote Suwayomi with Basic/Bearer auth) supporting Mihon/Keiyoushi `index.pb` repos. Features parallel multi-source search, **Direct URL / Paste-to-Bind**, 1-click **Per-Chapter Fallback**, speculative **Release Cadence Predictor**, opt-in **Dead-Source Auto-Healer**, and a **Bulk Source Migration Wizard**.
- **Native GPU Manga Reader:** 240 Hz virtualized Long-Strip / Single / Smart Double-Page Spread (with Cover Offset & wide-spread solo detection) modes, bounded sliding-window GPU texture LRU (~14 pages max in VRAM with deterministic VRAM reclamation on close), automatic tall webtoon strip tiling, `Ctrl+Wheel` zoom & drag-pan, smooth display-refresh-independent Auto-Scroll, off-thread Rust **White-Page Dimming**, **Auto-Trim Scanner Margins**, **Crisp** sharpening & optional 1-click **Real-CUGAN Vulkan AI 2×** upscaling (with Hold-`U` original comparison), **Reader Clip** PNG export (`Ctrl+S`), auto-hide theme-unified HUD, End-of-Chapter cards with Finish-Series AniList rating, page bookmarks with notes, and interactive keybind remapping.
- **6 Library Layouts, Smart Collections & Stats:** Switch live between *Comfortable*, *Compact*, *Large*, *Cover Wall*, *Wide Cards*, and *List* with GPU FLIP animations, **Shared-Element Cover Morph**, opt-in **Per-Manga Cover Palette Tinting**, **Integrated Window Titlebar** (default ON on Windows, opt-in on Linux), **Live Theme Studio** preview, **Smart Dynamic Collections**, `Ctrl+Click` / `Shift+Click` **Multi-Select Batch Bar**, `Ctrl+K` global search, **Active Reading-Time Tracker**, and a **365-Day Reading Heatmap**.
- **Downloads, Offline Travel Pack & Local `.cbz`:** Uniform `.cbz` downloads, **Offline Travel Pack** (*Download Next 3/5/10 across all Reading* with size estimate), expiring TTL cache with Pin protection, **Auto-Delete Read `.cbz`**, automatic `./data/local/` folder watcher with 1-click **AniList Metadata Matcher**, and automatic rolling daily SQLite snapshots.
- **In-App Updates, Desktop Notifications & OS Launcher Integration:** Self-updates in place from GitHub Releases (or custom `latest.json` feed) with SHA-256 verification without touching `./data/`, native OS desktop notifications + bell center for new chapters/extensions/app updates, and a 1-click **Add to Apps / Start Menu** toggle.

---

## Portable Directory Layout

```text
Koosuto/
├── koosuto                # Linux binary (or koosuto.exe on Windows — zero WebView2 needed)
└── data/
    ├── app.db             # SQLite (AniList cache, bindings, history, bookmarks, settings)
    ├── backups/           # Automatic daily rolling SQLite snapshots (last 5 days)
    ├── cache/             # Expiring page/chapter cache (TTL & size cap)
    ├── clips/             # Saved & cropped manga panels (Ctrl+S / Scissors)
    ├── downloads/         # Pinned & offline .cbz chapters
    ├── engine/            # Portable JRE, Suwayomi-Server, extensions & FlareSolverr
    └── local/             # Drop local .cbz archives or manga folders here
```

---

## Quick Start

1. Download the latest portable archive for **Linux** or **Windows** from [Releases](https://github.com/29380482390/koosuto/releases).
2. Extract it anywhere and launch `koosuto` (Linux) or `koosuto.exe` (Windows).
3. Pick the setup path that matches your setup below:

### Scenario A — No Suwayomi Server (Standalone / Local Sidecar)

Best if you want Koosuto to work out of the box on a single machine without hosting a server.

1. In the **Setup Wizard**:
   - *(Optional)* Sign in to **AniList** to import your lists, progress, scores, and custom lists — or click **Skip for now** to track locally.
   - Keep **Engine Mode** on **Local Sidecar** (default). Koosuto automatically downloads and manages a portable JRE + Suwayomi-Server inside `./data/engine/`.
   - Add your preferred Mihon/Keiyoushi `index.pb` extension repository and install the sources you want.
2. Open **Library** (or press `Ctrl+K` to search extensions), open a title, and click **Match Source** (or paste a manga URL) to bind a source and start reading.
3. Progress syncs automatically to AniList when signed in (with offline queuing in SQLite). Use per-manga **Private Mode** or global **Incognito** to pause syncing.

### Scenario B — Existing Remote Suwayomi Server

Best if you already run a Suwayomi server (on a NAS, home server, VPS, or another PC) and want to read your existing library from Koosuto.

1. In the **Setup Wizard**, click **Skip for now** on the AniList step. *(No separate AniList login is required — only sign in directly to AniList if you want AniList custom lists or want direct AniList writes to take precedence.)*
2. Open **Settings → Engine & Storage**, switch **Engine Mode** to **Remote Server**, and enter your server URL. Use **HTTPS**, especially outside a trusted local network.
3. Choose your server's authentication mode:
   - **UI Login** *(recommended when the server uses `server.authMode = "ui_login"`)*: enter your Suwayomi username and password and click **Sign in**. Access tokens refresh automatically and your password is never saved. By default, the session ends when Koosuto closes; **Stay signed in** is opt-in and saves an unencrypted refresh token in `data/suwayomi-session.json` (only enable on a trusted device). **Sign out** removes the local session.
   - **None**, **Basic Auth**, or **Bearer Token**: enter credentials if needed and click **Save & Test**.
4. Koosuto imports your remote library automatically after connecting:
   - Use **Library → Group by** to switch between **Suwayomi categories** (including the default category) and **AniList status** (untracked titles appear under **Local / Untracked**).
   - Click **Sync** to refresh the library and retry any pending tracker edits. Your last successful import stays cached locally for offline browsing, including after sign-out.
   - If AniList is linked on your Suwayomi server, Koosuto automatically loads your AniList profile (avatar, username, and cloud stats) without needing a second login, reads existing tracking records, and sends progress, status, and score updates through Suwayomi. Use **Retrack** in the Library header (or per-manga **Track on AniList**) to link untracked server manga to AniList — including alternate-name / AniList URL lookup and a **Not on AniList** skip failsafe. Reading also saves page position and chapter completion back to the server (unless **Private Mode** or **Incognito** is enabled).
   - Server library membership and category assignments are imported from Suwayomi — manage them on the server.

### Scenario C — Local `.cbz` / Image Folders Only (Offline)

Best if you already have manga files on disk and do not need extensions or a server.

1. Place `.cbz` archives or folders of images inside `./data/local/` next to the Koosuto binary.
2. Skip AniList and remote server setup, open **Library**, and start reading — no JRE, Suwayomi server, or internet connection required.

### Optional: OS Launcher Shortcut

Open **Settings → Updates & Backups** and click **Add to Apps / Add to Start Menu** to register a portable shortcut in your OS launcher.

---

## Credits & Acknowledgements

Koosuto is built on the shoulders of great open-source projects and community work:

- **[GPUI](https://www.gpui.rs/)** and **[GPUI Component](https://github.com/longbridge/gpui-component)** — Native desktop UI
- **[UniFFI](https://mozilla.github.io/uniffi-rs/)** — Rust bindings for Kotlin
- **[AniList](https://anilist.co/)** — GraphQL API for manga metadata, tracking, and library statistics
- **[Suwayomi-Server](https://github.com/Suwayomi/Suwayomi-Server)** — Local extension engine & GraphQL backend
- **[Mihon](https://github.com/mihonapp/mihon) & [Keiyoushi](https://github.com/keiyoushi/extensions)** — Extension ecosystem & Protobuf index/backup formats
- **[FlareSolverr](https://github.com/FlareSolverr/FlareSolverr)** — Open-source proxy server support
- **[realcugan-ncnn-vulkan](https://github.com/nihui/realcugan-ncnn-vulkan)** — Optional Vulkan 2× neural upscaler for manga/anime art (experimental)
- **[Lucide](https://lucide.dev/)** & **[Plus Jakarta Sans](https://github.com/tokotype/PlusJakartaSans)** — Clean iconography and typography
- **Community Inspirations:** [Moku](https://github.com/moku-project/Moku), [Manga-You-Know](https://github.com/manga-you-know/desktop), [Houdoku](https://github.com/xgi/houdoku), [Sorayomi](https://github.com/Suwayomi/Tachidesk-Sorayomi), and [Yokai](https://github.com/null2264/yokai)

---

## License

Released under the [MIT License](LICENSE).
