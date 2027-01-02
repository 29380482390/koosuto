//! Resolve available chapters against current tracker progress and exact local history.
//! Cache source facts only: a manual progress edit must take effect without a network pull.
use crate::db::Database;
use crate::matching::dedupe::deduplicate_chapters;
use crate::matching::normalize::{
    max_validated_chapter, normalize_and_validate_chapters, NormalizedChapter,
};
use crate::providers::{local_cbz::LocalCbzProvider, RemoteChapter};
use crate::trackers::{sync_queue, LibraryEntry};
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Serialize, Deserialize)]
struct Candidate {
    number: Option<f64>,
    ids: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    title: String,
}

#[derive(Serialize, Deserialize)]
pub struct ChapterIndex {
    latest: Option<f64>,
    candidates: Vec<Candidate>,
}

impl ChapterIndex {
    pub fn from_source(raw: &[RemoteChapter], total: Option<i32>) -> Self {
        Self::new(&deduplicate_chapters(
            normalize_and_validate_chapters(raw, total),
            None,
        ))
    }

    pub fn new(chapters: &[NormalizedChapter]) -> Self {
        let latest = max_validated_chapter(chapters);
        let mut candidates = Vec::new();
        for ch in chapters {
            if ch.is_outlier || ch.is_read || ch.alternatives.iter().any(|a| a.is_read) {
                continue;
            }
            let ids = std::iter::once(ch)
                .chain(&ch.alternatives)
                .map(|a| a.id.clone())
                .collect();
            candidates.push(Candidate {
                number: ch.chapter_number,
                ids,
                title: if ch.chapter_number.is_none() {
                    ch.raw_name.clone()
                } else {
                    String::new()
                },
            });
        }
        Self { latest, candidates }
    }

    fn unread<'a>(&'a self, progress: i32, history: &History) -> Vec<&'a Candidate> {
        self.candidates
            .iter()
            .filter(|ch| {
                ch.number.is_none_or(|n| n > f64::from(progress))
                    && !ch.ids.iter().any(|id| history.finished.contains(id))
            })
            .collect()
    }
}

pub fn cache_source(
    conn: &Connection,
    scope: &str,
    manga: &str,
    index: &ChapterIndex,
) -> Result<()> {
    conn.execute(
        "UPDATE source_bindings SET chapter_index=?1 WHERE provider_type='suwayomi'
         AND manga_id=?2 AND (server_scope IS NULL OR server_scope=?3)",
        params![serde_json::to_string(index)?, manga, scope],
    )?;
    Ok(())
}

struct Position {
    id: String,
    number: Option<f64>,
    title: String,
    page: i32,
    pages: i32,
    read_at: String,
    last_page_url: Option<String>,
}

#[derive(Default)]
struct History {
    last: Option<Position>,
    finished: HashSet<String>,
}

fn history(conn: &Connection, entry: i64, source: &str) -> Result<History> {
    let mut stmt = conn.prepare_cached(
        "SELECT chapter_id, chapter_number, chapter_title, page_index, total_pages, completed,
                read_at, last_page_url FROM chapter_history
         WHERE library_entry_id=?1 AND source_id=?2 ORDER BY read_at DESC, id DESC",
    )?;
    let mut rows = stmt.query(params![entry, source])?;
    let mut h = History::default();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let page: i32 = row.get(3)?;
        let pages: i32 = row.get(4)?;
        if row.get::<_, bool>(5)? || (pages > 0 && page >= pages - 1) {
            h.finished.insert(id.clone());
        }
        if h.last.is_none() {
            h.last = Some(Position {
                id,
                number: row.get(1)?,
                title: row.get(2)?,
                page,
                pages,
                read_at: row.get(6)?,
                last_page_url: row.get(7)?,
            });
        }
    }
    Ok(h)
}

pub fn count_unread(db: &Database, entry: &LibraryEntry, index: &ChapterIndex) -> Result<usize> {
    let Some(binding) = &entry.binding else {
        return Ok(0);
    };
    db.with_conn(|conn| {
        let h = history(conn, entry.id, &binding.source_id)?;
        Ok(index.unread(entry.progress, &h).len())
    })
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRow {
    #[serde(flatten)]
    pub entry: LibraryEntry,
    pub unread_count: Option<usize>,
    pub latest_available: Option<f64>,
    pub resume: Option<ContinueReadingItem>,
}

fn resolve(entry: LibraryEntry, index: Option<ChapterIndex>, history: History) -> LibraryRow {
    let latest_available = index.as_ref().and_then(|i| i.latest);
    let unread = index.as_ref().map(|i| i.unread(entry.progress, &history));
    let server = entry.suwayomi.as_ref().filter(|_| {
        entry
            .binding
            .as_ref()
            .is_some_and(|b| b.provider_type == "suwayomi")
    });
    // Older databases have only the raw upload count until the first successful
    // pull. A positive aggregate cannot establish that the tracker has chapters left.
    let unread_count = unread.as_ref().map(Vec::len).or_else(|| {
        server.and_then(|s| {
            if s.unread == 0
                || entry
                    .total_chapters
                    .is_some_and(|t| t > 0 && entry.progress >= t)
            {
                Some(0)
            } else {
                None
            }
        })
    });
    let resume = (|| {
        let binding = entry.binding.as_ref()?;
        let last = history.last?;
        if unread_count == Some(0) {
            return None;
        }
        let partial = !history.finished.contains(&last.id)
            && last
                .number
                .is_none_or(|n| n <= 0.0 || n > f64::from(entry.progress))
            && unread
                .as_ref()
                .is_none_or(|chs| chs.iter().any(|c| c.ids.contains(&last.id)));
        // A completed position is useful only if we can name a real next chapter.
        let target = if partial {
            last
        } else {
            let ch = unread.as_ref()?.iter().min_by(|a, b| {
                a.number
                    .unwrap_or(f64::INFINITY)
                    .total_cmp(&b.number.unwrap_or(f64::INFINITY))
            })?;
            Position {
                id: ch.ids.first()?.clone(),
                number: ch.number,
                title: ch.title.clone(),
                page: 0,
                pages: 0,
                read_at: last.read_at,
                last_page_url: None,
            }
        };
        Some(ContinueReadingItem {
            entry_id: entry.id,
            title_romaji: entry.title_romaji.clone(),
            title_english: entry.title_english.clone(),
            title_native: entry.title_native.clone(),
            cover_url: entry.cover_url.clone(),
            provider_type: binding.provider_type.clone(),
            source_id: binding.source_id.clone(),
            source_name: binding.source_name.clone(),
            manga_id: binding.manga_id.clone(),
            chapter_id: target.id,
            chapter_number: target.number,
            chapter_title: target.title,
            page_index: target.page.max(0),
            total_pages: target.pages,
            last_page_url: target.last_page_url,
            read_at: target.read_at,
            completed: false,
            next_up: !partial,
        })
    })();
    LibraryRow {
        entry,
        unread_count,
        latest_available,
        resume,
    }
}

fn all_history(conn: &Connection) -> Result<HashMap<(i64, String), History>> {
    let mut stmt = conn.prepare_cached(
        "SELECT library_entry_id, source_id, chapter_id, chapter_number, chapter_title,
                page_index, total_pages, completed, read_at, last_page_url
         FROM chapter_history
         ORDER BY read_at DESC, id DESC",
    )?;
    let mut rows = stmt.query([])?;
    let mut map: HashMap<(i64, String), History> = HashMap::new();
    while let Some(row) = rows.next()? {
        let entry_id: i64 = row.get(0)?;
        let source_id: String = row.get(1)?;
        let id: String = row.get(2)?;
        let page: i32 = row.get(5)?;
        let pages: i32 = row.get(6)?;
        let completed = row.get::<_, bool>(7)? || (pages > 0 && page >= pages - 1);
        let h = map.entry((entry_id, source_id)).or_default();
        if completed {
            h.finished.insert(id.clone());
        }
        if h.last.is_none() {
            h.last = Some(Position {
                id,
                number: row.get(3)?,
                title: row.get(4)?,
                page,
                pages,
                read_at: row.get(8)?,
                last_page_url: row.get(9)?,
            });
        }
    }
    Ok(map)
}

pub fn library(db: &Database) -> Result<Vec<LibraryRow>> {
    // Load entries + chapter_index + all reading history in 2 bulk SQL queries instead of 1 + 2N.
    let entries = sync_queue::list_library_entries_with_chapter_index(db)?;
    let mut histories = db.with_conn(all_history)?;
    let mut out = Vec::with_capacity(entries.len());
    for (entry, cached) in entries {
        let Some(binding) = &entry.binding else {
            out.push(resolve(entry, None, History::default()));
            continue;
        };
        let history = histories
            .remove(&(entry.id, binding.source_id.clone()))
            .unwrap_or_default();
        let index = if binding.provider_type == "local" {
            let raw =
                LocalCbzProvider::chapter_index(Path::new(&binding.manga_id)).unwrap_or_default();
            Some(ChapterIndex::from_source(&raw, entry.total_chapters))
        } else {
            cached.and_then(|s| serde_json::from_str(&s).ok())
        };
        out.push(resolve(entry, index, history));
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinueReadingItem {
    pub next_up: bool,
    pub entry_id: i64,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub cover_url: Option<String>,
    pub last_page_url: Option<String>,
    pub provider_type: String,
    pub source_id: String,
    pub source_name: String,
    pub manga_id: String,
    pub chapter_id: String,
    pub chapter_number: Option<f64>,
    pub chapter_title: String,
    pub page_index: i32,
    pub total_pages: i32,
    pub completed: bool,
    pub read_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::matcher::bind_source;
    use crate::providers::local_cbz::LOCAL_SOURCE_ID;
    use crate::trackers::SourceBindingInfo;
    use std::fs;

    #[test]
    fn local_progress_follows_files_and_exact_history_without_a_tracker() -> Result<()> {
        let db = Database::open(Path::new(":memory:"))?;
        let root = std::env::temp_dir().join(format!("koosuto-reading-{}", std::process::id()));
        fs::create_dir_all(&root)?;
        let first = root.join("Ch. 1.cbz");
        fs::write(&first, [])?;
        let id = sync_queue::create_local_entry(&db, "Local", None, false)?;
        let binding = SourceBindingInfo {
            provider_type: "local".into(),
            source_id: LOCAL_SOURCE_ID.into(),
            manga_id: root.to_string_lossy().into(),
            manga_url: String::new(),
            manga_title: "Local".into(),
            source_name: "Folder".into(),
            bound_at: String::new(),
        };
        bind_source(&db, id, &binding)?;
        let row = || -> Result<LibraryRow> { Ok(library(&db)?.remove(0)) };
        assert_eq!(row()?.unread_count, Some(1));
        assert!(row()?.resume.is_none());
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO chapter_history(library_entry_id,source_id,chapter_id,chapter_number,
                     chapter_title,page_index,total_pages,completed,read_at)
                 VALUES(?1,?2,?3,1,'One',3,10,0,'2026-01-01')",
                params![id, LOCAL_SOURCE_ID, first.to_string_lossy()],
            )?;
            Ok(())
        })?;
        assert_eq!(row()?.resume.unwrap().page_index, 3);
        db.with_conn(|conn| {
            conn.execute("UPDATE chapter_history SET page_index=9", [])?;
            Ok(())
        })?;
        assert!(row()?.resume.is_none());
        assert_eq!(row()?.unread_count, Some(0));
        let extra = root.join("Ch. 1.5.cbz");
        fs::write(&extra, [])?;
        fs::write(root.join("Ch. 3.cbz"), [])?;
        let updated = row()?;
        assert_eq!(updated.unread_count, Some(2));
        let next = updated.resume.unwrap();
        assert!(next.next_up && !next.completed);
        assert_eq!(next.chapter_number, Some(1.5));
        db.with_conn(|conn| {
            conn.execute("UPDATE library_entries SET progress=3", [])?;
            Ok(())
        })?;
        assert_eq!(row()?.unread_count, Some(0));
        assert!(row()?.resume.is_none());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
