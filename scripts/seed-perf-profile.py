#!/usr/bin/env python3
"""
Generate a realistic, 100% isolated portable Koosuto v2 performance-testing profile
with 150+ real AniList manga (covers, titles, bindings, chapter indexes, history,
bookmarks, reading sessions) plus a local multi-page .cbz for reader benchmarking.

Usage:
    python3 scripts/seed-perf-profile.py [output_data_dir] [--count 150]
"""

import argparse
import datetime
import json
import os
import random
import sqlite3
import struct
import sys
import urllib.request
import zipfile
import zlib
from pathlib import Path

ANILIST_URL = "https://graphql.anilist.co"
ANILIST_QUERY = """
query ($page: Int, $perPage: Int) {
  Page(page: $page, perPage: $perPage) {
    media(type: MANGA, sort: POPULARITY_DESC) {
      id
      title { romaji english native }
      synonyms
      coverImage { large medium }
      chapters
      averageScore
      countryOfOrigin
      isAdult
    }
  }
}
"""

SOURCES = [
    ("src-weebcentral", "Weeb Central"),
    ("src-mangakatana", "MangaKatana"),
    ("src-comick", "ComicK"),
    ("src-asura", "Asura Scans"),
    ("src-mangasee", "MangaSee"),
    ("src-bato", "Bato.to"),
]

CUSTOM_LIST_POOL = ["Favorites", "Peak Art", "Weekly", "Binge Queue", "Reread"]


def fetch_anilist_manga(target_count: int) -> list[dict]:
    items: list[dict] = []
    page = 1
    while len(items) < target_count and page <= 10:
        payload = json.dumps(
            {
                "query": ANILIST_QUERY,
                "variables": {"page": page, "perPage": 50},
            }
        ).encode("utf-8")
        req = urllib.request.Request(
            ANILIST_URL,
            data=payload,
            headers={
                "Content-Type": "application/json",
                "Accept": "application/json",
                "User-Agent": "Koosuto-PerfSeed/2.0",
            },
        )
        try:
            with urllib.request.urlopen(req, timeout=15) as resp:
                data = json.loads(resp.read().decode("utf-8"))
            media = data.get("data", {}).get("Page", {}).get("media", [])
            if not media:
                break
            items.extend(media)
            page += 1
        except Exception as exc:
            print(f"[warn] AniList page {page} fetch failed ({exc}); filling remainder synthetically", file=sys.stderr)
            break

    # Fallback synthetic items if offline or fewer than requested
    rng = random.Random(42)
    idx = len(items) + 1
    while len(items) < target_count:
        cc = rng.choice(["JP", "JP", "JP", "KR", "KR", "CN"])
        items.append(
            {
                "id": 900000 + idx,
                "title": {
                    "romaji": f"Chronicles of Sector {idx:03d}",
                    "english": f"Chronicles of Sector {idx:03d}",
                    "native": f"セクター{idx:03d}戦記",
                },
                "synonyms": [f"Sector {idx}"],
                "coverImage": {"large": None, "medium": None},
                "chapters": rng.choice([None, 24, 48, 86, 140, 220]),
                "averageScore": rng.randint(68, 92),
                "countryOfOrigin": cc,
                "isAdult": False,
            }
        )
        idx += 1

    return items[:target_count]


def make_manga_page_png(width: int, height: int, seed: int) -> bytes:
    """Create a realistic crisp B&W manga-like PNG (panel borders + halftone bands) with zero external deps."""
    # Precompute a few scanline patterns so generating 24 large pages takes <1s
    white_row = b"\x00" + bytes([246]) * width
    black_row = b"\x00" + bytes([22]) * width

    # Panel row with left/right margins, crisp black border, and subtle screentone dots
    margin = width // 14
    border = 6
    tone_a = bytearray([248] * width)
    tone_b = bytearray([248] * width)
    for x in range(margin, width - margin):
        if x < margin + border or x >= width - margin - border:
            tone_a[x] = 20
            tone_b[x] = 20
        elif (x + seed) % 6 == 0:
            tone_a[x] = 175
        elif (x + seed + 3) % 6 == 0:
            tone_b[x] = 185
    # Vertical gutter in middle
    mid = width // 2
    for x in range(mid - 4, mid + 4):
        tone_a[x] = 248
        tone_b[x] = 248
    for x in [mid - 7, mid - 6, mid + 5, mid + 6]:
        tone_a[x] = 20
        tone_b[x] = 20

    row_a = b"\x00" + bytes(tone_a)
    row_b = b"\x00" + bytes(tone_b)

    top_m = height // 16
    mid_h = height // 2 + ((seed % 5) - 2) * 35
    chunks = []
    for y in range(height):
        if y < top_m or y >= height - top_m:
            chunks.append(white_row)
        elif (
            y < top_m + border
            or y >= height - top_m - border
            or abs(y - mid_h) <= border
        ):
            chunks.append(black_row)
        elif (y // 3) % 2 == 0:
            chunks.append(row_a)
        else:
            chunks.append(row_b)

    raw = b"".join(chunks)

    def png_chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    # Color type 0 = 8-bit grayscale
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)
    idat = zlib.compress(raw, level=1)
    return (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", ihdr)
        + png_chunk(b"IDAT", idat)
        + png_chunk(b"IEND", b"")
    )


def create_bench_cbz(cbz_path: Path, pages: int = 24, width: int = 1600, height: int = 2400) -> None:
    cbz_path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(cbz_path, "w", compression=zipfile.ZIP_STORED) as zf:
        for i in range(1, pages + 1):
            zf.writestr(f"{i:03d}.png", make_manga_page_png(width, height, seed=i * 7))


SCHEMA_SQL = """
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS anilist_account (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    access_token TEXT NOT NULL,
    viewer_id INTEGER,
    username TEXT,
    avatar_url TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS library_entries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    anilist_id INTEGER UNIQUE,
    local_only INTEGER NOT NULL DEFAULT 0,
    title_romaji TEXT NOT NULL,
    title_english TEXT,
    title_native TEXT,
    synonyms_json TEXT NOT NULL DEFAULT '[]',
    cover_url TEXT,
    status TEXT NOT NULL DEFAULT 'PLANNING',
    progress INTEGER NOT NULL DEFAULT 0,
    total_chapters INTEGER,
    score REAL,
    country_of_origin TEXT,
    is_adult INTEGER NOT NULL DEFAULT 0,
    private_mode INTEGER NOT NULL DEFAULT 0,
    custom_lists_json TEXT NOT NULL DEFAULT '[]',
    reader_mode_override TEXT,
    scanlator_preference TEXT,
    anilist_updated_at INTEGER,
    local_updated_at TEXT NOT NULL,
    pinned INTEGER NOT NULL DEFAULT 0,
    custom_cover_url TEXT,
    suwayomi_only INTEGER NOT NULL DEFAULT 0,
    private_override INTEGER NOT NULL DEFAULT 0,
    upscale_mode TEXT NOT NULL DEFAULT 'off'
);

CREATE INDEX IF NOT EXISTS idx_library_status ON library_entries(status);
CREATE INDEX IF NOT EXISTS idx_library_anilist ON library_entries(anilist_id);

CREATE TABLE IF NOT EXISTS source_bindings (
    library_entry_id INTEGER PRIMARY KEY REFERENCES library_entries(id) ON DELETE CASCADE,
    provider_type TEXT NOT NULL DEFAULT 'suwayomi',
    source_id TEXT NOT NULL,
    source_name TEXT NOT NULL,
    manga_id TEXT NOT NULL,
    manga_url TEXT NOT NULL,
    manga_title TEXT NOT NULL,
    bound_at TEXT NOT NULL,
    server_scope TEXT,
    chapter_index TEXT
);

CREATE TABLE IF NOT EXISTS chapter_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    library_entry_id INTEGER NOT NULL REFERENCES library_entries(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    chapter_id TEXT NOT NULL,
    chapter_number REAL,
    chapter_title TEXT NOT NULL,
    scanlator TEXT,
    page_index INTEGER NOT NULL DEFAULT 0,
    total_pages INTEGER NOT NULL DEFAULT 0,
    completed INTEGER NOT NULL DEFAULT 0,
    read_at TEXT NOT NULL,
    last_page_url TEXT,
    UNIQUE(library_entry_id, source_id, chapter_id)
);

CREATE INDEX IF NOT EXISTS idx_chapter_history_entry ON chapter_history(library_entry_id, read_at DESC);

CREATE TABLE IF NOT EXISTS sync_queue (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    library_entry_id INTEGER NOT NULL REFERENCES library_entries(id) ON DELETE CASCADE,
    anilist_id INTEGER NOT NULL,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT
);

CREATE TABLE IF NOT EXISTS cache_entries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    cache_key TEXT UNIQUE NOT NULL,
    kind TEXT NOT NULL,
    library_entry_id INTEGER REFERENCES library_entries(id) ON DELETE SET NULL,
    chapter_id TEXT,
    rel_path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    pinned INTEGER NOT NULL DEFAULT 0,
    last_accessed_at TEXT NOT NULL,
    marked_read_at TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_cache_prune ON cache_entries(pinned, last_accessed_at);

CREATE TABLE IF NOT EXISTS extension_health (
    source_id TEXT PRIMARY KEY,
    source_name TEXT NOT NULL,
    error_count INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    last_ok_at TEXT,
    last_error_at TEXT
);

CREATE TABLE IF NOT EXISTS page_bookmarks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    library_entry_id INTEGER REFERENCES library_entries(id) ON DELETE CASCADE,
    manga_title TEXT NOT NULL,
    cover_url TEXT,
    provider_type TEXT NOT NULL DEFAULT 'suwayomi',
    source_id TEXT NOT NULL,
    source_name TEXT NOT NULL,
    manga_id TEXT NOT NULL,
    chapter_id TEXT NOT NULL,
    chapter_title TEXT NOT NULL,
    chapter_number REAL,
    page_index INTEGER NOT NULL,
    total_pages INTEGER NOT NULL DEFAULT 0,
    note TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    UNIQUE(library_entry_id, chapter_id, page_index)
);

CREATE INDEX IF NOT EXISTS idx_page_bookmarks_created ON page_bookmarks(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_page_bookmarks_entry ON page_bookmarks(library_entry_id, created_at DESC);

CREATE TABLE IF NOT EXISTS anilist_stats_cache (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    payload_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS anilist_media_cache (
    anilist_id INTEGER PRIMARY KEY,
    payload_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS suwayomi_libraries (
    scope TEXT PRIMARY KEY,
    categories_json TEXT NOT NULL,
    tracker_id INTEGER,
    connected INTEGER NOT NULL,
    synced_at TEXT NOT NULL,
    anilist_user_id INTEGER,
    anilist_username TEXT,
    anilist_avatar_url TEXT,
    anilist_profile_updated_at TEXT
);

CREATE TABLE IF NOT EXISTS suwayomi_items (
    scope TEXT NOT NULL REFERENCES suwayomi_libraries(scope),
    manga_id INTEGER NOT NULL,
    entry_id INTEGER NOT NULL REFERENCES library_entries(id) ON DELETE CASCADE,
    active INTEGER NOT NULL DEFAULT 1,
    category_ids TEXT NOT NULL,
    unread INTEGER NOT NULL,
    record_id INTEGER,
    anilist_id INTEGER,
    pending_json TEXT,
    track_ignored INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(scope, manga_id),
    UNIQUE(scope, entry_id)
);

CREATE INDEX IF NOT EXISTS suwayomi_entry ON suwayomi_items(entry_id);

CREATE TABLE IF NOT EXISTS secondary_tracker_accounts (
    provider TEXT PRIMARY KEY,
    access_token TEXT NOT NULL,
    username TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS secondary_tracker_links (
    library_entry_id INTEGER NOT NULL REFERENCES library_entries(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    remote_id TEXT NOT NULL,
    remote_title TEXT NOT NULL,
    remote_url TEXT,
    last_synced_chapter INTEGER,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (library_entry_id, provider)
);

CREATE TABLE IF NOT EXISTS reading_sessions (
    date TEXT PRIMARY KEY,
    active_seconds INTEGER NOT NULL DEFAULT 0,
    pages_turned INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);
"""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "out_dir",
        nargs="?",
        default="target/Koosuto-Portable/data-perf-150",
        help="Portable data directory to populate",
    )
    parser.add_argument("--count", type=int, default=150, help="Number of manga entries to seed")
    parser.add_argument("--seed", type=int, default=2027, help="RNG seed for reproducibility")
    args = parser.parse_args()

    out_dir = Path(args.out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    db_path = out_dir / "app.db"
    for suffix in ("", "-wal", "-shm"):
        p = Path(str(db_path) + suffix)
        if p.exists():
            p.unlink()

    print(f"==> Fetching {args.count} real manga entries from AniList public API...")
    media_list = fetch_anilist_manga(args.count)
    print(f"    Got {len(media_list)} titles.")

    rng = random.Random(args.seed)
    now = datetime.datetime.now(datetime.timezone.utc)
    now_iso = now.isoformat()

    conn = sqlite3.connect(db_path)
    conn.executescript(SCHEMA_SQL)

    # Mark all migrations v1..v11 applied
    for v in range(1, 12):
        conn.execute(
            "INSERT OR REPLACE INTO schema_migrations (version, applied_at) VALUES (?, ?)",
            (v, now_iso),
        )

    # Onboarding completed + sensible defaults so launching opens Library immediately
    settings_json = json.dumps(
        {
            "onboardingCompleted": True,
            "themeOverride": "dark",
            "libraryLayout": "comfortable",
            "showUnreadBadges": True,
            "showCountryBadges": True,
            "showAdultBadges": True,
            "showProgressBars": True,
            "showContinueShelf": True,
            "autoCheckUpdatesOnLaunch": False,
            "autoCheckAppUpdates": False,
        }
    )
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value_json, updated_at) VALUES ('app', ?, ?)",
        (settings_json, now_iso),
    )

    # Create a real local 24-page CBZ manga for instant offline reader benchmarking
    local_series_dir = out_dir / "local" / "Perf Bench Manga"
    cbz_ch1 = local_series_dir / "Ch. 01.cbz"
    cbz_ch2 = local_series_dir / "Ch. 02.cbz"
    print(f"==> Generating local 24-page manga CBZ fixtures in {local_series_dir}...")
    create_bench_cbz(cbz_ch1, pages=24, width=1600, height=2400)
    create_bench_cbz(cbz_ch2, pages=24, width=1600, height=2400)

    statuses = (
        ["CURRENT"] * 60
        + ["PLANNING"] * 35
        + ["COMPLETED"] * 30
        + ["PAUSED"] * 12
        + ["DROPPED"] * 8
        + ["LOCAL"] * max(5, args.count - 145)
    )
    rng.shuffle(statuses)

    bound_count = 0
    history_count = 0
    bookmark_count = 0

    for i, m in enumerate(media_list):
        status = statuses[i % len(statuses)]
        local_only = 1 if status == "LOCAL" else 0
        db_status = "CURRENT" if status == "LOCAL" else status

        title_obj = m.get("title") or {}
        romaji = (title_obj.get("romaji") or f"Manga #{i + 1}").strip()
        english = title_obj.get("english")
        native = title_obj.get("native")
        synonyms = m.get("synonyms") or []
        cover_obj = m.get("coverImage") or {}
        cover_url = cover_obj.get("large") or cover_obj.get("medium")
        total_ch = m.get("chapters")
        available_ch = total_ch if (total_ch and total_ch > 0) else rng.randint(18, 220)
        score = round((m.get("averageScore") or rng.randint(65, 92)) / 10.0, 1)
        country = m.get("countryOfOrigin") or rng.choice(["JP", "KR", "CN"])
        is_adult = 1 if (m.get("isAdult") or (i % 31 == 0)) else 0
        private_mode = 1 if (is_adult or i % 23 == 0) else 0
        pinned = 1 if i < 6 else 0

        if db_status == "COMPLETED":
            progress = available_ch
        elif db_status == "PLANNING":
            progress = 0
        else:
            progress = rng.randint(0, max(1, available_ch - rng.randint(1, min(25, available_ch))))

        custom_lists = []
        if i % 4 == 0:
            custom_lists.append(rng.choice(CUSTOM_LIST_POOL))
        if i % 11 == 0:
            extra = rng.choice(CUSTOM_LIST_POOL)
            if extra not in custom_lists:
                custom_lists.append(extra)

        days_ago = rng.randint(0, 60)
        updated_dt = now - datetime.timedelta(days=days_ago, minutes=rng.randint(0, 1400))
        updated_epoch = int(updated_dt.timestamp())
        updated_iso = updated_dt.isoformat()
        anilist_id = None if local_only else m.get("id")

        cur = conn.execute(
            """
            INSERT INTO library_entries (
                anilist_id, local_only, title_romaji, title_english, title_native,
                synonyms_json, cover_url, status, progress, total_chapters, score,
                country_of_origin, is_adult, private_mode, custom_lists_json,
                anilist_updated_at, local_updated_at, pinned, upscale_mode
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            """,
            (
                anilist_id,
                local_only,
                romaji,
                english,
                native,
                json.dumps(synonyms[:6]),
                cover_url,
                db_status,
                progress,
                total_ch,
                score,
                country,
                is_adult,
                private_mode,
                json.dumps(custom_lists),
                updated_epoch,
                updated_iso,
                pinned,
                "crisp" if i % 19 == 0 else "off",
            ),
        )
        entry_id = cur.lastrowid

        # Bind ~85% of entries with realistic chapter_index JSON (and entry #0 to our real local CBZ!)
        if i == 0:
            conn.execute(
                """
                INSERT INTO source_bindings (
                    library_entry_id, provider_type, source_id, source_name,
                    manga_id, manga_url, manga_title, bound_at
                ) VALUES (?, 'local', 'koosuto-local', 'Local Folder', ?, '', ?, ?)
                """,
                (entry_id, str(local_series_dir), romaji, now_iso),
            )
            conn.execute(
                """
                INSERT INTO chapter_history (
                    library_entry_id, source_id, chapter_id, chapter_number,
                    chapter_title, page_index, total_pages, completed, read_at
                ) VALUES (?, 'koosuto-local', ?, 1.0, 'Ch. 01', 5, 24, 0, ?)
                """,
                (entry_id, str(cbz_ch1), now_iso),
            )
            bound_count += 1
            history_count += 1
        elif i % 7 != 0:
            src_id, src_name = SOURCES[i % len(SOURCES)]
            manga_id = f"{src_id}-m-{entry_id}"
            # Build realistic ChapterIndex JSON matching crates/koosuto-core/src/reading.rs
            candidates = []
            # Unread + recent chapter candidates
            start_ch = max(1, progress - 2)
            for ch_num in range(start_ch, available_ch + 1):
                candidates.append(
                    {
                        "number": float(ch_num),
                        "ids": [f"ch-{entry_id}-{ch_num}"],
                    }
                )
            chapter_index = json.dumps(
                {
                    "latest": float(available_ch),
                    "candidates": candidates,
                }
            )
            conn.execute(
                """
                INSERT INTO source_bindings (
                    library_entry_id, provider_type, source_id, source_name,
                    manga_id, manga_url, manga_title, bound_at, chapter_index
                ) VALUES (?, 'suwayomi', ?, ?, ?, ?, ?, ?, ?)
                """,
                (
                    entry_id,
                    src_id,
                    src_name,
                    manga_id,
                    f"https://example.invalid/manga/{manga_id}",
                    english or romaji,
                    updated_iso,
                    chapter_index,
                ),
            )
            bound_count += 1

            # Seed realistic reading history across ~50 entries
            if db_status == "CURRENT" and i < 55:
                hist_chapters = min(progress + 1, available_ch)
                for offset in range(min(4, hist_chapters)):
                    ch_n = hist_chapters - offset
                    if ch_n <= 0:
                        continue
                    is_partial = offset == 0 and (i % 3 == 0)
                    tot_pages = rng.randint(18, 46)
                    pg = rng.randint(3, tot_pages - 4) if is_partial else tot_pages - 1
                    read_dt = now - datetime.timedelta(
                        hours=i * 3 + offset * 8, minutes=rng.randint(0, 59)
                    )
                    conn.execute(
                        """
                        INSERT OR IGNORE INTO chapter_history (
                            library_entry_id, source_id, chapter_id, chapter_number,
                            chapter_title, scanlator, page_index, total_pages, completed, read_at
                        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                        """,
                        (
                            entry_id,
                            src_id,
                            f"ch-{entry_id}-{ch_n}",
                            float(ch_n),
                            f"Chapter {ch_n}",
                            src_name,
                            pg,
                            tot_pages,
                            0 if is_partial else 1,
                            read_dt.isoformat(),
                        ),
                    )
                    history_count += 1

                if i < 20:
                    conn.execute(
                        """
                        INSERT OR IGNORE INTO page_bookmarks (
                            library_entry_id, manga_title, cover_url, provider_type,
                            source_id, source_name, manga_id, chapter_id, chapter_title,
                            chapter_number, page_index, total_pages, note, created_at
                        ) VALUES (?, ?, ?, 'suwayomi', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                        """,
                        (
                            entry_id,
                            english or romaji,
                            cover_url,
                            src_id,
                            src_name,
                            manga_id,
                            f"ch-{entry_id}-{max(1, progress)}",
                            f"Chapter {max(1, progress)}",
                            float(max(1, progress)),
                            rng.randint(2, 16),
                            32,
                            "Great panel composition",
                            updated_iso,
                        ),
                    )
                    bookmark_count += 1

    # Seed 180 days of reading_sessions for realistic activity heatmap
    for d in range(180):
        if rng.random() < 0.72:
            day_str = (now - datetime.timedelta(days=d)).strftime("%Y-%m-%d")
            conn.execute(
                """
                INSERT OR REPLACE INTO reading_sessions (date, active_seconds, pages_turned, updated_at)
                VALUES (?, ?, ?, ?)
                """,
                (day_str, rng.randint(240, 4200), rng.randint(15, 220), now_iso),
            )

    conn.commit()
    conn.execute("PRAGMA wal_checkpoint(TRUNCATE);")
    conn.close()

    print(
        f"==> Seeded portable perf profile at {out_dir}\n"
        f"    Titles: {len(media_list)} | Bound: {bound_count} | History rows: {history_count} | Bookmarks: {bookmark_count}\n"
        f"    Local 24-page CBZ: {cbz_ch1}"
    )


if __name__ == "__main__":
    main()
