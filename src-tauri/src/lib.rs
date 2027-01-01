pub mod backup;
pub mod cache;
pub mod commands;
pub mod db;
pub mod discord_rpc;
pub mod engine;
pub mod flaresolverr;
pub mod matching;
pub mod notifications;
pub mod os_integration;
pub mod paths;
pub mod providers;
pub mod reading;
pub mod sync_helper;
pub mod theme;
pub mod trackers;
pub mod updater;
pub mod updates;
pub mod upscaler;

use cache::CacheManager;
use commands::AppState;
use db::Database;
use discord_rpc::DiscordRpcManager;
use engine::EngineManager;
use flaresolverr::sidecar::FlareSolverrManager;
use flaresolverr::{FlareSolverrClient, FlareSolverrConfig};
use paths::AppPaths;
use providers::composite::CompositeProvider;
use providers::local_cbz::{self, LocalCbzProvider};
use providers::suwayomi::SuwayomiProvider;
use std::collections::HashMap;
use std::path::Path;
use tauri::{Emitter, Manager, RunEvent};
use trackers::anilist::AniListClient;
use upscaler::UpscalerManager;

const MEDIA_BASE: &str = if cfg!(target_os = "windows") {
    "http://koosuto-media.localhost"
} else {
    "koosuto-media://localhost"
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    updater::cleanup_stale_old_binary();
    let paths = AppPaths::resolve().expect("Failed to resolve Koosuto portable data paths");
    let db = Database::open(&paths.db_file).expect("Failed to open Koosuto SQLite database");
    let initial_settings = db.get_settings().unwrap_or_default();
    let engine = EngineManager::new(paths.clone(), &initial_settings);
    let suwayomi = SuwayomiProvider::new(engine.clone());
    let local_cbz = LocalCbzProvider::new(paths.local_library_dir.clone());
    let composite = CompositeProvider::new(suwayomi.clone(), local_cbz.clone());
    let flaresolverr = FlareSolverrClient::new(FlareSolverrConfig::from_settings(&initial_settings));
    let flare_manager = FlareSolverrManager::new(paths.clone(), flaresolverr.clone());
    let cache = CacheManager::new(
        paths.cache_dir.clone(),
        paths.downloads_dir.clone(),
        db.clone(),
        flaresolverr.clone(),
        Some(engine.clone()),
    );
    let anilist = AniListClient::new();
    let discord_rpc = DiscordRpcManager::new();
    let upscaler = UpscalerManager::new(
        paths.upscaler_dir(),
        paths.cache_dir.clone(),
        db.clone(),
    );

    // Run non-blocking expiring cache pruning + automatic daily portable DB snapshot on launch
    let startup_cache = cache.clone();
    let startup_settings = initial_settings.clone();
    let startup_db = db.clone();
    let startup_backups_dir = paths.root.join("backups");
    std::thread::spawn(move || {
        let _ = startup_cache.prune(&startup_settings);
        let _ = startup_db.ensure_daily_snapshot(&startup_backups_dir, 5);
    });

    let state = AppState {
        paths,
        db: db.clone(),
        engine: engine.clone(),
        suwayomi: suwayomi.clone(),
        local_cbz,
        composite,
        cache: cache.clone(),
        flaresolverr,
        flare_manager: flare_manager.clone(),
        anilist,
        oauth_cancel: std::sync::Mutex::new(None),
        discord_rpc: discord_rpc.clone(),
        upscaler: upscaler.clone(),
    };

    let proto_cache = cache.clone();
    let proto_upscaler = upscaler.clone();
    let proto_db = db.clone();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .register_asynchronous_uri_scheme_protocol("koosuto-media", move |_ctx, request, responder| {
            let cache = proto_cache.clone();
            let upscaler = proto_upscaler.clone();
            let db = proto_db.clone();
            let uri_str = request.uri().to_string();
            tauri::async_runtime::spawn(async move {
                let response = handle_media_request(&uri_str, &cache, &upscaler, &db).await;
                responder.respond(response);
            });
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            let state_ref = app.state::<AppState>();
            if let Ok(cfg) = state_ref.db.get_settings() {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.set_decorations(!cfg.custom_titlebar);
                    #[cfg(target_os = "linux")]
                    if cfg.window_opacity >= 0.995 {
                        let (r, g, b) =
                            theme::parse_hex_rgb(&cfg.custom_window_bg).unwrap_or((20, 18, 16));
                        let _ = win.set_background_color(Some(tauri::window::Color(r, g, b, 255)));
                    }
                }
                let bg_handle = handle.clone();
                let bg_cfg = cfg.clone();
                tauri::async_runtime::spawn(async move {
                    let tokens = theme::resolve_theme_from_settings(&bg_cfg).await;
                    theme::sync_window_background(&bg_handle, &tokens);
                });
            }
            theme::spawn_theme_watcher(handle.clone(), state_ref.db.clone());

            // Lightweight local ./data/local/ watcher (zero crate overhead, works identically on Linux & Windows)
            let watch_local_dir = state_ref.paths.local_library_dir.clone();
            let watch_handle = handle.clone();
            std::thread::spawn(move || {
                let fingerprint = |dir: &Path| -> String {
                    let mut items = Vec::new();
                    if let Ok(rd) = std::fs::read_dir(dir) {
                        for e in rd.flatten() {
                            let name = e.file_name().to_string_lossy().to_string();
                            let mtime = e
                                .metadata()
                                .ok()
                                .and_then(|m| m.modified().ok())
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs())
                                .unwrap_or(0);
                            items.push(format!("{name}:{mtime}"));
                        }
                    }
                    items.sort();
                    items.join("|")
                };
                let mut last = fingerprint(&watch_local_dir);
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(12));
                    let next = fingerprint(&watch_local_dir);
                    if next != last {
                        last = next;
                        let _ = watch_handle.emit("local://changed", ());
                    }
                }
            });

            // Auto-start bundled FlareSolverr and Suwayomi sidecars in background (zero manual clicking!)
            let bg_engine = state_ref.engine.clone();
            let bg_db = state_ref.db.clone();
            let bg_suwayomi = state_ref.suwayomi.clone();
            let bg_flare_manager = state_ref.flare_manager.clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(cfg) = bg_db.get_settings() {
                    if cfg.engine_mode == "remote" {
                        // Remote servers own their proxy and extension configuration.
                        // Check remote health first and inspect FlareSolverr read-only so
                        // packaged FlareSolverr stays disabled whenever the remote server has it active
                        // (and never starts prematurely while disconnected).
                        let st = bg_engine.health_check(&handle).await;
                        if st.is_ok() {
                            let remote_flare = bg_suwayomi
                                .get_remote_flaresolverr_status()
                                .await
                                .ok()
                                .flatten()
                                .map(|r| (r.enabled, r.url));
                            let flare_status = bg_flare_manager
                                .sync_with_remote(&cfg, remote_flare)
                                .await;
                            let _ = handle.emit("flaresolverr://status", &flare_status);
                        }
                        return;
                    }

                    // Local sidecar mode: start/reuse FlareSolverr first so Suwayomi receives its effective URL.
                    let flare_status = bg_flare_manager.sync_with_remote(&cfg, None).await;
                    let _ = handle.emit("flaresolverr://status", &flare_status);
                    let effective_cfg = flare_status.effective_settings(&cfg);

                    let st = bg_engine.status().await;
                    if cfg.engine_mode == "sidecar"
                        && st.assets.jre_installed
                        && st.assets.suwayomi_installed
                        && st.state == "stopped"
                    {
                        if bg_engine.start(&effective_cfg, &handle).await.is_ok() {
                            if !cfg.extension_repos.is_empty() {
                                let _ = bg_suwayomi
                                    .set_extension_repos(&cfg.extension_repos)
                                    .await;
                            }
                            let _ = bg_suwayomi
                                .apply_flaresolverr_settings(&effective_cfg)
                                .await;
                        }
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::get_settings,
            commands::update_settings,
            commands::get_theme_tokens,
            commands::get_engine_status,
            commands::get_engine_logs,
            commands::bootstrap_engine,
            commands::start_engine,
            commands::stop_engine,
            commands::check_engine_health,
            commands::suwayomi_login,
            commands::suwayomi_logout,
            commands::quick_setup_extensions,
            commands::test_flaresolverr,
            commands::get_flaresolverr_status,
            commands::open_external_url,
            commands::open_path_in_explorer,
            commands::get_anilist_account,
            commands::anilist_login_with_token,
            commands::anilist_start_oauth,
            commands::anilist_cancel_oauth,
            commands::anilist_logout,
            commands::anilist_pull_library,
            commands::get_library_entries,
            commands::get_suwayomi_library,
            commands::sync_suwayomi_library,
            commands::suwayomi_refresh_anilist_profile,
            commands::suwayomi_set_anilist_username,
            commands::suwayomi_search_anilist_tracker,
            commands::suwayomi_bind_anilist_track,
            commands::suwayomi_unbind_anilist_track,
            commands::suwayomi_set_track_ignored,
            commands::update_entry_progress,
            commands::flush_anilist_sync_queue,
            commands::set_entry_private_mode,
            commands::set_entry_pinned,
            commands::set_entry_upscale_mode,
            commands::get_upscaler_status,
            commands::install_ai_upscaler,
            commands::remove_ai_upscaler,
            commands::set_entry_custom_cover,
            commands::fetch_cover_candidates,
            commands::search_all_extensions,
            commands::get_anilist_custom_lists,
            commands::update_entry_custom_lists,
            commands::set_discord_presence,
            commands::clear_discord_presence,
            commands::get_anilist_media_details,
            commands::add_anilist_manga_to_library,
            commands::update_entry_metadata,
            commands::get_entry_chapter_history,
            commands::add_local_library_entry,
            commands::search_anilist_manga,
            commands::get_extension_repos,
            commands::set_extension_repos,
            commands::fetch_extensions,
            commands::list_extensions,
            commands::install_extension,
            commands::update_extension,
            commands::uninstall_extension,
            commands::list_installed_sources,
            commands::search_sources_for_entry,
            commands::resolve_manga_url,
            commands::bind_manga_source,
            commands::unbind_manga_source,
            commands::set_scanlator_preference,
            commands::fetch_manga_chapters,
            commands::find_chapter_fallback,
            commands::browse_source_manga,
            commands::add_remote_manga_to_library,
            commands::fetch_chapter_pages,
            commands::record_chapter_read_progress,
            commands::get_continue_reading,
            commands::get_reading_history,
            commands::clear_reading_history,
            commands::upsert_page_bookmark,
            commands::list_page_bookmarks,
            commands::delete_page_bookmark,
            commands::get_anilist_manga_stats,
            commands::get_chapter_resume_page,
            commands::set_entry_reader_mode,
            commands::scan_local_library,
            commands::fetch_local_chapters,
            commands::enqueue_chapter_download,
            commands::get_download_queue_status,
            commands::clear_download_queue,
            commands::get_cache_stats,
            commands::prune_cache_now,
            commands::clear_unpinned_cache,
            commands::list_downloaded_cbz,
            commands::set_download_pinned,
            commands::delete_downloaded_cbz,
            commands::check_reading_updates,
            commands::list_extension_health,
            commands::open_site_webview,
            commands::import_tachibk_backup,
            commands::export_portable_backup,
            commands::import_portable_backup,
            commands::list_db_snapshots,
            commands::create_db_snapshot_now,
            commands::check_app_update,
            commands::install_app_update,
            commands::get_app_launcher_status,
            commands::install_app_launcher,
            commands::uninstall_app_launcher,
            commands::save_reader_clip,
            commands::batch_update_library_entries,
            commands::list_downloaded_entry_ids,
            commands::list_secondary_accounts,
            commands::connect_mal_token,
            commands::connect_mangaupdates_login,
            commands::set_secondary_tracker_enabled,
            commands::disconnect_secondary_tracker,
            commands::get_entry_secondary_links,
            commands::search_secondary_tracker,
            commands::link_secondary_tracker,
            commands::unlink_secondary_tracker,
            commands::sync_entry_secondary_trackers,
            commands::get_sync_helper_status,
            commands::generate_syncthing_stignore,
            commands::merge_sync_conflict_db,
            commands::read_cover_bytes,
            commands::record_reading_heartbeat,
            commands::send_desktop_notification,
            commands::prefetch_media_urls,
            commands::trim_process_memory,
            commands::match_local_series_to_anilist,
        ])
        .build(tauri::generate_context!())
        .expect("Error while building Koosuto application");

    let shutdown_flare_manager = flare_manager.clone();
    app.run(move |_app_handle, event| {
        if let RunEvent::Exit = event {
            // Stop managed Suwayomi-Server and bundled FlareSolverr sidecars, then checkpoint WAL
            tauri::async_runtime::block_on(async {
                let _ = engine.stop(None).await;
                shutdown_flare_manager.stop().await;
            });
            discord_rpc.clear_and_disconnect();
            let _ = db.checkpoint();
        }
    });
}

async fn handle_media_request(
    uri_str: &str,
    cache: &CacheManager,
    upscaler: &UpscalerManager,
    db: &Database,
) -> tauri::http::Response<Vec<u8>> {
    let parsed = match url::Url::parse(uri_str) {
        Ok(u) => u,
        Err(_) => return error_response(400, "Invalid media URL"),
    };

    let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
    let path = parsed.path();
    let entry_id = params.get("entryId").and_then(|s| s.parse::<i64>().ok());
    let chapter_id = params.get("chapterId").cloned();

    let result: anyhow::Result<(Vec<u8>, &'static str)> = match path {
        "/cbz" => {
            let archive = params.get("archive").cloned().unwrap_or_default();
            let entry = params.get("entry").cloned().unwrap_or_default();
            tokio::task::spawn_blocking(move || local_cbz::read_cbz_entry(Path::new(&archive), &entry))
                .await
                .unwrap_or_else(|e| Err(anyhow::anyhow!(e)))
        }
        "/file" => {
            let file_path = params.get("path").cloned().unwrap_or_default();
            tokio::task::spawn_blocking(move || local_cbz::read_local_image(Path::new(&file_path)))
                .await
                .unwrap_or_else(|e| Err(anyhow::anyhow!(e)))
        }
        "/remote" => {
            let target_url = params.get("url").cloned().unwrap_or_default();
            if let Some(max_w) = params.get("thumb").and_then(|s| s.parse::<u32>().ok()) {
                cache
                    .get_or_create_thumbnail(&target_url, max_w, entry_id)
                    .await
            } else {
                cache
                    .get_or_fetch_page(&target_url, entry_id, chapter_id.as_deref())
                    .await
            }
        }
        _ => return error_response(404, "Unknown media route"),
    };

    match result {
        Ok((bytes, mime)) => {
            let want_ai = params
                .get("upscale")
                .map(|v| v.eq_ignore_ascii_case("ai"))
                .unwrap_or(false);

            let (final_bytes, final_mime, up_header) = if want_ai {
                let settings = db.get_settings().unwrap_or_default();
                let denoise = params
                    .get("denoise")
                    .map(String::as_str)
                    .unwrap_or(&settings.upscaler_ai_denoise);
                let max_w = params
                    .get("maxw")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(settings.upscaler_max_input_width);
                let out = upscaler
                    .upscale_page_bytes(
                        bytes,
                        mime,
                        denoise,
                        max_w,
                        entry_id,
                        chapter_id.as_deref(),
                    )
                    .await;
                (out.bytes, out.mime, Some(out.status_header))
            } else {
                (bytes, mime, None)
            };

            let is_remote_thumbnail = path == "/remote"
                && (params.contains_key("thumb")
                    || params
                        .get("url")
                        .map(|u| u.contains("/thumbnail") || u.contains("/cover/"))
                        .unwrap_or(false));

            let mut builder = tauri::http::Response::builder()
                .status(200)
                .header("Content-Type", final_mime)
                .header(
                    "Cache-Control",
                    if want_ai || (path == "/remote" && !is_remote_thumbnail) {
                        "no-store"
                    } else if is_remote_thumbnail {
                        "public, max-age=604800"
                    } else {
                        "public, max-age=86400"
                    },
                )
                .header("Access-Control-Allow-Origin", "*")
                .header("Access-Control-Expose-Headers", "X-Koosuto-Upscaled");

            if let Some(hdr) = up_header {
                builder = builder.header("X-Koosuto-Upscaled", hdr);
            }

            builder
                .body(final_bytes)
                .unwrap_or_else(|_| error_response(500, "Failed to build media response"))
        }
        Err(err) => error_response(500, &err.to_string()),
    }
}

fn error_response(status: u16, msg: &str) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", "text/plain; charset=utf-8")
        .header("Access-Control-Allow-Origin", "*")
        .body(msg.as_bytes().to_vec())
        .unwrap()
}
