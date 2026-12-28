<div align="center">
  <img src="docs/logo.svg" alt="Koosuto Logo" width="96" height="96" />
  <h1>Koosuto</h1>
  <p><strong>A fast, 100% portable, AniList-first desktop manga reader for Linux &amp; Windows.</strong></p>
  <p>
    <a href="https://github.com/29380482390/koosuto/releases"><img src="https://img.shields.io/badge/version-1.0.0-d4845a?style=flat-square" alt="Version 1.0.0" /></a>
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

- **100% Portable by Design:** Drop the executable in any folder or USB drive — everything lives inside `./data/` next to the binary. Zero installer, zero AppData/Registry clutter.
- **AniList-First Library & Offline Sync:** Bi-directional AniList OAuth2 sync (including custom lists, scores, start/finish dates, and an offline SQLite sync queue), plus global **Incognito** and per-manga **Private / Do Not Sync** controls.
- **Cross-Extension Source Matcher:** Runs a managed portable **Suwayomi-Server** sidecar (or connects to your remote Suwayomi instance) supporting Mihon/Keiyoushi `index.pb` extension repos. Features parallel multi-source matching, **Direct URL / Paste-to-Bind**, 1-click **Per-Chapter Fallback**, scanlator deduplication, and outlier-resistant chapter normalization.
- **Widescreen Desktop Reader:** Edge-to-edge zero-padding viewport with auto-hiding floating pill HUD, Long-Strip / Single / Smart Double-Page Spread modes, **Hold-Z 2.3× Loupe Zoom**, horizontal thumbnail filmstrip, smooth auto-scroll, page bookmarks, image adjustments, and rebindable keyboard shortcuts.
- **6 Library Layouts & Discovery:** Switch live between *Comfortable*, *Compact*, *Large*, *Cover Wall*, *Wide Cards*, and *List* views with GPU FLIP transitions, per-tab sort memory, pinned favorites, `Ctrl+K` quick-jump & global extension search, reading streaks, and a 14-day activity sparkline.
- **Downloads, Expiring Cache & Local `.cbz`:** Downloads chapters uniformly as `.cbz`, reads local `.cbz` archives & image folders directly in Rust, prunes unpinned cache by TTL/size, optionally auto-deletes finished chapters, and creates automatic rolling daily SQLite snapshots.
- **In-App Portable Updates & OS Launcher Integration:** Self-updates in place from GitHub Releases (or a custom `latest.json` feed) with SHA-256 verification without touching `./data/`, and includes a 1-click **Add to Apps / Start Menu** toggle in Settings.

---

## Portable Directory Layout

```text
Koosuto/
├── koosuto                # Linux binary (or koosuto.exe + WebView2Loader.dll on Windows)
└── data/
    ├── app.db             # SQLite (AniList cache, bindings, history, bookmarks, settings)
    ├── backups/           # Automatic daily rolling SQLite snapshots (last 5 days)
    ├── cache/             # Expiring page/chapter cache (TTL & size cap)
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

### Connect to a remote Suwayomi server

In **Settings → Engine & Storage → Remote Server**, enter the server URL, select **UI Login**, and sign in with your Suwayomi username and password. The server must use `server.authMode = "ui_login"`. Use HTTPS, especially outside a trusted local network. **None**, **Basic Auth**, and **Bearer Token** remain available.

UI Login refreshes access tokens automatically. By default, the session ends when Koosuto closes. **Stay signed in** saves an unencrypted refresh token in `data/suwayomi-session.json`, separate from the settings database. Only enable this on a trusted device. **Sign out** removes the local session. If the refresh token expires, sign in again.

Koosuto imports your remote library after connecting. **Library → Group by** switches between **Suwayomi categories** (including the default category) and **AniList status**. Untracked manga appear under **Local / Untracked** in the status view. Use **Sync** to refresh the library and retry pending tracker edits. The last successful import stays on the device for offline browsing, including after sign-out.

No separate AniList login is required. With AniList linked on the server, Koosuto reads its existing tracking records and sends progress, status and score edits through Suwayomi. A direct AniList login takes precedence for tracker edits and enables AniList custom lists. Reading also saves the page and chapter completion on the server. Private mode and incognito prevent these writes. Server categories and library membership are imported from Suwayomi; manage them on the server.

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
