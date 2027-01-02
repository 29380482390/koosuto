mod appearance_reader;
mod sync_engine_backups;

use self::{
    appearance_reader::{render_appearance_section, render_reader_section},
    sync_engine_backups::{render_backups_section, render_engine_section, render_sync_section},
};
use gpui::{
    div, prelude::*, px, rgba, AnyElement, Context, Entity, EventEmitter, FocusHandle, FontWeight,
    KeyDownEvent, MouseButton, PathPromptOptions, SharedString, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::InputState,
    ActiveTheme, Icon, IconName, Sizable, WindowExt,
};
use koosuto_core::{
    cache::CacheStats,
    db::{AppSettings, DbSnapshotInfo, ReaderKeybinds},
    engine::{bootstrap::BootstrapProgress, EngineStatus},
    flaresolverr::sidecar::FlareSolverrRuntimeStatus,
    sync_helper::SyncHelperStatus,
    trackers::{secondary::SecondaryTrackerAccount, TrackerAccount},
    upscaler::{UpscalerProgressEvent, UpscalerStatus},
    KoosutoCore,
};
use koosuto_desktop::platform::{
    discord_rpc::{now_unix_secs, DiscordRpcManager, PresenceUpdate},
    notifications,
    os_integration::{self, AppLauncherStatus},
    updater::{self, AppUpdateCheckResult},
};
use std::sync::Arc;
use tokio::runtime::Handle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Appearance,
    Reader,
    SyncTrackers,
    EngineSources,
    BackupsUpdates,
}

impl SettingsSection {
    pub const ALL: [Self; 5] = [
        Self::Appearance,
        Self::Reader,
        Self::SyncTrackers,
        Self::EngineSources,
        Self::BackupsUpdates,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Reader => "Reader",
            Self::SyncTrackers => "Sync & Trackers",
            Self::EngineSources => "Engine & Sources",
            Self::BackupsUpdates => "Backups & Updates",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Appearance => IconName::Palette,
            Self::Reader => IconName::BookOpen,
            Self::SyncTrackers => IconName::User,
            Self::EngineSources => IconName::Cpu,
            Self::BackupsUpdates => IconName::HardDrive,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeybindField {
    NextPage,
    PrevPage,
    NextChapter,
    PrevChapter,
    ToggleHud,
    ToggleFullscreen,
    ToggleAutoScroll,
    AutoScrollFaster,
    AutoScrollSlower,
    BookmarkPage,
    ToggleCoverOffset,
}

impl KeybindField {
    pub const ALL: [(Self, &'static str); 11] = [
        (Self::NextPage, "Next Page / Scroll Down"),
        (Self::PrevPage, "Previous Page / Scroll Up"),
        (Self::NextChapter, "Next Chapter"),
        (Self::PrevChapter, "Previous Chapter"),
        (Self::ToggleHud, "Toggle Reader HUD"),
        (Self::ToggleFullscreen, "Toggle Fullscreen"),
        (Self::ToggleAutoScroll, "Toggle Auto-Scroll"),
        (Self::AutoScrollFaster, "Auto-Scroll Faster"),
        (Self::AutoScrollSlower, "Auto-Scroll Slower"),
        (Self::BookmarkPage, "Bookmark Page"),
        (Self::ToggleCoverOffset, "Toggle Cover Solo"),
    ];

    pub fn get(self, kb: &ReaderKeybinds) -> &str {
        match self {
            Self::NextPage => &kb.next_page,
            Self::PrevPage => &kb.prev_page,
            Self::NextChapter => &kb.next_chapter,
            Self::PrevChapter => &kb.prev_chapter,
            Self::ToggleHud => &kb.toggle_hud,
            Self::ToggleFullscreen => &kb.toggle_fullscreen,
            Self::ToggleAutoScroll => &kb.toggle_auto_scroll,
            Self::AutoScrollFaster => &kb.auto_scroll_faster,
            Self::AutoScrollSlower => &kb.auto_scroll_slower,
            Self::BookmarkPage => &kb.bookmark_page,
            Self::ToggleCoverOffset => &kb.toggle_cover_offset,
        }
    }

    pub fn set(self, kb: &mut ReaderKeybinds, val: String) {
        match self {
            Self::NextPage => kb.next_page = val,
            Self::PrevPage => kb.prev_page = val,
            Self::NextChapter => kb.next_chapter = val,
            Self::PrevChapter => kb.prev_chapter = val,
            Self::ToggleHud => kb.toggle_hud = val,
            Self::ToggleFullscreen => kb.toggle_fullscreen = val,
            Self::ToggleAutoScroll => kb.toggle_auto_scroll = val,
            Self::AutoScrollFaster => kb.auto_scroll_faster = val,
            Self::AutoScrollSlower => kb.auto_scroll_slower = val,
            Self::BookmarkPage => kb.bookmark_page = val,
            Self::ToggleCoverOffset => kb.toggle_cover_offset = val,
        }
    }
}

#[derive(Debug, Clone)]
pub enum SettingsAction {
    Close,
    OpenSetupWizard,
    OpenExtensions,
}

pub struct SettingsView {
    pub(super) core: Arc<KoosutoCore>,
    pub(super) rt: Handle,
    pub(super) discord: DiscordRpcManager,
    pub(super) settings: AppSettings,
    pub(super) engine: EngineStatus,
    pub(super) bootstrap: Option<BootstrapProgress>,
    pub(super) section: SettingsSection,
    pub(super) focus: FocusHandle,
    pub(super) pending_syncs: i64,

    // Keybind capture
    pub(super) capturing_keybind: Option<KeybindField>,

    // Appearance inputs
    pub(super) matugen_input: Entity<InputState>,
    pub(super) accent_input: Entity<InputState>,
    pub(super) win_bg_input: Entity<InputState>,
    pub(super) surf_bg_input: Entity<InputState>,
    pub(super) win_fg_input: Entity<InputState>,
    pub(super) font_input: Entity<InputState>,

    // Sync & trackers
    pub(super) anilist_account: Option<TrackerAccount>,
    pub(super) oauth_busy: bool,
    pub(super) anilist_client_input: Entity<InputState>,
    pub(super) anilist_token_input: Entity<InputState>,
    pub(super) secondary_accounts: Vec<SecondaryTrackerAccount>,
    pub(super) mal_token_input: Entity<InputState>,
    pub(super) mu_user_input: Entity<InputState>,
    pub(super) mu_pass_input: Entity<InputState>,
    pub(super) discord_id_input: Entity<InputState>,
    pub(super) sync_helper: Option<SyncHelperStatus>,

    // Engine, FlareSolverr, Upscaler, Cache & OS Launcher
    pub(super) engine_port_input: Entity<InputState>,
    pub(super) remote_url_input: Entity<InputState>,
    pub(super) flare_url_input: Entity<InputState>,
    pub(super) flare_status: Option<FlareSolverrRuntimeStatus>,
    pub(super) engine_logs: Vec<String>,
    pub(super) show_logs: bool,
    pub(super) engine_busy: bool,
    pub(super) upscaler_status: Option<UpscalerStatus>,
    pub(super) upscaler_progress: Option<UpscalerProgressEvent>,
    pub(super) upscaler_busy: bool,
    pub(super) cache_stats: Option<CacheStats>,
    pub(super) launcher_status: Option<AppLauncherStatus>,

    // Backups & App Updates
    pub(super) snapshots: Vec<DbSnapshotInfo>,
    pub(super) backup_busy: bool,
    pub(super) manifest_url_input: Entity<InputState>,
    pub(super) update_result: Option<AppUpdateCheckResult>,
    pub(super) update_busy: bool,
}

impl EventEmitter<SettingsAction> for SettingsView {}

impl SettingsView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        discord: DiscordRpcManager,
        settings: AppSettings,
        engine: EngineStatus,
        pending_syncs: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let make_input =
            |val: &str, ph: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                let v = val.to_owned();
                cx.new(|cx| InputState::new(window, cx).placeholder(ph).default_value(v))
            };

        let matugen_input = make_input(
            &settings.matugen_path,
            "Auto-detect (~/.cache/matugen)",
            window,
            cx,
        );
        let accent_input = make_input(
            &settings.custom_accent_color,
            "#c78d4e (empty = default)",
            window,
            cx,
        );
        let win_bg_input = make_input(&settings.custom_window_bg, "#141210", window, cx);
        let surf_bg_input = make_input(&settings.custom_surface_bg, "#1f1b18", window, cx);
        let win_fg_input = make_input(&settings.custom_window_fg, "#ede7df", window, cx);
        let font_input = make_input(
            &settings.custom_font_family,
            "Inter, Noto Sans, ...",
            window,
            cx,
        );

        let anilist_client_input = make_input(
            &settings.anilist_client_id,
            "Optional custom Client ID",
            window,
            cx,
        );
        let anilist_token_input = make_input(
            "",
            "Paste AniList access token or callback URL...",
            window,
            cx,
        );
        let mal_token_input = make_input("", "Paste MyAnimeList OAuth access token...", window, cx);
        let mu_user_input = make_input("", "MangaUpdates username", window, cx);
        let mu_pass_input = make_input("", "MangaUpdates password", window, cx);
        let discord_id_input = make_input(
            &settings.discord_client_id,
            "Numeric Discord Application ID",
            window,
            cx,
        );

        let engine_port_input = make_input(&settings.engine_port.to_string(), "4567", window, cx);
        let remote_url_input = make_input(
            &settings.remote_suwayomi_url,
            "http://192.168.1.50:4567",
            window,
            cx,
        );
        let flare_url_input = make_input(
            &settings.flaresolverr_url,
            "http://127.0.0.1:8191/v1",
            window,
            cx,
        );
        let manifest_url_input = make_input(
            &settings.update_manifest_url,
            "latest.json manifest URL",
            window,
            cx,
        );

        let focus = cx.focus_handle();
        let mut view = Self {
            core,
            rt,
            discord,
            settings,
            engine,
            bootstrap: None,
            section: SettingsSection::Appearance,
            focus,
            pending_syncs,
            capturing_keybind: None,
            matugen_input,
            accent_input,
            win_bg_input,
            surf_bg_input,
            win_fg_input,
            font_input,
            anilist_account: None,
            oauth_busy: false,
            anilist_client_input,
            anilist_token_input,
            secondary_accounts: Vec::new(),
            mal_token_input,
            mu_user_input,
            mu_pass_input,
            discord_id_input,
            sync_helper: None,
            engine_port_input,
            remote_url_input,
            flare_url_input,
            flare_status: None,
            engine_logs: Vec::new(),
            show_logs: false,
            engine_busy: false,
            upscaler_status: None,
            upscaler_progress: None,
            upscaler_busy: false,
            cache_stats: None,
            launcher_status: None,
            snapshots: Vec::new(),
            backup_busy: false,
            manifest_url_input,
            update_result: None,
            update_busy: false,
        };
        view.refresh_runtime_state(cx);
        view
    }

    pub fn update_settings_snapshot(&mut self, settings: AppSettings, cx: &mut Context<Self>) {
        self.settings = settings;
        cx.notify();
    }

    pub fn update_engine(&mut self, status: EngineStatus, cx: &mut Context<Self>) {
        self.engine = status;
        cx.notify();
    }

    pub fn update_bootstrap(&mut self, progress: BootstrapProgress, cx: &mut Context<Self>) {
        self.bootstrap = Some(progress);
        cx.notify();
    }

    pub fn update_flaresolverr(
        &mut self,
        status: FlareSolverrRuntimeStatus,
        cx: &mut Context<Self>,
    ) {
        self.flare_status = Some(status);
        cx.notify();
    }

    pub fn update_upscaler_progress(
        &mut self,
        progress: UpscalerProgressEvent,
        cx: &mut Context<Self>,
    ) {
        self.upscaler_progress = Some(progress);
        cx.notify();
    }

    pub fn update_account(&mut self, account: TrackerAccount, cx: &mut Context<Self>) {
        self.anilist_account = Some(account);
        self.oauth_busy = false;
        cx.notify();
    }

    pub(super) fn refresh_runtime_state(&mut self, cx: &mut Context<Self>) {
        // Phase 1: fast local SQLite / filesystem / sidecar status (never blocks on remote Tailscale).
        let core_fast = self.core.clone();
        let fast_task = self.rt.spawn(async move {
            let acct = core_fast.get_anilist_account().ok().flatten();
            let sec = core_fast.list_secondary_accounts().unwrap_or_default();
            let sync_h = core_fast.get_sync_helper_status().ok();
            let cache = core_fast.get_cache_stats().ok();
            let snaps = core_fast.list_db_snapshots().unwrap_or_default();
            let up = core_fast.upscaler.status().await;
            let logs = core_fast.engine.logs().await;
            let launcher = os_integration::get_status().ok();
            (acct, sec, sync_h, cache, snaps, up, logs, launcher)
        });
        cx.spawn(async move |this, cx| {
            if let Ok((acct, sec, sync_h, cache, snaps, up, logs, launcher)) = fast_task.await {
                let _ = this.update(cx, |v, cx| {
                    v.anilist_account = acct;
                    v.secondary_accounts = sec;
                    v.sync_helper = sync_h;
                    v.cache_stats = cache;
                    v.snapshots = snaps;
                    v.upscaler_status = Some(up);
                    v.engine_logs = logs;
                    v.launcher_status = launcher;
                    cx.notify();
                });
            }
        })
        .detach();

        // Phase 2: remote FlareSolverr status fetched independently so slow Tailscale never stalls Settings.
        let core_remote = self.core.clone();
        let remote_task = self
            .rt
            .spawn(async move { core_remote.get_flaresolverr_status().await.ok() });
        cx.spawn(async move |this, cx| {
            if let Ok(flare) = remote_task.await {
                let _ = this.update(cx, |v, cx| {
                    v.flare_status = flare;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn persist_settings(
        &mut self,
        toast: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = self.settings.clone();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.update_settings(next).await });
        cx.spawn_in(window, async move |_, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = cx.update(|window, cx| match res {
                Ok(_) => {
                    if let Some(msg) = toast {
                        window.push_notification(msg, cx);
                    }
                }
                Err(e) => window.push_notification(format!("Could not save settings: {e}"), cx),
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn save_appearance_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.matugen_path = self.matugen_input.read(cx).value().trim().to_owned();
        self.settings.custom_accent_color = self.accent_input.read(cx).value().trim().to_owned();
        self.settings.custom_window_bg = self.win_bg_input.read(cx).value().trim().to_owned();
        self.settings.custom_surface_bg = self.surf_bg_input.read(cx).value().trim().to_owned();
        self.settings.custom_window_fg = self.win_fg_input.read(cx).value().trim().to_owned();
        self.settings.custom_font_family = self.font_input.read(cx).value().trim().to_owned();
        self.persist_settings(Some("Saved appearance settings."), window, cx);
    }

    // -------------------------------------------------------------------------
    // Sync & Trackers actions
    // -------------------------------------------------------------------------

    pub(super) fn start_anilist_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.oauth_busy {
            self.core.anilist_cancel_oauth();
            self.oauth_busy = false;
            cx.notify();
            return;
        }
        let cid = self.anilist_client_input.read(cx).value().trim().to_owned();
        let client_opt = (!cid.is_empty()).then_some(cid);
        self.oauth_busy = true;
        cx.notify();

        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.anilist_start_oauth(client_opt, |url| open::that(url))
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.oauth_busy = false;
                match res {
                    Ok(acct) => {
                        let name = acct.username.clone();
                        v.anilist_account = Some(acct);
                        window.push_notification(format!("Signed in to AniList as @{name}!"), cx);
                    }
                    Err(e) => window.push_notification(format!("AniList OAuth: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn login_anilist_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.anilist_token_input.read(cx).value().trim().to_owned();
        if token.is_empty() {
            return;
        }
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.anilist_login_with_token(token).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(acct) => {
                        let name = acct.username.clone();
                        v.anilist_account = Some(acct);
                        v.anilist_token_input
                            .update(cx, |i, cx| i.set_value("", window, cx));
                        window.push_notification(format!("Connected AniList as @{name}!"), cx);
                    }
                    Err(e) => window.push_notification(format!("Token login failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn logout_anilist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self.rt.spawn_blocking(move || core.anilist_logout());
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update_in(cx, |v, window, cx| {
                    v.anilist_account = None;
                    window.push_notification("Disconnected AniList account.", cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn pull_anilist_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.anilist_pull_library().await });
        cx.spawn_in(window, async move |_, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = cx.update(|window, cx| match res {
                Ok(n) => window.push_notification(format!("Pulled {n} titles from AniList."), cx),
                Err(e) => window.push_notification(format!("AniList pull failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn flush_sync_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.flush_anilist_sync_queue().await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| match res {
                Ok(rep) => {
                    v.pending_syncs = rep.remaining as i64;
                    window.push_notification(
                        format!(
                            "Flushed {} sync(s), {} remaining.",
                            rep.flushed, rep.remaining
                        ),
                        cx,
                    );
                    cx.notify();
                }
                Err(e) => window.push_notification(format!("Sync flush failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn connect_mal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.mal_token_input.read(cx).value().trim().to_owned();
        if token.is_empty() {
            return;
        }
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.connect_mal_token(token).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(acct) => {
                        v.mal_token_input
                            .update(cx, |i, cx| i.set_value("", window, cx));
                        window.push_notification(
                            format!("Connected MyAnimeList ({}).", acct.username),
                            cx,
                        );
                        v.refresh_runtime_state(cx);
                    }
                    Err(e) => window.push_notification(format!("MAL connect failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn connect_mangaupdates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let user = self.mu_user_input.read(cx).value().trim().to_owned();
        let pass = self.mu_pass_input.read(cx).value().to_string();
        if user.is_empty() || pass.is_empty() {
            return;
        }
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.connect_mangaupdates_login(user, pass).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(acct) => {
                        v.mu_pass_input
                            .update(cx, |i, cx| i.set_value("", window, cx));
                        window.push_notification(
                            format!("Connected MangaUpdates ({}).", acct.username),
                            cx,
                        );
                        v.refresh_runtime_state(cx);
                    }
                    Err(e) => {
                        window.push_notification(format!("MangaUpdates login failed: {e}"), cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_secondary_tracker(
        &mut self,
        provider: String,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let p = provider.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.set_secondary_tracker_enabled(p, enabled));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update(cx, |v, cx| v.refresh_runtime_state(cx));
            }
        })
        .detach();
    }

    pub(super) fn disconnect_secondary_tracker(
        &mut self,
        provider: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let p = provider.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.disconnect_secondary_tracker(p));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update_in(cx, |v, window, cx| {
                    window.push_notification(format!("Disconnected {provider}."), cx);
                    v.refresh_runtime_state(cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn save_and_test_discord(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.discord_client_id = self.discord_id_input.read(cx).value().trim().to_owned();
        let cid = self.settings.discord_client_id.clone();
        let enabled = self.settings.discord_rpc_enabled;
        self.persist_settings(None, window, cx);
        let discord = self.discord.clone();
        let task = self.rt.spawn_blocking(move || {
            if !enabled {
                discord.clear_and_disconnect();
                "Discord RPC disabled & cleared.".to_owned()
            } else {
                discord.set_activity(
                    &cid,
                    &PresenceUpdate {
                        details: "Browsing Manga Library".into(),
                        state: "Koosuto v2".into(),
                        large_image: None,
                        large_text: Some("Koosuto".into()),
                        start_timestamp: Some(now_unix_secs()),
                    },
                )
            }
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(msg) = task.await {
                let _ = cx.update(|w, cx| w.push_notification(msg, cx));
            }
        })
        .detach();
    }

    pub(super) fn generate_stignore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.generate_syncthing_stignore());
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(st) => {
                        v.sync_helper = Some(st);
                        window.push_notification("Generated Syncthing .stignore cleanly.", cx);
                    }
                    Err(e) => window.push_notification(format!(".stignore failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn merge_conflict_db(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.merge_sync_conflict_db(path));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(rep) => {
                        window.push_notification(
                            format!(
                                "Merged conflict DB: {} entries, {} history, {} bookmarks, {} bindings.",
                                rep.entries_updated, rep.history_merged, rep.bookmarks_merged, rep.bindings_merged
                            ),
                            cx,
                        );
                        v.refresh_runtime_state(cx);
                    }
                    Err(e) => window.push_notification(format!("Merge failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn pick_and_merge_conflict_db(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select SQLite Sync-Conflict .db File to Merge".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = rx
                .await
                .ok()
                .and_then(|r| r.ok())
                .flatten()
                .and_then(|v| v.into_iter().next())
            {
                let _ = this.update_in(cx, |v, window, cx| {
                    v.merge_conflict_db(path.to_string_lossy().to_string(), window, cx);
                });
            }
        })
        .detach();
    }

    // -------------------------------------------------------------------------
    // Engine, FlareSolverr, Upscaler, Cache & OS Launcher actions
    // -------------------------------------------------------------------------

    pub(super) fn save_engine_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(port) = self
            .engine_port_input
            .read(cx)
            .value()
            .trim()
            .parse::<u16>()
        {
            if port >= 1024 {
                self.settings.engine_port = port;
            }
        }
        self.settings.remote_suwayomi_url =
            self.remote_url_input.read(cx).value().trim().to_owned();
        self.settings.flaresolverr_url = self.flare_url_input.read(cx).value().trim().to_owned();
        self.persist_settings(Some("Saved engine & FlareSolverr settings."), window, cx);
    }

    pub(super) fn run_engine_action(
        &mut self,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.engine_busy {
            return;
        }
        self.engine_busy = true;
        cx.notify();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            match action {
                "bootstrap" => core.bootstrap_engine().await,
                "start" => core.start_engine().await,
                "stop" => core.stop_engine().await,
                _ => core.check_engine_health().await,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.engine_busy = false;
                match res {
                    Ok(st) => {
                        v.engine = st;
                        v.refresh_runtime_state(cx);
                    }
                    Err(e) => window.push_notification(format!("Engine {action} failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn test_flaresolverr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.flare_url_input.read(cx).value().trim().to_owned();
        let arg = (!url.is_empty()).then_some(url);
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.test_flaresolverr(arg).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(r) => window.push_notification(r.message, cx),
                    Err(e) => {
                        window.push_notification(format!("FlareSolverr test failed: {e}"), cx)
                    }
                }
                v.refresh_runtime_state(cx);
            });
        })
        .detach();
    }

    pub(super) fn refresh_logs(&mut self, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self.rt.spawn(async move { core.engine.logs().await });
        cx.spawn(async move |this, cx| {
            if let Ok(logs) = task.await {
                let _ = this.update(cx, |v, cx| {
                    v.engine_logs = logs;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn install_or_remove_upscaler(
        &mut self,
        install: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.upscaler_busy {
            return;
        }
        self.upscaler_busy = true;
        cx.notify();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            if install {
                core.install_ai_upscaler().await
            } else {
                core.upscaler.remove().await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.upscaler_busy = false;
                v.upscaler_progress = None;
                match res {
                    Ok(st) => {
                        v.upscaler_status = Some(st);
                        window.push_notification(
                            if install {
                                "Real-CUGAN AI 2× installed!"
                            } else {
                                "Removed Real-CUGAN AI binaries."
                            },
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(format!("Upscaler error: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn prune_cache(
        &mut self,
        clear_all_unpinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let task = self.rt.spawn_blocking(move || {
            if clear_all_unpinned {
                core.clear_unpinned_cache()
            } else {
                core.prune_cache_now()
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(rep) => {
                        window.push_notification(
                            format!(
                                "Cleaned {} cached file(s), freed {}.",
                                rep.removed_files,
                                crate::views::downloads::format_bytes(rep.freed_bytes)
                            ),
                            cx,
                        );
                        v.refresh_runtime_state(cx);
                    }
                    Err(e) => window.push_notification(format!("Cache clean failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_launcher_shortcut(
        &mut self,
        install: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = self.rt.spawn_blocking(move || {
            if install {
                os_integration::install()
            } else {
                os_integration::uninstall()
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(st) => {
                        v.launcher_status = Some(st);
                        window.push_notification(
                            if install {
                                "Installed OS app launcher shortcut."
                            } else {
                                "Removed OS app launcher shortcut."
                            },
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(format!("Launcher shortcut failed: {e}"), cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn send_test_notification(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = notifications::send_os_notification(
            "Koosuto",
            "Desktop notifications are enabled and working!",
        );
        window.push_notification("Sent test OS desktop notification.", cx);
    }

    // -------------------------------------------------------------------------
    // Backups & App Updates actions
    // -------------------------------------------------------------------------

    pub(super) fn import_tachibk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backup_busy {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select Tachiyomi / Mihon .tachibk or .proto.gz Backup".into()),
        });
        let core = self.core.clone();
        let rt = self.rt.clone();
        self.backup_busy = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let picked = rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next());
            let outcome = match picked {
                Some(path) => Some(
                    rt.spawn_blocking(move || {
                        let bytes = std::fs::read(&path)?;
                        core.import_tachibk_backup(bytes)
                    })
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|r| r),
                ),
                None => None,
            };
            let _ = this.update_in(cx, |v, window, cx| {
                v.backup_busy = false;
                if let Some(res) = outcome {
                    match res {
                        Ok(rep) => window.push_notification(
                            format!(
                                "Imported .tachibk: {} found, {} added, {} updated, {} AniList linked.",
                                rep.total_found, rep.imported, rep.updated, rep.anilist_linked
                            ),
                            cx,
                        ),
                        Err(e) => window.push_notification(format!(".tachibk import failed: {e}"), cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn export_portable_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backup_busy {
            return;
        }
        let suggested = format!(
            "koosuto-backup-{}.json",
            chrono::Local::now().format("%Y-%m-%d")
        );
        let dir = self.core.paths.root.join("backups");
        let _ = std::fs::create_dir_all(&dir);
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        let core = self.core.clone();
        let rt = self.rt.clone();
        self.backup_busy = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let picked = rx.await.ok().and_then(|r| r.ok()).flatten();
            let outcome = match picked {
                Some(path) => Some(
                    rt.spawn_blocking(move || {
                        let json = core.export_portable_backup()?;
                        let len = json.len();
                        std::fs::write(&path, json)?;
                        Ok::<_, anyhow::Error>((path, len))
                    })
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|r| r),
                ),
                None => None,
            };
            let _ = this.update_in(cx, |v, window, cx| {
                v.backup_busy = false;
                if let Some(res) = outcome {
                    match res {
                        Ok((p, len)) => window.push_notification(
                            format!(
                                "Exported portable backup ({}) to {}",
                                crate::views::downloads::format_bytes(len as u64),
                                p.display()
                            ),
                            cx,
                        ),
                        Err(e) => window.push_notification(format!("Export failed: {e}"), cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn import_portable_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backup_busy {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select Koosuto Portable JSON Backup".into()),
        });
        let core = self.core.clone();
        let rt = self.rt.clone();
        self.backup_busy = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let picked = rx
                .await
                .ok()
                .and_then(|r| r.ok())
                .flatten()
                .and_then(|v| v.into_iter().next());
            let outcome = match picked {
                Some(path) => Some(
                    rt.spawn_blocking(move || {
                        let text = std::fs::read_to_string(&path)?;
                        core.import_portable_backup(text)
                    })
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|r| r),
                ),
                None => None,
            };
            let _ = this.update_in(cx, |v, window, cx| {
                v.backup_busy = false;
                if let Some(res) = outcome {
                    match res {
                        Ok(rep) => window.push_notification(
                            format!(
                                "Imported JSON backup: {} found, {} added, {} updated.",
                                rep.total_found, rep.imported, rep.updated
                            ),
                            cx,
                        ),
                        Err(e) => window.push_notification(format!("Import failed: {e}"), cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn create_snapshot_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.create_db_snapshot_now());
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(snap) => {
                        window.push_notification(
                            format!(
                                "Created snapshot {} ({}).",
                                snap.file_name,
                                crate::views::downloads::format_bytes(snap.size_bytes)
                            ),
                            cx,
                        );
                        v.refresh_runtime_state(cx);
                    }
                    Err(e) => window.push_notification(format!("Snapshot failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn check_app_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_busy {
            return;
        }
        let url = self.manifest_url_input.read(cx).value().trim().to_owned();
        if url != self.settings.update_manifest_url {
            self.settings.update_manifest_url = url.clone();
            self.persist_settings(None, window, cx);
        }
        self.update_busy = true;
        cx.notify();
        let task = self
            .rt
            .spawn(async move { updater::check_for_update(&url).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.update_busy = false;
                match res {
                    Ok(info) => {
                        let msg = if info.update_available {
                            format!("Update available: v{}!", info.latest_version)
                        } else {
                            format!("Koosuto v{} is up to date.", info.current_version)
                        };
                        v.update_result = Some(info);
                        window.push_notification(msg, cx);
                    }
                    Err(e) => window.push_notification(format!("Update check failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn install_app_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_busy {
            return;
        }
        let url = self.settings.update_manifest_url.clone();
        self.update_busy = true;
        cx.notify();
        let task = self
            .rt
            .spawn(async move { updater::download_and_install_update(&url).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.update_busy = false;
                match res {
                    Ok(ver) => {
                        window.push_notification(format!("Installed v{ver}. Restarting..."), cx);
                        cx.quit();
                    }
                    Err(e) => window.push_notification(format!("Update install failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.capturing_keybind else {
            return;
        };
        cx.stop_propagation();
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            self.capturing_keybind = None;
            cx.notify();
            return;
        }
        let stored = normalize_captured_key(key);
        field.set(&mut self.settings.reader_keybinds, stored);
        self.capturing_keybind = None;
        self.persist_settings(Some("Updated reader keybind."), window, cx);
    }
}

pub fn normalize_captured_key(gpui_key: &str) -> String {
    match gpui_key {
        "right" => "ArrowRight".into(),
        "left" => "ArrowLeft".into(),
        "up" => "ArrowUp".into(),
        "down" => "ArrowDown".into(),
        "space" => " ".into(),
        "tab" => "Tab".into(),
        "enter" => "Enter".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        other => other.to_owned(),
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (popover, bg, muted, border, fg, muted_fg, primary) = {
            let t = cx.theme();
            (
                t.popover,
                t.background,
                t.muted,
                t.border,
                t.foreground,
                t.muted_foreground,
                t.primary,
            )
        };

        let content: AnyElement = match self.section {
            SettingsSection::Appearance => render_appearance_section(self, cx),
            SettingsSection::Reader => render_reader_section(self, cx),
            SettingsSection::SyncTrackers => render_sync_section(self, cx),
            SettingsSection::EngineSources => render_engine_section(self, cx),
            SettingsSection::BackupsUpdates => render_backups_section(self, cx),
        };

        let nav_rail = div()
            .w(px(220.0))
            .h_full()
            .p_3()
            .bg(muted)
            .border_r_1()
            .border_color(border)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .px_2()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Settings)
                            .with_size(px(16.0))
                            .text_color(primary),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg)
                            .child("Settings"),
                    ),
            )
            .children(SettingsSection::ALL.into_iter().map(|sec| {
                Button::new(SharedString::from(format!("set-nav-{sec:?}")))
                    .small()
                    .w_full()
                    .icon(sec.icon())
                    .label(sec.label())
                    .when_else(self.section == sec, |b| b.primary(), |b| b.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.section = sec;
                        this.capturing_keybind = None;
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(format!("Koosuto v{}", env!("CARGO_PKG_VERSION"))),
            );

        div()
            .id("settings-modal-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x0000008c))
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(SettingsAction::Close)),
            )
            .child(
                div()
                    .id("settings-modal-shell")
                    .w(px(980.0))
                    .max_w(px(1080.0))
                    .h(px(740.0))
                    .max_h(px(860.0))
                    .rounded_xl()
                    .overflow_hidden()
                    .bg(popover)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_row()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(nav_rail)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(bg)
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px_5()
                                    .py_3()
                                    .border_b_1()
                                    .border_color(border)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(fg)
                                            .child(self.section.label()),
                                    )
                                    .child(
                                        Button::new("settings-close")
                                            .small()
                                            .ghost()
                                            .icon(IconName::Close)
                                            .on_click(cx.listener(|_, _, _, cx| {
                                                cx.emit(SettingsAction::Close);
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .id("settings-content-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .p_5()
                                    .child(content),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::reader::state::keystroke_matches_bind;

    #[test]
    fn captured_gpui_key_round_trips_with_reader_keybind_matcher() {
        for gpui_key in ["right", "left", "space", "tab", "m", "]"] {
            let stored = normalize_captured_key(gpui_key);
            assert!(
                keystroke_matches_bind(gpui_key, &stored),
                "expected {gpui_key} to match stored {stored}"
            );
        }
    }
}
