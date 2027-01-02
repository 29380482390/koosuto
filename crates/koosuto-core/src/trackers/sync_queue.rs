use crate::db::{AppSettings, Database};
use crate::trackers::{
    FuzzyDate, LibraryEntry, QueueFlushReport, SourceBindingInfo, SyncOutcome, TrackerAccount,
    TrackerProgressMutation, TrackerProvider,
};
use anyhow::{bail, Context, Result};
use chrono::Datelike;
use rusqlite::{params, OptionalExtension};
use std::collections::HashSet;

pub fn save_account(db: &Database, token: &str, account: &TrackerAccount) -> Result<()> {
    db.with_conn(|conn| {
        conn.execute(
            r#"
            INSERT INTO anilist_account (id, access_token, viewer_id, username, avatar_url, updated_at)
            VALUES (1, ?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(id) DO UPDATE SET
                access_token = excluded.access_token,
                viewer_id = excluded.viewer_id,
                username = excluded.username,
                avatar_url = excluded.avatar_url,
                updated_at = excluded.updated_at
            "#,
            params![
                token.trim(),
                account.viewer_id,
                account.username,
                account.avatar_url,
                account.updated_at
            ],
        )?;
        Ok(())
    })
}

pub fn get_account(db: &Database) -> Result<Option<TrackerAccount>> {
    db.with_conn(|conn| {
        let row = conn
            .query_row(
                "SELECT viewer_id, username, avatar_url, updated_at FROM anilist_account WHERE id = 1",
                [],
                |r| {
                    Ok(TrackerAccount {
                        viewer_id: r.get(0)?,
                        username: r.get(1)?,
                        avatar_url: r.get(2)?,
                        updated_at: r.get(3)?,
                        source: "direct".to_string(),
                    })
                },
            )
            .optional()?;
        Ok(row)
    })
}

pub fn get_token_and_viewer(db: &Database) -> Result<Option<(String, i64)>> {
    db.with_conn(|conn| {
        let row = conn
            .query_row(
                "SELECT access_token, viewer_id FROM anilist_account WHERE id = 1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        Ok(row)
    })
}

pub fn clear_account(db: &Database) -> Result<()> {
    db.with_conn(|conn| {
        conn.execute("DELETE FROM anilist_account WHERE id = 1", [])?;
        Ok(())
    })
}

/// Pulls the user's AniList manga lists and merges them cleanly into SQLite.
/// Preserves local-only entries, source bindings, private flags, and reconciles queued local progress via `max(local, remote)`.
pub async fn pull_anilist_library<T: TrackerProvider>(
    db: &Database,
    tracker: &T,
    settings: &AppSettings,
) -> Result<usize> {
    let Some((token, viewer_id)) = get_token_and_viewer(db)? else {
        bail!("AniList account is not connected yet.");
    };

    let remote_entries = tracker.fetch_manga_lists(&token, viewer_id).await?;
    let count = remote_entries.len();
    let now = chrono::Utc::now().to_rfc3339();
    let scope = super::suwayomi::scope(settings);

    db.with_conn(|conn| {
        let mut pending_ids: HashSet<i64> = HashSet::new();
        {
            let mut stmt = conn.prepare("SELECT DISTINCT anilist_id FROM sync_queue")?;
            let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
            for id in rows.flatten() {
                pending_ids.insert(id);
            }
        }

        let tx = conn.unchecked_transaction()?;
        for entry in &remote_entries {
            let synonyms_json = serde_json::to_string(&entry.synonyms)?;
            let custom_lists_json = serde_json::to_string(&entry.custom_lists)?;
            // Adopt an imported edition on first direct AniList sync instead of
            // creating a second card and losing its binding and reading history.
            tx.execute(
                "UPDATE OR IGNORE library_entries SET anilist_id=?1, suwayomi_only=0, local_only=0
                 WHERE anilist_id IS NULL AND id=(
                    SELECT entry_id FROM suwayomi_items WHERE scope=?2 AND active=1
                    AND anilist_id=?1 ORDER BY entry_id LIMIT 1)",
                params![entry.anilist_id, scope],
            )?;

            let existing: Option<(i64, i32, i32)> = tx
                .query_row(
                    "SELECT id, progress, private_mode FROM library_entries WHERE anilist_id = ?1",
                    params![entry.anilist_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;

            if let Some((_id, local_progress, _private_mode)) = existing {
                // If we have unsynced offline progress locally, reconcile via max(local, remote)
                let merged_progress = if pending_ids.contains(&entry.anilist_id) {
                    local_progress.max(entry.progress)
                } else {
                    entry.progress
                };

                tx.execute(
                    r#"
                    UPDATE library_entries SET
                        title_romaji = ?1,
                        title_english = ?2,
                        title_native = ?3,
                        synonyms_json = ?4,
                        cover_url = ?5,
                        status = ?6,
                        progress = ?7,
                        total_chapters = ?8,
                        score = ?9,
                        country_of_origin = ?10,
                        is_adult = ?11,
                        custom_lists_json = ?12,
                        anilist_updated_at = ?13,
                        local_updated_at = ?14
                    WHERE anilist_id = ?15
                    "#,
                    params![
                        entry.title_romaji,
                        entry.title_english,
                        entry.title_native,
                        synonyms_json,
                        entry.cover_url,
                        entry.status,
                        merged_progress,
                        entry.total_chapters,
                        entry.score,
                        entry.country_of_origin,
                        i32::from(entry.is_adult),
                        custom_lists_json,
                        entry.updated_at,
                        now,
                        entry.anilist_id,
                    ],
                )?;
            } else {
                let default_private = settings.auto_private_nsfw && entry.is_adult;
                tx.execute(
                    r#"
                    INSERT INTO library_entries (
                        anilist_id, local_only, title_romaji, title_english, title_native,
                        synonyms_json, cover_url, status, progress, total_chapters, score,
                        country_of_origin, is_adult, private_mode, custom_lists_json,
                        anilist_updated_at, local_updated_at
                    ) VALUES (
                        ?1, 0, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16
                    )
                    "#,
                    params![
                        entry.anilist_id,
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
                        i32::from(default_private),
                        custom_lists_json,
                        entry.updated_at,
                        now,
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    })?;

    Ok(count)
}

pub fn list_library_entries(db: &Database) -> Result<Vec<LibraryEntry>> {
    Ok(query_library(db, None)?
        .into_iter()
        .map(|(entry, _)| entry)
        .collect())
}

pub fn list_library_entries_with_chapter_index(
    db: &Database,
) -> Result<Vec<(LibraryEntry, Option<String>)>> {
    query_library(db, None)
}

pub fn get_entry_by_id(db: &Database, entry_id: i64) -> Result<Option<LibraryEntry>> {
    Ok(query_library(db, Some(entry_id))?.pop().map(|(e, _)| e))
}

fn query_library(
    db: &Database,
    entry_id: Option<i64>,
) -> Result<Vec<(LibraryEntry, Option<String>)>> {
    let scope = super::suwayomi::scope(&db.get_settings()?);
    db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            r#"
            SELECT
                e.id, COALESCE(e.anilist_id,s.anilist_id), e.local_only, e.title_romaji, e.title_english, e.title_native,
                e.synonyms_json, e.cover_url, e.status, e.progress, e.total_chapters, e.score,
                e.country_of_origin, e.is_adult, e.private_mode, e.custom_lists_json,
                e.reader_mode_override, e.scanlator_preference, e.anilist_updated_at, e.local_updated_at,
                b.provider_type, b.source_id, b.source_name, b.manga_id, b.manga_url, b.manga_title, b.bound_at,
                e.pinned, e.custom_cover_url, s.category_ids, s.unread, s.record_id IS NOT NULL,
                e.upscale_mode, COALESCE(s.track_ignored, 0), b.chapter_index
            FROM library_entries e
            LEFT JOIN source_bindings b ON b.library_entry_id = e.id
                AND (b.server_scope IS NULL OR b.server_scope=?1)
            LEFT JOIN suwayomi_items s ON s.entry_id=e.id AND s.active=1 AND s.scope=?1
            WHERE (?2 IS NULL OR e.id = ?2) AND (e.suwayomi_only=0 OR s.entry_id IS NOT NULL)
            ORDER BY e.pinned DESC, COALESCE(e.anilist_updated_at, 0) DESC, e.local_updated_at DESC, e.title_romaji ASC
            "#,
        )?;

        let rows = stmt.query_map(params![scope, entry_id], |r| {
            let synonyms_raw: String = r.get(6)?;
            let custom_lists_raw: String = r.get(15)?;
            let binding_source_id: Option<String> = r.get(21)?;

            let binding = binding_source_id.map(|source_id| SourceBindingInfo {
                provider_type: r.get::<_, String>(20).unwrap_or_else(|_| "suwayomi".to_string()),
                source_id,
                source_name: r.get::<_, String>(22).unwrap_or_default(),
                manga_id: r.get::<_, String>(23).unwrap_or_default(),
                manga_url: r.get::<_, String>(24).unwrap_or_default(),
                manga_title: r.get::<_, String>(25).unwrap_or_default(),
                bound_at: r.get::<_, String>(26).unwrap_or_default(),
            });

            let default_cover: Option<String> = r.get(7)?;
            let custom_cover: Option<String> = r
                .get::<_, Option<String>>(28)
                .unwrap_or(None)
                .filter(|s| !s.trim().is_empty());
            let has_custom_cover = custom_cover.is_some();
            let effective_cover = custom_cover.or(default_cover);

            let chapter_index: Option<String> = r.get(34).unwrap_or(None);
            Ok((
                LibraryEntry {
                    id: r.get(0)?,
                    anilist_id: r.get(1)?,
                    local_only: r.get::<_, i32>(2)? != 0,
                    title_romaji: r.get(3)?,
                    title_english: r.get(4)?,
                    title_native: r.get(5)?,
                    synonyms: serde_json::from_str(&synonyms_raw).unwrap_or_default(),
                    cover_url: effective_cover,
                    has_custom_cover,
                    status: r.get(8)?,
                    progress: r.get(9)?,
                    total_chapters: r.get(10)?,
                    score: r.get(11)?,
                    country_of_origin: r.get(12)?,
                    is_adult: r.get::<_, i32>(13)? != 0,
                    private_mode: r.get::<_, i32>(14)? != 0,
                    pinned: r.get::<_, i32>(27).unwrap_or(0) != 0,
                    custom_lists: serde_json::from_str(&custom_lists_raw).unwrap_or_default(),
                    reader_mode_override: r.get(16)?,
                    upscale_mode: r
                        .get::<_, Option<String>>(32)
                        .unwrap_or(None)
                        .unwrap_or_else(|| "off".to_string()),
                    scanlator_preference: r.get(17)?,
                    anilist_updated_at: r.get(18)?,
                    local_updated_at: r.get(19)?,
                    binding,
                    suwayomi: match r.get::<_, Option<String>>(29)? {
                        Some(ids) => Some(super::suwayomi::Membership {
                            category_ids: serde_json::from_str(&ids).unwrap_or_default(),
                            unread: r.get(30)?,
                            tracked: r.get(31)?,
                            track_ignored: r.get::<_, i32>(33).unwrap_or(0) != 0,
                        }),
                        None => None,
                    },
                },
                chapter_index,
            ))
        })?;

        let mut list = Vec::new();
        for row in rows {
            list.push(row?);
        }
        Ok(list)
    })
}

pub fn set_entry_private_mode(db: &Database, entry_id: i64, private_mode: bool) -> Result<()> {
    let now = chrono::Utc::now().to_rfc3339();
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE library_entries SET private_mode = ?1, private_override=0, local_updated_at = ?2 WHERE id = ?3",
            params![i32::from(private_mode), now, entry_id],
        )?;
        Ok(())
    })
}

pub fn set_entry_pinned(db: &Database, entry_id: i64, pinned: bool) -> Result<()> {
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE library_entries SET pinned = ?1 WHERE id = ?2",
            params![i32::from(pinned), entry_id],
        )?;
        Ok(())
    })
}

pub fn set_entry_upscale_mode(db: &Database, entry_id: i64, upscale_mode: &str) -> Result<String> {
    let normalized = crate::image_ops::normalize_upscale_mode(upscale_mode);
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE library_entries SET upscale_mode = ?1 WHERE id = ?2",
            params![normalized, entry_id],
        )?;
        Ok(())
    })?;
    Ok(normalized.to_string())
}

pub fn set_entry_custom_cover(db: &Database, entry_id: i64, cover_url: Option<&str>) -> Result<()> {
    let cleaned = cover_url.map(str::trim).filter(|s| !s.is_empty());
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE library_entries SET custom_cover_url = ?1 WHERE id = ?2",
            params![cleaned, entry_id],
        )?;
        Ok(())
    })
}

pub async fn update_entry_metadata<T: TrackerProvider>(
    db: &Database,
    tracker: &T,
    settings: &AppSettings,
    entry_id: i64,
    status: Option<String>,
    score: Option<f64>,
    engine: Option<&crate::engine::EngineManager>,
) -> Result<SyncOutcome> {
    let _guard = match engine {
        Some(e) if settings.engine_mode == "remote" => Some(e.library_sync.lock().await),
        _ => None,
    };
    let entry = get_entry_by_id(db, entry_id)?.context("Library entry not found")?;
    let next_status = status.clone().unwrap_or_else(|| entry.status.clone());
    let next_score = score.or(entry.score);
    let now = chrono::Utc::now().to_rfc3339();

    db.with_conn(|conn| {
        conn.execute(
            "UPDATE library_entries SET status = ?1, score = ?2, local_updated_at = ?3,
             private_override=private_mode WHERE id = ?4",
            params![next_status, next_score, now, entry_id],
        )?;
        Ok(())
    })?;

    if settings.incognito_mode
        || entry.private_mode
        || entry.local_only
        || entry.anilist_id.is_none()
    {
        return Ok(SyncOutcome {
            synced_remote: false,
            queued_offline: false,
            skipped_reason: Some("Saved locally only".to_string()),
            applied_status: next_status,
            applied_progress: entry.progress,
        });
    }

    let mutation = TrackerProgressMutation {
        media_id: entry.anilist_id.unwrap(),
        status: Some(next_status.clone()),
        progress: entry.progress,
        score: next_score,
        started_at: None,
        completed_at: None,
    };

    let Some((token, _)) = get_token_and_viewer(db)? else {
        if let Some(engine) = engine.filter(|_| entry.suwayomi.as_ref().is_some_and(|m| m.tracked))
        {
            let synced =
                super::suwayomi::update_track(db, engine, entry_id, status.as_deref(), None, score)
                    .await?;
            return Ok(SyncOutcome {
                synced_remote: synced,
                queued_offline: !synced,
                skipped_reason: None,
                applied_status: next_status,
                applied_progress: entry.progress,
            });
        }
        enqueue_sync(db, entry_id, &mutation, Some("Not signed in"))?;
        return Ok(SyncOutcome {
            synced_remote: false,
            queued_offline: true,
            skipped_reason: Some("Queued until AniList sign-in".to_string()),
            applied_status: next_status,
            applied_progress: entry.progress,
        });
    };

    match tracker.save_progress(&token, &mutation).await {
        Ok(()) => Ok(SyncOutcome {
            synced_remote: true,
            queued_offline: false,
            skipped_reason: None,
            applied_status: next_status,
            applied_progress: entry.progress,
        }),
        Err(err) => {
            enqueue_sync(db, entry_id, &mutation, Some(&err.to_string()))?;
            Ok(SyncOutcome {
                synced_remote: false,
                queued_offline: true,
                skipped_reason: Some(format!("Queued offline ({err})")),
                applied_status: next_status,
                applied_progress: entry.progress,
            })
        }
    }
}

pub fn create_local_entry(
    db: &Database,
    title: &str,
    cover_url: Option<&str>,
    is_adult: bool,
) -> Result<i64> {
    let now = chrono::Utc::now().to_rfc3339();
    db.with_conn(|conn| {
        conn.execute(
            r#"
            INSERT INTO library_entries (
                anilist_id, local_only, title_romaji, cover_url, status, progress,
                is_adult, private_mode, local_updated_at
            ) VALUES (NULL, 1, ?1, ?2, 'CURRENT', 0, ?3, 1, ?4)
            "#,
            params![title.trim(), cover_url, i32::from(is_adult), now],
        )?;
        Ok(conn.last_insert_rowid())
    })
}

/// Updates progress for a library entry, applying auto status transitions, privacy/incognito rules,
/// and queuing offline if AniList cannot be reached.
pub async fn update_entry_progress<T: TrackerProvider>(
    db: &Database,
    tracker: &T,
    settings: &AppSettings,
    entry_id: i64,
    new_progress: i32,
    explicit_status: Option<String>,
    engine: Option<&crate::engine::EngineManager>,
) -> Result<SyncOutcome> {
    if settings.incognito_mode {
        return Ok(SyncOutcome {
            synced_remote: false,
            queued_offline: false,
            skipped_reason: Some("Incognito mode is enabled".to_string()),
            applied_status: explicit_status.unwrap_or_else(|| "UNCHANGED".to_string()),
            applied_progress: new_progress,
        });
    }

    let _guard = match engine {
        Some(e) if settings.engine_mode == "remote" => Some(e.library_sync.lock().await),
        _ => None,
    };
    let entry = get_entry_by_id(db, entry_id)?.context("Library entry not found")?;
    let today = today_fuzzy();

    let mut target_status = explicit_status.unwrap_or_else(|| entry.status.clone());
    let mut started_at = None;
    let mut completed_at = None;

    if settings.auto_move_planning_to_reading && entry.status == "PLANNING" && new_progress >= 1 {
        target_status = "CURRENT".to_string();
        started_at = Some(today.clone());
    }

    if settings.auto_mark_completed {
        if let Some(total) = entry.total_chapters {
            if total > 0 && new_progress >= total {
                target_status = "COMPLETED".to_string();
                completed_at = Some(today);
            }
        }
    }

    let now = chrono::Utc::now().to_rfc3339();
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE library_entries SET status = ?1, progress = ?2, local_updated_at = ?3,
             private_override=private_mode WHERE id = ?4",
            params![target_status, new_progress, now, entry_id],
        )?;
        Ok(())
    })?;

    // Private or Local-Only entries stay strictly local
    if entry.private_mode || entry.local_only || entry.anilist_id.is_none() {
        let reason = if entry.local_only || entry.anilist_id.is_none() {
            "Local / untracked entry"
        } else {
            "Per-manga Private / Do Not Sync enabled"
        };
        return Ok(SyncOutcome {
            synced_remote: false,
            queued_offline: false,
            skipped_reason: Some(reason.to_string()),
            applied_status: target_status,
            applied_progress: new_progress,
        });
    }

    let media_id = entry.anilist_id.unwrap();
    let mutation = TrackerProgressMutation {
        media_id,
        status: Some(target_status.clone()),
        progress: new_progress,
        score: None,
        started_at,
        completed_at,
    };

    let Some((token, _)) = get_token_and_viewer(db)? else {
        if let Some(engine) = engine.filter(|_| entry.suwayomi.as_ref().is_some_and(|m| m.tracked))
        {
            let status = (entry.status != target_status).then_some(target_status.as_str());
            let synced = super::suwayomi::update_track(
                db,
                engine,
                entry_id,
                status,
                Some(new_progress),
                None,
            )
            .await?;
            return Ok(SyncOutcome {
                synced_remote: synced,
                queued_offline: !synced,
                skipped_reason: None,
                applied_status: target_status,
                applied_progress: new_progress,
            });
        }
        enqueue_sync(db, entry_id, &mutation, Some("Not signed in to AniList"))?;
        return Ok(SyncOutcome {
            synced_remote: false,
            queued_offline: true,
            skipped_reason: Some("Queued until AniList sign-in".to_string()),
            applied_status: target_status,
            applied_progress: new_progress,
        });
    };

    match tracker.save_progress(&token, &mutation).await {
        Ok(()) => Ok(SyncOutcome {
            synced_remote: true,
            queued_offline: false,
            skipped_reason: None,
            applied_status: target_status,
            applied_progress: new_progress,
        }),
        Err(err) => {
            enqueue_sync(db, entry_id, &mutation, Some(&err.to_string()))?;
            Ok(SyncOutcome {
                synced_remote: false,
                queued_offline: true,
                skipped_reason: Some(format!("Queued offline ({err})")),
                applied_status: target_status,
                applied_progress: new_progress,
            })
        }
    }
}

/// Reconciles queued offline updates with `max(local, remote)` and pushes them to AniList.
pub async fn flush_sync_queue<T: TrackerProvider>(
    db: &Database,
    tracker: &T,
) -> Result<QueueFlushReport> {
    let Some((token, viewer_id)) = get_token_and_viewer(db)? else {
        bail!("AniList account is not connected.");
    };

    let queued: Vec<(i64, i64, String)> = db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT q.id, q.library_entry_id, q.payload_json FROM sync_queue q
             JOIN library_entries e ON e.id=q.library_entry_id WHERE e.private_mode=0 ORDER BY q.id ASC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    })?;

    let mut flushed = 0usize;
    let mut errors = Vec::new();

    for (queue_id, entry_id, payload_json) in queued {
        let mut mutation: TrackerProgressMutation = match serde_json::from_str(&payload_json) {
            Ok(m) => m,
            Err(e) => {
                errors.push(format!("Corrupt queue item #{queue_id}: {e}"));
                let _ = db.with_conn(|conn| {
                    conn.execute("DELETE FROM sync_queue WHERE id = ?1", params![queue_id])?;
                    Ok(())
                });
                continue;
            }
        };

        // Reconcile using max(local, remote) before pushing so newer remote progress is never rolled back
        if let Ok(Some(remote_progress)) = tracker
            .fetch_remote_progress(&token, viewer_id, mutation.media_id)
            .await
        {
            if remote_progress > mutation.progress {
                mutation.progress = remote_progress;
                let _ = db.with_conn(|conn| {
                    conn.execute(
                        "UPDATE library_entries SET progress = ?1 WHERE id = ?2",
                        params![remote_progress, entry_id],
                    )?;
                    Ok(())
                });
            }
        }

        match tracker.save_progress(&token, &mutation).await {
            Ok(()) => {
                flushed += 1;
                let _ = db.with_conn(|conn| {
                    conn.execute("DELETE FROM sync_queue WHERE id = ?1", params![queue_id])?;
                    Ok(())
                });
            }
            Err(err) => {
                let msg = err.to_string();
                errors.push(msg.clone());
                let _ = db.with_conn(|conn| {
                    conn.execute(
                        "UPDATE sync_queue SET attempts = attempts + 1, last_error = ?1 WHERE id = ?2",
                        params![msg, queue_id],
                    )?;
                    Ok(())
                });
            }
        }
    }

    let remaining: usize = db.with_conn(|conn| {
        let c: i64 = conn.query_row("SELECT COUNT(*) FROM sync_queue", [], |r| r.get(0))?;
        Ok(c as usize)
    })?;

    Ok(QueueFlushReport {
        flushed,
        remaining,
        errors,
    })
}

fn enqueue_sync(
    db: &Database,
    entry_id: i64,
    mutation: &TrackerProgressMutation,
    last_error: Option<&str>,
) -> Result<()> {
    let payload = serde_json::to_string(mutation)?;
    let now = chrono::Utc::now().to_rfc3339();
    db.with_conn(|conn| {
        // Collapse older queued updates for the same manga so we always push the latest state
        conn.execute(
            "DELETE FROM sync_queue WHERE library_entry_id = ?1",
            params![entry_id],
        )?;
        conn.execute(
            r#"
            INSERT INTO sync_queue (library_entry_id, anilist_id, payload_json, created_at, attempts, last_error)
            VALUES (?1, ?2, ?3, ?4, 0, ?5)
            "#,
            params![entry_id, mutation.media_id, payload, now, last_error],
        )?;
        Ok(())
    })
}

fn today_fuzzy() -> FuzzyDate {
    let now = chrono::Local::now();
    FuzzyDate {
        year: now.year(),
        month: now.month(),
        day: now.day(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trackers::{AniListSearchHit, TrackerMediaEntry};
    use async_trait::async_trait;

    struct FakeTracker {
        fail_save: bool,
        remote_progress: i32,
    }

    #[async_trait]
    impl TrackerProvider for FakeTracker {
        fn tracker_name(&self) -> &'static str {
            "Fake"
        }
        async fn fetch_viewer(&self, _token: &str) -> Result<TrackerAccount> {
            Ok(TrackerAccount {
                viewer_id: 1,
                username: "tester".into(),
                avatar_url: None,
                updated_at: "2026-01-01T00:00:00Z".into(),
                source: "direct".into(),
            })
        }
        async fn fetch_manga_lists(&self, _t: &str, _u: i64) -> Result<Vec<TrackerMediaEntry>> {
            Ok(vec![TrackerMediaEntry {
                anilist_id: 30001,
                title_romaji: "Monster".into(),
                title_english: Some("Monster".into()),
                title_native: None,
                synonyms: vec![],
                cover_url: None,
                status: "PLANNING".into(),
                progress: 0,
                total_chapters: Some(162),
                score: None,
                country_of_origin: Some("JP".into()),
                is_adult: false,
                custom_lists: vec![],
                updated_at: Some(1700000000),
            }])
        }
        async fn save_progress(&self, _t: &str, _m: &TrackerProgressMutation) -> Result<()> {
            if self.fail_save {
                bail!("offline");
            }
            Ok(())
        }
        async fn fetch_remote_progress(&self, _t: &str, _u: i64, _m: i64) -> Result<Option<i32>> {
            Ok(Some(self.remote_progress))
        }
        async fn search_manga(&self, _t: Option<&str>, _q: &str) -> Result<Vec<AniListSearchHit>> {
            Ok(vec![])
        }
    }

    #[tokio::test]
    async fn queues_offline_and_respects_incognito_and_private_mode() {
        let dir = std::env::temp_dir().join(format!("koosuto_sync_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = Database::open(&dir.join("app.db")).unwrap();
        let settings = AppSettings::default();

        let acct = TrackerAccount {
            viewer_id: 1,
            username: "tester".into(),
            avatar_url: None,
            updated_at: "2026-01-01T00:00:00Z".into(),
            source: "direct".into(),
        };
        save_account(&db, "tok", &acct).unwrap();

        let offline_tracker = FakeTracker {
            fail_save: true,
            remote_progress: 10,
        };
        let imported = pull_anilist_library(&db, &offline_tracker, &settings)
            .await
            .unwrap();
        assert_eq!(imported, 1);

        let entries = list_library_entries(&db).unwrap();
        let entry_id = entries[0].id;

        // Offline update should auto-move PLANNING -> CURRENT and queue
        let outcome =
            update_entry_progress(&db, &offline_tracker, &settings, entry_id, 5, None, None)
                .await
                .unwrap();
        assert!(outcome.queued_offline);
        assert_eq!(outcome.applied_status, "CURRENT");
        assert_eq!(db.stats().unwrap().pending_syncs, 1);

        // Flush when online should reconcile max(local=5, remote=10) -> 10
        let online_tracker = FakeTracker {
            fail_save: false,
            remote_progress: 10,
        };
        let report = flush_sync_queue(&db, &online_tracker).await.unwrap();
        assert_eq!(report.flushed, 1);
        assert_eq!(report.remaining, 0);
        let refreshed = list_library_entries(&db).unwrap();
        assert_eq!(refreshed[0].progress, 10);

        // Private mode should stay local only
        set_entry_private_mode(&db, entry_id, true).unwrap();
        let priv_outcome =
            update_entry_progress(&db, &online_tracker, &settings, entry_id, 12, None, None)
                .await
                .unwrap();
        assert!(!priv_outcome.synced_remote);
        assert!(!priv_outcome.queued_offline);

        // Incognito should skip entirely
        let mut incog = settings.clone();
        incog.incognito_mode = true;
        let incog_outcome =
            update_entry_progress(&db, &online_tracker, &incog, entry_id, 20, None, None)
                .await
                .unwrap();
        assert!(incog_outcome.skipped_reason.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
