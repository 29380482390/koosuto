use crate::db::Database;
use anyhow::{anyhow, Context, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondaryTrackerAccount {
    pub provider: String, // "mal" | "mangaupdates"
    pub username: String,
    pub enabled: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondaryTrackerLink {
    pub library_entry_id: i64,
    pub provider: String,
    pub remote_id: String,
    pub remote_title: String,
    pub remote_url: Option<String>,
    pub last_synced_chapter: Option<i32>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondarySearchHit {
    pub provider: String,
    pub remote_id: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub remote_url: Option<String>,
    pub year: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecondaryMirrorReport {
    pub provider: String,
    pub synced: bool,
    pub message: String,
}

pub fn map_anilist_status_to_mal(status: &str) -> &'static str {
    match status.to_ascii_uppercase().as_str() {
        "CURRENT" | "REPEATING" => "reading",
        "COMPLETED" => "completed",
        "PAUSED" => "on_hold",
        "DROPPED" => "dropped",
        _ => "plan_to_read",
    }
}

pub fn map_anilist_status_to_mu_list_id(status: &str) -> i64 {
    // MangaUpdates default list IDs:
    // 0 = Reading, 1 = Wish List, 2 = Complete, 3 = Unfinished, 4 = On Hold
    match status.to_ascii_uppercase().as_str() {
        "CURRENT" | "REPEATING" => 0,
        "COMPLETED" => 2,
        "DROPPED" => 3,
        "PAUSED" => 4,
        _ => 1,
    }
}

pub fn list_accounts(db: &Database) -> Result<Vec<SecondaryTrackerAccount>> {
    db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT provider, COALESCE(username, ''), enabled, updated_at FROM secondary_tracker_accounts ORDER BY provider ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SecondaryTrackerAccount {
                    provider: r.get(0)?,
                    username: r.get(1)?,
                    enabled: r.get::<_, i32>(2)? != 0,
                    updated_at: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

pub fn save_account(
    db: &Database,
    provider: &str,
    access_token: &str,
    username: &str,
    enabled: bool,
) -> Result<SecondaryTrackerAccount> {
    let prov = normalize_provider(provider)?;
    let now = chrono::Utc::now().to_rfc3339();
    db.with_conn(|conn| {
        conn.execute(
            r#"
            INSERT INTO secondary_tracker_accounts (provider, access_token, username, enabled, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(provider) DO UPDATE SET
                access_token = excluded.access_token,
                username = excluded.username,
                enabled = excluded.enabled,
                updated_at = excluded.updated_at
            "#,
            params![prov, access_token.trim(), username.trim(), if enabled { 1 } else { 0 }, now],
        )?;
        Ok(SecondaryTrackerAccount {
            provider: prov.to_string(),
            username: username.trim().to_string(),
            enabled,
            updated_at: now,
        })
    })
}

pub fn set_account_enabled(db: &Database, provider: &str, enabled: bool) -> Result<()> {
    let prov = normalize_provider(provider)?;
    let now = chrono::Utc::now().to_rfc3339();
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE secondary_tracker_accounts SET enabled = ?2, updated_at = ?3 WHERE provider = ?1",
            params![prov, if enabled { 1 } else { 0 }, now],
        )?;
        Ok(())
    })
}

pub fn disconnect_account(db: &Database, provider: &str) -> Result<()> {
    let prov = normalize_provider(provider)?;
    db.with_conn(|conn| {
        conn.execute(
            "DELETE FROM secondary_tracker_accounts WHERE provider = ?1",
            params![prov],
        )?;
        Ok(())
    })
}

fn get_account_token(db: &Database, provider: &str) -> Result<Option<(String, bool)>> {
    let prov = normalize_provider(provider)?;
    db.with_conn(|conn| {
        conn.query_row(
            "SELECT access_token, enabled FROM secondary_tracker_accounts WHERE provider = ?1",
            params![prov],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)? != 0)),
        )
        .optional()
        .map_err(Into::into)
    })
}

pub fn get_entry_links(db: &Database, entry_id: i64) -> Result<Vec<SecondaryTrackerLink>> {
    db.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT library_entry_id, provider, remote_id, remote_title, remote_url, last_synced_chapter, updated_at
             FROM secondary_tracker_links WHERE library_entry_id = ?1 ORDER BY provider ASC",
        )?;
        let rows = stmt
            .query_map(params![entry_id], |r| {
                Ok(SecondaryTrackerLink {
                    library_entry_id: r.get(0)?,
                    provider: r.get(1)?,
                    remote_id: r.get(2)?,
                    remote_title: r.get(3)?,
                    remote_url: r.get(4)?,
                    last_synced_chapter: r.get(5)?,
                    updated_at: r.get(6)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

pub fn upsert_entry_link(
    db: &Database,
    entry_id: i64,
    provider: &str,
    remote_id: &str,
    remote_title: &str,
    remote_url: Option<&str>,
    last_synced_chapter: Option<i32>,
) -> Result<SecondaryTrackerLink> {
    let prov = normalize_provider(provider)?;
    let now = chrono::Utc::now().to_rfc3339();
    db.with_conn(|conn| {
        conn.execute(
            r#"
            INSERT INTO secondary_tracker_links
                (library_entry_id, provider, remote_id, remote_title, remote_url, last_synced_chapter, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(library_entry_id, provider) DO UPDATE SET
                remote_id = excluded.remote_id,
                remote_title = excluded.remote_title,
                remote_url = excluded.remote_url,
                last_synced_chapter = COALESCE(excluded.last_synced_chapter, secondary_tracker_links.last_synced_chapter),
                updated_at = excluded.updated_at
            "#,
            params![
                entry_id,
                prov,
                remote_id.trim(),
                remote_title.trim(),
                remote_url,
                last_synced_chapter,
                now
            ],
        )?;
        Ok(SecondaryTrackerLink {
            library_entry_id: entry_id,
            provider: prov.to_string(),
            remote_id: remote_id.trim().to_string(),
            remote_title: remote_title.trim().to_string(),
            remote_url: remote_url.map(String::from),
            last_synced_chapter,
            updated_at: now,
        })
    })
}

pub fn unlink_entry(db: &Database, entry_id: i64, provider: &str) -> Result<()> {
    let prov = normalize_provider(provider)?;
    db.with_conn(|conn| {
        conn.execute(
            "DELETE FROM secondary_tracker_links WHERE library_entry_id = ?1 AND provider = ?2",
            params![entry_id, prov],
        )?;
        Ok(())
    })
}

fn normalize_provider(raw: &str) -> Result<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mal" | "myanimelist" => Ok("mal"),
        "mu" | "mangaupdates" => Ok("mangaupdates"),
        other => Err(anyhow!("Unsupported secondary tracker provider: {other}")),
    }
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("Koosuto/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(Into::into)
}

/// Validates a MyAnimeList OAuth2 Bearer access token against `/v2/users/@me`.
pub async fn connect_mal_token(db: &Database, token: &str) -> Result<SecondaryTrackerAccount> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("MyAnimeList access token cannot be empty."));
    }
    let client = http_client()?;
    let resp = client
        .get("https://api.myanimelist.net/v2/users/@me")
        .bearer_auth(trimmed)
        .send()
        .await
        .context("Failed reaching MyAnimeList API")?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "MyAnimeList rejected the token (HTTP {}).",
            resp.status()
        ));
    }
    let val: Value = resp.json().await.context("Invalid MAL user payload")?;
    let username = val
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("MAL User");
    save_account(db, "mal", trimmed, username, true)
}

/// Logs in to MangaUpdates using username + password via `PUT /v1/account/login`
/// and stores only the returned session token (never the password).
pub async fn connect_mangaupdates_login(
    db: &Database,
    username: &str,
    password: &str,
) -> Result<SecondaryTrackerAccount> {
    if username.trim().is_empty() || password.is_empty() {
        return Err(anyhow!("MangaUpdates username and password are required."));
    }
    let client = http_client()?;
    let resp = client
        .put("https://api.mangaupdates.com/v1/account/login")
        .json(&serde_json::json!({
            "username": username.trim(),
            "password": password,
        }))
        .send()
        .await
        .context("Failed reaching MangaUpdates API")?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "MangaUpdates login failed (HTTP {}). Check credentials.",
            resp.status()
        ));
    }
    let val: Value = resp
        .json()
        .await
        .context("Invalid MangaUpdates login response")?;
    let session_token = val
        .pointer("/context/session_token")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("MangaUpdates did not return a session_token."))?;
    let resolved_name = val
        .pointer("/context/uid")
        .map(|_| username.trim())
        .unwrap_or(username.trim());
    save_account(db, "mangaupdates", session_token, resolved_name, true)
}

/// Searches MyAnimeList or MangaUpdates by title for linking.
pub async fn search_tracker(
    db: &Database,
    provider: &str,
    query: &str,
) -> Result<Vec<SecondarySearchHit>> {
    let prov = normalize_provider(provider)?;
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let client = http_client()?;

    if prov == "mal" {
        let Some((token, _)) = get_account_token(db, "mal")? else {
            return Err(anyhow!(
                "Connect MyAnimeList in Settings first to search MAL."
            ));
        };
        let resp = client
            .get("https://api.myanimelist.net/v2/manga")
            .bearer_auth(&token)
            .query(&[
                ("q", q),
                ("limit", "8"),
                ("fields", "id,title,main_picture,start_date"),
            ])
            .send()
            .await
            .context("MAL search request failed")?;
        if !resp.status().is_success() {
            return Err(anyhow!("MAL search returned HTTP {}", resp.status()));
        }
        let val: Value = resp.json().await?;
        let mut hits = Vec::new();
        if let Some(arr) = val.get("data").and_then(Value::as_array) {
            for item in arr {
                let Some(node) = item.get("node") else {
                    continue;
                };
                let Some(id) = node.get("id").and_then(Value::as_i64) else {
                    continue;
                };
                let title = node
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("Untitled")
                    .to_string();
                let cover = node
                    .pointer("/main_picture/medium")
                    .or_else(|| node.pointer("/main_picture/large"))
                    .and_then(Value::as_str)
                    .map(String::from);
                let year = node
                    .get("start_date")
                    .and_then(Value::as_str)
                    .map(|s| s.chars().take(4).collect());
                hits.push(SecondarySearchHit {
                    provider: "mal".to_string(),
                    remote_id: id.to_string(),
                    title,
                    cover_url: cover,
                    remote_url: Some(format!("https://myanimelist.net/manga/{id}")),
                    year,
                });
            }
        }
        return Ok(hits);
    }

    // MangaUpdates public v1 series search (works even before login!)
    let resp = client
        .post("https://api.mangaupdates.com/v1/series/search")
        .json(&serde_json::json!({
            "search": q,
            "perpage": 8
        }))
        .send()
        .await
        .context("MangaUpdates search failed")?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "MangaUpdates search returned HTTP {}",
            resp.status()
        ));
    }
    let val: Value = resp.json().await?;
    let mut hits = Vec::new();
    if let Some(arr) = val.get("results").and_then(Value::as_array) {
        for item in arr {
            let Some(rec) = item.get("record") else {
                continue;
            };
            let Some(id) = rec.get("series_id").and_then(Value::as_i64) else {
                continue;
            };
            let title = rec
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("Untitled")
                .to_string();
            let cover = rec
                .pointer("/image/url/thumb")
                .or_else(|| rec.pointer("/image/url/original"))
                .and_then(Value::as_str)
                .map(String::from);
            let url = rec
                .get("url")
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| Some(format!("https://www.mangaupdates.com/series.html?id={id}")));
            let year = rec.get("year").and_then(Value::as_str).map(String::from);
            hits.push(SecondarySearchHit {
                provider: "mangaupdates".to_string(),
                remote_id: id.to_string(),
                title,
                cover_url: cover,
                remote_url: url,
                year,
            });
        }
    }
    Ok(hits)
}

/// Mirrors progress & status to any enabled secondary trackers linked to `entry_id`.
/// Automatically no-ops when global Incognito or per-manga Private mode is active.
pub async fn mirror_progress(
    db: &Database,
    entry_id: i64,
    chapter_progress: i32,
    anilist_status: &str,
    incognito: bool,
    private_mode: bool,
) -> Vec<SecondaryMirrorReport> {
    if incognito || private_mode {
        return Vec::new();
    }
    let Ok(links) = get_entry_links(db, entry_id) else {
        return Vec::new();
    };
    if links.is_empty() {
        return Vec::new();
    }
    let Ok(client) = http_client() else {
        return Vec::new();
    };

    let mut reports = Vec::new();
    for link in links {
        let Ok(Some((token, enabled))) = get_account_token(db, &link.provider) else {
            continue;
        };
        if !enabled || token.trim().is_empty() {
            continue;
        }

        if link.provider == "mal" {
            let url = format!(
                "https://api.myanimelist.net/v2/manga/{}/my_list_status",
                link.remote_id
            );
            let mal_status = map_anilist_status_to_mal(anilist_status);
            let res = client
                .put(&url)
                .bearer_auth(&token)
                .form(&[
                    ("status", mal_status),
                    ("num_chapters_read", &chapter_progress.to_string()),
                ])
                .send()
                .await;
            match res {
                Ok(r) if r.status().is_success() => {
                    let _ = upsert_entry_link(
                        db,
                        entry_id,
                        "mal",
                        &link.remote_id,
                        &link.remote_title,
                        link.remote_url.as_deref(),
                        Some(chapter_progress),
                    );
                    reports.push(SecondaryMirrorReport {
                        provider: "mal".to_string(),
                        synced: true,
                        message: format!("Mirrored Ch. {chapter_progress} to MyAnimeList"),
                    });
                }
                Ok(r) => reports.push(SecondaryMirrorReport {
                    provider: "mal".to_string(),
                    synced: false,
                    message: format!("MAL sync HTTP {}", r.status()),
                }),
                Err(e) => reports.push(SecondaryMirrorReport {
                    provider: "mal".to_string(),
                    synced: false,
                    message: e.to_string(),
                }),
            }
        } else if link.provider == "mangaupdates" {
            let Ok(series_id) = link.remote_id.parse::<i64>() else {
                continue;
            };
            let list_id = map_anilist_status_to_mu_list_id(anilist_status);
            let payload = serde_json::json!([{
                "series": { "id": series_id },
                "list_id": list_id,
                "status": { "chapter": chapter_progress }
            }]);
            // Update existing list item, or add if not on list yet
            let res = client
                .post("https://api.mangaupdates.com/v1/lists/series/update")
                .bearer_auth(&token)
                .json(&payload)
                .send()
                .await;
            let ok = match res {
                Ok(r) if r.status().is_success() => true,
                _ => client
                    .post("https://api.mangaupdates.com/v1/lists/series")
                    .bearer_auth(&token)
                    .json(&payload)
                    .send()
                    .await
                    .map(|r| r.status().is_success())
                    .unwrap_or(false),
            };
            if ok {
                let _ = upsert_entry_link(
                    db,
                    entry_id,
                    "mangaupdates",
                    &link.remote_id,
                    &link.remote_title,
                    link.remote_url.as_deref(),
                    Some(chapter_progress),
                );
                reports.push(SecondaryMirrorReport {
                    provider: "mangaupdates".to_string(),
                    synced: true,
                    message: format!("Mirrored Ch. {chapter_progress} to MangaUpdates"),
                });
            } else {
                reports.push(SecondaryMirrorReport {
                    provider: "mangaupdates".to_string(),
                    synced: false,
                    message: "MangaUpdates sync failed".to_string(),
                });
            }
        }
    }

    reports
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trackers::sync_queue;

    #[test]
    fn maps_statuses_and_persists_accounts_and_links() {
        assert_eq!(map_anilist_status_to_mal("CURRENT"), "reading");
        assert_eq!(map_anilist_status_to_mal("PAUSED"), "on_hold");
        assert_eq!(map_anilist_status_to_mu_list_id("COMPLETED"), 2);
        assert_eq!(map_anilist_status_to_mu_list_id("PLANNING"), 1);

        let dir = std::env::temp_dir().join(format!("koosuto_sec_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = Database::open(&dir.join("app.db")).expect("open db");

        let acct =
            save_account(&db, "mal", "secret-token", "test_mal_user", true).expect("save mal");
        assert_eq!(acct.provider, "mal");
        assert_eq!(acct.username, "test_mal_user");
        assert_eq!(list_accounts(&db).expect("list").len(), 1);

        let entry_id = sync_queue::create_local_entry(&db, "Vagabond", None, false).expect("entry");
        let link = upsert_entry_link(
            &db,
            entry_id,
            "mangaupdates",
            "387",
            "Vagabond",
            Some("https://www.mangaupdates.com/series.html?id=387"),
            Some(120),
        )
        .expect("link");
        assert_eq!(link.remote_id, "387");
        assert_eq!(get_entry_links(&db, entry_id).expect("links").len(), 1);

        unlink_entry(&db, entry_id, "mangaupdates").expect("unlink");
        assert!(get_entry_links(&db, entry_id).expect("links").is_empty());

        disconnect_account(&db, "mal").expect("disconnect");
        assert!(list_accounts(&db).expect("list").is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
