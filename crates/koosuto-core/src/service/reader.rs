use super::KoosutoCore;
use crate::{
    matching::{
        dedupe::deduplicate_chapters,
        normalize::{normalize_and_validate_chapters, NormalizedChapter},
    },
    media::MediaSource,
    providers::{local_cbz::LocalSeriesSummary, SourceProvider},
    reading::{self, ChapterIndex, ContinueReadingItem},
    trackers::suwayomi,
};
use anyhow::Result;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterHistoryState {
    pub chapter_id: String,
    pub page_index: i32,
    pub total_pages: i32,
    pub completed: bool,
    pub read_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageBookmark {
    pub id: i64,
    pub entry_id: Option<i64>,
    pub manga_title: String,
    pub cover_url: Option<String>,
    pub provider_type: String,
    pub source_id: String,
    pub source_name: String,
    pub manga_id: String,
    pub chapter_id: String,
    pub chapter_title: String,
    pub chapter_number: Option<f64>,
    pub page_index: i32,
    pub total_pages: i32,
    pub note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedClipInfo {
    pub path: String,
    pub dir: String,
    pub size_bytes: usize,
}

impl KoosutoCore {
    pub fn get_entry_chapter_history(&self, entry_id: i64) -> Result<Vec<ChapterHistoryState>> {
        self.db.with_conn(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT h.chapter_id, h.page_index, h.total_pages,
                       h.completed OR (h.total_pages > 0 AND h.page_index >= h.total_pages - 1), h.read_at
                FROM chapter_history h JOIN source_bindings b ON b.library_entry_id=h.library_entry_id
                WHERE h.library_entry_id = ?1 AND h.source_id=b.source_id
                "#,
            )?;
            let rows = stmt.query_map(rusqlite::params![entry_id], |r| {
                Ok(ChapterHistoryState {
                    chapter_id: r.get(0)?,
                    page_index: r.get(1)?,
                    total_pages: r.get(2)?,
                    completed: r.get::<_, i32>(3)? != 0,
                    read_at: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub async fn fetch_manga_chapters(
        &self,
        manga_id: String,
        provider_type: Option<String>,
        known_total: Option<i32>,
        preferred_scanlator: Option<String>,
        force_refresh: Option<bool>,
    ) -> Result<Vec<NormalizedChapter>> {
        let refresh = force_refresh.unwrap_or(false) || self.engine.status().await.mode != "remote";
        let scope = suwayomi::scope(&self.db.get_settings()?);
        let raw = match provider_type.as_deref() {
            Some(pt) => {
                self.composite
                    .fetch_chapters_for_provider(pt, &manga_id, refresh)
                    .await?
            }
            None => self.composite.fetch_chapters(&manga_id, refresh).await?,
        };
        let normalized = normalize_and_validate_chapters(&raw, known_total);
        let chapters = deduplicate_chapters(normalized, preferred_scanlator.as_deref());
        if provider_type.as_deref() != Some("local") && manga_id.parse::<i64>().is_ok() {
            let index = ChapterIndex::new(&chapters);
            self.db
                .with_conn(|conn| reading::cache_source(conn, &scope, &manga_id, &index))?;
        }
        Ok(chapters)
    }

    pub async fn fetch_chapter_pages(
        &self,
        provider_type: String,
        chapter_id: String,
        entry_id: Option<i64>,
    ) -> Result<Vec<MediaSource>> {
        if provider_type == "local" {
            return tokio::task::spawn_blocking(move || {
                crate::providers::local_cbz::LocalCbzProvider::list_chapter_pages(
                    std::path::Path::new(&chapter_id),
                )
            })
            .await?;
        }
        let pages = self.suwayomi.fetch_page_urls(&chapter_id).await?;
        Ok(pages
            .into_iter()
            .map(|url| MediaSource::Remote {
                url,
                entry_id,
                chapter_id: Some(chapter_id.clone()),
                thumb_max_width: None,
            })
            .collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_chapter_read_progress(
        &self,
        entry_id: i64,
        source_id: String,
        chapter_id: String,
        chapter_number: Option<f64>,
        chapter_title: String,
        scanlator: Option<String>,
        page_index: i32,
        total_pages: i32,
        completed: bool,
        last_page_url: Option<String>,
    ) -> Result<()> {
        self.record_chapter_read_progress_with_remote(
            entry_id,
            source_id,
            chapter_id,
            chapter_number,
            chapter_title,
            scanlator,
            page_index,
            total_pages,
            completed,
            last_page_url,
            true,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_chapter_read_progress_with_remote(
        &self,
        entry_id: i64,
        source_id: String,
        chapter_id: String,
        chapter_number: Option<f64>,
        chapter_title: String,
        scanlator: Option<String>,
        page_index: i32,
        total_pages: i32,
        completed: bool,
        last_page_url: Option<String>,
        sync_remote: bool,
    ) -> Result<()> {
        let settings = self.db.get_settings()?;
        if settings.incognito_mode {
            return Ok(());
        }

        let now = chrono::Utc::now().to_rfc3339();
        self.db.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO chapter_history (
                    library_entry_id, source_id, chapter_id, chapter_number,
                    chapter_title, scanlator, page_index, total_pages, completed, read_at, last_page_url
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                ON CONFLICT(library_entry_id, source_id, chapter_id) DO UPDATE SET
                    page_index = excluded.page_index,
                    total_pages = excluded.total_pages,
                    completed = MAX(chapter_history.completed, excluded.completed),
                    read_at = excluded.read_at,
                    last_page_url = COALESCE(excluded.last_page_url, chapter_history.last_page_url)
                "#,
                rusqlite::params![
                    entry_id,
                    source_id,
                    chapter_id,
                    chapter_number,
                    chapter_title,
                    scanlator,
                    page_index,
                    total_pages,
                    i32::from(completed),
                    now,
                    last_page_url,
                ],
            )?;
            Ok(())
        })?;

        if completed {
            let _ = self.cache.mark_chapter_read(entry_id, &chapter_id);

            // Moku-inspired automation: optionally delete unpinned downloaded .cbz after finishing a chapter
            if settings.auto_delete_read_downloads {
                if let Some(ch_num) = chapter_number {
                    if let Ok(dls) = self.cache.list_downloaded_cbz() {
                        let entry_title: Option<String> = self.db.with_conn(|conn| {
                            use rusqlite::OptionalExtension;
                            let t: Option<String> = conn
                                .query_row(
                                    "SELECT COALESCE(b.manga_title, e.title_romaji) FROM library_entries e LEFT JOIN source_bindings b ON b.library_entry_id = e.id WHERE e.id = ?1",
                                    rusqlite::params![entry_id],
                                    |r| r.get(0),
                                )
                                .optional()?;
                            Ok(t)
                        })
                        .unwrap_or(None);

                        let ch_str = if (ch_num - ch_num.round()).abs() < 0.01 {
                            format!("{}", ch_num.round() as i64)
                        } else {
                            format!("{ch_num}")
                        };
                        for dl in dls {
                            if dl.pinned {
                                continue;
                            }
                            let series_match = entry_title
                                .as_deref()
                                .map(|t| dl.series_name.to_lowercase().contains(&t.to_lowercase()))
                                .unwrap_or(false);
                            let file_lower = dl.file_name.to_lowercase();
                            if series_match
                                && (file_lower.contains(&format!("ch. {ch_str}"))
                                    || file_lower.contains(&format!("ch.{ch_str}"))
                                    || file_lower.contains(&format!("chapter {ch_str}")))
                            {
                                let _ = self.cache.delete_downloaded_cbz(&dl.path);
                            }
                        }
                    }
                }
            }
        }

        if !sync_remote {
            return Ok(());
        }

        suwayomi::save_page(
            &self.db,
            &self.engine,
            entry_id,
            &source_id,
            &chapter_id,
            page_index,
            completed,
        )
        .await
    }

    pub fn get_continue_reading(&self, limit: Option<usize>) -> Result<Vec<ContinueReadingItem>> {
        let mut items: Vec<_> = reading::library(&self.db)?
            .into_iter()
            .filter_map(|row| row.resume)
            .collect();
        items.sort_by(|a, b| b.read_at.cmp(&a.read_at));
        items.truncate(limit.unwrap_or(6));
        Ok(items)
    }

    pub fn get_reading_history(&self, limit: Option<usize>) -> Result<Vec<ContinueReadingItem>> {
        let scope = suwayomi::scope(&self.db.get_settings()?);
        let max_items = limit.unwrap_or(100) as i64;
        self.db.with_conn(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT
                    h.library_entry_id,
                    e.title_romaji,
                    e.title_english,
                    e.title_native,
                    COALESCE(NULLIF(e.custom_cover_url, ''), e.cover_url),
                    COALESCE(b.provider_type, 'suwayomi'),
                    h.source_id,
                    COALESCE(b.source_name, 'Source'),
                    COALESCE(b.manga_id, ''),
                    h.chapter_id,
                    h.chapter_number,
                    h.chapter_title,
                    h.page_index,
                    h.total_pages,
                    h.completed,
                    h.read_at,
                    h.last_page_url
                FROM chapter_history h
                INNER JOIN library_entries e ON e.id = h.library_entry_id
                LEFT JOIN source_bindings b ON b.library_entry_id = e.id
                WHERE (b.server_scope IS NULL OR b.server_scope=?2)
                  AND (e.suwayomi_only=0 OR EXISTS (SELECT 1 FROM suwayomi_items s
                       WHERE s.scope=?2 AND s.entry_id=e.id AND s.active=1))
                ORDER BY h.read_at DESC
                LIMIT ?1
                "#,
            )?;

            let rows = stmt.query_map(rusqlite::params![max_items, scope], |r| {
                Ok(ContinueReadingItem {
                    next_up: false,
                    entry_id: r.get(0)?,
                    title_romaji: r.get(1)?,
                    title_english: r.get(2)?,
                    title_native: r.get(3)?,
                    cover_url: r.get(4)?,
                    last_page_url: r.get(16).unwrap_or(None),
                    provider_type: r.get(5)?,
                    source_id: r.get(6)?,
                    source_name: r.get(7)?,
                    manga_id: r.get(8)?,
                    chapter_id: r.get(9)?,
                    chapter_number: r.get(10)?,
                    chapter_title: r.get(11)?,
                    page_index: r.get(12)?,
                    total_pages: r.get(13)?,
                    completed: r.get::<_, i32>(14)? != 0,
                    read_at: r.get(15)?,
                })
            })?;

            Ok(rows.filter_map(Result::ok).collect())
        })
    }

    pub fn clear_reading_history(&self) -> Result<()> {
        self.db.with_conn(|conn| {
            conn.execute("DELETE FROM chapter_history", [])?;
            Ok(())
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_page_bookmark(
        &self,
        entry_id: Option<i64>,
        manga_title: String,
        cover_url: Option<String>,
        provider_type: String,
        source_id: String,
        source_name: String,
        manga_id: String,
        chapter_id: String,
        chapter_title: String,
        chapter_number: Option<f64>,
        page_index: i32,
        total_pages: i32,
        note: String,
    ) -> Result<PageBookmark> {
        let now = chrono::Utc::now().to_rfc3339();
        self.db.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO page_bookmarks (
                    library_entry_id, manga_title, cover_url, provider_type,
                    source_id, source_name, manga_id, chapter_id, chapter_title,
                    chapter_number, page_index, total_pages, note, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                ON CONFLICT(library_entry_id, chapter_id, page_index) DO UPDATE SET
                    note = excluded.note,
                    created_at = excluded.created_at
                "#,
                rusqlite::params![
                    entry_id,
                    manga_title,
                    cover_url,
                    provider_type,
                    source_id,
                    source_name,
                    manga_id,
                    chapter_id,
                    chapter_title,
                    chapter_number,
                    page_index,
                    total_pages,
                    note.trim(),
                    now,
                ],
            )?;

            let mut stmt = conn.prepare(
                r#"
                SELECT id, library_entry_id, manga_title, cover_url, provider_type,
                       source_id, source_name, manga_id, chapter_id, chapter_title,
                       chapter_number, page_index, total_pages, note, created_at
                FROM page_bookmarks
                WHERE chapter_id = ?1 AND page_index = ?2
                ORDER BY id DESC LIMIT 1
                "#,
            )?;
            let bm = stmt.query_row(rusqlite::params![chapter_id, page_index], |r| {
                Ok(PageBookmark {
                    id: r.get(0)?,
                    entry_id: r.get(1)?,
                    manga_title: r.get(2)?,
                    cover_url: r.get(3)?,
                    provider_type: r.get(4)?,
                    source_id: r.get(5)?,
                    source_name: r.get(6)?,
                    manga_id: r.get(7)?,
                    chapter_id: r.get(8)?,
                    chapter_title: r.get(9)?,
                    chapter_number: r.get(10)?,
                    page_index: r.get(11)?,
                    total_pages: r.get(12)?,
                    note: r.get(13)?,
                    created_at: r.get(14)?,
                })
            })?;
            Ok(bm)
        })
    }

    pub fn list_page_bookmarks(&self, entry_id: Option<i64>) -> Result<Vec<PageBookmark>> {
        self.db.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, library_entry_id, manga_title, cover_url, provider_type,
                        source_id, source_name, manga_id, chapter_id, chapter_title,
                        chapter_number, page_index, total_pages, note, created_at
                 FROM page_bookmarks
                 WHERE ?1 IS NULL OR library_entry_id = ?1
                 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map([entry_id], |r| {
                Ok(PageBookmark {
                    id: r.get(0)?,
                    entry_id: r.get(1)?,
                    manga_title: r.get(2)?,
                    cover_url: r.get(3)?,
                    provider_type: r.get(4)?,
                    source_id: r.get(5)?,
                    source_name: r.get(6)?,
                    manga_id: r.get(7)?,
                    chapter_id: r.get(8)?,
                    chapter_title: r.get(9)?,
                    chapter_number: r.get(10)?,
                    page_index: r.get(11)?,
                    total_pages: r.get(12)?,
                    note: r.get(13)?,
                    created_at: r.get(14)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn delete_page_bookmark(&self, id: i64) -> Result<()> {
        self.db.with_conn(|conn| {
            conn.execute(
                "DELETE FROM page_bookmarks WHERE id = ?1",
                rusqlite::params![id],
            )?;
            Ok(())
        })
    }

    pub fn get_chapter_resume_page(
        &self,
        entry_id: i64,
        chapter_id: String,
    ) -> Result<Option<i32>> {
        use rusqlite::OptionalExtension;
        self.db.with_conn(|conn| {
            let page: Option<(i32, i32)> = conn
                .query_row(
                    "SELECT h.page_index, h.completed OR (h.total_pages>0 AND h.page_index>=h.total_pages-1)
                     FROM chapter_history h JOIN source_bindings b ON b.library_entry_id=h.library_entry_id
                     WHERE h.library_entry_id=?1 AND h.chapter_id=?2 AND h.source_id=b.source_id",
                    rusqlite::params![entry_id, chapter_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            // If already finished or recorded at page 0, explicitly return Some(0) so the reader
            // starts at the top instead of falling back to a stale remote lastPageRead value.
            Ok(page.map(|(idx, completed)| if completed == 0 { idx.max(0) } else { 0 }))
        })
    }

    pub fn set_entry_reader_mode(&self, entry_id: i64, reader_mode: Option<String>) -> Result<()> {
        self.db.with_conn(|conn| {
            conn.execute(
                "UPDATE library_entries SET reader_mode_override = ?1 WHERE id = ?2",
                rusqlite::params![reader_mode, entry_id],
            )?;
            Ok(())
        })?;
        let _ = self.events.send(crate::events::CoreEvent::LibraryUpdated);
        Ok(())
    }

    pub fn scan_local_library(&self) -> Result<Vec<LocalSeriesSummary>> {
        self.local_cbz.scan_series()
    }

    pub async fn fetch_local_chapters(&self, path: String) -> Result<Vec<NormalizedChapter>> {
        let raw = self.local_cbz.fetch_chapters(&path, false).await?;
        let normalized = normalize_and_validate_chapters(&raw, None);
        Ok(deduplicate_chapters(normalized, None))
    }

    pub fn save_reader_clip(
        &self,
        manga_title: String,
        chapter_label: String,
        page_number: usize,
        bytes: Vec<u8>,
        ext: Option<String>,
    ) -> Result<SavedClipInfo> {
        if bytes.is_empty() {
            anyhow::bail!("Clip image data is empty.");
        }
        let clips_dir = self.paths.root.join("clips");
        std::fs::create_dir_all(&clips_dir)?;

        let sanitize = |s: &str| -> String {
            let cleaned: String = s
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else if c.is_whitespace() {
                        '_'
                    } else {
                        '-'
                    }
                })
                .collect();
            cleaned.trim_matches(['-', '_']).chars().take(48).collect()
        };

        let safe_title = {
            let s = sanitize(&manga_title);
            if s.is_empty() {
                "manga".to_string()
            } else {
                s
            }
        };
        let safe_ch = sanitize(&chapter_label);
        let safe_ext = match ext
            .as_deref()
            .unwrap_or("png")
            .to_ascii_lowercase()
            .as_str()
        {
            "jpg" | "jpeg" => "jpg",
            "webp" => "webp",
            _ => "png",
        };
        let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let filename = format!("{safe_title}_{safe_ch}_p{page_number}_{stamp}.{safe_ext}");
        let out_path = clips_dir.join(filename);
        let size_bytes = bytes.len();
        std::fs::write(&out_path, bytes)?;

        Ok(SavedClipInfo {
            path: out_path.to_string_lossy().to_string(),
            dir: clips_dir.to_string_lossy().to_string(),
            size_bytes,
        })
    }

    pub fn record_reading_heartbeat(&self, active_seconds: i64, pages_turned: i64) -> Result<()> {
        if active_seconds <= 0 && pages_turned <= 0 {
            return Ok(());
        }
        let cfg = self.db.get_settings().unwrap_or_default();
        if cfg.incognito_mode {
            return Ok(());
        }
        let clamped_sec = active_seconds.clamp(0, 300);
        let clamped_pages = pages_turned.clamp(0, 500);
        let date = chrono::Local::now().format("%Y-%m-%d").to_string();
        let now = chrono::Utc::now().to_rfc3339();
        self.db.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO reading_sessions (date, active_seconds, pages_turned, updated_at)
                VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(date) DO UPDATE SET
                    active_seconds = reading_sessions.active_seconds + excluded.active_seconds,
                    pages_turned = reading_sessions.pages_turned + excluded.pages_turned,
                    updated_at = excluded.updated_at
                "#,
                rusqlite::params![date, clamped_sec, clamped_pages, now],
            )?;
            Ok(())
        })
    }
}
