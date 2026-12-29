pub mod migrations;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReaderKeybinds {
    pub next_page: String,
    pub prev_page: String,
    pub next_chapter: String,
    pub prev_chapter: String,
    pub toggle_hud: String,
    pub toggle_fullscreen: String,
    pub toggle_auto_scroll: String,
    pub auto_scroll_faster: String,
    pub auto_scroll_slower: String,
    pub bookmark_page: String,
    pub toggle_cover_offset: String,
}

impl Default for ReaderKeybinds {
    fn default() -> Self {
        Self {
            next_page: "ArrowRight".to_string(),
            prev_page: "ArrowLeft".to_string(),
            next_chapter: "n".to_string(),
            prev_chapter: "p".to_string(),
            toggle_hud: "m".to_string(),
            toggle_fullscreen: "f".to_string(),
            toggle_auto_scroll: "g".to_string(),
            auto_scroll_faster: "]".to_string(),
            auto_scroll_slower: "[".to_string(),
            bookmark_page: "b".to_string(),
            toggle_cover_offset: "c".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub theme_override: String, // "system" | "matugen" | "dark" | "light" | "amoled" | "custom"
    pub matugen_path: String,   // Optional custom Matugen JSON/CSS path (auto-detected if empty)
    pub custom_accent_color: String,
    pub custom_window_bg: String,
    pub custom_surface_bg: String,
    pub custom_window_fg: String,
    pub window_opacity: f32,    // 0.55..=1.0 (Linux compositor transparency)
    pub font_mode: String,      // "app" | "system" | "custom"
    pub custom_font_family: String,
    pub ui_roundness: String,   // "sharp" | "subtle" | "default" | "rounded" | "pill"
    pub ui_scale: String,       // "auto" | "85" | "95" | "100" | "110" | "120" | "130"
    pub engine_mode: String,    // "sidecar" | "remote"
    pub engine_port: u16,
    pub remote_suwayomi_url: String,
    pub remote_suwayomi_auth_mode: String, // "none" | "basic" | "bearer" | "ui_login"
    pub remote_suwayomi_username: String,
    pub remote_suwayomi_password: String,
    // FlareSolverr Cloudflare bypass (applied to Suwayomi engine and direct page fetches)
    pub flaresolverr_enabled: bool,
    pub flaresolverr_url: String,
    pub flaresolverr_timeout_secs: u32,
    pub anilist_client_id: String,
    pub extension_repos: Vec<String>,
    pub incognito_mode: bool,
    pub auto_private_nsfw: bool,
    pub discord_rpc_enabled: bool,
    pub discord_client_id: String,
    pub sync_trigger_percent: u8,
    pub auto_move_planning_to_reading: bool,
    pub auto_mark_completed: bool,
    pub cache_ttl_days: u32,
    pub cache_read_ttl_days: u32,
    pub cache_max_gb: f64,
    pub onboarding_completed: bool,
    // Background Updates
    pub auto_check_updates_on_launch: bool,
    pub auto_check_interval_minutes: u32,
    // Layout & Library Customization
    pub library_layout: String,     // "comfortable" | "compact" | "large" | "poster" | "detailed" | "list"
    pub title_language: String,     // "english" | "romaji" | "native"
    pub show_continue_shelf: bool,
    pub show_country_badges: bool,
    pub show_adult_badges: bool,
    pub show_unread_badges: bool,
    pub show_increment_button: bool,
    pub show_progress_bars: bool,
    // Reader Defaults & Presets
    pub reader_default_mode: String, // "long-strip" | "single-ltr" | "spread-ltr" | "single-rtl" | "spread-rtl"
    pub reader_default_zoom: String, // "fit-height" | "fit-width" | "original"
    pub reader_strip_width_pct: u8,
    pub reader_page_gap_px: u8,
    pub reader_preload_pages: u8,
    pub reader_backdrop: String,
    pub reader_brightness: u8,
    pub reader_contrast: u8,
    pub reader_warmth: u8,
    pub reader_crop_margin_pct: u8,
    pub reader_cover_offset: bool,
    pub reader_show_page_numbers: bool,
    pub auto_preload_next_chapters: u8,
    pub auto_delete_read_downloads: bool,
    pub smooth_scroll_enabled: bool,
    pub custom_titlebar: bool,
    pub cover_palette_tinting: bool,
    pub reader_white_dim_enabled: bool,
    pub reader_white_dim_strength: u8,
    pub reader_white_dim_tint: String,
    pub experimental_auto_trim_margins: bool,
    pub upscaler_shader_strength: String, // "subtle" | "balanced" | "strong"
    pub upscaler_ai_denoise: String,      // "conservative" | "no-denoise" | "denoise1x" | "denoise2x" | "denoise3x"
    pub upscaler_max_input_width: u32,    // Auto-skip pages already >= this width (0 = always upscale)
    pub dead_source_auto_healer: bool,
    pub desktop_notifications_enabled: bool,
    pub enabled_smart_collections: Vec<String>,
    pub auto_check_app_updates: bool,
    pub update_manifest_url: String,
    pub reader_keybinds: ReaderKeybinds,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_override: "system".to_string(),
            matugen_path: String::new(),
            custom_accent_color: String::new(),
            custom_window_bg: "#141210".to_string(),
            custom_surface_bg: "#1f1b18".to_string(),
            custom_window_fg: "#ede7df".to_string(),
            window_opacity: 1.0,
            font_mode: "app".to_string(),
            custom_font_family: String::new(),
            ui_roundness: "default".to_string(),
            ui_scale: "auto".to_string(),
            engine_mode: "sidecar".to_string(),
            engine_port: 4567,
            remote_suwayomi_url: String::new(),
            remote_suwayomi_auth_mode: "none".to_string(),
            remote_suwayomi_username: String::new(),
            remote_suwayomi_password: String::new(),
            flaresolverr_enabled: true,
            flaresolverr_url: crate::flaresolverr::DEFAULT_FLARESOLVERR_URL.to_string(),
            flaresolverr_timeout_secs: crate::flaresolverr::DEFAULT_FLARESOLVERR_TIMEOUT_SECS,
            anilist_client_id: String::new(),
            extension_repos: Vec::new(),
            incognito_mode: false,
            auto_private_nsfw: true,
            discord_rpc_enabled: false,
            discord_client_id: String::new(),
            sync_trigger_percent: 80,
            auto_move_planning_to_reading: true,
            auto_mark_completed: true,
            cache_ttl_days: 14,
            cache_read_ttl_days: 3,
            cache_max_gb: 4.0,
            onboarding_completed: false,
            auto_check_updates_on_launch: true,
            auto_check_interval_minutes: 120,
            library_layout: "comfortable".to_string(),
            title_language: "english".to_string(),
            show_continue_shelf: true,
            show_country_badges: true,
            show_adult_badges: true,
            show_unread_badges: true,
            show_increment_button: false,
            show_progress_bars: true,
            reader_default_mode: "long-strip".to_string(),
            reader_default_zoom: "fit-height".to_string(),
            reader_strip_width_pct: 72,
            reader_page_gap_px: 0,
            reader_preload_pages: 5,
            reader_backdrop: "#000000".to_string(),
            reader_brightness: 100,
            reader_contrast: 100,
            reader_warmth: 0,
            reader_crop_margin_pct: 0,
            reader_cover_offset: true,
            reader_show_page_numbers: false,
            auto_preload_next_chapters: 0,
            auto_delete_read_downloads: false,
            smooth_scroll_enabled: true,
            custom_titlebar: cfg!(target_os = "windows"),
            cover_palette_tinting: false,
            reader_white_dim_enabled: false,
            reader_white_dim_strength: 24,
            reader_white_dim_tint: "warm".to_string(),
            experimental_auto_trim_margins: false,
            upscaler_shader_strength: "balanced".to_string(),
            upscaler_ai_denoise: "conservative".to_string(),
            upscaler_max_input_width: 1600,
            dead_source_auto_healer: false,
            desktop_notifications_enabled: true,
            enabled_smart_collections: vec![
                "unread-updates".to_string(),
                "downloaded".to_string(),
                "quick-reads".to_string(),
                "manhwa".to_string(),
            ],
            auto_check_app_updates: true,
            update_manifest_url: crate::updater::DEFAULT_UPDATE_MANIFEST_URL.to_string(),
            reader_keybinds: ReaderKeybinds::default(),
        }
    }
}

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)
            .with_context(|| format!("Failed to open SQLite database at {}", path.display()))?;

        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            "#,
        )
        .context("Failed to configure SQLite PRAGMAs")?;

        migrations::run_migrations(&conn)?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn remove_local_entries(&self, ids: &[i64]) -> Result<()> {
        anyhow::ensure!(!ids.is_empty(), "Select a local title first.");
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            // A source binding is fine, but a server library owns its own membership.
            for id in ids {
                let changed = tx.execute(
                    "DELETE FROM library_entries
                     WHERE id = ?1 AND local_only = 1 AND anilist_id IS NULL
                       AND suwayomi_only = 0
                       AND NOT EXISTS (SELECT 1 FROM suwayomi_items WHERE entry_id = ?1)",
                    [id],
                )?;
                anyhow::ensure!(
                    changed == 1,
                    "A title is missing or managed by a tracker or server. Nothing was removed."
                );
            }
            tx.commit()?;
            Ok(())
        })
    }

    pub fn with_conn<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&Connection) -> Result<T>,
    {
        let guard = self
            .conn
            .lock()
            .map_err(|_| anyhow::anyhow!("Database mutex poisoned"))?;
        f(&guard)
    }

    /// Checkpoint WAL cleanly on exit so `./data/app.db` is Syncthing / USB portable safe.
    pub fn checkpoint(&self) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
                .context("Failed to checkpoint SQLite WAL")?;
            Ok(())
        })
    }

    /// Create an atomic SQLite snapshot in `backups_dir` and prune oldest snapshots beyond `max_keep`.
    pub fn create_snapshot(
        &self,
        backups_dir: &Path,
        file_name: &str,
        max_keep: usize,
    ) -> Result<DbSnapshotInfo> {
        std::fs::create_dir_all(backups_dir)
            .with_context(|| format!("Failed to create {}", backups_dir.display()))?;
        let target = backups_dir.join(file_name);
        if target.exists() {
            let _ = std::fs::remove_file(&target);
        }
        let escaped = target.to_string_lossy().replace('\'', "''");
        self.with_conn(|conn| {
            conn.execute_batch(&format!("VACUUM INTO '{escaped}';"))
                .context("SQLite VACUUM INTO snapshot failed")?;
            Ok(())
        })?;

        let mut all = list_db_snapshots_in_dir(backups_dir);
        if all.len() > max_keep {
            for old in all.drain(max_keep..) {
                let _ = std::fs::remove_file(&old.path);
            }
        }

        let meta = std::fs::metadata(&target)?;
        Ok(DbSnapshotInfo {
            file_name: file_name.to_string(),
            path: target.to_string_lossy().to_string(),
            size_bytes: meta.len(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
    }

    pub fn ensure_daily_snapshot(
        &self,
        backups_dir: &Path,
        max_keep: usize,
    ) -> Result<Option<DbSnapshotInfo>> {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let file_name = format!("koosuto-{today}.db");
        if backups_dir.join(&file_name).is_file() {
            return Ok(None);
        }
        let info = self.create_snapshot(backups_dir, &file_name, max_keep)?;
        Ok(Some(info))
    }

    pub fn get_settings(&self) -> Result<AppSettings> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT value_json FROM settings WHERE key = 'app'")?;
            let mut rows = stmt.query([])?;
            if let Some(row) = rows.next()? {
                let raw: String = row.get(0)?;
                // Merge with defaults via serde so newly added settings fields never break old DBs
                let mut default_val = serde_json::to_value(AppSettings::default())?;
                if let Ok(stored_val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    merge_json(&mut default_val, stored_val);
                }
                let settings: AppSettings = serde_json::from_value(default_val)?;
                Ok(settings)
            } else {
                Ok(AppSettings::default())
            }
        })
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let json = serde_json::to_string(settings)?;
        let now = chrono::Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO settings (key, value_json, updated_at)
                VALUES ('app', ?1, ?2)
                ON CONFLICT(key) DO UPDATE SET
                    value_json = excluded.value_json,
                    updated_at = excluded.updated_at
                "#,
                params![json, now],
            )?;
            Ok(())
        })
    }

    pub fn stats(&self) -> Result<DbHealth> {
        self.with_conn(|conn| {
            let schema_version: i64 = conn.query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |r| r.get(0),
            )?;
            let library_count: i64 =
                conn.query_row("SELECT COUNT(*) FROM library_entries", [], |r| r.get(0))?;
            let pending_syncs: i64 =
                conn.query_row("SELECT COUNT(*) FROM sync_queue", [], |r| r.get(0))?;
            Ok(DbHealth {
                schema_version,
                library_count,
                pending_syncs,
            })
        })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbHealth {
    pub schema_version: i64,
    pub library_count: i64,
    pub pending_syncs: i64,
}

fn merge_json(base: &mut serde_json::Value, patch: serde_json::Value) {
    if let (Some(base_obj), Some(patch_obj)) = (base.as_object_mut(), patch.as_object()) {
        for (k, v) in patch_obj {
            if v.is_null() && base_obj.get(k).is_some_and(|existing| !existing.is_null()) {
                continue;
            }
            if let Some(existing) = base_obj.get_mut(k) {
                if existing.is_object() && v.is_object() {
                    merge_json(existing, v.clone());
                    continue;
                }
            }
            base_obj.insert(k.clone(), v.clone());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbSnapshotInfo {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
}

pub fn list_db_snapshots_in_dir(backups_dir: &Path) -> Vec<DbSnapshotInfo> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(backups_dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("db") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta
            .modified()
            .ok()
            .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339())
            .unwrap_or_default();
        out.push(DbSnapshotInfo {
            file_name: entry.file_name().to_string_lossy().to_string(),
            path: p.to_string_lossy().to_string(),
            size_bytes: meta.len(),
            created_at: modified,
        });
    }
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.file_name.cmp(&a.file_name))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_settings_get_badge_defaults_and_save_independent_choices() -> Result<()> {
        let db = Database::open(Path::new(":memory:"))?;
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value_json, updated_at) VALUES ('app', ?1, '2026-01-01')",
                [r#"{"showCountryBadges":false}"#],
            )?;
            Ok(())
        })?;
        let mut settings = db.get_settings()?;
        assert!(!settings.show_country_badges && !settings.show_increment_button);
        assert!(settings.show_adult_badges && settings.show_unread_badges);
        settings.show_adult_badges = false;
        settings.show_increment_button = true;
        db.save_settings(&settings)?;
        let saved = db.get_settings()?;
        assert!(!saved.show_country_badges && !saved.show_adult_badges);
        assert!(saved.show_increment_button && saved.show_unread_badges);
        Ok(())
    }

    #[test]
    fn remove_local_entries_is_atomic_and_retains_files() -> Result<()> {
        let db = Database::open(Path::new(":memory:"))?;
        db.with_conn(|conn| {
            conn.execute_batch(
                "INSERT INTO library_entries (id, title_romaji, local_only, anilist_id, local_updated_at)
                 VALUES (1,'Bound',1,NULL,'now'),(2,'Unbound',1,NULL,'now'),
                        (3,'Tracked',0,123,'now'),(4,'Server',1,NULL,'now'),
                        (5,'Linked',1,456,'now'),(6,'Other',0,NULL,'now');
                 INSERT INTO suwayomi_libraries (scope,categories_json,connected,synced_at)
                 VALUES ('server','[]',1,'now');
                 INSERT INTO suwayomi_items (scope,manga_id,entry_id,category_ids,unread)
                 VALUES ('server',10,4,'[]',0);
                 INSERT INTO source_bindings (library_entry_id,source_id,source_name,manga_id,manga_url,manga_title,bound_at)
                 VALUES (1,'a','Source','1','url','Bound','now');
                 INSERT INTO cache_entries (cache_key,kind,library_entry_id,rel_path,last_accessed_at,created_at)
                 VALUES ('key','cbz',1,'downloads/one.cbz','now','now');"
            )?;
            Ok(())
        })?;
        assert!(db.remove_local_entries(&[]).is_err());
        for invalid in [1, 3, 4, 5, 6, 99] {
            assert!(db.remove_local_entries(&[1, invalid]).is_err());
        }
        db.with_conn(|conn| {
            assert_eq!(conn.query_row("SELECT count(*) FROM library_entries", [], |r| r.get::<_, i64>(0))?, 6);
            assert_eq!(conn.query_row("SELECT count(*) FROM source_bindings", [], |r| r.get::<_, i64>(0))?, 1);
            Ok(())
        })?;
        db.remove_local_entries(&[1, 2])?;
        db.with_conn(|conn| {
            assert_eq!(conn.query_row("SELECT count(*) FROM library_entries WHERE id IN (1,2)", [], |r| r.get::<_, i64>(0))?, 0);
            assert_eq!(conn.query_row("SELECT count(*) FROM library_entries", [], |r| r.get::<_, i64>(0))?, 4);
            assert_eq!(conn.query_row("SELECT count(*) FROM source_bindings", [], |r| r.get::<_, i64>(0))?, 0);
            let path: String = conn.query_row("SELECT rel_path FROM cache_entries WHERE library_entry_id IS NULL", [], |r| r.get(0))?;
            assert_eq!(path, "downloads/one.cbz");
            Ok(())
        })
    }

    #[test]
    fn opens_migrates_saves_settings_and_checkpoints() {
        let dir = std::env::temp_dir().join(format!("koosuto_db_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db_path = dir.join("app.db");
        let _ = std::fs::remove_file(&db_path);

        let db = Database::open(&db_path).expect("open db");
        let health = db.stats().expect("stats");
        assert_eq!(health.schema_version, 9);

        let mut cfg = db.get_settings().expect("default settings");
        assert_eq!(cfg.theme_override, "system");
        assert_eq!(cfg.reader_keybinds.bookmark_page, "b");
        cfg.theme_override = "amoled".to_string();
        cfg.cache_ttl_days = 7;
        cfg.reader_keybinds.bookmark_page = "k".to_string();
        db.save_settings(&cfg).expect("save settings");

        let reloaded = db.get_settings().expect("reloaded settings");
        assert_eq!(reloaded.theme_override, "amoled");
        assert_eq!(reloaded.cache_ttl_days, 7);
        assert_eq!(reloaded.reader_keybinds.bookmark_page, "k");

        db.checkpoint().expect("checkpoint wal");

        // Verify atomic rolling snapshot creation & pruning
        let backups = dir.join("backups");
        let snap = db
            .create_snapshot(&backups, "koosuto-2026-01-01.db", 2)
            .expect("snap 1");
        assert!(snap.size_bytes > 0);
        let _ = db
            .create_snapshot(&backups, "koosuto-2026-01-02.db", 2)
            .expect("snap 2");
        let _ = db
            .create_snapshot(&backups, "koosuto-2026-01-03.db", 2)
            .expect("snap 3");
        let remaining = list_db_snapshots_in_dir(&backups);
        assert_eq!(remaining.len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
