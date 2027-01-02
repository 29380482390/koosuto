use crate::db::Database;
use crate::matching::dedupe::deduplicate_chapters;
use crate::matching::matcher::{self, record_extension_health};
use crate::matching::normalize::{
    max_validated_chapter, normalize_and_validate_chapters, NormalizedChapter,
};
use crate::providers::SourceProvider;
use crate::reading::{cache_source, count_unread, ChapterIndex};
use crate::trackers::{suwayomi, sync_queue};
use anyhow::Result;
use futures_util::future::join_all;
use serde::Serialize;
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BetterSourceHint {
    pub source_id: String,
    pub source_name: String,
    pub source_lang: String,
    pub manga_id: String,
    pub latest_chapter: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateFeedItem {
    pub entry_id: i64,
    pub title: String,
    pub cover_url: Option<String>,
    pub current_progress: i32,
    pub bound_source_name: String,
    pub latest_validated_chapter: Option<f64>,
    pub unread_count: usize,
    pub latest_chapter: Option<NormalizedChapter>,
    pub all_chapters: Vec<NormalizedChapter>,
    pub better_source_hint: Option<BetterSourceHint>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionHealthItem {
    pub source_id: String,
    pub source_name: String,
    pub error_count: i64,
    pub last_error: Option<String>,
    pub last_ok_at: Option<String>,
    pub last_error_at: Option<String>,
}

/// Checks updates for all bound `CURRENT` (Reading) entries in parallel.
/// When `check_better_sources` is true, also checks other installed extensions for genuinely
/// newer, outlier-validated chapters and attaches a non-intrusive hint badge.
pub async fn check_reading_updates<P: SourceProvider + 'static>(
    provider: &P,
    db: &Database,
    check_better_sources: bool,
) -> Result<Vec<UpdateFeedItem>> {
    let entries = sync_queue::list_library_entries(db)?;
    let scope = suwayomi::scope(&db.get_settings()?);
    let reading_bound: Vec<_> = entries
        .into_iter()
        .filter(|e| {
            (e.status == "CURRENT" || e.status == "REPEATING")
                && e.binding
                    .as_ref()
                    .map(|b| matches!(b.provider_type.as_str(), "suwayomi" | "local"))
                    .unwrap_or(false)
        })
        .collect();

    if reading_bound.is_empty() {
        return Ok(Vec::new());
    }

    let sem = Arc::new(Semaphore::new(6));
    let tasks = reading_bound.into_iter().map(|entry| {
        let sem = sem.clone();
        let db = db.clone();
        let scope = &scope;
        async move {
            let _permit = sem.acquire_owned().await.ok()?;
            let binding = entry.binding.clone()?;
            let raw = match tokio::time::timeout(
                std::time::Duration::from_secs(15),
                provider.fetch_chapters(&binding.manga_id, true),
            )
            .await
            {
                Ok(Ok(chs)) => {
                    record_extension_health(&db, &binding.source_id, &binding.source_name, None);
                    chs
                }
                Ok(Err(e)) => {
                    record_extension_health(
                        &db,
                        &binding.source_id,
                        &binding.source_name,
                        Some(&e.to_string()),
                    );
                    return None;
                }
                Err(_) => {
                    record_extension_health(
                        &db,
                        &binding.source_id,
                        &binding.source_name,
                        Some("Update check timed out"),
                    );
                    return None;
                }
            };

            let normalized = normalize_and_validate_chapters(&raw, entry.total_chapters);
            let deduped = deduplicate_chapters(normalized, entry.scanlator_preference.as_deref());
            let latest_val = max_validated_chapter(&deduped);

            let index = ChapterIndex::new(&deduped);
            if binding.provider_type == "suwayomi" {
                db.with_conn(|conn| cache_source(conn, scope, &binding.manga_id, &index))
                    .ok()?;
            }
            let unread_count = count_unread(&db, &entry, &index).ok()?;

            let latest_chapter = deduped.iter().find(|c| !c.is_outlier).cloned();

            let mut better_source_hint = None;
            if check_better_sources && binding.provider_type != "local" {
                if let Ok(cands) =
                    matcher::search_sources_for_entry(provider, &db, &entry, None).await
                {
                    let bound_max = latest_val.unwrap_or(0.0);
                    if let Some(best_other) = cands
                        .into_iter()
                        .filter(|c| {
                            c.source_id != binding.source_id
                                && c.similarity_score >= 0.70
                                && c.latest_chapter
                                    .map(|n| n > bound_max + 0.01)
                                    .unwrap_or(false)
                        })
                        .max_by(|a, b| {
                            a.latest_chapter
                                .unwrap_or(0.0)
                                .partial_cmp(&b.latest_chapter.unwrap_or(0.0))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                    {
                        if let Some(ch_num) = best_other.latest_chapter {
                            better_source_hint = Some(BetterSourceHint {
                                source_id: best_other.source_id,
                                source_name: best_other.source_name,
                                source_lang: best_other.source_lang,
                                manga_id: best_other.manga_id,
                                latest_chapter: ch_num,
                            });
                        }
                    }
                }
            }

            Some(UpdateFeedItem {
                entry_id: entry.id,
                title: entry.title_english.unwrap_or(entry.title_romaji),
                cover_url: entry.cover_url,
                current_progress: entry.progress,
                bound_source_name: binding.source_name,
                latest_validated_chapter: latest_val,
                unread_count,
                latest_chapter,
                all_chapters: deduped,
                better_source_hint,
            })
        }
    });

    let mut feed: Vec<UpdateFeedItem> = join_all(tasks).await.into_iter().flatten().collect();
    // Show entries with unread chapters or better-source hints first, ordered by most recent upload
    feed.sort_by(|a, b| {
        (b.unread_count > 0)
            .cmp(&(a.unread_count > 0))
            .then_with(|| {
                b.better_source_hint
                    .is_some()
                    .cmp(&a.better_source_hint.is_some())
            })
            .then_with(|| {
                let da = a
                    .latest_chapter
                    .as_ref()
                    .and_then(|c| c.upload_date)
                    .unwrap_or(0);
                let db = b
                    .latest_chapter
                    .as_ref()
                    .and_then(|c| c.upload_date)
                    .unwrap_or(0);
                db.cmp(&da)
            })
    });

    Ok(feed)
}

pub fn list_extension_health(db: &Database) -> Result<Vec<ExtensionHealthItem>> {
    db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            r#"
            SELECT source_id, source_name, error_count, last_error, last_ok_at, last_error_at
            FROM extension_health
            ORDER BY error_count DESC, source_name ASC
            "#,
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ExtensionHealthItem {
                source_id: r.get(0)?,
                source_name: r.get(1)?,
                error_count: r.get(2)?,
                last_error: r.get(3)?,
                last_ok_at: r.get(4)?,
                last_error_at: r.get(5)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    })
}
