#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bench;
mod runtime;
mod theme;
mod views;

use anyhow::Result;
use gpui::{
    px, size, App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions,
};
use gpui_component::{Root, TitleBar};
use koosuto_core::{
    db::{AppSettings, DbHealth},
    engine::EngineStatus,
    theme::ThemeTokens,
    KoosutoCore,
};
use koosuto_desktop::platform::{
    discord_rpc::DiscordRpcManager, theme::resolve_theme_from_settings, updater,
};
use std::sync::Arc;
use tokio::{
    runtime::{Handle, Runtime},
    sync::watch,
};

struct Session {
    core: Arc<KoosutoCore>,
    rt: Handle,
    discord: DiscordRpcManager,
    settings: AppSettings,
    themes: watch::Sender<ThemeTokens>,
    engine: EngineStatus,
    stats: DbHealth,
    bench: Option<bench::LibraryBench>,
    reader_bench: Option<bench::ReaderBenchConfig>,
    offline: bool,
    retain_all_cache: bool,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    let value_of = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .filter(|v| !v.is_empty() && !v.starts_with("--"))
            .cloned()
    };
    if flag("--help") {
        println!(
            "koosuto-desktop [--data-dir PATH | --non-portable] [--fullscreen] [--offline] [--layout MODE] [--opacity FLOAT] [--retain-all-cache] [--bench] [--bench-exit] [--bench-reader PATH] [--bench-reader-exit] [--bench-reader-filters]"
        );
        return Ok(());
    }
    if flag("--data-dir") {
        anyhow::ensure!(
            value_of("--data-dir").is_some(),
            "--data-dir requires a path"
        );
    }
    updater::cleanup_stale_old_binary();
    let runtime = Runtime::new()?;
    let core = Arc::new(KoosutoCore::open_portable()?);
    let discord = DiscordRpcManager::new();
    let mut settings = core.db.get_settings()?;
    if let Some(layout_override) = value_of("--layout") {
        settings.library_layout = layout_override;
    }
    if let Some(opacity_override) = value_of("--opacity").and_then(|v| v.parse::<f32>().ok()) {
        settings.window_opacity = opacity_override.clamp(0.55, 1.0);
    }
    let stats = core.db.stats()?;
    let events = core.subscribe();
    let tokens = runtime.block_on(resolve_theme_from_settings(&settings));
    let themes = watch::Sender::new(tokens.clone());
    #[cfg(target_os = "linux")]
    {
        let _entered = runtime.enter();
        koosuto_desktop::platform::theme::linux::spawn_portal_and_css_watcher(
            themes.clone(),
            core.db.clone(),
        );
    }
    let fullscreen = flag("--fullscreen");
    let offline = flag("--offline");
    let retain_all_cache = flag("--retain-all-cache");
    let bench = (flag("--bench") || flag("--bench-exit"))
        .then(|| bench::LibraryBench::new(flag("--bench-exit")));
    let reader_bench = value_of("--bench-reader").map(|path| bench::ReaderBenchConfig {
        chapter_path: std::path::PathBuf::from(path),
        exit_after_return: flag("--bench-reader-exit"),
        with_filters: flag("--bench-reader-filters"),
        delay_open_secs: 3,
        idle_after_close_secs: 4,
    });
    eprintln!(
        "Koosuto {} · schema {} · {} titles · {}",
        env!("CARGO_PKG_VERSION"),
        stats.schema_version,
        stats.library_count,
        tokens.theme_name
    );
    let session = Session {
        core: core.clone(),
        rt: runtime.handle().clone(),
        discord: discord.clone(),
        engine: runtime.block_on(core.engine.status()),
        settings,
        themes,
        stats,
        bench,
        reader_bench,
        offline,
        retain_all_cache,
    };
    let mut startup = runtime::startup(runtime.handle(), core.clone(), offline);
    let (opened, result) = std::sync::mpsc::channel();
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            theme::apply(&tokens, &session.settings, cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            cx.activate(true);
            let bounds = Bounds::centered(None, size(px(1400.), px(900.)), cx);
            let custom = session.settings.custom_titlebar;
            let options = WindowOptions {
                window_bounds: Some(if fullscreen {
                    WindowBounds::Fullscreen(bounds)
                } else {
                    WindowBounds::Windowed(bounds)
                }),
                window_min_size: Some(size(px(720.), px(480.))),
                window_background: theme::appearance(&tokens),
                window_decorations: Some(if custom {
                    WindowDecorations::Client
                } else {
                    WindowDecorations::Server
                }),
                app_id: Some("com.koosuto.app".into()),
                ..if custom {
                    TitleBar::window_options()
                } else {
                    WindowOptions {
                        titlebar: Some(TitlebarOptions {
                            title: Some("Koosuto".into()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }
                }
            };
            let task = cx.open_window(options, move |window, cx| {
                window.set_window_title("Koosuto");
                let model = cx.new(|cx| app::AppModel::mount(session, events, window, cx));
                window.on_next_frame(|window, _| {
                    let viewport = window.viewport_size();
                    let scale = window.scale_factor();
                    eprintln!(
                        "Koosuto window: {:.0}x{:.0} scale={scale:.2} phys={:.0}x{:.0}",
                        f32::from(viewport.width),
                        f32::from(viewport.height),
                        f32::from(viewport.width) * scale,
                        f32::from(viewport.height) * scale
                    );
                });
                cx.new(|cx| Root::new(model, window, cx))
            });
            cx.spawn(async move |cx| {
                let outcome = task.await.map(|_| ());
                let failed = outcome.is_err();
                let _ = opened.send(outcome);
                if failed {
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    discord.clear_and_disconnect();
    runtime.block_on(async {
        // Wait for in-flight blocking maintenance before the final WAL checkpoint.
        startup.shutdown().await;
        core.shutdown().await
    })?;
    eprintln!("Koosuto shutdown: WAL checkpoint complete");
    result.try_recv()??;
    Ok(())
}
