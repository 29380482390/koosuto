<div align="center">
  <img src="docs/logo.svg" alt="Koosuto Logo" width="96" height="96" />
  <h1>Koosuto</h1>
  <p><strong>A fast, 100% portable, AniList-first desktop manga reader for Linux &amp; Windows.</strong></p>
  <p>
    <a href="https://github.com/29380482390/koosuto/releases"><img src="https://img.shields.io/badge/version-1.2.0-d4845a?style=flat-square" alt="Version 1.2.0" /></a>
    <img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows-1f1b18?style=flat-square" alt="Linux & Windows" />
    <img src="https://img.shields.io/badge/stack-Tauri%20v2%20%C2%B7%20Rust%20%C2%B7%20React-322c26?style=flat-square" alt="Tauri v2, Rust, React" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-6fa87a?style=flat-square" alt="MIT License" /></a>
  </p>
</div>

---

## Themes

Koosuto syncs natively with your **Linux GTK / Matugen** palette (with optional compositor transparency) and ships with handcrafted **Warm Espresso**, **Warm Paper**, **Pure Black (AMOLED)**, and **Custom Color Wheel** themes.

### Warm Dark (Warm Espresso)
![Koosuto Warm Dark Theme](docs/screenshots/warm-dark.png)

### Pure Black (AMOLED)
![Koosuto AMOLED Theme](docs/screenshots/amoled.png)

### Warm Light (Warm Paper — Wide Cards Layout)
![Koosuto Warm Light Theme](docs/screenshots/warm-light.png)

---

## Features

- **100% Portable & Cloud-Sync Friendly:** Drop the executable anywhere — everything lives inside `./data/` beside the binary. Includes a 1-click **Syncthing `.stignore` generator** (syncs only `app.db` ~1–2 MB across Linux & Windows) and an automatic **Conflict DB Merger** if cloud sync creates a conflicted copy.
- **AniList-First + Secondary Trackers:** Bi-directional AniList OAuth2 sync (custom lists, scores, start/finish dates, offline SQLite sync queue) plus optional **MyAnimeList** & **MangaUpdates** progress mirroring, global **Incognito**, and per-manga **Private / Do Not Sync** controls.
- **Cross-Extension Matcher & Source Resilience:** Managed portable **Suwayomi-Server** sidecar (or remote Suwayomi with Basic/Bearer auth) supporting Mihon/Keiyoushi `index.pb` repos. Features parallel multi-source search, **Direct URL / Paste-to-Bind**, 1-click **Per-Chapter Fallback**, speculative **Release Cadence Predictor**, opt-in **Dead-Source Auto-Healer**, and a **Bulk Source Migration Wizard**.
- **Widescreen Desktop Reader:** Edge-to-edge zero-padding viewport with refreshed auto-hiding pill HUD, YouTube-style **Hover Scrubber Thumbnail**, Long-Strip / Single / Smart Double-Page Spread modes, **Hold-Z 2.3× Loupe Zoom**, opt-in **Smart White-Page Dimming**, experimental **Auto-Trim Scanner Margins**, **Copy / Save / Drag-Crop Panel** (`Ctrl+C` / `Ctrl+S`), End-of-Chapter Transition Cards, smooth auto-scroll, page bookmarks, and rebindable shortcuts.
- **6 Library Layouts, Smart Collections & Stats:** Switch live between *Comfortable*, *Compact*, *Large*, *Cover Wall*, *Wide Cards*, and *List* with GPU FLIP animations, **Shared-Element Cover Morph**, opt-in **Per-Manga Cover Palette Tinting**, **Integrated Window Titlebar** (default ON on Windows, opt-in on Linux), **Live Theme Studio** preview, **Smart Dynamic Collections**, `Ctrl+Click` / `Shift+Click` **Multi-Select Batch Bar**, `Ctrl+K` global search, **Active Reading-Time Tracker**, and a **365-Day Reading Heatmap**.
- **Downloads, Offline Travel Pack & Local `.cbz`:** Uniform `.cbz` downloads, **Offline Travel Pack** (*Download Next 3/5/10 across all Reading* with size estimate), expiring TTL cache with Pin protection, **Auto-Delete Read `.cbz`**, automatic `./data/local/` folder watcher with 1-click **AniList Metadata Matcher**, and automatic rolling daily SQLite snapshots.
- **In-App Updates, Desktop Notifications & OS Launcher Integration:** Self-updates in place from GitHub Releases (or custom `latest.json` feed) with SHA-256 verification without touching `./data/`, native OS desktop notifications + bell center for new chapters/extensions/app updates, and a 1-click **Add to Apps / Start Menu** toggle.

---

## Portable Directory Layout

```text
Koosuto/
├── koosuto                # Linux binary (or koosuto.exe + WebView2Loader.dll on Windows)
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

### Run Prebuilt Portable Binaries
1. Download the latest archive for **Linux** or **Windows** from [Releases](https://github.com/29380482390/koosuto/releases).
2. Extract anywhere and launch `koosuto` (Linux) or `koosuto.exe` (Windows).
3. Follow the 3-step Setup Wizard to sign in to AniList and add your preferred extension repository.
4. *(Optional)* Open **Settings → Updates & Backups** and click **Add to Apps / Add to Start Menu** to register a portable shortcut in your OS launcher.

### Build from Source

**Prerequisites:** [Rust](https://rustup.rs/), [Node.js 20+](https://nodejs.org/), and [Tauri v2 system dependencies](https://v2.tauri.app/start/prerequisites/).

```bash
git clone https://github.com/29380482390/koosuto.git
cd koosuto
npm install

# Run in development mode
npm run tauri dev

# Build standalone portable binaries for Linux & Windows (outputs to Koosuto-Portable/)
bash scripts/build-portable.sh

# Package clean shareable archives + latest.json with SHA-256 checksums (outputs to release/)
bash scripts/pack-release.sh "Release notes here"
```

---

## Credits & Acknowledgements

Koosuto is built on the shoulders of great open-source projects and community work:

- **[Tauri](https://v2.tauri.app/)** — Lightweight Rust + WebView cross-platform desktop framework
- **[AniList](https://anilist.co/)** — GraphQL API for manga metadata, tracking, and library statistics
- **[Suwayomi-Server](https://github.com/Suwayomi/Suwayomi-Server)** — Local extension engine & GraphQL backend
- **[Mihon](https://github.com/mihonapp/mihon) & [Keiyoushi](https://github.com/keiyoushi/extensions)** — Extension ecosystem & Protobuf index/backup formats
- **[FlareSolverr](https://github.com/FlareSolverr/FlareSolverr)** — Open-source proxy server support
- **[Lucide](https://lucide.dev/)** & **[Plus Jakarta Sans](https://github.com/tokotype/PlusJakartaSans)** — Clean iconography and typography
- **Community Inspirations:** [Moku](https://github.com/moku-project/Moku), [Manga-You-Know](https://github.com/manga-you-know/desktop), [Houdoku](https://github.com/xgi/houdoku), [Sorayomi](https://github.com/Suwayomi/Tachidesk-Sorayomi), and [Yokai](https://github.com/null2264/yokai)

---

## License

Released under the [MIT License](LICENSE).
