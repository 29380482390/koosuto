use anyhow::{Context, Result};
use rusqlite::Connection;

const MIGRATIONS: &[(i64, &str)] = &[(
    1,
    r#"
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
        local_updated_at TEXT NOT NULL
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
        bound_at TEXT NOT NULL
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
    "#,
), (
    2,
    r#"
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
    "#,
), (
    3,
    r#"
    ALTER TABLE library_entries ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;

    CREATE TABLE IF NOT EXISTS anilist_media_cache (
        anilist_id INTEGER PRIMARY KEY,
        payload_json TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    "#,
), (
    4,
    r#"
    ALTER TABLE library_entries ADD COLUMN custom_cover_url TEXT;
    ALTER TABLE chapter_history ADD COLUMN last_page_url TEXT;
    "#,
), (
    5,
    r#"
    ALTER TABLE library_entries ADD COLUMN suwayomi_only INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE library_entries ADD COLUMN private_override INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE source_bindings ADD COLUMN server_scope TEXT;
    CREATE TABLE suwayomi_libraries (
        scope TEXT PRIMARY KEY,
        categories_json TEXT NOT NULL,
        tracker_id INTEGER,
        connected INTEGER NOT NULL,
        synced_at TEXT NOT NULL
    );
    CREATE TABLE suwayomi_items (
        scope TEXT NOT NULL REFERENCES suwayomi_libraries(scope),
        manga_id INTEGER NOT NULL,
        entry_id INTEGER NOT NULL REFERENCES library_entries(id) ON DELETE CASCADE,
        active INTEGER NOT NULL DEFAULT 1,
        category_ids TEXT NOT NULL,
        unread INTEGER NOT NULL,
        record_id INTEGER,
        anilist_id INTEGER,
        pending_json TEXT,
        PRIMARY KEY(scope, manga_id),
        UNIQUE(scope, entry_id)
    );
    CREATE INDEX suwayomi_entry ON suwayomi_items(entry_id);
    "#,
), (
    6,
    r#"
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
    "#,
), (
    7,
    r#"
    CREATE TABLE IF NOT EXISTS reading_sessions (
        date TEXT PRIMARY KEY,
        active_seconds INTEGER NOT NULL DEFAULT 0,
        pages_turned INTEGER NOT NULL DEFAULT 0,
        updated_at TEXT NOT NULL
    );
    "#,
), (
    8,
    r#"
    ALTER TABLE source_bindings ADD COLUMN chapter_index TEXT;
    "#,
)];

pub fn run_migrations(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL
        );
        "#,
    )
    .context("Failed to initialize schema_migrations table")?;

    let current_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);

    for (version, sql) in MIGRATIONS {
        if *version > current_version {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)
                .with_context(|| format!("Failed to apply migration v{version}"))?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                rusqlite::params![version, chrono::Utc::now().to_rfc3339()],
            )
            .with_context(|| format!("Failed to record migration v{version}"))?;
            tx.commit()?;
        }
    }

    Ok(())
}
