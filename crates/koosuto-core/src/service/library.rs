use super::KoosutoCore;
use crate::{
    events::CoreEvent,
    matching::matcher,
    providers::{composite::CompositeProvider, RemoteManga},
    reading,
    trackers::{
        sync_queue, AniListSearchHit, SourceBindingInfo, SyncOutcome, TrackerProgressMutation,
        TrackerProvider,
    },
};
use anyhow::Result;

impl KoosutoCore {
    pub fn get_library_entries(&self) -> Result<Vec<reading::LibraryRow>> {
        reading::library(&self.db)
    }

    pub async fn update_entry_progress(
        &self,
        entry_id: i64,
        progress: i32,
        status: Option<String>,
    ) -> Result<SyncOutcome> {
        let settings = self.db.get_settings()?;
        let outcome = sync_queue::update_entry_progress(
            &self.db,
            &self.anilist,
            &settings,
            entry_id,
            progress,
            status,
            Some(&self.engine),
        )
        .await?;

        // Non-blocking mirror to linked secondary trackers (MAL / MangaUpdates), honoring privacy flags
        let is_private = self
            .db
            .with_conn(|c| {
                let p: i32 = c
                    .query_row(
                        "SELECT private_mode FROM library_entries WHERE id = ?1",
                        rusqlite::params![entry_id],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                Ok(p != 0)
            })
            .unwrap_or(true);
        let mirror_db = self.db.clone();
        let mirror_status = outcome.applied_status.clone();
        let mirror_prog = outcome.applied_progress;
        let incog = settings.incognito_mode;
        tokio::spawn(async move {
            let _ = crate::trackers::secondary::mirror_progress(
                &mirror_db,
                entry_id,
                mirror_prog,
                &mirror_status,
                incog,
                is_private,
            )
            .await;
        });

        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(outcome)
    }

    pub fn set_entry_private_mode(&self, entry_id: i64, private_mode: bool) -> Result<()> {
        sync_queue::set_entry_private_mode(&self.db, entry_id, private_mode)?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(())
    }

    pub fn set_entry_pinned(&self, entry_id: i64, pinned: bool) -> Result<()> {
        sync_queue::set_entry_pinned(&self.db, entry_id, pinned)?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(())
    }

    pub fn set_entry_upscale_mode(&self, entry_id: i64, upscale_mode: String) -> Result<String> {
        let mode = sync_queue::set_entry_upscale_mode(&self.db, entry_id, &upscale_mode)?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(mode)
    }

    pub fn set_entry_custom_cover(&self, entry_id: i64, cover_url: Option<String>) -> Result<()> {
        sync_queue::set_entry_custom_cover(&self.db, entry_id, cover_url.as_deref())?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn add_anilist_manga_to_library(
        &self,
        anilist_id: i64,
        title_romaji: String,
        title_english: Option<String>,
        cover_url: Option<String>,
        chapters: Option<i32>,
        is_adult: bool,
        initial_status: String,
    ) -> Result<i64> {
        let settings = self.db.get_settings()?;
        let now = chrono::Utc::now().to_rfc3339();
        let default_private = settings.auto_private_nsfw && is_adult;

        let entry_id = self.db.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO library_entries (
                    anilist_id, local_only, title_romaji, title_english,
                    cover_url, status, progress, total_chapters, is_adult,
                    private_mode, local_updated_at
                ) VALUES (?1, 0, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?9)
                ON CONFLICT(anilist_id) DO UPDATE SET
                    status = excluded.status,
                    local_updated_at = excluded.local_updated_at
                "#,
                rusqlite::params![
                    anilist_id,
                    title_romaji,
                    title_english,
                    cover_url,
                    initial_status,
                    chapters,
                    i32::from(is_adult),
                    i32::from(default_private),
                    now,
                ],
            )?;
            let id: i64 = conn.query_row(
                "SELECT id FROM library_entries WHERE anilist_id = ?1",
                rusqlite::params![anilist_id],
                |r| r.get(0),
            )?;
            Ok(id)
        })?;

        if !settings.incognito_mode && !default_private {
            if let Ok(Some((token, _))) = sync_queue::get_token_and_viewer(&self.db) {
                let _ = self
                    .anilist
                    .save_progress(
                        &token,
                        &TrackerProgressMutation {
                            media_id: anilist_id,
                            status: Some(initial_status),
                            progress: 0,
                            score: None,
                            started_at: None,
                            completed_at: None,
                        },
                    )
                    .await;
            }
        }

        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(entry_id)
    }

    pub async fn update_entry_metadata(
        &self,
        entry_id: i64,
        status: Option<String>,
        score: Option<f64>,
    ) -> Result<SyncOutcome> {
        let settings = self.db.get_settings()?;
        let outcome = sync_queue::update_entry_metadata(
            &self.db,
            &self.anilist,
            &settings,
            entry_id,
            status,
            score,
            Some(&self.engine),
        )
        .await?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(outcome)
    }

    pub fn add_local_library_entry(
        &self,
        title: String,
        cover_url: Option<String>,
        is_adult: bool,
    ) -> Result<i64> {
        let id = sync_queue::create_local_entry(&self.db, &title, cover_url.as_deref(), is_adult)?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(id)
    }

    pub async fn add_remote_manga_to_library(
        &self,
        remote_manga: RemoteManga,
        source_name: String,
        anilist_hit: Option<AniListSearchHit>,
        initial_status: String,
    ) -> Result<i64> {
        let settings = self.db.get_settings()?;
        let now = chrono::Utc::now().to_rfc3339();

        let entry_id = if let Some(hit) = anilist_hit {
            let default_private = settings.auto_private_nsfw && hit.is_adult;
            let synonyms_json =
                serde_json::to_string(&hit.synonyms).unwrap_or_else(|_| "[]".to_string());

            // Add to AniList remotely if signed in & not private/incognito
            if !default_private && !settings.incognito_mode {
                if let Ok(Some((token, _))) = sync_queue::get_token_and_viewer(&self.db) {
                    let _ = self
                        .anilist
                        .save_progress(
                            &token,
                            &TrackerProgressMutation {
                                media_id: hit.anilist_id,
                                status: Some(initial_status.clone()),
                                progress: 0,
                                score: None,
                                started_at: None,
                                completed_at: None,
                            },
                        )
                        .await;
                }
            }

            self.db.with_conn(|conn| {
                conn.execute(
                    r#"
                    INSERT INTO library_entries (
                        anilist_id, local_only, title_romaji, title_english, title_native,
                        synonyms_json, cover_url, status, progress, total_chapters,
                        country_of_origin, is_adult, private_mode, local_updated_at
                    ) VALUES (
                        ?1, 0, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10, ?11, ?12
                    )
                    ON CONFLICT(anilist_id) DO UPDATE SET
                        status = excluded.status,
                        local_updated_at = excluded.local_updated_at
                    "#,
                    rusqlite::params![
                        hit.anilist_id,
                        hit.title_romaji,
                        hit.title_english,
                        hit.title_native,
                        synonyms_json,
                        hit.cover_url.or_else(|| remote_manga.thumbnail_url.clone()),
                        initial_status,
                        hit.chapters,
                        hit.country_of_origin,
                        i32::from(hit.is_adult),
                        i32::from(default_private),
                        now,
                    ],
                )?;
                let id: i64 = conn.query_row(
                    "SELECT id FROM library_entries WHERE anilist_id = ?1",
                    rusqlite::params![hit.anilist_id],
                    |r| r.get(0),
                )?;
                Ok(id)
            })?
        } else {
            sync_queue::create_local_entry(
                &self.db,
                &remote_manga.title,
                remote_manga.thumbnail_url.as_deref(),
                false,
            )?
        };

        let provider_type = CompositeProvider::provider_type_for_source(&remote_manga.source_id);
        let binding = SourceBindingInfo {
            provider_type: provider_type.to_string(),
            source_id: remote_manga.source_id,
            source_name,
            manga_id: remote_manga.id,
            manga_url: remote_manga.url,
            manga_title: remote_manga.title,
            bound_at: now,
        };
        matcher::bind_source(&self.db, entry_id, &binding)?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(entry_id)
    }

    pub async fn batch_update_library_entries(
        &self,
        entry_ids: Vec<i64>,
        status: Option<String>,
        pinned: Option<bool>,
        private_mode: Option<bool>,
    ) -> Result<usize> {
        let settings = self.db.get_settings()?;
        let mut updated = 0usize;
        for id in entry_ids {
            if let Some(p) = pinned {
                let _ = sync_queue::set_entry_pinned(&self.db, id, p);
            }
            if let Some(priv_flag) = private_mode {
                let _ = sync_queue::set_entry_private_mode(&self.db, id, priv_flag);
            }
            if let Some(ref st) = status {
                let _ = sync_queue::update_entry_metadata(
                    &self.db,
                    &self.anilist,
                    &settings,
                    id,
                    Some(st.clone()),
                    None,
                    Some(&self.engine),
                )
                .await;
            }
            updated += 1;
        }
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(updated)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn match_local_series_to_anilist(
        &self,
        local_path: String,
        series_title: String,
        anilist_id: i64,
        title_romaji: String,
        title_english: Option<String>,
        cover_url: Option<String>,
        chapters: Option<i32>,
        country_of_origin: Option<String>,
        is_adult: bool,
    ) -> Result<i64> {
        use rusqlite::OptionalExtension;
        let now = chrono::Utc::now().to_rfc3339();
        let cfg = self.db.get_settings().unwrap_or_default();
        let private_flag = if is_adult && cfg.auto_private_nsfw {
            1
        } else {
            0
        };

        let entry_id = self.db.with_conn(|conn| {
            let existing: Option<i64> = conn
                .query_row(
                    "SELECT id FROM library_entries WHERE anilist_id = ?1",
                    rusqlite::params![anilist_id],
                    |r| r.get(0),
                )
                .optional()?;

            let id = if let Some(eid) = existing {
                conn.execute(
                    r#"
                    UPDATE library_entries
                    SET title_romaji = ?2,
                        title_english = COALESCE(?3, title_english),
                        cover_url = COALESCE(?4, cover_url),
                        total_chapters = COALESCE(?5, total_chapters),
                        country_of_origin = COALESCE(?6, country_of_origin),
                        local_updated_at = ?7
                    WHERE id = ?1
                    "#,
                    rusqlite::params![
                        eid,
                        title_romaji,
                        title_english,
                        cover_url,
                        chapters,
                        country_of_origin,
                        now
                    ],
                )?;
                eid
            } else {
                conn.execute(
                    r#"
                    INSERT INTO library_entries
                        (anilist_id, local_only, title_romaji, title_english, cover_url, status, progress, total_chapters, country_of_origin, is_adult, private_mode, local_updated_at)
                    VALUES (?1, 0, ?2, ?3, ?4, 'CURRENT', 0, ?5, ?6, ?7, ?8, ?9)
                    "#,
                    rusqlite::params![
                        anilist_id,
                        title_romaji,
                        title_english,
                        cover_url,
                        chapters,
                        country_of_origin,
                        if is_adult { 1 } else { 0 },
                        private_flag,
                        now
                    ],
                )?;
                conn.last_insert_rowid()
            };

            conn.execute(
                r#"
                INSERT INTO source_bindings
                    (library_entry_id, provider_type, source_id, source_name, manga_id, manga_url, manga_title, bound_at)
                VALUES (?1, 'local', 'koosuto-local', 'Local CBZ', ?2, ?2, ?3, ?4)
                ON CONFLICT(library_entry_id) DO UPDATE SET
                    provider_type = 'local',
                    server_scope = NULL,
                    chapter_index = NULL,
                    source_id = 'koosuto-local',
                    source_name = 'Local CBZ',
                    manga_id = excluded.manga_id,
                    manga_url = excluded.manga_url,
                    manga_title = excluded.manga_title,
                    bound_at = excluded.bound_at
                "#,
                rusqlite::params![id, local_path, series_title, now],
            )?;
            Ok(id)
        })?;

        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(entry_id)
    }
}
