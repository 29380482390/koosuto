use crate::backup::portable_json;
use crate::backup::tachibk::{self, BackupImportReport};
use crate::cache::{CacheManager, CacheStats, DownloadedCbzItem, PruneReport};
use crate::db::{
    list_db_snapshots_in_dir, AppSettings, Database, DbHealth, DbSnapshotInfo,
};
use crate::discord_rpc::{now_unix_secs, DiscordRpcManager, PresenceUpdate};
use crate::engine::{EngineManager, EngineStatus};
use crate::flaresolverr::sidecar::{FlareSolverrManager, FlareSolverrRuntimeStatus};
use crate::flaresolverr::{
    normalize_base_url, FlareSolverrClient, FlareSolverrConfig, FlareSolverrTestResult,
};
use crate::matching::dedupe::deduplicate_chapters;
use crate::matching::matcher::{
    self, ChapterFallbackHit, CoverCandidate, GlobalSearchHit, SourceMatchCandidate,
};
use crate::matching::normalize::{normalize_and_validate_chapters, NormalizedChapter};
use crate::paths::AppPaths;
use crate::providers::composite::CompositeProvider;
use crate::providers::local_cbz::{LocalCbzProvider, LocalSeriesSummary};
use crate::providers::suwayomi::{
    DownloadQueueStatus, ExtensionInfo, SuwayomiProvider,
};
use crate::providers::{PagedMangaList, RemoteManga, SourceInfo, SourceProvider};
use crate::reading::{self, ChapterIndex};
use crate::theme::{resolve_theme_from_settings, ThemeTokens};
use crate::trackers::anilist::{
    extract_access_token, AniListClient, AniListMangaStats, AniListMediaDetails,
    LocalOAuthSession, ANILIST_OAUTH_REDIRECT_URI,
};
use crate::trackers::{suwayomi, sync_queue};
use crate::trackers::{
    AniListSearchHit, QueueFlushReport, SourceBindingInfo, SyncOutcome,
    TrackerAccount, TrackerProgressMutation, TrackerProvider,
};
use crate::updates::{self, ExtensionHealthItem, UpdateFeedItem};
use crate::upscaler::{UpscalerManager, UpscalerStatus};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

pub struct AppState {
    pub paths: AppPaths,
    pub db: Database,
    pub engine: EngineManager,
    pub suwayomi: SuwayomiProvider,
    pub local_cbz: LocalCbzProvider,
    pub composite: CompositeProvider,
    pub cache: CacheManager,
    pub flaresolverr: FlareSolverrClient,
    pub flare_manager: FlareSolverrManager,
    pub anilist: AniListClient,
    pub oauth_cancel: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    pub discord_rpc: DiscordRpcManager,
    pub upscaler: UpscalerManager,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub app_name: String,
    pub version: String,
    pub platform: String,
    pub arch: String,
    pub paths: AppPaths,
    pub db: DbHealth,
    pub anilist_redirect_uri: String,
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> Result<AppInfo, String> {
    let db = state.db.stats().map_err(|e| e.to_string())?;
    Ok(AppInfo {
        app_name: "Koosuto".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        platform: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        paths: state.paths.clone(),
        db,
        anilist_redirect_uri: ANILIST_OAUTH_REDIRECT_URI.to_string(),
    })
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state.db.get_settings().map_err(|e| e.to_string())
}

async fn sync_flaresolverr_runtime(
    app: &AppHandle,
    state: &AppState,
    settings: &AppSettings,
) -> FlareSolverrRuntimeStatus {
    let remote_status = if settings.engine_mode == "remote" {
        state
            .suwayomi
            .get_remote_flaresolverr_status()
            .await
            .ok()
            .flatten()
            .map(|r| (r.enabled, r.url))
    } else {
        None
    };

    let flare_status = state
        .flare_manager
        .sync_with_remote(settings, remote_status)
        .await;
    let effective_settings = flare_status.effective_settings(settings);
    state
        .flaresolverr
        .update_config(FlareSolverrConfig::from_settings(&effective_settings))
        .await;
    let _ = app.emit("flaresolverr://status", &flare_status);

    // Live-apply FlareSolverr ONLY to our local managed sidecar — NEVER to a remote server.
    if settings.engine_mode == "sidecar" {
        let engine_status = state.engine.status().await;
        if engine_status.mode == "sidecar" && engine_status.state == "running" {
            let _ = state
                .suwayomi
                .apply_flaresolverr_settings(&effective_settings)
                .await;
        }
    }

    flare_status
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    mut settings: AppSettings,
) -> Result<AppSettings, String> {
    if settings.remote_suwayomi_auth_mode == "ui_login" {
        settings.remote_suwayomi_password.clear();
    }
    state
        .db
        .save_settings(&settings)
        .map_err(|e| e.to_string())?;
    if !settings.discord_rpc_enabled || settings.incognito_mode {
        state.discord_rpc.clear_and_disconnect();
    }
    state
        .engine
        .sync_settings(&settings)
        .await
        .map_err(|e| e.to_string())?;

    let _ = sync_flaresolverr_runtime(&app, &state, &settings).await;

    let tokens = resolve_theme_from_settings(&settings).await;
    crate::theme::sync_window_background(&app, &tokens);
    let _ = app.emit("theme://changed", tokens);

    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_decorations(!settings.custom_titlebar);
    }

    let engine_status = state.engine.status().await;
    let _ = app.emit("engine://status", engine_status);

    Ok(settings)
}

#[tauri::command]
pub async fn get_theme_tokens(state: State<'_, AppState>) -> Result<ThemeTokens, String> {
    let settings = state.db.get_settings().unwrap_or_default();
    Ok(resolve_theme_from_settings(&settings).await)
}

#[tauri::command]
pub async fn get_engine_status(state: State<'_, AppState>) -> Result<EngineStatus, String> {
    Ok(state.engine.status().await)
}

#[tauri::command]
pub async fn get_engine_logs(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state.engine.logs().await)
}

#[tauri::command]
pub async fn bootstrap_engine(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<EngineStatus, String> {
    let status = state
        .engine
        .bootstrap(&app)
        .await
        .map_err(|e| e.to_string())?;

    // Bring up the freshly bootstrapped FlareSolverr only in local sidecar mode.
    if let Ok(settings) = state.db.get_settings() {
        if settings.engine_mode == "sidecar" {
            let _ = sync_flaresolverr_runtime(&app, &state, &settings).await;
        }
    }

    Ok(status)
}

#[tauri::command]
pub async fn start_engine(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<EngineStatus, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    if settings.engine_mode == "remote" {
        let status = state
            .engine
            .start(&settings, &app)
            .await
            .map_err(|e| e.to_string())?;
        let _ = sync_flaresolverr_runtime(&app, &state, &settings).await;
        return Ok(status);
    }

    let flare_status = state.flare_manager.sync_with_remote(&settings, None).await;
    let _ = app.emit("flaresolverr://status", &flare_status);
    let effective_settings = flare_status.effective_settings(&settings);
    let status = state
        .engine
        .start(&effective_settings, &app)
        .await
        .map_err(|e| e.to_string())?;

    if !settings.extension_repos.is_empty() {
        let _ = state
            .suwayomi
            .set_extension_repos(&settings.extension_repos)
            .await;
    }
    let _ = state
        .suwayomi
        .apply_flaresolverr_settings(&effective_settings)
        .await;

    Ok(status)
}

#[tauri::command]
pub async fn get_flaresolverr_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<FlareSolverrRuntimeStatus, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    if settings.engine_mode == "remote" {
        let eng = state.engine.status().await;
        if eng.state == "remote" && eng.server_version.is_some() {
            return Ok(sync_flaresolverr_runtime(&app, &state, &settings).await);
        }
    }
    Ok(state.flare_manager.cached_status(&settings).await)
}

#[tauri::command]
pub async fn test_flaresolverr(
    app: AppHandle,
    state: State<'_, AppState>,
    url: Option<String>,
) -> Result<FlareSolverrTestResult, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    if settings.engine_mode == "remote" {
        let status = sync_flaresolverr_runtime(&app, &state, &settings).await;
        if status.remote_active {
            return Ok(FlareSolverrTestResult {
                ok: true,
                version: None,
                user_agent: None,
                message: "FlareSolverr is active in your remote Suwayomi environment (packaged FlareSolverr is disabled).".to_string(),
                managed: false,
                effective_url: status.remote_url.unwrap_or_default(),
            });
        }
    }
    let configured_url = normalize_base_url(&settings.flaresolverr_url);
    let override_norm = url.as_deref().map(normalize_base_url);

    // Only start/reconfigure the bundled sidecar when testing the configured URL.
    // An ad-hoc URL override is probed without disturbing the active runtime config.
    let same_target = override_norm
        .as_deref()
        .map(|u| u == configured_url)
        .unwrap_or(true);

    if !same_target {
        let target = override_norm.unwrap_or_else(|| configured_url.clone());
        let mut result = state.flaresolverr.test_connection(Some(&target)).await;
        result.effective_url = target;
        return Ok(result);
    }

    let mut test_settings = settings.clone();
    if let Some(url) = override_norm {
        test_settings.flaresolverr_url = url;
    }
    let status = state.flare_manager.ensure_started(&test_settings).await;
    let _ = app.emit("flaresolverr://status", &status);
    let mut result = state.flaresolverr.test_connection(Some(&status.url)).await;
    result.managed = status.managed;
    result.effective_url = status.url.clone();
    if !result.ok {
        if let Some(err) = &status.last_error {
            if !result.message.contains(err) {
                result.message = format!("{} · {err}", result.message);
            }
        }
    }
    Ok(result)
}

#[tauri::command]
pub async fn stop_engine(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<EngineStatus, String> {
    state
        .engine
        .stop(Some(&app))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn suwayomi_login(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    username: String,
    password: String,
    remember: bool,
) -> Result<AppSettings, String> {
    let settings = state
        .engine
        .login(&state.db, &url, &username, &password, remember)
        .await
        .map_err(|e| e.to_string())?;
    let _ = sync_flaresolverr_runtime(&app, &state, &settings).await;
    let _ = app.emit("engine://status", state.engine.status().await);
    Ok(settings)
}

#[tauri::command]
pub async fn suwayomi_logout(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<EngineStatus, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    state.engine.logout(&settings).await.map_err(|e| e.to_string())?;
    state.flare_manager.clear_remote_status().await;
    let flare_status = state.flare_manager.cached_status(&settings).await;
    let _ = app.emit("flaresolverr://status", &flare_status);
    let status = state.engine.status().await;
    let _ = app.emit("engine://status", &status);
    Ok(status)
}

#[tauri::command]
pub async fn check_engine_health(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<EngineStatus, String> {
    let status = state
        .engine
        .health_check(&app)
        .await
        .map_err(|e| e.to_string())?;
    if let Ok(settings) = state.db.get_settings() {
        if settings.engine_mode == "remote" {
            let _ = sync_flaresolverr_runtime(&app, &state, &settings).await;
        }
    }
    Ok(status)
}

/// 1-click chained setup: bootstrap JRE+Suwayomi if missing -> start sidecar -> add Keiyoushi index.pb if empty -> fetch extensions.
#[tauri::command]
pub async fn quick_setup_extensions(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<ExtensionInfo>, String> {
    let mut settings = state.db.get_settings().map_err(|e| e.to_string())?;
    if settings.engine_mode == "remote" {
        return state.suwayomi.list_extensions().await.map_err(|e| e.to_string());
    }

    let st = state.engine.status().await;
    let needs_flare = settings.flaresolverr_enabled
        && st.assets.flaresolverr_supported
        && !st.assets.flaresolverr_installed;
    if settings.engine_mode == "sidecar" {
        if !st.assets.jre_installed || !st.assets.suwayomi_installed || needs_flare {
            state
                .engine
                .bootstrap(&app)
                .await
                .map_err(|e| e.to_string())?;
        }
    } else if needs_flare {
        state
            .engine
            .bootstrap(&app)
            .await
            .map_err(|e| e.to_string())?;
    }

    let flare_status = state.flare_manager.ensure_started(&settings).await;
    let _ = app.emit("flaresolverr://status", &flare_status);
    let effective_settings = flare_status.effective_settings(&settings);

    if settings.engine_mode == "sidecar" {
        let st2 = state.engine.status().await;
        if st2.state != "running" {
            state
                .engine
                .start(&effective_settings, &app)
                .await
                .map_err(|e| e.to_string())?;
        }
    }

    if settings.extension_repos.is_empty() {
        settings.extension_repos = vec![
            "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.pb".to_string(),
        ];
        let _ = state.db.save_settings(&settings);
    }

    let _ = state
        .suwayomi
        .set_extension_repos(&settings.extension_repos)
        .await;
    let _ = state
        .suwayomi
        .apply_flaresolverr_settings(&effective_settings)
        .await;

    state
        .suwayomi
        .fetch_extensions()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    app.opener()
        .open_url(url.trim(), None::<&str>)
        .map_err(|e| format!("Failed to open URL: {e}"))
}

#[tauri::command]
pub fn open_path_in_explorer(app: AppHandle, path: String) -> Result<(), String> {
    app.opener()
        .open_path(path.trim(), None::<&str>)
        .map_err(|e| format!("Failed to open path: {e}"))
}

// ============================================================================
// Phase 2: AniList OAuth, Sync Queue & Library Commands
// ============================================================================

#[tauri::command]
pub fn get_anilist_account(state: State<'_, AppState>) -> Result<Option<TrackerAccount>, String> {
    if let Some(direct) = sync_queue::get_account(&state.db).map_err(|e| e.to_string())? {
        return Ok(Some(direct));
    }
    suwayomi::linked_anilist_account(&state.db).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn anilist_login_with_token(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> Result<TrackerAccount, String> {
    let extracted = extract_access_token(&token)
        .ok_or_else(|| "Paste a valid AniList access token or OAuth callback URL.".to_string())?;
    let account = state
        .anilist
        .fetch_viewer(&extracted)
        .await
        .map_err(|e| e.to_string())?;
    sync_queue::save_account(&state.db, &extracted, &account).map_err(|e| e.to_string())?;
    let _ = app.emit("anilist://authenticated", account.clone());
    Ok(account)
}

#[tauri::command]
pub async fn anilist_start_oauth(
    app: AppHandle,
    state: State<'_, AppState>,
    client_id: Option<String>,
) -> Result<TrackerAccount, String> {
    // Cancel any previous in-flight OAuth listener so re-clicking Sign In never conflicts.
    if let Ok(mut guard) = state.oauth_cancel.lock() {
        if let Some(prev) = guard.take() {
            let _ = prev.send(());
        }
    }

    let custom_id = client_id.as_deref().map(str::trim).unwrap_or("");
    let (auth_url, session) = if custom_id.is_empty() {
        LocalOAuthSession::bind_suwayomi()
            .await
            .map_err(|e| e.to_string())?
    } else {
        if let Ok(mut cfg) = state.db.get_settings() {
            cfg.anilist_client_id = custom_id.to_string();
            let _ = state.db.save_settings(&cfg);
        }
        LocalOAuthSession::bind_custom(custom_id)
            .await
            .map_err(|e| e.to_string())?
    };

    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
    if let Ok(mut guard) = state.oauth_cancel.lock() {
        *guard = Some(cancel_tx);
    }

    let token_fut = tokio::spawn(session.await_token(cancel_rx));

    if let Err(e) = app.opener().open_url(&auth_url, None::<&str>) {
        if let Ok(mut guard) = state.oauth_cancel.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(());
            }
        }
        return Err(format!("Failed to open browser: {e}"));
    }

    let token = token_fut
        .await
        .map_err(|e| format!("OAuth listener panicked: {e}"))?
        .map_err(|e| e.to_string())?;

    if let Ok(mut guard) = state.oauth_cancel.lock() {
        let _ = guard.take();
    }

    let account = state
        .anilist
        .fetch_viewer(&token)
        .await
        .map_err(|e| e.to_string())?;
    sync_queue::save_account(&state.db, &token, &account).map_err(|e| e.to_string())?;
    let _ = app.emit("anilist://authenticated", account.clone());
    Ok(account)
}

#[tauri::command]
pub fn anilist_cancel_oauth(state: State<'_, AppState>) {
    if let Ok(mut guard) = state.oauth_cancel.lock() {
        if let Some(tx) = guard.take() {
            let _ = tx.send(());
        }
    }
}

#[tauri::command]
pub fn anilist_logout(state: State<'_, AppState>) -> Result<(), String> {
    sync_queue::clear_account(&state.db).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn anilist_pull_library(state: State<'_, AppState>) -> Result<usize, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    sync_queue::pull_anilist_library(&state.db, &state.anilist, &settings)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_suwayomi_library(state: State<'_, AppState>) -> Result<Option<suwayomi::LibraryInfo>, String> {
    suwayomi::info(&state.db).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_suwayomi_library(state: State<'_, AppState>, retry: bool) -> Result<suwayomi::LibraryInfo, String> {
    if retry {
        let _ = suwayomi::retry_pending(&state.db, &state.engine).await;
    }
    suwayomi::pull(&state.db, &state.engine, &state.anilist)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn suwayomi_refresh_anilist_profile(
    state: State<'_, AppState>,
) -> Result<Option<TrackerAccount>, String> {
    suwayomi::refresh_linked_anilist_profile(&state.db, &state.engine, &state.anilist)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn suwayomi_set_anilist_username(
    state: State<'_, AppState>,
    username: String,
) -> Result<TrackerAccount, String> {
    let account = state
        .anilist
        .fetch_public_user_by_name(&username)
        .await
        .map_err(|e| e.to_string())?;
    suwayomi::save_linked_anilist_profile(&state.db, &account).map_err(|e| e.to_string())?;
    Ok(account)
}

#[tauri::command]
pub async fn suwayomi_search_anilist_tracker(
    state: State<'_, AppState>,
    query: String,
    reference_title: Option<String>,
) -> Result<Vec<suwayomi::TrackSearchHit>, String> {
    suwayomi::search_anilist_tracker(
        &state.db,
        &state.engine,
        &state.anilist,
        &query,
        reference_title.as_deref(),
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn suwayomi_bind_anilist_track(
    state: State<'_, AppState>,
    entry_id: i64,
    remote_id: String,
) -> Result<(), String> {
    suwayomi::bind_anilist_track(&state.db, &state.engine, &state.anilist, entry_id, &remote_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn suwayomi_unbind_anilist_track(
    state: State<'_, AppState>,
    entry_id: i64,
) -> Result<(), String> {
    suwayomi::unbind_anilist_track(&state.db, &state.engine, entry_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn suwayomi_set_track_ignored(
    state: State<'_, AppState>,
    entry_id: i64,
    ignored: bool,
) -> Result<(), String> {
    suwayomi::set_track_ignored(&state.db, entry_id, ignored).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_library_entries(state: State<'_, AppState>) -> Result<Vec<reading::LibraryRow>, String> {
    reading::library(&state.db).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_entry_progress(
    state: State<'_, AppState>,
    entry_id: i64,
    progress: i32,
    status: Option<String>,
) -> Result<SyncOutcome, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    let outcome = sync_queue::update_entry_progress(
        &state.db,
        &state.anilist,
        &settings,
        entry_id,
        progress,
        status,
        Some(&state.engine),
    )
    .await
    .map_err(|e| e.to_string())?;

    // Non-blocking mirror to linked secondary trackers (MAL / MangaUpdates), honoring privacy flags
    let is_private = state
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
    let mirror_db = state.db.clone();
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

    Ok(outcome)
}

#[tauri::command]
pub async fn flush_anilist_sync_queue(
    state: State<'_, AppState>,
) -> Result<QueueFlushReport, String> {
    if state.db.get_settings().map_err(|e| e.to_string())?.incognito_mode {
        return Err("AniList sync is paused in incognito mode.".into());
    }
    sync_queue::flush_sync_queue(&state.db, &state.anilist)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_entry_private_mode(
    state: State<'_, AppState>,
    entry_id: i64,
    private_mode: bool,
) -> Result<(), String> {
    sync_queue::set_entry_private_mode(&state.db, entry_id, private_mode).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_entry_pinned(
    state: State<'_, AppState>,
    entry_id: i64,
    pinned: bool,
) -> Result<(), String> {
    sync_queue::set_entry_pinned(&state.db, entry_id, pinned).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_entry_upscale_mode(
    state: State<'_, AppState>,
    entry_id: i64,
    upscale_mode: String,
) -> Result<String, String> {
    sync_queue::set_entry_upscale_mode(&state.db, entry_id, &upscale_mode)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_upscaler_status(state: State<'_, AppState>) -> Result<UpscalerStatus, String> {
    Ok(state.upscaler.status().await)
}

#[tauri::command]
pub async fn install_ai_upscaler(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<UpscalerStatus, String> {
    state.upscaler.install(&app).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_ai_upscaler(state: State<'_, AppState>) -> Result<UpscalerStatus, String> {
    state.upscaler.remove().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_entry_custom_cover(
    state: State<'_, AppState>,
    entry_id: i64,
    cover_url: Option<String>,
) -> Result<(), String> {
    sync_queue::set_entry_custom_cover(&state.db, entry_id, cover_url.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn fetch_cover_candidates(
    state: State<'_, AppState>,
    entry_id: i64,
) -> Result<Vec<CoverCandidate>, String> {
    let entries = sync_queue::list_library_entries(&state.db).map_err(|e| e.to_string())?;
    let entry = entries
        .into_iter()
        .find(|e| e.id == entry_id)
        .ok_or_else(|| "Library entry not found".to_string())?;

    matcher::fetch_cover_candidates(&state.composite, &state.db, &entry)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_all_extensions(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<GlobalSearchHit>, String> {
    matcher::search_all_extensions(&state.composite, &state.db, &query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_anilist_custom_lists(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let mut set = std::collections::BTreeSet::new();
    // Always include lists already seen locally across library entries
    if let Ok(entries) = sync_queue::list_library_entries(&state.db) {
        for e in entries {
            for l in e.custom_lists {
                if !l.trim().is_empty() {
                    set.insert(l);
                }
            }
        }
    }
    // Also fetch all custom list names configured on AniList (including empty ones)
    if let Ok(Some((token, _))) = sync_queue::get_token_and_viewer(&state.db) {
        if let Ok(remote) = state.anilist.fetch_custom_list_names(&token).await {
            for l in remote {
                if !l.trim().is_empty() {
                    set.insert(l);
                }
            }
        }
    }
    Ok(set.into_iter().collect())
}

#[tauri::command]
pub async fn update_entry_custom_lists(
    state: State<'_, AppState>,
    entry_id: i64,
    custom_lists: Vec<String>,
) -> Result<SyncOutcome, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    let cleaned: Vec<String> = custom_lists
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let json = serde_json::to_string(&cleaned).map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().to_rfc3339();

    let meta: (Option<i64>, bool, bool, String, i32) = state
        .db
        .with_conn(|conn| {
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
        })
        .map_err(|e| e.to_string())?;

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
        (anilist_id, sync_queue::get_token_and_viewer(&state.db))
    {
        if state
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

#[tauri::command]
pub fn set_discord_presence(
    state: State<'_, AppState>,
    details: String,
    activity_state: String,
    large_image: Option<String>,
    is_private_or_adult: bool,
) -> Result<String, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    // Strictly respect Discord RPC toggle, Global Incognito, Per-Manga Private, and 18+ flags
    if !settings.discord_rpc_enabled || settings.incognito_mode || is_private_or_adult {
        state.discord_rpc.clear();
        return Ok("Hidden (Incognito / Private / Disabled)".to_string());
    }
    let rpc = state.discord_rpc.clone();
    let cid = settings.discord_client_id.clone();
    let update = PresenceUpdate {
        details,
        state: activity_state,
        large_image,
        large_text: Some("Koosuto Manga Reader".to_string()),
        start_timestamp: Some(now_unix_secs()),
    };
    Ok(rpc.set_activity(&cid, &update))
}

#[tauri::command]
pub fn clear_discord_presence(state: State<'_, AppState>) -> Result<(), String> {
    state.discord_rpc.clear();
    Ok(())
}

#[tauri::command]
pub async fn get_anilist_media_details(
    state: State<'_, AppState>,
    anilist_id: i64,
    force_refresh: Option<bool>,
) -> Result<AniListMediaDetails, String> {
    use rusqlite::OptionalExtension;

    let cached: Option<AniListMediaDetails> = state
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

    let token_opt: Option<String> = state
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

    let details = state
        .anilist
        .fetch_media_details(token_opt.as_deref(), anilist_id)
        .await
        .map_err(|e| e.to_string())?;

    if let Ok(json) = serde_json::to_string(&details) {
        let now = chrono::Utc::now().to_rfc3339();
        let _ = state.db.with_conn(|conn| {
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

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn add_anilist_manga_to_library(
    state: State<'_, AppState>,
    anilist_id: i64,
    title_romaji: String,
    title_english: Option<String>,
    cover_url: Option<String>,
    chapters: Option<i32>,
    is_adult: bool,
    initial_status: String,
) -> Result<i64, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().to_rfc3339();
    let default_private = settings.auto_private_nsfw && is_adult;

    let entry_id = state
        .db
        .with_conn(|conn| {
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
        })
        .map_err(|e| e.to_string())?;

    if !settings.incognito_mode && !default_private {
        if let Ok(Some((token, _))) = sync_queue::get_token_and_viewer(&state.db) {
            let _ = state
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

    Ok(entry_id)
}

#[tauri::command]
pub async fn update_entry_metadata(
    state: State<'_, AppState>,
    entry_id: i64,
    status: Option<String>,
    score: Option<f64>,
) -> Result<SyncOutcome, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    sync_queue::update_entry_metadata(&state.db, &state.anilist, &settings, entry_id, status, score, Some(&state.engine))
        .await
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterHistoryState {
    pub chapter_id: String,
    pub page_index: i32,
    pub total_pages: i32,
    pub completed: bool,
    pub read_at: String,
}

#[tauri::command]
pub fn get_entry_chapter_history(
    state: State<'_, AppState>,
    entry_id: i64,
) -> Result<Vec<ChapterHistoryState>, String> {
    state
        .db
        .with_conn(|conn| {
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
            Ok(rows.filter_map(Result::ok).collect())
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn add_local_library_entry(
    state: State<'_, AppState>,
    title: String,
    cover_url: Option<String>,
    is_adult: bool,
) -> Result<i64, String> {
    sync_queue::create_local_entry(&state.db, &title, cover_url.as_deref(), is_adult)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_anilist_manga(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<AniListSearchHit>, String> {
    let token = sync_queue::get_token_and_viewer(&state.db)
        .ok()
        .flatten()
        .map(|(t, _)| t);
    state
        .anilist
        .search_manga(token.as_deref(), &query)
        .await
        .map_err(|e| e.to_string())
}

// ============================================================================
// Phase 2: Extension Repositories & Extension Install/Uninstall Commands
// ============================================================================

#[tauri::command]
pub async fn get_extension_repos(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    match state.suwayomi.get_extension_repos().await {
        Ok(repos) => Ok(repos),
        Err(_) => state
            .db
            .get_settings()
            .map(|s| s.extension_repos)
            .map_err(|e| e.to_string()),
    }
}

#[tauri::command]
pub async fn set_extension_repos(
    state: State<'_, AppState>,
    repos: Vec<String>,
) -> Result<Vec<String>, String> {
    let clean: Vec<String> = repos
        .into_iter()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .collect();

    if let Ok(mut cfg) = state.db.get_settings() {
        cfg.extension_repos = clean.clone();
        let _ = state.db.save_settings(&cfg);
    }

    state
        .suwayomi
        .set_extension_repos(&clean)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn fetch_extensions(state: State<'_, AppState>) -> Result<Vec<ExtensionInfo>, String> {
    state
        .suwayomi
        .fetch_extensions()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_extensions(state: State<'_, AppState>) -> Result<Vec<ExtensionInfo>, String> {
    state
        .suwayomi
        .list_extensions()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn install_extension(
    state: State<'_, AppState>,
    pkg_name: String,
) -> Result<(), String> {
    state
        .suwayomi
        .mutate_extension(&pkg_name, Some(true), None, None)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_extension(
    state: State<'_, AppState>,
    pkg_name: String,
) -> Result<(), String> {
    state
        .suwayomi
        .mutate_extension(&pkg_name, None, Some(true), None)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn uninstall_extension(
    state: State<'_, AppState>,
    pkg_name: String,
) -> Result<(), String> {
    state
        .suwayomi
        .mutate_extension(&pkg_name, None, None, Some(true))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_installed_sources(state: State<'_, AppState>) -> Result<Vec<SourceInfo>, String> {
    state
        .composite
        .list_sources()
        .await
        .map_err(|e| e.to_string())
}

// ============================================================================
// Phase 3: Cross-Extension Source Matcher, Migration, Fallback & Browsing
// ============================================================================

#[tauri::command]
pub async fn search_sources_for_entry(
    state: State<'_, AppState>,
    entry_id: i64,
    custom_query: Option<String>,
) -> Result<Vec<SourceMatchCandidate>, String> {
    let entries = sync_queue::list_library_entries(&state.db).map_err(|e| e.to_string())?;
    let entry = entries
        .into_iter()
        .find(|e| e.id == entry_id)
        .ok_or_else(|| "Library entry not found".to_string())?;

    matcher::search_sources_for_entry(&state.composite, &state.db, &entry, custom_query.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn bind_manga_source(
    state: State<'_, AppState>,
    entry_id: i64,
    binding: SourceBindingInfo,
) -> Result<(), String> {
    matcher::bind_source(&state.db, entry_id, &binding).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn unbind_manga_source(state: State<'_, AppState>, entry_id: i64) -> Result<(), String> {
    matcher::unbind_source(&state.db, entry_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_scanlator_preference(
    state: State<'_, AppState>,
    entry_id: i64,
    preference: Option<String>,
) -> Result<(), String> {
    matcher::set_scanlator_preference(&state.db, entry_id, preference.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn resolve_manga_url(
    state: State<'_, AppState>,
    entry_id: i64,
    raw_url: String,
) -> Result<Vec<SourceMatchCandidate>, String> {
    let entries = sync_queue::list_library_entries(&state.db).map_err(|e| e.to_string())?;
    let entry = entries
        .into_iter()
        .find(|e| e.id == entry_id)
        .ok_or_else(|| "Library entry not found".to_string())?;

    matcher::resolve_manga_url(&state.composite, &state.db, &entry, &raw_url)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn fetch_manga_chapters(
    state: State<'_, AppState>,
    manga_id: String,
    provider_type: Option<String>,
    known_total: Option<i32>,
    preferred_scanlator: Option<String>,
    force_refresh: Option<bool>,
) -> Result<Vec<NormalizedChapter>, String> {
    let refresh = force_refresh.unwrap_or(false) || state.engine.status().await.mode != "remote";
    let scope = suwayomi::scope(&state.db.get_settings().map_err(|e| e.to_string())?);
    let raw = match provider_type.as_deref() {
        Some(pt) => state
            .composite
            .fetch_chapters_for_provider(pt, &manga_id, refresh)
            .await
            .map_err(|e| e.to_string())?,
        None => state
            .composite
            .fetch_chapters(&manga_id, refresh)
            .await
            .map_err(|e| e.to_string())?,
    };
    let normalized = normalize_and_validate_chapters(&raw, known_total);
    let chapters = deduplicate_chapters(normalized, preferred_scanlator.as_deref());
    if provider_type.as_deref() != Some("local") && manga_id.parse::<i64>().is_ok() {
        let index = ChapterIndex::new(&chapters);
        state.db.with_conn(|conn| reading::cache_source(conn, &scope, &manga_id, &index))
            .map_err(|e| e.to_string())?;
    }
    Ok(chapters)
}

#[tauri::command]
pub async fn find_chapter_fallback(
    state: State<'_, AppState>,
    entry_id: i64,
    target_chapter: f64,
) -> Result<Vec<ChapterFallbackHit>, String> {
    let entries = sync_queue::list_library_entries(&state.db).map_err(|e| e.to_string())?;
    let entry = entries
        .into_iter()
        .find(|e| e.id == entry_id)
        .ok_or_else(|| "Library entry not found".to_string())?;

    matcher::find_chapter_fallback(&state.composite, &state.db, &entry, target_chapter)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn browse_source_manga(
    state: State<'_, AppState>,
    source_id: String,
    mode: String,
    query: Option<String>,
    page: u32,
) -> Result<PagedMangaList, String> {
    let res = match mode.as_str() {
        "latest" => state.composite.latest(&source_id, page).await,
        "search" => {
            let q = query.unwrap_or_default();
            state.composite.search(&source_id, &q, page).await
        }
        _ => state.composite.popular(&source_id, page).await,
    };
    res.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn add_remote_manga_to_library(
    state: State<'_, AppState>,
    remote_manga: RemoteManga,
    source_name: String,
    anilist_hit: Option<AniListSearchHit>,
    initial_status: String,
) -> Result<i64, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().to_rfc3339();

    let entry_id = if let Some(hit) = anilist_hit {
        let default_private = settings.auto_private_nsfw && hit.is_adult;
        let synonyms_json =
            serde_json::to_string(&hit.synonyms).unwrap_or_else(|_| "[]".to_string());

        // Add to AniList remotely if signed in & not private/incognito
        if !default_private && !settings.incognito_mode {
            if let Ok(Some((token, _))) = sync_queue::get_token_and_viewer(&state.db) {
                let _ = state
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

        state
            .db
            .with_conn(|conn| {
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
            })
            .map_err(|e| e.to_string())?
    } else {
        sync_queue::create_local_entry(
            &state.db,
            &remote_manga.title,
            remote_manga.thumbnail_url.as_deref(),
            false,
        )
        .map_err(|e| e.to_string())?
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
    matcher::bind_source(&state.db, entry_id, &binding).map_err(|e| e.to_string())?;

    Ok(entry_id)
}

// ============================================================================
// Phase 4: Reader Pages, History, Local CBZ & Expiring Disk Cache
// ============================================================================

#[tauri::command]
pub async fn fetch_chapter_pages(
    state: State<'_, AppState>,
    provider_type: String,
    chapter_id: String,
    entry_id: Option<i64>,
) -> Result<Vec<String>, String> {
    let raw_pages = state
        .composite
        .fetch_page_urls_for_provider(&provider_type, &chapter_id)
        .await
        .map_err(|e| e.to_string())?;

    let base = crate::MEDIA_BASE;

    let mut urls = Vec::with_capacity(raw_pages.len());
    for raw in raw_pages {
        if let Some(rest) = raw.strip_prefix("local-cbz://") {
            if let Some((archive, entry)) = rest.split_once('|') {
                let mut u = url::Url::parse(&format!("{base}/cbz")).unwrap();
                u.query_pairs_mut()
                    .append_pair("archive", archive)
                    .append_pair("entry", entry);
                urls.push(u.to_string());
            }
        } else if let Some(path) = raw.strip_prefix("local-file://") {
            let mut u = url::Url::parse(&format!("{base}/file")).unwrap();
            u.query_pairs_mut().append_pair("path", path);
            urls.push(u.to_string());
        } else {
            // Route remote pages through Koosuto's portable expiring disk cache
            let mut u = url::Url::parse(&format!("{base}/remote")).unwrap();
            {
                let mut q = u.query_pairs_mut();
                q.append_pair("url", &raw);
                q.append_pair("chapterId", &chapter_id);
                if let Some(eid) = entry_id {
                    q.append_pair("entryId", &eid.to_string());
                }
            }
            urls.push(u.to_string());
        }
    }

    Ok(urls)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn record_chapter_read_progress(
    state: State<'_, AppState>,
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
) -> Result<(), String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    if settings.incognito_mode {
        return Ok(());
    }

    let now = chrono::Utc::now().to_rfc3339();
    state
        .db
        .with_conn(|conn| {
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
        })
        .map_err(|e| e.to_string())?;

    if completed {
        let _ = state.cache.mark_chapter_read(entry_id, &chapter_id);

        // Moku-inspired automation: optionally delete unpinned downloaded .cbz after finishing a chapter
        if settings.auto_delete_read_downloads {
            if let Some(ch_num) = chapter_number {
                if let Ok(dls) = state.cache.list_downloaded_cbz() {
                    let entry_title: Option<String> = state
                        .db
                        .with_conn(|conn| {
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
                            .map(|t| {
                                dl.series_name
                                    .to_lowercase()
                                    .contains(&t.to_lowercase())
                            })
                            .unwrap_or(false);
                        let file_lower = dl.file_name.to_lowercase();
                        if series_match
                            && (file_lower.contains(&format!("ch. {ch_str}"))
                                || file_lower.contains(&format!("ch.{ch_str}"))
                                || file_lower.contains(&format!("chapter {ch_str}")))
                        {
                            let _ = state.cache.delete_downloaded_cbz(&dl.path);
                        }
                    }
                }
            }
        }
    }

    suwayomi::save_page(&state.db, &state.engine, entry_id, &source_id, &chapter_id, page_index, completed)
        .await.map_err(|e| e.to_string())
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

#[tauri::command]
pub async fn get_continue_reading(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<ContinueReadingItem>, String> {
    let mut items: Vec<_> = reading::library(&state.db).map_err(|e| e.to_string())?
        .into_iter().filter_map(|row| row.resume).collect();
    items.sort_by(|a, b| b.read_at.cmp(&a.read_at));
    items.truncate(limit.unwrap_or(6));
    Ok(items)
}

#[tauri::command]
pub fn get_reading_history(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<ContinueReadingItem>, String> {
    let scope = suwayomi::scope(&state.db.get_settings().map_err(|e| e.to_string())?);
    let max_items = limit.unwrap_or(100) as i64;
    state
        .db
        .with_conn(|conn| {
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
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn clear_reading_history(state: State<'_, AppState>) -> Result<(), String> {
    state
        .db
        .with_conn(|conn| {
            conn.execute("DELETE FROM chapter_history", [])?;
            Ok(())
        })
        .map_err(|e| e.to_string())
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

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn upsert_page_bookmark(
    state: State<'_, AppState>,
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
) -> Result<PageBookmark, String> {
    let now = chrono::Utc::now().to_rfc3339();
    state
        .db
        .with_conn(|conn| {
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
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_page_bookmarks(
    state: State<'_, AppState>,
    entry_id: Option<i64>,
) -> Result<Vec<PageBookmark>, String> {
    state
        .db
        .with_conn(|conn| {
            let (sql, has_filter) = if entry_id.is_some() {
                (
                    r#"
                    SELECT id, library_entry_id, manga_title, cover_url, provider_type,
                           source_id, source_name, manga_id, chapter_id, chapter_title,
                           chapter_number, page_index, total_pages, note, created_at
                    FROM page_bookmarks
                    WHERE library_entry_id = ?1
                    ORDER BY created_at DESC
                    "#,
                    true,
                )
            } else {
                (
                    r#"
                    SELECT id, library_entry_id, manga_title, cover_url, provider_type,
                           source_id, source_name, manga_id, chapter_id, chapter_title,
                           chapter_number, page_index, total_pages, note, created_at
                    FROM page_bookmarks
                    ORDER BY created_at DESC
                    "#,
                    false,
                )
            };

            let mut stmt = conn.prepare(sql)?;
            let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<PageBookmark> {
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
            };

            let list = if has_filter {
                stmt.query_map(rusqlite::params![entry_id.unwrap()], map_row)?
                    .filter_map(Result::ok)
                    .collect()
            } else {
                stmt.query_map([], map_row)?
                    .filter_map(Result::ok)
                    .collect()
            };
            Ok(list)
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_page_bookmark(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state
        .db
        .with_conn(|conn| {
            conn.execute("DELETE FROM page_bookmarks WHERE id = ?1", rusqlite::params![id])?;
            Ok(())
        })
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyActivityPoint {
    pub date: String,
    pub label: String,
    pub chapters: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatmapDay {
    pub date: String,
    pub chapters: i64,
    pub active_minutes: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalReadingStats {
    pub chapters_logged: i64,
    pub chapters_completed: i64,
    pub chapters_last_7_days: i64,
    pub bookmarks_count: i64,
    pub current_streak_days: i64,
    pub longest_streak_days: i64,
    pub total_reading_seconds: i64,
    pub reading_seconds_last_7_days: i64,
    pub avg_pages_per_minute: f64,
    pub daily_activity: Vec<DailyActivityPoint>,
    pub heatmap_365: Vec<HeatmapDay>,
}

fn compute_reading_streaks_and_sparkline(
    read_timestamps: &[String],
) -> (i64, i64, Vec<DailyActivityPoint>) {
    use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
    use std::collections::{BTreeSet, HashMap};

    let mut counts_by_day: HashMap<NaiveDate, i64> = HashMap::new();
    let mut active_days: BTreeSet<NaiveDate> = BTreeSet::new();

    for ts in read_timestamps {
        let parsed_day = DateTime::parse_from_rfc3339(ts)
            .map(|dt| dt.with_timezone(&Local).date_naive())
            .or_else(|_| {
                ts.get(0..10)
                    .ok_or(())
                    .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| ()))
            });
        if let Ok(day) = parsed_day {
            *counts_by_day.entry(day).or_insert(0) += 1;
            active_days.insert(day);
        }
    }

    let today = Utc::now().with_timezone(&Local).date_naive();

    // Current streak: consecutive days ending today or yesterday
    let mut current_streak = 0_i64;
    let mut cursor = if active_days.contains(&today) {
        today
    } else if active_days.contains(&(today - Duration::days(1))) {
        today - Duration::days(1)
    } else {
        today + Duration::days(1) // sentinel -> 0
    };
    while active_days.contains(&cursor) {
        current_streak += 1;
        cursor -= Duration::days(1);
    }

    // Longest streak across recorded history
    let mut longest_streak = 0_i64;
    let mut run = 0_i64;
    let mut prev: Option<NaiveDate> = None;
    for day in &active_days {
        if let Some(p) = prev {
            if *day == p + Duration::days(1) {
                run += 1;
            } else {
                run = 1;
            }
        } else {
            run = 1;
        }
        longest_streak = longest_streak.max(run);
        prev = Some(*day);
    }

    // 14-day sparkline
    let mut daily_activity = Vec::with_capacity(14);
    for offset in (0..14).rev() {
        let day = today - Duration::days(offset);
        daily_activity.push(DailyActivityPoint {
            date: day.format("%Y-%m-%d").to_string(),
            label: day.format("%a").to_string(),
            chapters: *counts_by_day.get(&day).unwrap_or(&0),
        });
    }

    (current_streak, longest_streak, daily_activity)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsDashboardPayload {
    pub anilist: Option<AniListMangaStats>,
    pub local: LocalReadingStats,
}

#[tauri::command]
pub async fn get_anilist_manga_stats(
    state: State<'_, AppState>,
    force_refresh: Option<bool>,
) -> Result<StatsDashboardPayload, String> {
    use rusqlite::OptionalExtension;

    let local = state
        .db
        .with_conn(|conn| {
            let chapters_logged: i64 = conn
                .query_row("SELECT COUNT(*) FROM chapter_history", [], |r| r.get(0))
                .unwrap_or(0);
            let chapters_completed: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM chapter_history WHERE completed = 1",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let week_ago = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
            let chapters_last_7_days: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM chapter_history WHERE read_at >= ?1",
                    rusqlite::params![week_ago],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let bookmarks_count: i64 = conn
                .query_row("SELECT COUNT(*) FROM page_bookmarks", [], |r| r.get(0))
                .unwrap_or(0);
            let mut stmt = conn.prepare("SELECT read_at FROM chapter_history")?;
            let timestamps: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .filter_map(Result::ok)
                .collect();
            let (current_streak_days, longest_streak_days, daily_activity) =
                compute_reading_streaks_and_sparkline(&timestamps);

            // Active reading time & 365-day heatmap
            let total_reading_seconds: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(active_seconds), 0) FROM reading_sessions",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let total_pages_turned: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(pages_turned), 0) FROM reading_sessions",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let week_date = (chrono::Local::now().date_naive() - chrono::Duration::days(6))
                .format("%Y-%m-%d")
                .to_string();
            let reading_seconds_last_7_days: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(active_seconds), 0) FROM reading_sessions WHERE date >= ?1",
                    rusqlite::params![week_date],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let avg_pages_per_minute = if total_reading_seconds >= 60 {
                ((total_pages_turned as f64) / (total_reading_seconds as f64 / 60.0) * 10.0)
                    .round()
                    / 10.0
            } else {
                0.0
            };

            // Build 365-day heatmap combining chapter_history + reading_sessions
            let mut ch_by_date = std::collections::HashMap::<String, i64>::new();
            for ts in &timestamps {
                if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts) {
                    let key = dt.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string();
                    *ch_by_date.entry(key).or_insert(0) += 1;
                } else if ts.len() >= 10 {
                    *ch_by_date.entry(ts[0..10].to_string()).or_insert(0) += 1;
                }
            }
            let mut mins_by_date = std::collections::HashMap::<String, i64>::new();
            if let Ok(mut s2) = conn.prepare("SELECT date, active_seconds FROM reading_sessions") {
                if let Ok(rows) = s2.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                }) {
                    for row in rows.flatten() {
                        mins_by_date.insert(row.0, (row.1 + 30) / 60);
                    }
                }
            }
            let today = chrono::Local::now().date_naive();
            let mut heatmap_365 = Vec::with_capacity(365);
            for offset in (0..365).rev() {
                let d = today - chrono::Duration::days(offset);
                let key = d.format("%Y-%m-%d").to_string();
                heatmap_365.push(HeatmapDay {
                    chapters: *ch_by_date.get(&key).unwrap_or(&0),
                    active_minutes: *mins_by_date.get(&key).unwrap_or(&0),
                    date: key,
                });
            }

            Ok(LocalReadingStats {
                chapters_logged,
                chapters_completed,
                chapters_last_7_days,
                bookmarks_count,
                current_streak_days,
                longest_streak_days,
                total_reading_seconds,
                reading_seconds_last_7_days,
                avg_pages_per_minute,
                daily_activity,
                heatmap_365,
            })
        })
        .map_err(|e| e.to_string())?;

    let direct_creds: Option<(String, String)> = state
        .db
        .with_conn(|conn| {
            conn.query_row(
                "SELECT access_token, COALESCE(username, '') FROM anilist_account WHERE id = 1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(Into::into)
        })
        .unwrap_or(None)
        .filter(|(t, _)| !t.trim().is_empty());

    let suwayomi_linked = if direct_creds.is_none() {
        suwayomi::linked_anilist_account(&state.db)
            .ok()
            .flatten()
            .filter(|a| a.viewer_id > 0)
    } else {
        None
    };

    let active_username: Option<&str> = direct_creds
        .as_ref()
        .map(|(_, u)| u.as_str())
        .or_else(|| suwayomi_linked.as_ref().map(|a| a.username.as_str()));

    let cached: Option<AniListMangaStats> = state
        .db
        .with_conn(|conn| {
            let raw: Option<String> = conn
                .query_row(
                    "SELECT payload_json FROM anilist_stats_cache WHERE id = 1",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(raw.and_then(|s| serde_json::from_str::<AniListMangaStats>(&s).ok()))
        })
        .unwrap_or(None)
        .filter(|c| match active_username {
            Some(u) if !u.is_empty() => c.username.eq_ignore_ascii_case(u),
            _ => false,
        });

    let want_refresh = force_refresh.unwrap_or(false) || cached.is_none();
    if !want_refresh {
        return Ok(StatsDashboardPayload {
            anilist: cached,
            local,
        });
    }

    let fetched = if let Some((token, _)) = direct_creds {
        Some(state.anilist.fetch_manga_statistics(&token).await)
    } else if let Some(linked) = suwayomi_linked {
        Some(
            state
                .anilist
                .fetch_manga_statistics_by_user_id(linked.viewer_id)
                .await,
        )
    } else {
        None
    };

    let Some(res) = fetched else {
        return Ok(StatsDashboardPayload {
            anilist: None,
            local,
        });
    };

    match res {
        Ok(fresh) => {
            if let Ok(json) = serde_json::to_string(&fresh) {
                let now = chrono::Utc::now().to_rfc3339();
                let _ = state.db.with_conn(|conn| {
                    conn.execute(
                        r#"
                        INSERT INTO anilist_stats_cache (id, payload_json, updated_at)
                        VALUES (1, ?1, ?2)
                        ON CONFLICT(id) DO UPDATE SET
                            payload_json = excluded.payload_json,
                            updated_at = excluded.updated_at
                        "#,
                        rusqlite::params![json, now],
                    )?;
                    Ok(())
                });
            }
            Ok(StatsDashboardPayload {
                anilist: Some(fresh),
                local,
            })
        }
        Err(_) => Ok(StatsDashboardPayload {
            anilist: cached,
            local,
        }),
    }
}

#[tauri::command]
pub fn get_chapter_resume_page(
    state: State<'_, AppState>,
    entry_id: i64,
    chapter_id: String,
) -> Result<Option<i32>, String> {
    use rusqlite::OptionalExtension;
    state
        .db
        .with_conn(|conn| {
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
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_entry_reader_mode(
    state: State<'_, AppState>,
    entry_id: i64,
    reader_mode: Option<String>,
) -> Result<(), String> {
    state
        .db
        .with_conn(|conn| {
            conn.execute(
                "UPDATE library_entries SET reader_mode_override = ?1 WHERE id = ?2",
                rusqlite::params![reader_mode, entry_id],
            )?;
            Ok(())
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn scan_local_library(state: State<'_, AppState>) -> Result<Vec<LocalSeriesSummary>, String> {
    state.local_cbz.scan_series().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn fetch_local_chapters(
    state: State<'_, AppState>,
    path: String,
) -> Result<Vec<NormalizedChapter>, String> {
    let raw = state
        .local_cbz
        .fetch_chapters(&path, false)
        .await
        .map_err(|e| e.to_string())?;
    let normalized = normalize_and_validate_chapters(&raw, None);
    Ok(deduplicate_chapters(normalized, None))
}

#[tauri::command]
pub async fn enqueue_chapter_download(
    state: State<'_, AppState>,
    chapter_id: String,
) -> Result<(), String> {
    state
        .suwayomi
        .enqueue_chapter_download(&chapter_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_download_queue_status(
    state: State<'_, AppState>,
) -> Result<DownloadQueueStatus, String> {
    state
        .suwayomi
        .get_download_status()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn clear_download_queue(state: State<'_, AppState>) -> Result<(), String> {
    state
        .suwayomi
        .clear_download_queue()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_cache_stats(state: State<'_, AppState>) -> Result<CacheStats, String> {
    state.cache.stats().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn prune_cache_now(state: State<'_, AppState>) -> Result<PruneReport, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    state.cache.prune(&settings).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn clear_unpinned_cache(state: State<'_, AppState>) -> Result<PruneReport, String> {
    state
        .cache
        .clear_unpinned_cache()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_downloaded_cbz(state: State<'_, AppState>) -> Result<Vec<DownloadedCbzItem>, String> {
    state
        .cache
        .list_downloaded_cbz()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_download_pinned(
    state: State<'_, AppState>,
    path: String,
    pinned: bool,
) -> Result<(), String> {
    state
        .cache
        .set_pin_for_path(&path, pinned)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_downloaded_cbz(state: State<'_, AppState>, path: String) -> Result<(), String> {
    state
        .cache
        .delete_downloaded_cbz(&path)
        .map_err(|e| e.to_string())
}

// ============================================================================
// Phase 5: Updates Feed, Extension Health, Interactive WebView & Backups
// ============================================================================

#[tauri::command]
pub async fn check_reading_updates(
    state: State<'_, AppState>,
    check_better_sources: bool,
) -> Result<Vec<UpdateFeedItem>, String> {
    updates::check_reading_updates(&state.composite, &state.db, check_better_sources)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_extension_health(state: State<'_, AppState>) -> Result<Vec<ExtensionHealthItem>, String> {
    updates::list_extension_health(&state.db).map_err(|e| e.to_string())
}

/// Opens a visible secondary in-app WebView window for the user to inspect or interact
/// with a manga source page directly inside Koosuto.
#[tauri::command]
pub fn open_site_webview(app: AppHandle, url: String, title: Option<String>) -> Result<(), String> {
    let parsed = url::Url::parse(url.trim()).map_err(|e| format!("Invalid URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only http:// and https:// URLs can be opened in WebView.".to_string());
    }

    let label = "koosuto-webview";
    if let Some(existing) = app.get_webview_window(label) {
        let _ = existing.close();
    }

    WebviewWindowBuilder::new(&app, label, WebviewUrl::External(parsed))
        .title(title.unwrap_or_else(|| "Koosuto WebView".to_string()))
        .inner_size(1100.0, 760.0)
        .resizable(true)
        .build()
        .map_err(|e| format!("Failed to open WebView window: {e}"))?;

    Ok(())
}

#[tauri::command]
pub fn import_tachibk_backup(
    state: State<'_, AppState>,
    bytes: Vec<u8>,
) -> Result<BackupImportReport, String> {
    tachibk::import_tachibk_bytes(&state.db, &bytes).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn export_portable_backup(state: State<'_, AppState>) -> Result<String, String> {
    portable_json::export_portable_json(&state.db).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn import_portable_backup(
    state: State<'_, AppState>,
    json_text: String,
) -> Result<BackupImportReport, String> {
    portable_json::import_portable_json(&state.db, &json_text).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_db_snapshots(state: State<'_, AppState>) -> Result<Vec<DbSnapshotInfo>, String> {
    let backups_dir = state.paths.root.join("backups");
    Ok(list_db_snapshots_in_dir(&backups_dir))
}

#[tauri::command]
pub fn create_db_snapshot_now(state: State<'_, AppState>) -> Result<DbSnapshotInfo, String> {
    let backups_dir = state.paths.root.join("backups");
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string();
    state
        .db
        .create_snapshot(&backups_dir, &format!("koosuto-{stamp}.db"), 5)
        .map_err(|e| e.to_string())
}

// ============================================================================
// Portable Self-Updater & OS App-Launcher Integration
// ============================================================================

#[tauri::command]
pub async fn check_app_update(
    state: State<'_, AppState>,
    manifest_url: Option<String>,
) -> Result<crate::updater::AppUpdateCheckResult, String> {
    let url = manifest_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            state
                .db
                .get_settings()
                .map(|s| s.update_manifest_url)
                .unwrap_or_else(|_| crate::updater::DEFAULT_UPDATE_MANIFEST_URL.to_string())
        });
    crate::updater::check_for_update(&url)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn install_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
    manifest_url: Option<String>,
) -> Result<String, String> {
    let url = manifest_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            state
                .db
                .get_settings()
                .map(|s| s.update_manifest_url)
                .unwrap_or_else(|_| crate::updater::DEFAULT_UPDATE_MANIFEST_URL.to_string())
        });

    let installed_ver = crate::updater::download_and_install_update(&url)
        .await
        .map_err(|e| e.to_string())?;

    // Give the UI a brief beat to show status, then exit cleanly (triggers RunEvent::Exit)
    let app_clone = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(350));
        app_clone.exit(0);
    });

    Ok(installed_ver)
}

#[tauri::command]
pub fn get_app_launcher_status() -> Result<crate::os_integration::AppLauncherStatus, String> {
    crate::os_integration::get_status().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn install_app_launcher() -> Result<crate::os_integration::AppLauncherStatus, String> {
    crate::os_integration::install().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn uninstall_app_launcher() -> Result<crate::os_integration::AppLauncherStatus, String> {
    crate::os_integration::uninstall().map_err(|e| e.to_string())
}

// ============================================================================
// Reader Clips, Library Batch Actions, Secondary Trackers & Sync Helper
// ============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedClipInfo {
    pub path: String,
    pub dir: String,
    pub size_bytes: usize,
}

#[tauri::command]
pub fn save_reader_clip(
    state: State<'_, AppState>,
    manga_title: String,
    chapter_label: String,
    page_number: usize,
    bytes: Vec<u8>,
    ext: Option<String>,
) -> Result<SavedClipInfo, String> {
    if bytes.is_empty() {
        return Err("Clip image data is empty.".to_string());
    }
    let clips_dir = state.paths.root.join("clips");
    std::fs::create_dir_all(&clips_dir).map_err(|e| e.to_string())?;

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
        if s.is_empty() { "manga".to_string() } else { s }
    };
    let safe_ch = sanitize(&chapter_label);
    let safe_ext = match ext.as_deref().unwrap_or("png").to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        _ => "png",
    };
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let filename = format!("{safe_title}_{safe_ch}_p{page_number}_{stamp}.{safe_ext}");
    let out_path = clips_dir.join(filename);
    let size_bytes = bytes.len();
    std::fs::write(&out_path, bytes).map_err(|e| e.to_string())?;

    Ok(SavedClipInfo {
        path: out_path.to_string_lossy().to_string(),
        dir: clips_dir.to_string_lossy().to_string(),
        size_bytes,
    })
}

#[tauri::command]
pub async fn batch_update_library_entries(
    state: State<'_, AppState>,
    entry_ids: Vec<i64>,
    status: Option<String>,
    pinned: Option<bool>,
    private_mode: Option<bool>,
) -> Result<usize, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    let mut updated = 0usize;
    for id in entry_ids {
        if let Some(p) = pinned {
            let _ = sync_queue::set_entry_pinned(&state.db, id, p);
        }
        if let Some(priv_flag) = private_mode {
            let _ = sync_queue::set_entry_private_mode(&state.db, id, priv_flag);
        }
        if let Some(ref st) = status {
            let _ = sync_queue::update_entry_metadata(
                &state.db,
                &state.anilist,
                &settings,
                id,
                Some(st.clone()),
                None,
                Some(&state.engine),
            )
            .await;
        }
        updated += 1;
    }
    Ok(updated)
}

#[tauri::command]
pub fn list_downloaded_entry_ids(state: State<'_, AppState>) -> Result<Vec<i64>, String> {
    state
        .db
        .with_conn(|conn| {
            let mut ids = std::collections::BTreeSet::<i64>::new();
            // Entries with cached/downloaded files or local CBZ bindings
            let mut s1 = conn.prepare(
                "SELECT DISTINCT library_entry_id FROM cache_entries WHERE library_entry_id IS NOT NULL AND kind = 'download'",
            )?;
            for row in s1.query_map([], |r| r.get::<_, i64>(0))? {
                if let Ok(id) = row {
                    ids.insert(id);
                }
            }
            let mut s2 = conn.prepare(
                "SELECT DISTINCT library_entry_id FROM source_bindings WHERE provider_type = 'local'",
            )?;
            for row in s2.query_map([], |r| r.get::<_, i64>(0))? {
                if let Ok(id) = row {
                    ids.insert(id);
                }
            }
            Ok(ids.into_iter().collect())
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_secondary_accounts(
    state: State<'_, AppState>,
) -> Result<Vec<crate::trackers::secondary::SecondaryTrackerAccount>, String> {
    crate::trackers::secondary::list_accounts(&state.db).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn connect_mal_token(
    state: State<'_, AppState>,
    token: String,
) -> Result<crate::trackers::secondary::SecondaryTrackerAccount, String> {
    crate::trackers::secondary::connect_mal_token(&state.db, &token)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn connect_mangaupdates_login(
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> Result<crate::trackers::secondary::SecondaryTrackerAccount, String> {
    crate::trackers::secondary::connect_mangaupdates_login(&state.db, &username, &password)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_secondary_tracker_enabled(
    state: State<'_, AppState>,
    provider: String,
    enabled: bool,
) -> Result<(), String> {
    crate::trackers::secondary::set_account_enabled(&state.db, &provider, enabled)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn disconnect_secondary_tracker(
    state: State<'_, AppState>,
    provider: String,
) -> Result<(), String> {
    crate::trackers::secondary::disconnect_account(&state.db, &provider)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_entry_secondary_links(
    state: State<'_, AppState>,
    entry_id: i64,
) -> Result<Vec<crate::trackers::secondary::SecondaryTrackerLink>, String> {
    crate::trackers::secondary::get_entry_links(&state.db, entry_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_secondary_tracker(
    state: State<'_, AppState>,
    provider: String,
    query: String,
) -> Result<Vec<crate::trackers::secondary::SecondarySearchHit>, String> {
    crate::trackers::secondary::search_tracker(&state.db, &provider, &query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn link_secondary_tracker(
    state: State<'_, AppState>,
    entry_id: i64,
    provider: String,
    remote_id: String,
    remote_title: String,
    remote_url: Option<String>,
) -> Result<crate::trackers::secondary::SecondaryTrackerLink, String> {
    crate::trackers::secondary::upsert_entry_link(
        &state.db,
        entry_id,
        &provider,
        &remote_id,
        &remote_title,
        remote_url.as_deref(),
        None,
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn unlink_secondary_tracker(
    state: State<'_, AppState>,
    entry_id: i64,
    provider: String,
) -> Result<(), String> {
    crate::trackers::secondary::unlink_entry(&state.db, entry_id, &provider)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_entry_secondary_trackers(
    state: State<'_, AppState>,
    entry_id: i64,
) -> Result<Vec<crate::trackers::secondary::SecondaryMirrorReport>, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    let (progress, status, private_mode) = state
        .db
        .with_conn(|c| {
            c.query_row(
                "SELECT progress, status, private_mode FROM library_entries WHERE id = ?1",
                rusqlite::params![entry_id],
                |r| Ok((r.get::<_, i32>(0)?, r.get::<_, String>(1)?, r.get::<_, i32>(2)? != 0)),
            )
            .map_err(Into::into)
        })
        .map_err(|e| e.to_string())?;

    Ok(crate::trackers::secondary::mirror_progress(
        &state.db,
        entry_id,
        progress,
        &status,
        settings.incognito_mode,
        private_mode,
    )
    .await)
}

#[tauri::command]
pub fn get_sync_helper_status(
    state: State<'_, AppState>,
) -> Result<crate::sync_helper::SyncHelperStatus, String> {
    Ok(crate::sync_helper::get_status(&state.paths.root))
}

#[tauri::command]
pub fn generate_syncthing_stignore(
    state: State<'_, AppState>,
) -> Result<crate::sync_helper::SyncHelperStatus, String> {
    crate::sync_helper::generate_stignore(&state.paths.root).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn merge_sync_conflict_db(
    state: State<'_, AppState>,
    conflict_path: String,
) -> Result<crate::sync_helper::ConflictMergeReport, String> {
    crate::sync_helper::merge_conflict_db(
        &state.db,
        &state.paths.root,
        std::path::Path::new(&conflict_path),
    )
    .map_err(|e| e.to_string())
}

/// Fetches cached cover image bytes cleanly from Rust so frontend palette sampling
/// uses a same-origin Blob URL (zero CORS / WebKitGTK canvas tainting issues).
#[tauri::command]
pub async fn read_cover_bytes(
    state: State<'_, AppState>,
    url: String,
) -> Result<Vec<u8>, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Empty cover URL".to_string());
    }
    let (bytes, _mime) = state
        .cache
        .get_or_fetch_page(trimmed, None, None)
        .await
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[tauri::command]
pub fn record_reading_heartbeat(
    state: State<'_, AppState>,
    active_seconds: i64,
    pages_turned: i64,
) -> Result<(), String> {
    if active_seconds <= 0 && pages_turned <= 0 {
        return Ok(());
    }
    let cfg = state.db.get_settings().unwrap_or_default();
    if cfg.incognito_mode {
        return Ok(());
    }
    let clamped_sec = active_seconds.clamp(0, 300);
    let clamped_pages = pages_turned.clamp(0, 500);
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let now = chrono::Utc::now().to_rfc3339();
    state
        .db
        .with_conn(|conn| {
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
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn send_desktop_notification(
    state: State<'_, AppState>,
    title: String,
    body: String,
) -> Result<(), String> {
    let cfg = state.db.get_settings().unwrap_or_default();
    if !cfg.desktop_notifications_enabled || cfg.incognito_mode {
        return Ok(());
    }
    crate::notifications::send_os_notification(&title, &body).map_err(|e| e.to_string())
}

fn parse_prefetch_media_url(raw: &str) -> Option<(String, Option<i64>, Option<String>)> {
    let parsed = url::Url::parse(raw).ok()?;
    if parsed.path() != "/remote" {
        return None;
    }
    let mut target_url = None;
    let mut entry_id = None;
    let mut chapter_id = None;
    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "url" if !v.trim().is_empty() => target_url = Some(v.into_owned()),
            "entryId" => entry_id = v.parse::<i64>().ok(),
            "chapterId" if !v.trim().is_empty() => chapter_id = Some(v.into_owned()),
            _ => {}
        }
    }
    Some((target_url?, entry_id, chapter_id))
}

/// Pre-warm remote chapter page URLs directly into `./data/cache/` on disk without decoding
/// RGBA bitmaps inside WebKit. Bounded to 12 URLs and 2 concurrent fetches per request.
#[tauri::command]
pub async fn prefetch_media_urls(
    state: State<'_, AppState>,
    urls: Vec<String>,
) -> Result<(), String> {
    let cache = state.cache.clone();
    let targets: Vec<(String, Option<i64>, Option<String>)> = urls
        .into_iter()
        .take(12)
        .filter_map(|raw| parse_prefetch_media_url(&raw))
        .collect();

    if targets.is_empty() {
        return Ok(());
    }

    tokio::spawn(async move {
        let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(2));
        let mut handles = Vec::with_capacity(targets.len());
        for (url, entry_id, chapter_id) in targets {
            let cache = cache.clone();
            let sem = sem.clone();
            handles.push(tokio::spawn(async move {
                let Ok(_permit) = sem.acquire().await else {
                    return;
                };
                let _ = cache
                    .get_or_fetch_page(&url, entry_id, chapter_id.as_deref())
                    .await;
            }));
        }
        for h in handles {
            let _ = h.await;
        }
    });
    Ok(())
}

/// Hint the OS allocator to release freed multi-MB page buffers back to the kernel
/// (called when switching chapters or closing the reader).
#[tauri::command]
pub fn trim_process_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
}

#[tauri::command]
pub fn match_local_series_to_anilist(
    state: State<'_, AppState>,
    local_path: String,
    series_title: String,
    anilist_id: i64,
    title_romaji: String,
    title_english: Option<String>,
    cover_url: Option<String>,
    chapters: Option<i32>,
    country_of_origin: Option<String>,
    is_adult: bool,
) -> Result<i64, String> {
    use rusqlite::OptionalExtension;
    let now = chrono::Utc::now().to_rfc3339();
    let cfg = state.db.get_settings().unwrap_or_default();
    let private_flag = if is_adult && cfg.auto_private_nsfw { 1 } else { 0 };

    let entry_id = state
        .db
        .with_conn(|conn| {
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
        })
        .map_err(|e| e.to_string())?;

    Ok(entry_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_reading_streaks_and_14_day_sparkline() {
        let today = chrono::Utc::now().date_naive();
        let day = |offset: i64| -> String {
            (today - chrono::Duration::days(offset))
                .and_hms_opt(12, 0, 0)
                .unwrap()
                .and_utc()
                .to_rfc3339()
        };

        // Current 3-day streak (today, yesterday, 2 days ago) + older 4-day streak (6..=9 days ago)
        let stamps = vec![
            day(0),
            day(0),
            day(1),
            day(2),
            day(6),
            day(7),
            day(8),
            day(9),
        ];

        let (current, longest, spark) = compute_reading_streaks_and_sparkline(&stamps);
        assert_eq!(current, 3);
        assert_eq!(longest, 4);
        assert_eq!(spark.len(), 14);
        assert_eq!(spark.last().unwrap().chapters, 2);
        assert_eq!(spark[12].chapters, 1);
        assert_eq!(spark[11].chapters, 1);
        assert_eq!(spark[10].chapters, 0);
    }

    #[test]
    fn parses_remote_media_urls_for_disk_prefetch() {
        let parsed = parse_prefetch_media_url(
            "http://127.0.0.1:41234/remote?url=http%3A%2F%2F127.0.0.1%3A4567%2Fapi%2Fv1%2Fmanga%2F1%2Fchapter%2F2%2Fpage%2F3&entryId=42&chapterId=ch-99",
        );
        assert_eq!(
            parsed,
            Some((
                "http://127.0.0.1:4567/api/v1/manga/1/chapter/2/page/3".to_string(),
                Some(42),
                Some("ch-99".to_string()),
            ))
        );
        assert_eq!(
            parse_prefetch_media_url("http://127.0.0.1:41234/local?path=%2Ftmp%2Fpage.png"),
            None
        );
        assert_eq!(
            parse_prefetch_media_url("http://127.0.0.1:41234/remote?url="),
            None
        );
    }
}
