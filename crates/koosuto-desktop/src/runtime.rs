use crate::{app::AppModel, theme};
use gpui::{Context, Window};
use koosuto_core::{events::CoreEvent, theme::ThemeTokens, KoosutoCore};
use koosuto_desktop::platform::{
    discord_rpc::DiscordRpcManager, theme::resolve_theme_from_settings,
};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::{
    runtime::Handle,
    sync::{broadcast, watch},
    task::JoinSet,
};

fn fingerprint(dir: &Path) -> Vec<(std::ffi::OsString, Option<SystemTime>)> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.file_name(), e.metadata().and_then(|m| m.modified()).ok()))
        .collect();
    entries.sort_unstable();
    entries
}

pub fn startup(rt: &Handle, core: Arc<KoosutoCore>, offline: bool) -> JoinSet<()> {
    let _runtime = rt.enter();
    let mut tasks = JoinSet::new();
    let maintenance = core.clone();
    tasks.spawn_blocking(move || {
        if let Err(e) = maintenance.prune_cache_now() {
            eprintln!("Cache pruning: {e:#}");
        }
        if let Err(e) = maintenance
            .db
            .ensure_daily_snapshot(&maintenance.paths.root.join("backups"), 5)
        {
            eprintln!("Daily snapshot: {e:#}");
        }
    });
    let local = core.clone();
    tasks.spawn(async move {
        let dir = &local.paths.local_library_dir;
        let mut last = fingerprint(dir);
        loop {
            tokio::time::sleep(Duration::from_secs(12)).await;
            let current = fingerprint(dir);
            if last != current {
                last = current;
                local.local_library_changed();
            }
        }
    });
    if !offline {
        tasks.spawn(async move {
            if let Err(e) = core.auto_start().await {
                eprintln!("Engine startup: {e:#}");
            }
        });
    }
    tasks
}

/// Tokio owns IO and timers. GPUI only wakes when a new snapshot or event arrives.
pub fn subscribe(
    model: &AppModel,
    mut events: broadcast::Receiver<CoreEvent>,
    mut themes: watch::Receiver<ThemeTokens>,
    window: &Window,
    cx: &mut Context<AppModel>,
) {
    let core = model.core.clone();
    let rt = model.rt.clone();
    let discord = model.discord.clone();
    cx.spawn(async move |this, cx| loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(broadcast::error::RecvError::Lagged(_)) => {
                let status = core.engine.status().await;
                if this
                    .update(cx, |model, cx| {
                        model.event(CoreEvent::EngineStatus(status), cx)
                    })
                    .is_err()
                {
                    break;
                }
                CoreEvent::SettingsChanged
            }
            Err(broadcast::error::RecvError::Closed) => break,
        };
        if matches!(
            event,
            CoreEvent::LibraryUpdated | CoreEvent::LocalLibraryChanged
        ) {
            let local_changed = matches!(event, CoreEvent::LocalLibraryChanged);
            let db = core.db.clone();
            if let Ok(Ok(stats)) = rt.spawn_blocking(move || db.stats()).await {
                if this
                    .update(cx, |model, cx| {
                        model.on_library_updated(stats, local_changed, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        } else if matches!(event, CoreEvent::SettingsChanged) {
            let c = core.clone();
            let d = discord.clone();
            let Ok(Ok((settings, tokens))) = rt
                .spawn(async move {
                    let settings = c.db.get_settings()?;
                    clear_private_presence(&d, &settings);
                    let tokens = resolve_theme_from_settings(&settings).await;
                    Ok::<_, anyhow::Error>((settings, tokens))
                })
                .await
            else {
                continue;
            };
            if this
                .update(cx, |model, cx| {
                    model.on_settings_changed(settings, tokens, cx);
                })
                .is_err()
            {
                break;
            }
        } else if this.update(cx, |model, cx| model.event(event, cx)).is_err() {
            break;
        }
    })
    .detach();
    cx.spawn_in(window, async move |this, cx| {
        while themes.changed().await.is_ok() {
            let tokens = themes.borrow_and_update().clone();
            if this
                .update_in(cx, |model, window, cx| {
                    // Keep fullscreen Reader swapchain opaque even when Linux window transparency is enabled.
                    if !model.has_active_reader() {
                        window.set_background_appearance(theme::appearance(&tokens));
                    }
                    theme::apply(&tokens, &model.settings, cx);
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

fn clear_private_presence(discord: &DiscordRpcManager, settings: &koosuto_core::db::AppSettings) {
    if !settings.discord_rpc_enabled || settings.incognito_mode {
        discord.clear_and_disconnect();
    }
}
