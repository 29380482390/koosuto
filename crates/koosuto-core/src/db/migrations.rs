use anyhow::{Context, Result};
use rusqlite::Connection;

const MIGRATIONS: &[(i64, &str)] = &[
    (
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
    ),
    (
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
    ),
    (
        3,
        r#"
    ALTER TABLE library_entries ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;

    CREATE TABLE IF NOT EXISTS anilist_media_cache (
        anilist_id INTEGER PRIMARY KEY,
        payload_json TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    "#,
    ),
    (
        4,
        r#"
    ALTER TABLE library_entries ADD COLUMN custom_cover_url TEXT;
    ALTER TABLE chapter_history ADD COLUMN last_page_url TEXT;
    "#,
    ),
    (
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
    ),
    (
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
    ),
    (
        7,
        r#"
    CREATE TABLE IF NOT EXISTS reading_sessions (
        date TEXT PRIMARY KEY,
        active_seconds INTEGER NOT NULL DEFAULT 0,
        pages_turned INTEGER NOT NULL DEFAULT 0,
        updated_at TEXT NOT NULL
    );
    "#,
    ),
    (
        8,
        r#"
    ALTER TABLE source_bindings ADD COLUMN chapter_index TEXT;
    "#,
    ),
    (
        9,
        r#"
    ALTER TABLE library_entries ADD COLUMN upscale_mode TEXT NOT NULL DEFAULT 'off';
    "#,
    ),
    (
        10,
        r#"
    CREATE TABLE IF NOT EXISTS suwayomi_libraries (
        scope TEXT PRIMARY KEY,
        categories_json TEXT NOT NULL,
        tracker_id INTEGER,
        connected INTEGER NOT NULL,
        synced_at TEXT NOT NULL
    );
    ALTER TABLE suwayomi_libraries ADD COLUMN anilist_user_id INTEGER;
    ALTER TABLE suwayomi_libraries ADD COLUMN anilist_username TEXT;
    ALTER TABLE suwayomi_libraries ADD COLUMN anilist_avatar_url TEXT;
    ALTER TABLE suwayomi_libraries ADD COLUMN anilist_profile_updated_at TEXT;
    "#,
    ),
    (
        11,
        r#"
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
        PRIMARY KEY(scope, manga_id),
        UNIQUE(scope, entry_id)
    );
    ALTER TABLE suwayomi_items ADD COLUMN track_ignored INTEGER NOT NULL DEFAULT 0;
    "#,
    ),
];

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

    // Self-heal any databases upgraded across historical migration renumbering
    // (e.g. databases that recorded v5 before Suwayomi library tables took slot v5).
    ensure_schema_integrity(conn)?;

    Ok(())
}

fn table_has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for c in cols {
        if c?.eq_ignore_ascii_case(column) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn ensure_column(conn: &Connection, table: &str, column: &str, ddl: &str) -> Result<()> {
    if !table_has_column(conn, table, column)? {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {ddl};"))
            .with_context(|| format!("Failed to add missing column {table}.{column}"))?;
    }
    Ok(())
}

fn ensure_schema_integrity(conn: &Connection) -> Result<()> {
    // Ensure all optional/newer tables and indexes exist without touching existing rows.
    conn.execute_batch(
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
            synced_at TEXT NOT NULL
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
        "#,
    )
    .context("Failed to ensure required SQLite tables exist")?;

    ensure_column(
        conn,
        "library_entries",
        "pinned",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    ensure_column(conn, "library_entries", "custom_cover_url", "TEXT")?;
    ensure_column(
        conn,
        "library_entries",
        "suwayomi_only",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    ensure_column(
        conn,
        "library_entries",
        "private_override",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    ensure_column(
        conn,
        "library_entries",
        "upscale_mode",
        "TEXT NOT NULL DEFAULT 'off'",
    )?;
    ensure_column(conn, "chapter_history", "last_page_url", "TEXT")?;
    ensure_column(conn, "source_bindings", "server_scope", "TEXT")?;
    ensure_column(conn, "source_bindings", "chapter_index", "TEXT")?;
    ensure_column(conn, "suwayomi_libraries", "anilist_user_id", "INTEGER")?;
    ensure_column(conn, "suwayomi_libraries", "anilist_username", "TEXT")?;
    ensure_column(conn, "suwayomi_libraries", "anilist_avatar_url", "TEXT")?;
    ensure_column(
        conn,
        "suwayomi_libraries",
        "anilist_profile_updated_at",
        "TEXT",
    )?;
    ensure_column(
        conn,
        "suwayomi_items",
        "track_ignored",
        "INTEGER NOT NULL DEFAULT 0",
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;

    #[test]
    fn repairs_v5_migration_collision_missing_suwayomi_schema() {
        let dir = std::env::temp_dir().join(format!("koosuto_mig_repair_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("app.db");

        // Simulate a legacy DB that applied v1..v4 + secondary_tracker_accounts as v5
        // and then v6..v9, leaving v5's Suwayomi tables/columns completely absent.
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(MIGRATIONS[0].1).unwrap();
            conn.execute_batch(MIGRATIONS[1].1).unwrap();
            conn.execute_batch(MIGRATIONS[2].1).unwrap();
            conn.execute_batch(MIGRATIONS[3].1).unwrap();
            conn.execute_batch(MIGRATIONS[5].1).unwrap(); // secondary_tracker_*
            conn.execute_batch(MIGRATIONS[6].1).unwrap(); // reading_sessions
            conn.execute_batch(MIGRATIONS[7].1).unwrap(); // chapter_index
            conn.execute_batch(MIGRATIONS[8].1).unwrap(); // upscale_mode
            conn.execute_batch(
                "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);",
            )
            .unwrap();
            for v in 1..=9 {
                conn.execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, '2026-12-29T00:00:00Z')",
                    [v],
                )
                .unwrap();
            }
            conn.execute(
                "INSERT INTO library_entries (title_romaji, local_updated_at) VALUES ('Fool Night', '2026-12-29T00:00:00Z')",
                [],
            )
            .unwrap();
        }

        // Opening via Database::open must self-heal missing tables/columns cleanly without losing rows!
        let db = Database::open(&db_path).expect("self-heal legacy DB");
        let entries = crate::reading::library(&db).expect("reading::library succeeds after repair");
        assert_eq!(entries.len(), 1);
        let list = crate::trackers::sync_queue::list_library_entries(&db)
            .expect("list_library_entries succeeds after repair");
        assert_eq!(list[0].title_romaji, "Fool Night");
        assert!(crate::trackers::suwayomi::info(&db)
            .expect("suwayomi::info succeeds")
            .is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
