//! Mirror the signed-in Suwayomi library. Only the server talks to its linked AniList account.
use crate::db::{AppSettings, Database};
use crate::engine::{resolve_graphql_url, Connection, EngineManager};
use crate::providers::RemoteChapter;
use crate::reading::{cache_source, ChapterIndex};
use crate::trackers::{
    anilist::{parse_anilist_manga_id, AniListClient},
    TrackerAccount,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::Arc, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(60);
const PROFILE_REFRESH_SECS: i64 = 24 * 60 * 60;
const STATUSES: [&str; 6] = [
    "CURRENT",
    "COMPLETED",
    "PAUSED",
    "DROPPED",
    "PLANNING",
    "REPEATING",
];

fn deserialize_opt_i64<'de, D>(deserializer: D) -> std::result::Result<Option<i64>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    })
}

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
    #[serde(default)]
    pub track_ignored: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSearchHit {
    pub remote_id: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub summary: Option<String>,
    pub publishing_status: Option<String>,
    pub publishing_type: Option<String>,
    pub start_date: Option<String>,
    pub total_chapters: Option<i32>,
    pub tracking_url: Option<String>,
    pub confidence: f64,
    pub exact_match: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfo {
    pub categories: Vec<Category>,
    pub connected: bool,
    pub total: usize,
    pub tracked: usize,
    pub pending: usize,
    pub synced_at: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub order: i32,
    pub is_default_category: bool,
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
    #[serde(default, deserialize_with = "deserialize_opt_i64")]
    library_id: Option<i64>,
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
    #[serde(default)]
    last_page_read: i32,
    #[serde(default)]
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
      mangas(condition: {inLibrary: true}, first: 50, offset: $offset) {
        totalCount
        nodes {
          id title url thumbnailUrl sourceId source { name isNsfw }
          categories { nodes { id } }
          unreadCount
          chapters { totalCount nodes { id name chapterNumber isRead } }
          latestReadChapter { chapterNumber }
          lastReadChapter { id name chapterNumber isRead lastPageRead pageCount lastReadAt }
          #TRACKS
        }
      }
    }"#;

/// Return the AniList account linked on the active remote Suwayomi server (if any).
/// Returns a resolved profile (`viewer_id > 0`) when public metadata was fetched from AniList,
/// or a placeholder `"AniList (Suwayomi)"` (`viewer_id == 0`) while connected with no public entries yet.
pub fn linked_anilist_account(db: &Database) -> Result<Option<TrackerAccount>> {
    let key = scope(&db.get_settings()?);
    if key.is_empty() {
        return Ok(None);
    }
    db.with_conn(|conn| {
        type LinkedProfile = (bool, String, Option<i64>, Option<String>, Option<String>, Option<String>);
        let row: Option<LinkedProfile> =
            conn.query_row(
                "SELECT connected, synced_at, anilist_user_id, anilist_username, anilist_avatar_url, anilist_profile_updated_at
                 FROM suwayomi_libraries WHERE scope = ?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()?;
        let Some((connected, synced_at, user_id, username, avatar_url, profile_updated_at)) = row else {
            return Ok(None);
        };
        if !connected {
            return Ok(None);
        }
        let Some(name) = username.filter(|s| !s.trim().is_empty()) else {
            return Ok(Some(TrackerAccount {
                viewer_id: 0,
                username: "AniList (Suwayomi)".to_string(),
                avatar_url: None,
                updated_at: synced_at,
                source: "suwayomi".to_string(),
            }));
        };
        Ok(Some(TrackerAccount {
            viewer_id: user_id.unwrap_or(0),
            username: name,
            avatar_url: avatar_url.filter(|s| !s.trim().is_empty()),
            updated_at: profile_updated_at.unwrap_or(synced_at),
            source: "suwayomi".to_string(),
        }))
    })
}

pub fn save_linked_anilist_profile(db: &Database, account: &TrackerAccount) -> Result<()> {
    let key = scope(&db.get_settings()?);
    ensure!(
        !key.is_empty(),
        "Connect to a remote Suwayomi server first."
    );
    let now = chrono::Utc::now().to_rfc3339();
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE suwayomi_libraries
             SET anilist_user_id = ?2,
                 anilist_username = ?3,
                 anilist_avatar_url = ?4,
                 anilist_profile_updated_at = ?5
             WHERE scope = ?1",
            params![
                key,
                account.viewer_id,
                account.username,
                account.avatar_url,
                now
            ],
        )?;
        Ok(())
    })
}

fn should_refresh_profile(db: &Database, key: &str) -> Result<bool> {
    db.with_conn(|conn| {
        let row: Option<(Option<i64>, Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT anilist_user_id, anilist_username, anilist_profile_updated_at
                 FROM suwayomi_libraries WHERE scope = ?1 AND connected = 1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((Some(uid), Some(name), Some(ts))) = row else {
            return Ok(true);
        };
        if uid <= 0 || name.trim().is_empty() {
            return Ok(true);
        }
        let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(&ts) else {
            return Ok(true);
        };
        let age = chrono::Utc::now()
            .signed_duration_since(parsed.with_timezone(&chrono::Utc))
            .num_seconds();
        Ok(age >= PROFILE_REFRESH_SECS)
    })
}

fn cached_profile_user_id(db: &Database, key: &str) -> Result<Option<i64>> {
    db.with_conn(|conn| {
        let id: Option<i64> = conn
            .query_row(
                "SELECT anilist_user_id FROM suwayomi_libraries WHERE scope = ?1 AND connected = 1",
                [key],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(id.filter(|v| *v > 0))
    })
}

async fn fetch_fallback_library_ids(connection: &Connection, tracker_id: i64) -> Vec<i64> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct TrackLibNode {
        #[serde(default, deserialize_with = "deserialize_opt_i64")]
        library_id: Option<i64>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Resp {
        track_records: Nodes<TrackLibNode>,
    }

    let query = r#"
        query ($trackerId: Int!) {
          trackRecords(condition: { trackerId: $trackerId }, first: 10) {
            nodes { libraryId }
          }
        }"#;
    let Ok(resp) = connection
        .graphql::<Resp>(query, json!({ "trackerId": tracker_id }), TIMEOUT)
        .await
    else {
        return Vec::new();
    };
    resp.track_records
        .nodes
        .into_iter()
        .filter_map(|n| n.library_id.filter(|id| *id > 0))
        .collect()
}

async fn resolve_and_cache_profile(
    db: &Database,
    connection: &Connection,
    key: &str,
    tracker_id: i64,
    anilist: &AniListClient,
    candidate_library_ids: &[i64],
) {
    // 1. If we already know the user ID (from earlier detection or public username), refresh directly.
    if let Ok(Some(uid)) = cached_profile_user_id(db, key) {
        if let Ok(Some(fresh)) = anilist.fetch_public_user_by_id(uid).await {
            let _ = save_profile_for_scope(db, key, &fresh);
            return;
        }
    }

    // 2. Otherwise inspect AniList MediaList entry IDs (`libraryId`) from Suwayomi track records.
    let mut ids: Vec<i64> = Vec::new();
    let mut seen = HashSet::new();
    for &id in candidate_library_ids {
        if id > 0 && seen.insert(id) {
            ids.push(id);
            if ids.len() >= 8 {
                break;
            }
        }
    }
    if ids.is_empty() {
        for id in fetch_fallback_library_ids(connection, tracker_id).await {
            if id > 0 && seen.insert(id) {
                ids.push(id);
                if ids.len() >= 8 {
                    break;
                }
            }
        }
    }

    for lib_id in ids {
        match anilist.fetch_user_by_media_list_id(lib_id).await {
            Ok(Some(profile)) => {
                let _ = save_profile_for_scope(db, key, &profile);
                return;
            }
            Ok(None) => continue, // Entry may be private or deleted on AniList; try next
            Err(_) => break,      // Network/rate-limit error; retry on next sync
        }
    }
}

fn save_profile_for_scope(db: &Database, key: &str, account: &TrackerAccount) -> Result<()> {
    let now = chrono::Utc::now().to_rfc3339();
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE suwayomi_libraries
             SET anilist_user_id = ?2,
                 anilist_username = ?3,
                 anilist_avatar_url = ?4,
                 anilist_profile_updated_at = ?5
             WHERE scope = ?1",
            params![
                key,
                account.viewer_id,
                account.username,
                account.avatar_url,
                now
            ],
        )?;
        Ok(())
    })
}

pub async fn refresh_linked_anilist_profile(
    db: &Database,
    engine: &EngineManager,
    anilist: &AniListClient,
) -> Result<Option<TrackerAccount>> {
    let connection = engine.connection().await;
    let cfg = db.get_settings()?;
    let key = scope(&cfg);
    ensure!(
        !key.is_empty() && connection.matches(&cfg),
        "Connect to a remote Suwayomi server first."
    );
    let tracker_id: Option<i64> = db.with_conn(|conn| {
        let id: Option<i64> = conn
            .query_row(
                "SELECT tracker_id FROM suwayomi_libraries WHERE scope = ?1 AND connected = 1",
                [&key],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(id)
    })?;
    let Some(tid) = tracker_id else {
        return Ok(None);
    };
    let fallback_ids = fetch_fallback_library_ids(&connection, tid).await;
    resolve_and_cache_profile(db, &connection, &key, tid, anilist, &fallback_ids).await;
    linked_anilist_account(db)
}

pub async fn pull(
    db: &Database,
    engine: &EngineManager,
    anilist: &AniListClient,
) -> Result<LibraryInfo> {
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
        "trackRecords { nodes { id trackerId remoteId libraryId status score lastChapterRead totalChapters } }");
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

    // Release library_sync before querying external AniList HTTP so chapter/tracker pushes aren't blocked.
    drop(_guard);

    // Resolve and cache the linked AniList profile (username, avatar, userId) via public AniList
    // GraphQL so users already linked on Suwayomi never have to sign in a second time.
    if let Some(t) = tracker
        .as_ref()
        .filter(|t| t.is_logged_in && !t.is_token_expired)
    {
        if should_refresh_profile(db, &key).unwrap_or(true) {
            let candidate_ids: Vec<i64> = mangas
                .iter()
                .filter_map(|m| m.track_records.as_ref())
                .flat_map(|r| r.nodes.iter())
                .filter(|r| r.tracker_id == t.id)
                .filter_map(|r| r.library_id.filter(|id| *id > 0))
                .collect();
            resolve_and_cache_profile(db, &connection, &key, t.id, anilist, &candidate_ids).await;
        }
    }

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
        let connected = tracker.is_some_and(|t| t.is_logged_in && !t.is_token_expired);
        tx.execute(
            "INSERT INTO suwayomi_libraries(scope,categories_json,tracker_id,connected,synced_at)
             VALUES (?1,?2,?3,?4,?5) ON CONFLICT(scope) DO UPDATE SET
               categories_json=excluded.categories_json, tracker_id=excluded.tracker_id,
               connected=excluded.connected, synced_at=excluded.synced_at,
               anilist_user_id=CASE WHEN excluded.connected=1 THEN anilist_user_id ELSE NULL END,
               anilist_username=CASE WHEN excluded.connected=1 THEN anilist_username ELSE NULL END,
               anilist_avatar_url=CASE WHEN excluded.connected=1 THEN anilist_avatar_url ELSE NULL END,
               anilist_profile_updated_at=CASE WHEN excluded.connected=1 THEN anilist_profile_updated_at ELSE NULL END",
            params![key,serde_json::to_string(categories)?,tracker_id,connected,now],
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
                    anilist_id=CASE WHEN ?8 THEN anilist_id ELSE excluded.anilist_id END,
                    track_ignored=CASE WHEN NOT ?8 AND excluded.record_id IS NOT NULL THEN 0 ELSE track_ignored END",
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

fn strip_bracketed_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut depth_round = 0usize;
    let mut depth_square = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' => depth_round += 1,
            ')' => depth_round = depth_round.saturating_sub(1),
            '[' => depth_square += 1,
            ']' => depth_square = depth_square.saturating_sub(1),
            _ if depth_round == 0 && depth_square == 0 => out.push(ch),
            _ => {}
        }
    }
    let cleaned = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        raw.trim().to_string()
    } else {
        cleaned
    }
}

fn normalize_for_match(raw: &str) -> String {
    let stripped = strip_bracketed_tags(raw);
    let mut out = String::with_capacity(stripped.len());
    let mut prev_space = true;
    for ch in stripped.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

pub(crate) fn score_track_title(reference: &str, candidate: &str) -> f64 {
    let a = normalize_for_match(reference);
    let b = normalize_for_match(candidate);
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let a_tokens: HashSet<&str> = a.split_whitespace().collect();
    let b_tokens: HashSet<&str> = b.split_whitespace().collect();
    if a_tokens.is_empty() || b_tokens.is_empty() {
        return 0.0;
    }
    let inter = a_tokens.intersection(&b_tokens).count() as f64;
    if inter == 0.0 {
        return 0.0;
    }
    let union = a_tokens.union(&b_tokens).count() as f64;
    let dice = (2.0 * inter) / (a_tokens.len() as f64 + b_tokens.len() as f64);
    let jaccard = inter / union;
    (0.5 * dice + 0.5 * jaccard).clamp(0.0, 0.99)
}

async fn resolve_anilist_tracker_id(
    db: &Database,
    connection: &Connection,
    key: &str,
) -> Result<i64> {
    let cached: Option<i64> = db.with_conn(|conn| {
        let row: Option<(Option<i64>, bool)> = conn
            .query_row(
                "SELECT tracker_id, connected FROM suwayomi_libraries WHERE scope = ?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.and_then(|(id, connected)| if connected { id } else { None }))
    })?;
    if let Some(id) = cached {
        return Ok(id);
    }

    let trackers: Trackers = connection
        .graphql(
            "{ trackers { nodes { id name isLoggedIn isTokenExpired } } }",
            json!({}),
            TIMEOUT,
        )
        .await?;
    let tracker = trackers
        .trackers
        .nodes
        .into_iter()
        .find(|t| t.name.eq_ignore_ascii_case("AniList"))
        .context("AniList tracker is not available on this Suwayomi server.")?;
    ensure!(
        tracker.is_logged_in && !tracker.is_token_expired,
        "Sign in to AniList on your Suwayomi server first."
    );
    Ok(tracker.id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTrackSearchItem {
    remote_id: Value,
    title: String,
    #[serde(default)]
    cover_url: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    publishing_status: Option<String>,
    #[serde(default)]
    publishing_type: Option<String>,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    total_chapters: Option<i32>,
    #[serde(default)]
    tracking_url: Option<String>,
}

impl RawTrackSearchItem {
    fn remote_id_string(&self) -> Option<String> {
        match &self.remote_id {
            Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }
}

async fn run_suwayomi_tracker_search(
    connection: &Connection,
    tracker_id: i64,
    query: &str,
) -> Result<Vec<RawTrackSearchItem>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct SearchPayload {
        track_searches: Vec<RawTrackSearchItem>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Resp {
        search_tracker: SearchPayload,
    }

    let gql = r#"
        query SearchTracker($trackerId: Int!, $query: String!) {
          searchTracker(input: { trackerId: $trackerId, query: $query }) {
            trackSearches {
              remoteId
              title
              coverUrl
              summary
              publishingStatus
              publishingType
              startDate
              totalChapters
              trackingUrl
            }
          }
        }"#;

    let resp: Resp = connection
        .graphql(
            gql,
            json!({ "trackerId": tracker_id, "query": query }),
            TIMEOUT,
        )
        .await?;
    Ok(resp.search_tracker.track_searches)
}

/// Search AniList through the remote Suwayomi server (populating Suwayomi's TrackSearchTable
/// so `bindTrack` can link the chosen entry immediately). Supports normal titles, alternate
/// names, and direct AniList URLs / numeric IDs (`https://anilist.co/manga/30002` or `#30002`).
pub async fn search_anilist_tracker(
    db: &Database,
    engine: &EngineManager,
    anilist: &AniListClient,
    query: &str,
    reference_title: Option<&str>,
) -> Result<Vec<TrackSearchHit>> {
    let trimmed = query.trim();
    ensure!(
        !trimmed.is_empty(),
        "Enter a manga title or AniList URL to search."
    );
    let cfg = db.get_settings()?;
    let key = scope(&cfg);
    let connection = engine.connection().await;
    ensure!(
        !key.is_empty() && connection.matches(&cfg),
        "Connect to a remote Suwayomi server first."
    );
    let tracker_id = resolve_anilist_tracker_id(db, &connection, &key).await?;

    let mut pinned_remote_id: Option<String> = None;
    let mut raw_items: Vec<RawTrackSearchItem>;

    if let Some(anilist_id) = parse_anilist_manga_id(trimmed) {
        let target_id = anilist_id.to_string();
        pinned_remote_id = Some(target_id.clone());
        let titles = anilist
            .fetch_media_titles_by_id(anilist_id)
            .await?
            .with_context(|| format!("AniList manga #{anilist_id} was not found."))?;
        raw_items = run_suwayomi_tracker_search(&connection, tracker_id, &titles.0).await?;
        let found = raw_items
            .iter()
            .any(|item| item.remote_id_string().as_deref() == Some(target_id.as_str()));
        if !found {
            if let Some(eng) = titles
                .1
                .as_deref()
                .filter(|e| !e.eq_ignore_ascii_case(&titles.0))
            {
                let extra = run_suwayomi_tracker_search(&connection, tracker_id, eng).await?;
                for item in extra {
                    if let Some(rid) = item.remote_id_string() {
                        if !raw_items.iter().any(|existing| {
                            existing.remote_id_string().as_deref() == Some(rid.as_str())
                        }) {
                            raw_items.push(item);
                        }
                    }
                }
            }
        }
    } else {
        raw_items = run_suwayomi_tracker_search(&connection, tracker_id, trimmed).await?;
        if raw_items.is_empty() {
            let cleaned = strip_bracketed_tags(trimmed);
            if !cleaned.is_empty() && !cleaned.eq_ignore_ascii_case(trimmed) {
                raw_items = run_suwayomi_tracker_search(&connection, tracker_id, &cleaned).await?;
            }
        }
    }

    let ref_title = reference_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed);

    let mut seen = HashSet::new();
    let mut hits: Vec<TrackSearchHit> = Vec::new();
    for item in raw_items {
        let Some(rid) = item.remote_id_string() else {
            continue;
        };
        if !seen.insert(rid.clone()) {
            continue;
        }
        let is_pinned = pinned_remote_id.as_deref() == Some(rid.as_str());
        let confidence = if is_pinned {
            1.0
        } else {
            score_track_title(ref_title, &item.title)
        };
        hits.push(TrackSearchHit {
            remote_id: rid,
            title: item.title,
            cover_url: item.cover_url.filter(|s| !s.trim().is_empty()),
            summary: item.summary.filter(|s| !s.trim().is_empty()),
            publishing_status: item.publishing_status.filter(|s| !s.trim().is_empty()),
            publishing_type: item.publishing_type.filter(|s| !s.trim().is_empty()),
            start_date: item.start_date.filter(|s| !s.trim().is_empty()),
            total_chapters: item.total_chapters.filter(|n| *n > 0),
            tracking_url: item.tracking_url.filter(|s| !s.trim().is_empty()),
            confidence,
            exact_match: is_pinned || confidence >= 0.92,
        });
    }

    hits.sort_by(|a, b| {
        b.exact_match
            .cmp(&a.exact_match)
            .then_with(|| b.confidence.total_cmp(&a.confidence))
    });

    Ok(hits)
}

/// Bind a remote Suwayomi library entry to an AniList `remote_id` on the Suwayomi server,
/// immediately sync higher local progress if present, and update Koosuto's SQLite tables.
pub async fn bind_anilist_track(
    db: &Database,
    engine: &EngineManager,
    anilist: &AniListClient,
    entry_id: i64,
    remote_id: &str,
) -> Result<()> {
    let _guard = engine.library_sync.lock().await;
    let remote_id_trimmed = remote_id.trim();
    let media_id: i64 = remote_id_trimmed
        .parse()
        .ok()
        .filter(|id| *id > 0)
        .context("Invalid AniList manga ID.")?;

    let cfg = db.get_settings()?;
    let key = scope(&cfg);
    let connection = engine.connection().await;
    ensure!(
        !key.is_empty() && connection.matches(&cfg),
        "Connect to a remote Suwayomi server first."
    );
    let tracker_id = resolve_anilist_tracker_id(db, &connection, &key).await?;

    let (manga_id, existing_record_id, existing_anilist_id, local_progress, private_mode): (
        i64,
        Option<i64>,
        Option<i64>,
        i32,
        bool,
    ) = db
        .with_conn(|conn| {
            conn.query_row(
                "SELECT s.manga_id, s.record_id, s.anilist_id, e.progress, e.private_mode
             FROM suwayomi_items s
             JOIN library_entries e ON e.id = s.entry_id
             WHERE s.scope = ?1 AND s.entry_id = ?2 AND s.active = 1",
                params![key, entry_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get::<_, i32>(4)? != 0,
                    ))
                },
            )
            .optional()
            .map_err(Into::into)
        })?
        .context("This manga is not linked to the active remote Suwayomi server.")?;

    // If re-matching to a different AniList ID, cleanly unbind the old server record first.
    if let Some(old_rec) = existing_record_id {
        if existing_anilist_id != Some(media_id) {
            let _: Value = connection
                .graphql(
                    "mutation ($input: UnbindTrackInput!) { unbindTrack(input: $input) { trackRecord { id } } }",
                    json!({ "input": { "recordId": old_rec, "deleteRemoteTrack": false } }),
                    TIMEOUT,
                )
                .await?;
        }
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct BindPayload {
        track_record: Track,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct BindResp {
        bind_track: BindPayload,
    }

    let bind_resp: BindResp = connection
        .graphql(
            r#"mutation ($input: BindTrackInput!) {
                bindTrack(input: $input) {
                  trackRecord {
                    id trackerId remoteId libraryId status score lastChapterRead totalChapters
                  }
                }
              }"#,
            json!({
                "input": {
                    "mangaId": manga_id,
                    "trackerId": tracker_id,
                    "remoteId": remote_id_trimmed,
                }
            }),
            TIMEOUT,
        )
        .await?;

    let rec = bind_resp.bind_track.track_record;
    let remote_progress = rec.last_chapter_read.max(0.0) as i32;
    let mut final_progress = remote_progress.max(local_progress);
    let mut final_status = rec
        .status
        .checked_sub(1)
        .and_then(|i| STATUSES.get(i))
        .copied()
        .unwrap_or(if final_progress > 0 {
            "CURRENT"
        } else {
            "PLANNING"
        });

    // Push higher local progress to AniList through Suwayomi immediately when not private/incognito.
    if !cfg.incognito_mode && !private_mode && local_progress > remote_progress {
        let mut update_input = json!({
            "recordId": rec.id,
            "lastChapterRead": local_progress,
        });
        if cfg.auto_move_planning_to_reading && final_status == "PLANNING" && local_progress >= 1 {
            update_input["status"] = json!(1); // READING
            final_status = "CURRENT";
        }
        if connection
            .graphql::<Value>(
                "mutation ($input: UpdateTrackInput!) { updateTrack(input: $input) { trackRecord { id } } }",
                json!({ "input": update_input }),
                TIMEOUT,
            )
            .await
            .is_err()
        {
            final_progress = remote_progress;
        }
    }

    let total = (rec.total_chapters > 0).then_some(rec.total_chapters);
    let score = (rec.score > 0.0).then_some(rec.score / 10.0);
    let now = chrono::Utc::now().to_rfc3339();

    db.with_conn(|conn| {
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE suwayomi_items
             SET record_id = ?3, anilist_id = ?4, track_ignored = 0, pending_json = NULL
             WHERE scope = ?1 AND entry_id = ?2",
            params![key, entry_id, rec.id, media_id],
        )?;
        tx.execute(
            "UPDATE library_entries
             SET local_only = 0,
                 status = ?2,
                 progress = MAX(progress, ?3),
                 total_chapters = COALESCE(?4, total_chapters),
                 score = COALESCE(?5, score),
                 local_updated_at = ?6
             WHERE id = ?1",
            params![entry_id, final_status, final_progress, total, score, now],
        )?;
        tx.commit()?;
        Ok(())
    })?;

    // If we didn't have the linked AniList profile cached yet, resolve it right away from this new record.
    if let Some(lib_id) = rec.library_id.filter(|id| *id > 0) {
        if cached_profile_user_id(db, &key).ok().flatten().is_none() {
            if let Ok(Some(profile)) = anilist.fetch_user_by_media_list_id(lib_id).await {
                let _ = save_profile_for_scope(db, &key, &profile);
            }
        }
    }

    Ok(())
}

/// Unbind an AniList track record on the remote Suwayomi server (keeps the AniList list entry intact).
pub async fn unbind_anilist_track(
    db: &Database,
    engine: &EngineManager,
    entry_id: i64,
) -> Result<()> {
    let _guard = engine.library_sync.lock().await;
    let cfg = db.get_settings()?;
    let key = scope(&cfg);
    let connection = engine.connection().await;
    ensure!(
        !key.is_empty() && connection.matches(&cfg),
        "Connect to a remote Suwayomi server first."
    );

    let record_id: Option<i64> = db.with_conn(|conn| {
        conn.query_row(
            "SELECT record_id FROM suwayomi_items WHERE scope = ?1 AND entry_id = ?2 AND active = 1",
            params![key, entry_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(Into::into)
    })?
    .flatten();

    if let Some(rec_id) = record_id {
        let _: Value = connection
            .graphql(
                "mutation ($input: UnbindTrackInput!) { unbindTrack(input: $input) { trackRecord { id } } }",
                json!({ "input": { "recordId": rec_id, "deleteRemoteTrack": false } }),
                TIMEOUT,
            )
            .await?;
    }

    db.with_conn(|conn| {
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE suwayomi_items SET record_id = NULL, anilist_id = NULL, pending_json = NULL
             WHERE scope = ?1 AND entry_id = ?2",
            params![key, entry_id],
        )?;
        tx.execute(
            "UPDATE library_entries SET local_only = 1
             WHERE id = ?1 AND suwayomi_only = 1 AND anilist_id IS NULL",
            params![entry_id],
        )?;
        tx.commit()?;
        Ok(())
    })?;

    Ok(())
}

/// Mark or unmark an untracked Suwayomi entry as "Not on AniList / Skip" so bulk Retrack ignores it.
pub fn set_track_ignored(db: &Database, entry_id: i64, ignored: bool) -> Result<()> {
    let key = scope(&db.get_settings()?);
    ensure!(
        !key.is_empty(),
        "Connect to a remote Suwayomi server first."
    );
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE suwayomi_items SET track_ignored = ?3 WHERE scope = ?1 AND entry_id = ?2",
            params![key, entry_id, i32::from(ignored)],
        )?;
        Ok(())
    })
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
        let paths = AppPaths::from_root(root.clone(), true).unwrap();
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
        let chapter = |id, n: f64, read| {
            json!({
                "id":id, "name":format!("Ch. {n}"), "chapterNumber":n,
                "isRead":read, "pageCount":20, "lastPageRead":0
            })
        };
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
            Ok(serde_json::to_value(
                crate::reading::library(&db)?.remove(0),
            )?)
        };
        let caught_up = pull_row(&m)?;
        assert_eq!(caught_up["unreadCount"], 0);
        assert!(caught_up["resume"].is_null());
        m["chapters"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(chapter(46, 6., false));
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
        let anilist_client = AniListClient::new();
        let report = pull(&db, &engine, &anilist_client).await?;
        assert_eq!(
            (report.total, report.tracked, report.connected),
            (2, 0, false)
        );
        assert_eq!(report.categories[0].id, 0);
        assert_eq!(report.categories.len(), 2);
        assert!(pull(&db, &engine, &anilist_client).await.is_err());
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

    #[tokio::test]
    async fn pull_resolves_and_caches_linked_anilist_profile_without_double_login() -> Result<()> {
        let suwayomi_listener = TcpListener::bind("127.0.0.1:0").await?;
        let anilist_listener = TcpListener::bind("127.0.0.1:0").await?;
        let (db, _, engine) = fixture(&format!("http://{}", suwayomi_listener.local_addr()?));
        let anilist_client =
            AniListClient::with_graphql_url(format!("http://{}", anilist_listener.local_addr()?));

        let suwayomi_srv = tokio::spawn(async move {
            for step in 0..3 {
                let (mut stream, _) = suwayomi_listener.accept().await.unwrap();
                let (_, _, _body) = read_request(&mut stream).await;
                let reply = match step {
                    0 => json!({"data":{"categories":{"nodes":[
                        {"id":0,"order":0,"name":"Default","isDefaultCategory":true}
                    ]}}}),
                    1 => json!({"data":{"trackers":{"nodes":[
                        {"id":2,"name":"AniList","isLoggedIn":true,"isTokenExpired":false}
                    ]}}}),
                    _ => {
                        let mut m = manga(1);
                        m["trackRecords"]["nodes"][1]["libraryId"] = json!("987654");
                        json!({"data":{"mangas":{"totalCount":1,"nodes":[m]}}})
                    }
                };
                write_response(&mut stream, "200 OK", &[], reply.to_string().as_bytes()).await;
            }
        });

        let anilist_srv = tokio::spawn(async move {
            let (mut stream, _) = anilist_listener.accept().await.unwrap();
            let (_, _, body) = read_request(&mut stream).await;
            let doc: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(doc["variables"]["id"], 987654);
            let reply = json!({
                "data": {
                    "MediaList": {
                        "user": {
                            "id": 12345,
                            "name": "RemoteReader",
                            "avatar": {
                                "large": "https://s4.anilist.co/avatar/large/12345.png",
                                "medium": "https://s4.anilist.co/avatar/medium/12345.png"
                            }
                        }
                    }
                }
            });
            write_response(&mut stream, "200 OK", &[], reply.to_string().as_bytes()).await;
        });

        let report = pull(&db, &engine, &anilist_client).await?;
        assert!(report.connected);
        suwayomi_srv.await?;
        anilist_srv.await?;

        // No direct AniList login was performed, yet linked account is resolved with avatar!
        assert!(get_account(&db)?.is_none());
        let linked = linked_anilist_account(&db)?.expect("linked AniList profile");
        assert_eq!(linked.viewer_id, 12345);
        assert_eq!(linked.username, "RemoteReader");
        assert_eq!(
            linked.avatar_url.as_deref(),
            Some("https://s4.anilist.co/avatar/large/12345.png")
        );
        assert_eq!(linked.source, "suwayomi");
        Ok(())
    }

    #[test]
    fn title_scoring_prevents_spinoff_false_positives_and_matches_editions() {
        assert_eq!(score_track_title("Solo Leveling", "Solo Leveling"), 1.0);
        assert_eq!(
            score_track_title("Solo Leveling (Official)", "Solo Leveling"),
            1.0
        );
        assert_eq!(score_track_title("Berserk [Colored]", "Berserk"), 1.0);
        assert!(
            score_track_title("Berserk", "Berserk: The Flame Dragon Knight") < 0.5,
            "spin-offs must not be marked high confidence"
        );
        assert!(score_track_title("Chainsaw Man", "Jujutsu Kaisen") == 0.0);
    }

    #[tokio::test]
    async fn search_bind_unbind_and_ignore_suwayomi_anilist_track() -> Result<()> {
        let suwayomi_listener = TcpListener::bind("127.0.0.1:0").await?;
        let anilist_listener = TcpListener::bind("127.0.0.1:0").await?;
        let (db, cfg, engine) = fixture(&format!("http://{}", suwayomi_listener.local_addr()?));
        let connection = engine.connection().await;
        let anilist_client =
            AniListClient::with_graphql_url(format!("http://{}", anilist_listener.local_addr()?));

        // Seed an untracked Suwayomi manga with 5 chapters read locally
        let mut m = manga(1);
        m["trackRecords"] = json!({"nodes": []});
        m["latestReadChapter"] = json!({"chapterNumber": 5.0});
        let rows = [serde_json::from_value(m)?];
        merge(&db, &cfg, &connection, &[], Some(&anilist()), &rows)?;

        let entry = list_library_entries(&db)?.remove(0);
        assert!(entry.local_only);
        assert!(!entry.suwayomi.as_ref().unwrap().tracked);
        assert!(!entry.suwayomi.as_ref().unwrap().track_ignored);

        // Failsafe: mark ignored ("Not on AniList") and un-ignore
        set_track_ignored(&db, entry.id, true)?;
        assert!(
            list_library_entries(&db)?[0]
                .suwayomi
                .as_ref()
                .unwrap()
                .track_ignored
        );
        set_track_ignored(&db, entry.id, false)?;
        assert!(
            !list_library_entries(&db)?[0]
                .suwayomi
                .as_ref()
                .unwrap()
                .track_ignored
        );

        let suwayomi_srv = tokio::spawn(async move {
            for step in 0..4 {
                let (mut stream, _) = suwayomi_listener.accept().await.unwrap();
                let (_, _, body) = read_request(&mut stream).await;
                let doc: Value = serde_json::from_slice(&body).unwrap();
                let reply = match step {
                    0 => {
                        // searchTracker via pasted AniList URL (resolved title "Berserk")
                        assert_eq!(doc["variables"]["trackerId"], 2);
                        assert_eq!(doc["variables"]["query"], "Berserk");
                        json!({"data":{"searchTracker":{"trackSearches":[
                            {"remoteId":"30002","title":"Berserk","totalChapters":380,"publishingType":"MANGA"},
                            {"remoteId":"99999","title":"Berserk: Flame Dragon","totalChapters":10,"publishingType":"NOVEL"}
                        ]}}})
                    }
                    1 => {
                        // bindTrack
                        assert_eq!(doc["variables"]["input"]["mangaId"], 1);
                        assert_eq!(doc["variables"]["input"]["trackerId"], 2);
                        assert_eq!(doc["variables"]["input"]["remoteId"], "30002");
                        json!({"data":{"bindTrack":{"trackRecord":{
                            "id":77,"trackerId":2,"remoteId":"30002","libraryId":"555001",
                            "status":5,"score":0.0,"lastChapterRead":0.0,"totalChapters":380
                        }}}})
                    }
                    2 => {
                        // Immediate progress sync since local progress (5) > remote (0)
                        assert_eq!(doc["variables"]["input"]["recordId"], 77);
                        assert_eq!(doc["variables"]["input"]["lastChapterRead"], 5);
                        assert_eq!(doc["variables"]["input"]["status"], 1);
                        json!({"data":{"updateTrack":{"trackRecord":{"id":77}}}})
                    }
                    _ => {
                        // unbindTrack
                        assert_eq!(doc["variables"]["input"]["recordId"], 77);
                        assert_eq!(doc["variables"]["input"]["deleteRemoteTrack"], false);
                        json!({"data":{"unbindTrack":{"trackRecord":{"id":77}}}})
                    }
                };
                write_response(&mut stream, "200 OK", &[], reply.to_string().as_bytes()).await;
            }
        });

        let anilist_srv = tokio::spawn(async move {
            for step in 0..2 {
                let (mut stream, _) = anilist_listener.accept().await.unwrap();
                let (_, _, body) = read_request(&mut stream).await;
                let doc: Value = serde_json::from_slice(&body).unwrap();
                let reply = if step == 0 {
                    assert_eq!(doc["variables"]["id"], 30002);
                    json!({"data":{"Media":{"title":{"romaji":"Berserk","english":"Berserk","native":"ベルセルク"}}}})
                } else {
                    assert_eq!(doc["variables"]["id"], 555001);
                    json!({"data":{"MediaList":{"user":{"id":99,"name":"GutsFan","avatar":{"large":"https://cdn/guts.png","medium":null}}}}})
                };
                write_response(&mut stream, "200 OK", &[], reply.to_string().as_bytes()).await;
            }
        });

        // Search by pasted AniList URL (different-name failsafe)
        let hits = search_anilist_tracker(
            &db,
            &engine,
            &anilist_client,
            "https://anilist.co/manga/30002/Berserk/",
            Some("Edition"),
        )
        .await?;
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].remote_id, "30002");
        assert!(hits[0].exact_match);

        // Bind track -> pushes progress 5 & moves to CURRENT, caches AniList profile
        bind_anilist_track(&db, &engine, &anilist_client, entry.id, "30002").await?;
        let after_bind = list_library_entries(&db)?.remove(0);
        assert!(!after_bind.local_only);
        assert_eq!(after_bind.anilist_id, Some(30002));
        assert_eq!(after_bind.progress, 5);
        assert_eq!(after_bind.status, "CURRENT");
        assert!(after_bind.suwayomi.as_ref().unwrap().tracked);
        assert_eq!(linked_anilist_account(&db)?.unwrap().username, "GutsFan");

        // Unbind track -> reverts to untracked local_only
        unbind_anilist_track(&db, &engine, entry.id).await?;
        let after_unbind = list_library_entries(&db)?.remove(0);
        assert!(after_unbind.local_only);
        assert!(!after_unbind.suwayomi.as_ref().unwrap().tracked);

        suwayomi_srv.await?;
        anilist_srv.await?;
        Ok(())
    }
}
