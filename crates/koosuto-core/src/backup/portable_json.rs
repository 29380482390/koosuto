use crate::backup::tachibk::BackupImportReport;
use crate::db::{AppSettings, Database};
use crate::matching::matcher;
use crate::trackers::sync_queue;
use crate::trackers::LibraryEntry;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KoosutoPortableBackup {
    pub schema_version: u32,
    pub exported_at: String,
    pub settings: AppSettings,
    pub entries: Vec<LibraryEntry>,
}

pub fn export_portable_json(db: &Database) -> Result<String> {
    let settings = db.get_settings()?;
    let entries = sync_queue::list_library_entries(db)?;
    let backup = KoosutoPortableBackup {
        schema_version: 1,
        exported_at: chrono::Utc::now().to_rfc3339(),
        settings,
        entries,
    };
    Ok(serde_json::to_string_pretty(&backup)?)
}

pub fn import_portable_json(db: &Database, json_text: &str) -> Result<BackupImportReport> {
    let backup: KoosutoPortableBackup = serde_json::from_str(json_text)?;
    let total_found = backup.entries.len();
    let mut imported = 0usize;
    let mut updated = 0usize;
    let mut anilist_linked = 0usize;
    let now = chrono::Utc::now().to_rfc3339();

    for entry in &backup.entries {
        let synonyms_json = serde_json::to_string(&entry.synonyms)?;
        let custom_lists_json = serde_json::to_string(&entry.custom_lists)?;

        let entry_id: i64 = db.with_conn(|conn| {
            let existing: Option<i64> = if let Some(al_id) = entry.anilist_id {
                anilist_linked += 1;
                conn.query_row(
                    "SELECT id FROM library_entries WHERE anilist_id = ?1",
                    params![al_id],
                    |r| r.get(0),
                )
                .optional()?
            } else {
                conn.query_row(
                    "SELECT id FROM library_entries WHERE local_only = 1 AND LOWER(title_romaji) = LOWER(?1)",
                    params![entry.title_romaji],
                    |r| r.get(0),
                )
                .optional()?
            };

            if let Some(id) = existing {
                conn.execute(
                    r#"
                    UPDATE library_entries SET
                        progress = MAX(progress, ?1),
                        private_mode = ?2,
                        reader_mode_override = COALESCE(?3, reader_mode_override),
                        scanlator_preference = COALESCE(?4, scanlator_preference),
                        upscale_mode = CASE WHEN ?5 != '' THEN ?5 ELSE upscale_mode END,
                        local_updated_at = ?6
                    WHERE id = ?7
                    "#,
                    params![
                        entry.progress,
                        i32::from(entry.private_mode),
                        entry.reader_mode_override,
                        entry.scanlator_preference,
                        entry.upscale_mode,
                        now,
                        id,
                    ],
                )?;
                updated += 1;
                Ok(id)
            } else {
                conn.execute(
                    r#"
                    INSERT INTO library_entries (
                        anilist_id, local_only, title_romaji, title_english, title_native,
                        synonyms_json, cover_url, status, progress, total_chapters, score,
                        country_of_origin, is_adult, private_mode, custom_lists_json,
                        reader_mode_override, scanlator_preference, upscale_mode, anilist_updated_at, local_updated_at
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20
                    )
                    "#,
                    params![
                        entry.anilist_id,
                        i32::from(entry.local_only),
                        entry.title_romaji,
                        entry.title_english,
                        entry.title_native,
                        synonyms_json,
                        entry.cover_url,
                        entry.status,
                        entry.progress,
                        entry.total_chapters,
                        entry.score,
                        entry.country_of_origin,
                        i32::from(entry.is_adult),
                        i32::from(entry.private_mode),
                        custom_lists_json,
                        entry.reader_mode_override,
                        entry.scanlator_preference,
                        crate::image_ops::normalize_upscale_mode(&entry.upscale_mode),
                        entry.anilist_updated_at,
                        now,
                    ],
                )?;
                imported += 1;
                Ok(conn.last_insert_rowid())
            }
        })?;

        if let Some(binding) = &entry.binding {
            matcher::bind_source(db, entry_id, binding)?;
        }
    }

    Ok(BackupImportReport {
        total_found,
        imported,
        updated,
        anilist_linked,
    })
}
