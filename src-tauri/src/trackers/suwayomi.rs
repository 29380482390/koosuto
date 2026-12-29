//! Mirror the signed-in Suwayomi library. Only the server talks to its linked AniList account.
use crate::db::{AppSettings, Database};
use crate::engine::{resolve_graphql_url, Connection, EngineManager};
use crate::providers::RemoteChapter;
use crate::reading::{cache_source, ChapterIndex};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::Arc, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(60);
const STATUSES: [&str; 6] = [
    "CURRENT",
    "COMPLETED",
    "PAUSED",
    "DROPPED",
    "PLANNING",
    "REPEATING",
];

// Manga, category and tracking record IDs are local to a server and account.
pub fn scope(cfg: &AppSettings) -> String {
    if cfg.engine_mode != "remote" || cfg.remote_suwayomi_url.trim().is_empty() {
        return String::new();
    }
    let identity = match cfg.remote_suwayomi_auth_mode.as_str() {
        "bearer" => cfg.remote_suwayomi_password.trim(),
        "ui_login" | "basic" => cfg.remote_suwayomi_username.trim(),
        _ => "",
    };
    let key = format!(
        "{}\0{}\0{}",
        resolve_graphql_url(cfg),
        cfg.remote_suwayomi_auth_mode,
        identity
    );
    format!("{:x}", Sha256::digest(key))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Membership {
    pub category_ids: Vec<i64>,
    pub unread: usize,
    pub tracked: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfo {
    categories: Vec<Category>,
    pub connected: bool,
    pub total: usize,
    pub tracked: usize,
    pub pending: usize,
    synced_at: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Category {
    id: i64,
    name: String,
    order: i32,
    is_default_category: bool,
}

pub fn info(db: &Database) -> Result<Option<LibraryInfo>> {
    let key = scope(&db.get_settings()?);
    db.with_conn(|conn| {
        Ok(conn
            .query_row(
                "SELECT l.categories_json,l.connected,l.synced_at,COUNT(s.entry_id),
                    COUNT(s.record_id),COUNT(s.pending_json)
             FROM suwayomi_libraries l LEFT JOIN suwayomi_items s
               ON s.scope=l.scope AND s.active=1 WHERE l.scope=?1 GROUP BY l.scope",
                [&key],
                |r| {
                    Ok(LibraryInfo {
                        categories: serde_json::from_str(&r.get::<_, String>(0)?)
                            .unwrap_or_default(),
                        connected: r.get(1)?,
                        synced_at: r.get(2)?,
                        total: r.get(3)?,
                        tracked: r.get(4)?,
                        pending: r.get(5)?,
                    })
                },
            )
            .optional()?)
    })
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tracker {
    id: i64,
    name: String,
    is_logged_in: bool,
    #[serde(default)]
    is_token_expired: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    id: i64,
    tracker_id: i64,
    remote_id: String,
    status: usize,
    score: f64,
    last_chapter_read: f64,
    total_chapters: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    name: String,
    is_nsfw: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LastChapter {
    id: i64,
    name: String,
    chapter_number: f64,
    is_read: bool,
    last_read_at: String,
    last_page_read: i32,
    page_count: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadChapter {
    chapter_number: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterList {
    total_count: usize,
    nodes: Vec<Chapter>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chapter {
    id: i64,
    name: String,
    chapter_number: Option<f64>,
    is_read: bool,
    last_page_read: i32,
    page_count: i32,
}

#[derive(Deserialize)]
struct CategoryId {
    id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manga {
    id: i64,
    source_id: String,
    source: Option<Source>,
    title: String,
    url: String,
    thumbnail_url: Option<String>,
    categories: Nodes<CategoryId>,
    unread_count: usize,
    chapters: Option<ChapterList>,
    latest_read_chapter: Option<ReadChapter>,
    last_read_chapter: Option<LastChapter>,
    track_records: Option<Nodes<Track>>,
}

#[derive(Deserialize)]
struct Catalog {
    categories: Nodes<Category>,
}

#[derive(Deserialize)]
struct Trackers {
    trackers: Nodes<Tracker>,
}

#[derive(Deserialize)]
struct Page {
    mangas: MangaPage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaPage {
    total_count: usize,
    nodes: Vec<Manga>,
}

const LIBRARY: &str = r#"
    query Library($offset: Int!) {
      mangas(condition: {inLibrary: true}, first: 25, offset: $offset) {
        totalCount
        nodes {
          id title url thumbnailUrl sourceId source { name isNsfw }
          categories { nodes { id } }
          unreadCount
          chapters { totalCount nodes { id name chapterNumber isRead lastPageRead pageCount } }
          latestReadChapter { chapterNumber }
          lastReadChapter { id name chapterNumber isRead lastPageRead pageCount lastReadAt }
          #TRACKS
        }
      }
    }"#;

pub async fn pull(db: &Database, engine: &EngineManager) -> Result<LibraryInfo> {
    let _guard = engine.library_sync.lock().await;
    let connection = engine.connection().await;
    let cfg = db.get_settings()?;
    let key = scope(&cfg);
    ensure!(
        !key.is_empty() && connection.matches(&cfg),
        "Connect to a remote Suwayomi server first."
    );
    let catalog: Catalog = connection
        .graphql(
            "{ categories { nodes { id name order isDefaultCategory } } }",
            json!({}),
            TIMEOUT,
        )
        .await?;
    let mut categories = catalog.categories.nodes;
    categories.sort_by_key(|c| (c.order, c.id));
    // Accounts without tracker access can still read their library.
    let mut tracker = connection
        .graphql::<Trackers>(
            "{ trackers { nodes { id name isLoggedIn isTokenExpired } } }",
            json!({}),
            TIMEOUT,
        )
        .await
        .ok()
        .and_then(|t| {
            t.trackers
                .nodes
                .into_iter()
                .find(|t| t.name.eq_ignore_ascii_case("AniList"))
        });
    let mut mangas = Vec::new();
    let mut seen = HashSet::new();
    let mut expected = None;
    let with_tracks = LIBRARY.replace("#TRACKS",
        "trackRecords { nodes { id trackerId remoteId status score lastChapterRead totalChapters } }");
    loop {
        let query = if tracker.is_some() {
            with_tracks.as_str()
        } else {
            LIBRARY
        };
        let page = match connection
            .graphql::<Page>(query, json!({"offset": mangas.len()}), TIMEOUT)
            .await
        {
            Ok(page) => page,
            Err(_) if tracker.is_some() => {
                // Some servers expose the tracker list but deny access to records.
                // Restart the snapshot without requesting any tracking fields.
                tracker = None;
                mangas.clear();
                seen.clear();
                expected = None;
                continue;
            }
            Err(error) => return Err(error),
        };
        let total = *expected.get_or_insert(page.mangas.total_count);
        let batch = page.mangas.nodes;
        ensure!(
            total == page.mangas.total_count
                && mangas.len() + batch.len() <= total
                && (!batch.is_empty() || total == 0)
                && batch.iter().all(|m| seen.insert(m.id)),
            "The server returned an incomplete or changing library. Please retry."
        );
        mangas.extend(batch);
        if mangas.len() == total {
            break;
        }
    }
    if !categories.iter().any(|c| c.is_default_category)
        && mangas.iter().any(|m| m.categories.nodes.is_empty())
    {
        categories.insert(
            0,
            Category {
                id: 0,
                name: "Uncategorized".into(),
                order: 0,
                is_default_category: true,
            },
        );
    }
    let cfg = db.get_settings()?;
    ensure!(
        Arc::ptr_eq(&connection, &engine.connection().await) && scope(&cfg) == key,
        "Remote server changed during sync."
    );
    merge(
        db,
        &cfg,
        &connection,
        &categories,
        tracker.as_ref(),
        &mangas,
    )?;
    info(db)?.context("Remote server changed during sync.")
}

fn merge(
    db: &Database,
    cfg: &AppSettings,
    connection: &Connection,
    categories: &[Category],
    tracker: Option<&Tracker>,
    mangas: &[Manga],
) -> Result<()> {
    let now = chrono::Utc::now().to_rfc3339();
    let key = scope(cfg);
    let default = categories
        .iter()
        .find(|c| c.is_default_category)
        .map(|c| c.id)
        .unwrap_or(0);
    let tracker_id = tracker.map(|t| t.id);
    db.with_conn(|conn| {
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO suwayomi_libraries(scope,categories_json,tracker_id,connected,synced_at)
             VALUES (?1,?2,?3,?4,?5) ON CONFLICT(scope) DO UPDATE SET
               categories_json=excluded.categories_json, tracker_id=excluded.tracker_id,
               connected=excluded.connected, synced_at=excluded.synced_at",
            params![key,serde_json::to_string(categories)?,tracker_id,tracker.is_some_and(|t| t.is_logged_in && !t.is_token_expired),now],
        )?;
        // Only a complete, successful pull can retire missing items. Keep their history
        // and preferences so a later re-add restores the same local entry.
        tx.execute("UPDATE suwayomi_items SET active=0 WHERE scope=?1", [&key])?;
        let direct: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM anilist_account)", [], |r| r.get(0))?;
        for m in mangas {
            let track = m.track_records.as_ref().and_then(|records|
                records.nodes.iter().find(|r| Some(r.tracker_id)==tracker_id));
            let media = track.and_then(|t| t.remote_id.parse::<i64>().ok()).filter(|id| *id>0);
            let record = track.filter(|_|media.is_some()).map(|t| t.id);
            let mut ids: Vec<_> = m.categories.nodes.iter().map(|c| c.id).collect();
            if ids.is_empty() { ids.push(default); }
            let adult = m.source.as_ref().is_some_and(|s| s.is_nsfw);
            let cover = m.thumbnail_url.as_deref().and_then(|u| connection.asset_url(u));
            let progress = track.map(|t| t.last_chapter_read)
                .or_else(|| m.latest_read_chapter.as_ref().map(|c| c.chapter_number))
                .unwrap_or_default().max(0.0) as i32;
            let status = track.and_then(|t| t.status.checked_sub(1)).and_then(|i| STATUSES.get(i)).copied()
                .unwrap_or(if progress > 0 { "CURRENT" } else { "PLANNING" });
            let total = track.map(|t| t.total_chapters).filter(|n| *n>0);
            let score = track.map(|t| t.score/10.0).filter(|n| *n>0.0);
            let existing: Option<i64> = tx.query_row(
                "SELECT entry_id FROM suwayomi_items WHERE scope=?1 AND manga_id=?2",
                params![key,m.id], |r| r.get(0)
            ).optional()?;
            // Never match on title: editions and translations can share a name.
            let matched: Option<i64> = if existing.is_some() { existing } else {
                tx.query_row(
                    "SELECT e.id FROM library_entries e LEFT JOIN source_bindings b ON b.library_entry_id=e.id
                     WHERE e.suwayomi_only=0 AND NOT EXISTS(SELECT 1 FROM suwayomi_items s WHERE s.entry_id=e.id)
                       AND (b.server_scope IS NULL OR b.server_scope=?4)
                       AND (e.anilist_id=?1 OR (b.provider_type='suwayomi' AND b.source_id=?2 AND b.manga_id=?3
                            AND (e.anilist_id IS NULL OR ?1 IS NULL)))
                     ORDER BY e.anilist_id=?1 DESC LIMIT 1",
                    params![media,m.source_id,m.id.to_string(),key], |r| r.get(0)
                ).optional()?
            };
            let entry_id = if let Some(id) = matched { id } else {
                tx.execute(
                    "INSERT INTO library_entries(suwayomi_only,local_only,title_romaji,cover_url,status,progress,
                         total_chapters,score,is_adult,private_mode,local_updated_at)
                     VALUES(1,?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                    params![media.is_none(),m.title,cover,status,progress,total,score,adult,adult && cfg.auto_private_nsfw,now],
                )?;
                tx.last_insert_rowid()
            };
            tx.execute(
                "INSERT INTO suwayomi_items(scope,manga_id,entry_id,category_ids,unread,record_id,anilist_id)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(scope,manga_id) DO UPDATE SET active=1,category_ids=excluded.category_ids,
                    unread=excluded.unread,
                    pending_json=CASE WHEN ?8 OR (record_id IS excluded.record_id AND anilist_id IS excluded.anilist_id)
                                      THEN pending_json END,
                    record_id=CASE WHEN ?8 THEN record_id ELSE excluded.record_id END,
                    anilist_id=CASE WHEN ?8 THEN anilist_id ELSE excluded.anilist_id END",
                params![key,m.id,entry_id,serde_json::to_string(&ids)?,m.unread_count,record,media,tracker.is_none()],
            )?;
            tx.execute(
                "UPDATE library_entries SET title_romaji=?2,cover_url=COALESCE(?3,cover_url),is_adult=?4
                 WHERE id=?1 AND suwayomi_only=1",params![entry_id,m.title,cover,adult])?;
            // Preserve explicit local changes while offline or private. A directly
            // linked AniList library owns its metadata when both logins exist.
            tx.execute(
                "UPDATE library_entries SET local_only=CASE WHEN anilist_id IS NULL THEN ?2 ELSE 0 END,
                    status=CASE WHEN ?3 OR ?4>progress THEN ?5 ELSE status END,
                    progress=CASE WHEN ?3 THEN ?4 ELSE MAX(progress,?4) END,
                    score=CASE WHEN ?3 THEN ?6 ELSE score END,
                    total_chapters=CASE WHEN ?3 THEN ?7 ELSE total_chapters END
                 WHERE id=?1 AND (?3 OR suwayomi_only=1) AND NOT (?8 AND anilist_id IS NOT NULL)
                   AND (anilist_id IS NULL OR anilist_id=?10)
                   AND NOT (private_mode AND private_override)
                   AND NOT EXISTS(SELECT 1 FROM sync_queue WHERE library_entry_id=?1)
                   AND NOT EXISTS(SELECT 1 FROM suwayomi_items WHERE entry_id=?1
                         AND (pending_json IS NOT NULL OR (?9 AND record_id IS NOT NULL)))",
                params![entry_id,media.is_none(),track.is_some(),progress,status,score,total,direct,tracker.is_none(),media],
            )?;
            tx.execute(
                "INSERT INTO source_bindings(library_entry_id,provider_type,source_id,source_name,manga_id,manga_url,manga_title,bound_at,server_scope)
                 VALUES(?1,'suwayomi',?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(library_entry_id) DO UPDATE SET source_name=excluded.source_name,
                    manga_url=excluded.manga_url,manga_title=excluded.manga_title
                 WHERE provider_type='suwayomi' AND source_id=excluded.source_id AND manga_id=excluded.manga_id",
                params![entry_id,m.source_id,m.source.as_ref().map(|s|s.name.as_str()).unwrap_or("Unavailable source"),
                    m.id.to_string(),m.url,m.title,now,key],
            )?;
            if !cfg.incognito_mode {
                if let Some(last) = &m.last_read_chapter {
                    import_history(&tx,entry_id,m,last)?;
                }
            }
            // A raw unreadCount includes alternate uploads and chapters covered by tracker
            // progress. Only replace the offline index with a complete chapter list.
            if let Some(list) = m.chapters.as_ref().filter(|l| l.nodes.len() == l.total_count) {
                let raw: Vec<_> = list.nodes.iter().map(|ch| RemoteChapter {
                    id: ch.id.to_string(),
                    manga_id: m.id.to_string(),
                    name: ch.name.clone(),
                    chapter_number: ch.chapter_number,
                    scanlator: None,
                    upload_date: None,
                    url: String::new(),
                    page_count: Some(ch.page_count),
                    is_downloaded: false,
                    is_read: ch.is_read,
                    last_page_read: ch.last_page_read,
                }).collect();
                cache_source(&tx, &key, &m.id.to_string(), &ChapterIndex::from_source(&raw, total))?;
            }
        }
        tx.commit()?;
        Ok(())
    })
}

fn import_history(
    tx: &Transaction<'_>,
    entry: i64,
    manga: &Manga,
    last: &LastChapter,
) -> Result<()> {
    // Suwayomi can return a chapter with lastReadAt=0 for a never-opened title.
    let Some(seconds) = last.last_read_at.parse::<i64>().ok().filter(|n| *n > 0) else {
        return Ok(());
    };
    let Some(at) = chrono::DateTime::from_timestamp(seconds, 0) else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO chapter_history(library_entry_id,source_id,chapter_id,chapter_number,chapter_title,
             page_index,total_pages,completed,read_at)
         SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9 WHERE EXISTS(
             SELECT 1 FROM source_bindings WHERE library_entry_id=?1 AND source_id=?2 AND manga_id=?10)
         ON CONFLICT(library_entry_id,source_id,chapter_id) DO UPDATE SET
            page_index=excluded.page_index,total_pages=excluded.total_pages,completed=excluded.completed,
            read_at=excluded.read_at,last_page_url=NULL
         WHERE julianday(excluded.read_at)>julianday(chapter_history.read_at)",
        params![entry,manga.source_id,last.id.to_string(),last.chapter_number,last.name,last.last_page_read,
            last.page_count,last.is_read,at.to_rfc3339(),manga.id.to_string()],
    )?;
    Ok(())
}

// Keep server-bound edits separate from the direct OAuth queue. A later sign-in
// to a different AniList account must never replay these edits there.
pub(super) async fn update_track(
    db: &Database,
    engine: &EngineManager,
    entry_id: i64,
    status: Option<&str>,
    progress: Option<i32>,
    score: Option<f64>,
) -> Result<bool> {
    let cfg = db.get_settings()?;
    let key = scope(&cfg);
    ensure!(
        !cfg.incognito_mode && !key.is_empty(),
        "Server sync is paused."
    );
    let mut patch = json!({});
    if let Some(status) = status {
        let code = STATUSES
            .iter()
            .position(|s| *s == status)
            .context("Unknown AniList status")?
            + 1;
        patch["status"] = json!(code);
    }
    if let Some(progress) = progress {
        patch["lastChapterRead"] = json!(progress.max(0));
    }
    if let Some(score) = score {
        patch["score"] = json!(score.clamp(0.0, 10.0));
    }
    let changed = db.with_conn(|conn| {
        Ok(conn.execute(
            "UPDATE suwayomi_items SET pending_json=json_patch(COALESCE(pending_json,'{}'),?3)
         WHERE scope=?1 AND entry_id=?2 AND active=1 AND record_id IS NOT NULL
         AND EXISTS(SELECT 1 FROM library_entries e WHERE e.id=?2 AND e.private_mode=0
                    AND (e.anilist_id IS NULL OR e.anilist_id=suwayomi_items.anilist_id))",
            params![key, entry_id, patch.to_string()],
        )?)
    })?;
    ensure!(
        changed == 1,
        "The Suwayomi tracking link has changed. Sync the library again."
    );
    Ok(send_pending(db, engine, &key, entry_id, false)
        .await
        .is_ok())
}

fn score_string(score: f64, scores: &[Value]) -> Result<&str> {
    // Suwayomi expects the exact label for the user's configured AniList scale.
    let index = match scores.len() {
        101 => (score * 10.0).round() as usize,
        11 => score.round() as usize,
        6 => (score / 2.0).ceil() as usize,
        4 => {
            if score <= 0.0 {
                0
            } else if score <= 3.5 {
                1
            } else if score <= 6.0 {
                2
            } else {
                3
            }
        }
        _ => anyhow::bail!("Unknown AniList score format."),
    };
    scores
        .get(index)
        .and_then(Value::as_str)
        .context("Invalid AniList score.")
}

async fn send_pending(
    db: &Database,
    engine: &EngineManager,
    key: &str,
    entry: i64,
    retry: bool,
) -> Result<()> {
    let connection = engine.connection().await;
    let cfg = db.get_settings()?;
    ensure!(
        !cfg.incognito_mode && scope(&cfg) == key && connection.matches(&cfg),
        "Server sync paused."
    );
    let (record, manga, media, pending): (i64, i64, i64, String) = db.with_conn(|conn| {
        Ok(conn.query_row(
            "SELECT s.record_id,s.manga_id,s.anilist_id,s.pending_json FROM suwayomi_items s
         JOIN library_entries e ON e.id=s.entry_id
         WHERE s.scope=?1 AND s.entry_id=?2 AND s.active=1 AND e.private_mode=0",
            params![key, entry],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?)
    })?;
    let mut input: Value = serde_json::from_str(&pending)?;
    let check: Value = connection
        .graphql(
            "query ($id:Int!, $score:Boolean!) { trackRecord(id:$id) {
            mangaId remoteId lastChapterRead tracker { name isLoggedIn scores @include(if:$score) }
        } }",
            json!({"id":record,"score":input["score"].is_number()}),
            TIMEOUT,
        )
        .await?;
    let current = &check["trackRecord"];
    let tracker = &current["tracker"];
    ensure!(
        current["mangaId"] == manga
            && current["remoteId"]
                .as_str()
                .and_then(|id| id.parse::<i64>().ok())
                == Some(media)
            && tracker["name"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("AniList"))
            && tracker["isLoggedIn"] == true,
        "The server's AniList link is unavailable."
    );
    if retry {
        if let Some(progress) = input["lastChapterRead"].as_f64() {
            input["lastChapterRead"] =
                json!(progress.max(current["lastChapterRead"].as_f64().unwrap_or_default()));
        }
    }
    if let Some(score) = input
        .as_object_mut()
        .and_then(|o| o.remove("score"))
        .and_then(|s| s.as_f64())
    {
        input["scoreString"] = json!(score_string(
            score,
            tracker["scores"]
                .as_array()
                .context("Missing score scale")?
        )?);
    }
    input["recordId"] = json!(record);
    let still_pending: bool = db.with_conn(|conn| {
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM suwayomi_items s JOIN library_entries e ON e.id=s.entry_id
          WHERE s.scope=?1 AND s.entry_id=?2 AND s.active=1 AND e.private_mode=0
            AND s.record_id=?3 AND s.pending_json=?4)",
            params![key, entry, record, pending],
            |r| r.get(0),
        )?)
    })?;
    ensure!(
        still_pending
            && Arc::ptr_eq(&connection, &engine.connection().await)
            && !db.get_settings()?.incognito_mode,
        "Server sync paused."
    );
    let result: Value = connection.graphql(
        "mutation ($input: UpdateTrackInput!) { updateTrack(input:$input) { trackRecord { id } } }",
        json!({"input":input}), TIMEOUT).await?;
    ensure!(
        result["updateTrack"]["trackRecord"]["id"] == record,
        "Suwayomi did not confirm the update."
    );
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE suwayomi_items SET pending_json=NULL WHERE scope=?1 AND entry_id=?2
            AND record_id=?3 AND pending_json=?4",
            params![key, entry, record, pending],
        )?;
        Ok(())
    })
}

pub async fn retry_pending(db: &Database, engine: &EngineManager) -> Result<()> {
    let _guard = engine.library_sync.lock().await;
    let settings = db.get_settings()?;
    if settings.incognito_mode || super::sync_queue::get_account(db)?.is_some() {
        return Ok(());
    }
    let key = scope(&settings);
    let ids = db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT s.entry_id FROM suwayomi_items s JOIN library_entries e ON e.id=s.entry_id
             WHERE s.scope=?1 AND s.active=1 AND s.pending_json IS NOT NULL AND e.private_mode=0
             ORDER BY s.entry_id",
        )?;
        let ids = stmt.query_map([&key], |r| r.get::<_, i64>(0))?;
        Ok(ids.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    for id in ids {
        // A stale link on one series must not prevent other pending edits.
        if scope(&db.get_settings()?) != key {
            break;
        }
        let _ = send_pending(db, engine, &key, id, true).await;
    }
    Ok(())
}

pub async fn save_page(
    db: &Database,
    engine: &EngineManager,
    entry: i64,
    source: &str,
    chapter: &str,
    page: i32,
    completed: bool,
) -> Result<()> {
    let Ok(chapter) = chapter.parse::<i32>() else {
        return Ok(());
    };
    let cfg = db.get_settings()?;
    if cfg.incognito_mode || cfg.engine_mode != "remote" {
        return Ok(());
    }
    let connection = engine.connection().await;
    let bound: bool = db.with_conn(|conn| Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM suwayomi_items s
            JOIN library_entries e ON e.id=s.entry_id JOIN source_bindings b ON b.library_entry_id=e.id
            WHERE s.scope=?1 AND s.entry_id=?2 AND s.active=1 AND e.private_mode=0
              AND b.provider_type='suwayomi' AND b.source_id=?3 AND s.manga_id=b.manga_id)",
        params![scope(&cfg),entry,source],|r|r.get(0)
    )?))?;
    if !bound || !connection.matches(&cfg) {
        return Ok(());
    }
    let mut patch = json!({"lastPageRead":page.max(0)});
    if completed {
        patch["isRead"] = json!(true);
    }
    let _: Value = connection.graphql(
        "mutation ($input: UpdateChapterInput!) { updateChapter(input:$input) { chapter { id } } }",
        json!({"input":{"id":chapter,"patch":patch}}), TIMEOUT).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::test_http::{read_request, write_response};
    use crate::paths::AppPaths;
    use crate::trackers::{anilist::AniListClient, sync_queue::*};
    use tokio::net::TcpListener;

    fn fixture(url: &str) -> (Database, AppSettings, EngineManager) {
        let cfg = AppSettings {
            engine_mode: "remote".into(),
            remote_suwayomi_url: url.into(),
            remote_suwayomi_auth_mode: "none".into(),
            ..AppSettings::default()
        };
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        db.save_settings(&cfg).unwrap();
        let root = std::env::temp_dir().join(format!(
            "koosuto-sync-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let paths = AppPaths::at_root(root.clone(), true).unwrap();
        let engine = EngineManager::new(paths, &cfg);
        std::fs::remove_dir_all(root).unwrap();
        (db, cfg, engine)
    }

    fn manga(id: i64) -> Value {
        json!({
            "id":id, "title":"Edition","url":"/series","sourceId":"987654321012345678",
            "categories":{"nodes":[]}, "unreadCount":2,
            "latestReadChapter":{"chapterNumber":3.5},
            "lastReadChapter":{"id":42,"name":"Fourth","chapterNumber":4.0,
                "lastReadAt":"1700000000","lastPageRead":7,"pageCount":20,"isRead":false},
            "trackRecords":{"nodes":[
                {"trackerId":5,"id":1,"remoteId":"999","status":2,"lastChapterRead":99,"score":100,"totalChapters":99},
                {"trackerId":2,"id":id+10,"remoteId":"500","status":5,"lastChapterRead":0,"score":85,"totalChapters":20}
            ]}
        })
    }

    fn anilist() -> Tracker {
        Tracker {
            id: 2,
            name: "AniList".into(),
            is_logged_in: true,
            is_token_expired: false,
        }
    }

    #[tokio::test]
    async fn reading_shelf_reconciles_tracker_editions_and_server_changes() -> Result<()> {
        let (db, cfg, engine) = fixture("https://example.org");
        let connection = engine.connection().await;
        let chapter = |id, n: f64, read| json!({
            "id":id, "name":format!("Ch. {n}"), "chapterNumber":n,
            "isRead":read, "pageCount":20, "lastPageRead":0
        });
        let mut m = manga(1);
        m["trackRecords"]["nodes"][1]["lastChapterRead"] = json!(3);
        m["lastReadChapter"]["isRead"] = json!(true);
        m["chapters"] = json!({"totalCount":5, "nodes":[
            chapter(40, 3., false), chapter(42, 4., false), chapter(43, 4., false),
            chapter(44, 4.5, true), chapter(45, 4.5, false)
        ]});
        let pull_row = |doc: &Value| -> Result<Value> {
            let rows = [serde_json::from_value(doc.clone())?];
            merge(&db, &cfg, &connection, &[], Some(&anilist()), &rows)?;
            Ok(serde_json::to_value(crate::reading::library(&db)?.remove(0))?)
        };
        let caught_up = pull_row(&m)?;
        assert_eq!(caught_up["unreadCount"], 0);
        assert!(caught_up["resume"].is_null());
        m["chapters"]["nodes"].as_array_mut().unwrap().push(chapter(46, 6., false));
        m["chapters"]["totalCount"] = json!(6);
        let updated = pull_row(&m)?;
        assert_eq!(updated["unreadCount"], 1);
        assert_eq!(updated["resume"]["chapterNumber"], 6.0);
        assert_eq!(updated["resume"]["nextUp"], true);
        m["lastReadChapter"] = json!({"id":46,"name":"Six","chapterNumber":6,
            "lastReadAt":"1700000001","lastPageRead":8,"pageCount":20,"isRead":false});
        let partial = pull_row(&m)?;
        assert_eq!(partial["resume"]["pageIndex"], 8);
        assert_eq!(partial["resume"]["nextUp"], false);
        m["chapters"]["nodes"][5]["isRead"] = json!(true);
        m["unreadCount"] = json!(0);
        let finished = pull_row(&m)?;
        assert_eq!(finished["unreadCount"], 0);
        assert!(finished["resume"].is_null());
        Ok(())
    }

    #[tokio::test]
    async fn repeated_import_preserves_editions_preferences_history_and_server_scope() -> Result<()>
    {
        let (db, mut cfg, engine) = fixture("https://example.org");
        let connection = engine.connection().await;
        let mut a = manga(1);
        a["categories"]["nodes"] = json!([{"id":7},{"id":9}]);
        let rows: Vec<Manga> = serde_json::from_value(json!([a, manga(2)]))?;
        let local = create_local_entry(&db, "Edition", None, false)?;
        merge(&db, &cfg, &connection, &[], Some(&anilist()), &rows)?;
        let entries = list_library_entries(&db)?;
        assert_eq!(entries.len(), 3);
        let entry = entries
            .iter()
            .find(|e| {
                e.suwayomi
                    .as_ref()
                    .is_some_and(|s| s.category_ids == [7, 9])
            })
            .unwrap();
        assert_eq!(entry.anilist_id, Some(500));
        assert_eq!(entry.score, Some(8.5));
        assert_eq!(entry.status, "PLANNING");
        let id = entry.id;
        set_entry_pinned(&db, id, true)?;
        set_entry_custom_cover(&db, id, Some("custom"))?;
        db.with_conn(|c| {
            c.execute("UPDATE chapter_history SET page_index=12,read_at='2030-01-01T00:00:00Z' WHERE library_entry_id=?1",[id])?;
            Ok(())
        })?;
        merge(&db, &cfg, &connection, &[], Some(&anilist()), &[])?;
        assert_eq!(list_library_entries(&db)?[0].id, local);
        assert_eq!(info(&db)?.unwrap().total, 0);
        merge(&db, &cfg, &connection, &[], Some(&anilist()), &rows)?;
        let entries = list_library_entries(&db)?;
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].id, id);
        assert!(entries[0].pinned);
        assert_eq!(entries[0].cover_url.as_deref(), Some("custom"));
        let count: i64 = db.with_conn(|c| {
            Ok(
                c.query_row("SELECT SUM(page_index) FROM chapter_history", [], |r| {
                    r.get(0)
                })?,
            )
        })?;
        assert_eq!(count, 19);
        cfg.remote_suwayomi_url = "https://other.example.org".into();
        db.save_settings(&cfg)?;
        assert!(info(&db)?.is_none());
        assert_eq!(list_library_entries(&db)?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn optional_tracking_pagination_and_incomplete_snapshot() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let (db, _, engine) = fixture(&format!("http://{}", listener.local_addr()?));
        let server = tokio::spawn(async move {
            for step in 0..8 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (_, _, body) = read_request(&mut stream).await;
                let doc: Value = serde_json::from_slice(&body).unwrap();
                let query = doc["query"].as_str().unwrap();
                assert!(!query.contains("mutation"));
                let reply = match step {
                    0 | 5 => json!({"data":{"categories":{"nodes":[
                        {"id":5,"order":2,"name":"Empty","isDefaultCategory":false},
                        {"id":0,"order":0,"name":"Default","isDefaultCategory":true}
                    ]}}}),
                    1 => {
                        json!({"data":{"trackers":{"nodes":[{"id":2,"name":"AniList","isLoggedIn":false}]}}})
                    }
                    2 => {
                        assert!(query.contains("trackRecords"));
                        json!({"errors":[{"message":"Tracking unavailable"}]})
                    }
                    3 | 4 => {
                        assert!(!query.contains("trackRecords"));
                        assert_eq!(doc["variables"]["offset"], step - 3);
                        let mut m = manga(step);
                        m.as_object_mut().unwrap().remove("trackRecords");
                        json!({"data":{"mangas":{"totalCount":2,"nodes":[m]}}})
                    }
                    6 => json!({"data":{"trackers":{"nodes":[]}}}),
                    _ => json!({"data":{"mangas":{"totalCount":2,"nodes":[]}}}),
                };
                write_response(&mut stream, "200 OK", &[], reply.to_string().as_bytes()).await;
            }
        });
        let report = pull(&db, &engine).await?;
        assert_eq!(
            (report.total, report.tracked, report.connected),
            (2, 0, false)
        );
        assert_eq!(report.categories[0].id, 0);
        assert_eq!(report.categories.len(), 2);
        assert!(pull(&db, &engine).await.is_err());
        server.await?;
        let entries = list_library_entries(&db)?;
        assert_eq!(entries.len(), 2);
        for entry in entries {
            assert!(entry.local_only && entry.anilist_id.is_none());
            assert_eq!(entry.progress, 3);
            assert_eq!(entry.suwayomi.unwrap().category_ids, [0]);
        }
        Ok(())
    }

    #[tokio::test]
    async fn server_updates_only_verified_anilist_records_and_respects_privacy() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let (db, mut cfg, engine) = fixture(&format!("http://{}", listener.local_addr()?));
        let connection = engine.connection().await;
        let rows = [serde_json::from_value(manga(1))?];
        merge(&db, &cfg, &connection, &[], Some(&anilist()), &rows)?;
        let entry = list_library_entries(&db)?.remove(0);
        let id = entry.id;
        let source = entry.binding.unwrap().source_id;
        let client = AniListClient::new();
        let server = tokio::spawn(async move {
            for step in 0..6 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (_, _, body) = read_request(&mut stream).await;
                let doc: Value = serde_json::from_slice(&body).unwrap();
                let input = &doc["variables"]["input"];
                let reply = match step {
                    0 | 1 | 3 => {
                        assert_eq!(doc["variables"]["id"], 11);
                        let name = if step == 0 { "Other" } else { "AniList" };
                        json!({"trackRecord":{"remoteId":"500","mangaId":1,"lastChapterRead":6,
                            "tracker":{"name":name,"isLoggedIn":true,"scores":["0","1","2","3","4","5","6","7","8","9","10"]}}})
                    }
                    2 | 4 => {
                        assert!(doc["query"].as_str().unwrap().contains("updateTrack("));
                        if step == 2 {
                            assert_eq!(
                                input,
                                &json!({"recordId":11,"lastChapterRead":6.0,"status":1})
                            );
                        } else {
                            assert_eq!(input, &json!({"recordId":11,"scoreString":"8","status":3}));
                        }
                        json!({"updateTrack":{"trackRecord":{"id":11}}})
                    }
                    _ => {
                        assert_eq!(
                            input,
                            &json!({"id":42,"patch":{"lastPageRead":19,"isRead":true}})
                        );
                        json!({"updateChapter":{"chapter":{"id":42}}})
                    }
                };
                write_response(
                    &mut stream,
                    "200 OK",
                    &[],
                    json!({"data":reply}).to_string().as_bytes(),
                )
                .await;
            }
        });
        let result = update_entry_progress(&db, &client, &cfg, id, 4, None, Some(&engine)).await?;
        assert!(result.queued_offline);
        assert_eq!(info(&db)?.unwrap().pending, 1);
        merge(&db, &cfg, &connection, &[], Some(&anilist()), &rows)?;
        assert_eq!(list_library_entries(&db)?[0].progress, 4);
        set_entry_private_mode(&db, id, true)?;
        retry_pending(&db, &engine).await?;
        save_page(&db, &engine, id, &source, "42", 12, false).await?;
        assert_eq!(info(&db)?.unwrap().pending, 1);
        set_entry_private_mode(&db, id, false)?;
        retry_pending(&db, &engine).await?;
        assert_eq!(info(&db)?.unwrap().pending, 0);
        let meta = update_entry_metadata(
            &db,
            &client,
            &cfg,
            id,
            Some("PAUSED".into()),
            Some(8.0),
            Some(&engine),
        )
        .await?;
        assert!(meta.synced_remote);
        cfg.incognito_mode = true;
        db.save_settings(&cfg)?;
        save_page(&db, &engine, id, &source, "42", 13, false).await?;
        cfg.incognito_mode = false;
        db.save_settings(&cfg)?;
        save_page(&db, &engine, id, &source, "42", 19, true).await?;
        server.await?;
        Ok(())
    }
}
