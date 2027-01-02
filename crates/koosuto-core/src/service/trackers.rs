use super::KoosutoCore;
use crate::trackers::SyncOutcome;
use crate::{
    events::CoreEvent,
    trackers::{
        anilist::{extract_access_token, AniListMediaDetails, LocalOAuthSession},
        suwayomi, sync_queue, AniListSearchHit, QueueFlushReport, TrackerAccount, TrackerProvider,
    },
};
use anyhow::Context;
use anyhow::Result;

impl KoosutoCore {
    pub fn get_anilist_account(&self) -> Result<Option<TrackerAccount>> {
        if let Some(direct) = sync_queue::get_account(&self.db)? {
            return Ok(Some(direct));
        }
        suwayomi::linked_anilist_account(&self.db)
    }

    pub async fn anilist_login_with_token(&self, token: String) -> Result<TrackerAccount> {
        let extracted = extract_access_token(&token)
            .context("Paste a valid AniList access token or OAuth callback URL.")?;
        let account = self.anilist.fetch_viewer(&extracted).await?;
        sync_queue::save_account(&self.db, &extracted, &account)?;
        let _ = self
            .events
            .send(CoreEvent::AniListAuthenticated(account.clone()));
        Ok(account)
    }

    pub async fn anilist_start_oauth(
        &self,
        client_id: Option<String>,
        open_browser: impl FnOnce(&str) -> std::io::Result<()>,
    ) -> Result<TrackerAccount> {
        // Cancel any previous in-flight OAuth listener so re-clicking Sign In never conflicts.
        if let Ok(mut guard) = self.oauth_cancel.lock() {
            if let Some(prev) = guard.take() {
                let _ = prev.send(());
            }
        }

        let custom_id = client_id.as_deref().map(str::trim).unwrap_or("");
        let (auth_url, session) = if custom_id.is_empty() {
            LocalOAuthSession::bind_suwayomi().await?
        } else {
            if let Ok(mut cfg) = self.db.get_settings() {
                cfg.anilist_client_id = custom_id.to_string();
                let _ = self.db.save_settings(&cfg);
            }
            LocalOAuthSession::bind_custom(custom_id).await?
        };

        let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
        if let Ok(mut guard) = self.oauth_cancel.lock() {
            *guard = Some(cancel_tx);
        }

        let token_fut = tokio::spawn(session.await_token(cancel_rx));

        if let Err(e) = open_browser(&auth_url) {
            if let Ok(mut guard) = self.oauth_cancel.lock() {
                if let Some(tx) = guard.take() {
                    let _ = tx.send(());
                }
            }
            anyhow::bail!("Failed to open browser: {e}");
        }

        let token = token_fut.await.context("OAuth listener panicked")??;

        if let Ok(mut guard) = self.oauth_cancel.lock() {
            let _ = guard.take();
        }

        let account = self.anilist.fetch_viewer(&token).await?;
        sync_queue::save_account(&self.db, &token, &account)?;
        let _ = self
            .events
            .send(CoreEvent::AniListAuthenticated(account.clone()));
        Ok(account)
    }

    pub fn anilist_cancel_oauth(&self) {
        if let Ok(mut guard) = self.oauth_cancel.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(());
            }
        }
    }

    pub fn anilist_logout(&self) -> Result<()> {
        sync_queue::clear_account(&self.db)
    }

    pub async fn anilist_pull_library(&self) -> Result<usize> {
        let settings = self.db.get_settings()?;
        let count = sync_queue::pull_anilist_library(&self.db, &self.anilist, &settings).await?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(count)
    }

    pub fn get_suwayomi_library(&self) -> Result<Option<suwayomi::LibraryInfo>> {
        suwayomi::info(&self.db)
    }

    pub async fn sync_suwayomi_library(&self, retry: bool) -> Result<suwayomi::LibraryInfo> {
        if retry {
            let _ = suwayomi::retry_pending(&self.db, &self.engine).await;
        }
        let info = suwayomi::pull(&self.db, &self.engine, &self.anilist).await?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(info)
    }

    pub async fn suwayomi_refresh_anilist_profile(&self) -> Result<Option<TrackerAccount>> {
        suwayomi::refresh_linked_anilist_profile(&self.db, &self.engine, &self.anilist).await
    }

    pub async fn suwayomi_set_anilist_username(&self, username: String) -> Result<TrackerAccount> {
        let account = self.anilist.fetch_public_user_by_name(&username).await?;
        suwayomi::save_linked_anilist_profile(&self.db, &account)?;
        Ok(account)
    }

    pub async fn suwayomi_search_anilist_tracker(
        &self,
        query: String,
        reference_title: Option<String>,
    ) -> Result<Vec<suwayomi::TrackSearchHit>> {
        suwayomi::search_anilist_tracker(
            &self.db,
            &self.engine,
            &self.anilist,
            &query,
            reference_title.as_deref(),
        )
        .await
    }

    pub async fn suwayomi_bind_anilist_track(
        &self,
        entry_id: i64,
        remote_id: String,
    ) -> Result<()> {
        suwayomi::bind_anilist_track(&self.db, &self.engine, &self.anilist, entry_id, &remote_id)
            .await?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(())
    }

    pub async fn suwayomi_unbind_anilist_track(&self, entry_id: i64) -> Result<()> {
        suwayomi::unbind_anilist_track(&self.db, &self.engine, entry_id).await?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(())
    }

    pub fn suwayomi_set_track_ignored(&self, entry_id: i64, ignored: bool) -> Result<()> {
        suwayomi::set_track_ignored(&self.db, entry_id, ignored)?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(())
    }

    pub async fn flush_anilist_sync_queue(&self) -> Result<QueueFlushReport> {
        if self.db.get_settings()?.incognito_mode {
            anyhow::bail!("AniList sync is paused in incognito mode.");
        }
        sync_queue::flush_sync_queue(&self.db, &self.anilist).await
    }

    pub async fn get_anilist_custom_lists(&self) -> Result<Vec<String>> {
        let mut set = std::collections::BTreeSet::new();
        // Always include lists already seen locally across library entries
        if let Ok(entries) = sync_queue::list_library_entries(&self.db) {
            for e in entries {
                for l in e.custom_lists {
                    if !l.trim().is_empty() {
                        set.insert(l);
                    }
                }
            }
        }
        // Also fetch all custom list names configured on AniList (including empty ones)
        if let Ok(Some((token, _))) = sync_queue::get_token_and_viewer(&self.db) {
            if let Ok(remote) = self.anilist.fetch_custom_list_names(&token).await {
                for l in remote {
                    if !l.trim().is_empty() {
                        set.insert(l);
                    }
                }
            }
        }
        Ok(set.into_iter().collect())
    }

    pub async fn update_entry_custom_lists(
        &self,
        entry_id: i64,
        custom_lists: Vec<String>,
    ) -> Result<SyncOutcome> {
        let settings = self.db.get_settings()?;
        let cleaned: Vec<String> = custom_lists
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let json = serde_json::to_string(&cleaned)?;
        let now = chrono::Utc::now().to_rfc3339();

        let meta: (Option<i64>, bool, bool, String, i32) = self.db.with_conn(|conn| {
            conn.execute(
                "UPDATE library_entries SET custom_lists_json = ?1, local_updated_at = ?2 WHERE id = ?3",
                rusqlite::params![json, now, entry_id],
            )?;
            let row = conn.query_row(
                "SELECT anilist_id, local_only, private_mode, status, progress FROM library_entries WHERE id = ?1",
                rusqlite::params![entry_id],
                |r| {
                    Ok((
                        r.get::<_, Option<i64>>(0)?,
                        r.get::<_, i32>(1)? != 0,
                        r.get::<_, i32>(2)? != 0,
                        r.get::<_, String>(3)?,
                        r.get::<_, i32>(4)?,
                    ))
                },
            )?;
            Ok(row)
        })?;

        let _ = self.events.send(CoreEvent::LibraryUpdated);
        let (anilist_id, local_only, private_mode, status, progress) = meta;
        if local_only || private_mode || settings.incognito_mode {
            return Ok(SyncOutcome {
                synced_remote: false,
                queued_offline: false,
                skipped_reason: Some("Saved locally (Private / Incognito)".to_string()),
                applied_status: status,
                applied_progress: progress,
            });
        }

        let mut synced_remote = false;
        if let (Some(media_id), Ok(Some((token, _)))) =
            (anilist_id, sync_queue::get_token_and_viewer(&self.db))
        {
            if self
                .anilist
                .save_custom_lists(&token, media_id, &cleaned)
                .await
                .is_ok()
            {
                synced_remote = true;
            }
        }

        Ok(SyncOutcome {
            synced_remote,
            queued_offline: false,
            skipped_reason: None,
            applied_status: status,
            applied_progress: progress,
        })
    }

    pub async fn get_anilist_media_details(
        &self,
        anilist_id: i64,
        force_refresh: Option<bool>,
    ) -> Result<AniListMediaDetails> {
        use rusqlite::OptionalExtension;

        let cached: Option<AniListMediaDetails> = self
            .db
            .with_conn(|conn| {
                let raw: Option<String> = conn
                    .query_row(
                        "SELECT payload_json FROM anilist_media_cache WHERE anilist_id = ?1",
                        rusqlite::params![anilist_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                Ok(raw.and_then(|s| serde_json::from_str::<AniListMediaDetails>(&s).ok()))
            })
            .unwrap_or(None);

        if !force_refresh.unwrap_or(false) {
            if let Some(hit) = cached {
                return Ok(hit);
            }
        }

        let token_opt: Option<String> = self
            .db
            .with_conn(|conn| {
                let tok: Option<String> = conn
                    .query_row(
                        "SELECT access_token FROM anilist_account WHERE id = 1",
                        [],
                        |r| r.get(0),
                    )
                    .optional()?;
                Ok(tok)
            })
            .unwrap_or(None);

        let details = self
            .anilist
            .fetch_media_details(token_opt.as_deref(), anilist_id)
            .await?;

        if let Ok(json) = serde_json::to_string(&details) {
            let now = chrono::Utc::now().to_rfc3339();
            let _ = self.db.with_conn(|conn| {
                conn.execute(
                    r#"
                INSERT INTO anilist_media_cache (anilist_id, payload_json, updated_at)
                VALUES (?1, ?2, ?3)
                ON CONFLICT(anilist_id) DO UPDATE SET
                    payload_json = excluded.payload_json,
                    updated_at = excluded.updated_at
                "#,
                    rusqlite::params![anilist_id, json, now],
                )?;
                Ok(())
            });
        }

        Ok(details)
    }

    pub async fn search_anilist_manga(&self, query: String) -> Result<Vec<AniListSearchHit>> {
        let token = sync_queue::get_token_and_viewer(&self.db)
            .ok()
            .flatten()
            .map(|(t, _)| t);
        self.anilist.search_manga(token.as_deref(), &query).await
    }

    pub async fn discover_anilist_manga(
        &self,
        mode: String,
        page: u32,
    ) -> Result<(Vec<AniListSearchHit>, bool)> {
        let token = sync_queue::get_token_and_viewer(&self.db)
            .ok()
            .flatten()
            .map(|(t, _)| t);
        self.anilist
            .discover_manga(token.as_deref(), &mode, page)
            .await
    }

    pub fn list_secondary_accounts(
        &self,
    ) -> Result<Vec<crate::trackers::secondary::SecondaryTrackerAccount>> {
        crate::trackers::secondary::list_accounts(&self.db)
    }

    pub async fn connect_mal_token(
        &self,
        token: String,
    ) -> Result<crate::trackers::secondary::SecondaryTrackerAccount> {
        crate::trackers::secondary::connect_mal_token(&self.db, &token).await
    }

    pub async fn connect_mangaupdates_login(
        &self,
        username: String,
        password: String,
    ) -> Result<crate::trackers::secondary::SecondaryTrackerAccount> {
        crate::trackers::secondary::connect_mangaupdates_login(&self.db, &username, &password).await
    }

    pub fn set_secondary_tracker_enabled(&self, provider: String, enabled: bool) -> Result<()> {
        crate::trackers::secondary::set_account_enabled(&self.db, &provider, enabled)
    }

    pub fn disconnect_secondary_tracker(&self, provider: String) -> Result<()> {
        crate::trackers::secondary::disconnect_account(&self.db, &provider)
    }

    pub fn get_entry_secondary_links(
        &self,
        entry_id: i64,
    ) -> Result<Vec<crate::trackers::secondary::SecondaryTrackerLink>> {
        crate::trackers::secondary::get_entry_links(&self.db, entry_id)
    }

    pub async fn search_secondary_tracker(
        &self,
        provider: String,
        query: String,
    ) -> Result<Vec<crate::trackers::secondary::SecondarySearchHit>> {
        crate::trackers::secondary::search_tracker(&self.db, &provider, &query).await
    }

    pub fn link_secondary_tracker(
        &self,
        entry_id: i64,
        provider: String,
        remote_id: String,
        remote_title: String,
        remote_url: Option<String>,
    ) -> Result<crate::trackers::secondary::SecondaryTrackerLink> {
        crate::trackers::secondary::upsert_entry_link(
            &self.db,
            entry_id,
            &provider,
            &remote_id,
            &remote_title,
            remote_url.as_deref(),
            None,
        )
    }

    pub fn unlink_secondary_tracker(&self, entry_id: i64, provider: String) -> Result<()> {
        crate::trackers::secondary::unlink_entry(&self.db, entry_id, &provider)
    }

    pub async fn sync_entry_secondary_trackers(
        &self,
        entry_id: i64,
    ) -> Result<Vec<crate::trackers::secondary::SecondaryMirrorReport>> {
        let settings = self.db.get_settings()?;
        let (progress, status, private_mode) = self.db.with_conn(|c| {
            c.query_row(
                "SELECT progress, status, private_mode FROM library_entries WHERE id = ?1",
                rusqlite::params![entry_id],
                |r| {
                    Ok((
                        r.get::<_, i32>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i32>(2)? != 0,
                    ))
                },
            )
            .map_err(Into::into)
        })?;

        Ok(crate::trackers::secondary::mirror_progress(
            &self.db,
            entry_id,
            progress,
            &status,
            settings.incognito_mode,
            private_mode,
        )
        .await)
    }
}
