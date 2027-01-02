use crate::{
    bench::{ReaderBenchConfig, ScrollBench},
    runtime,
    views::{
        activity::{ActivityAction, ActivityStatsDrawer, ActivityTab},
        browse::{BrowseAction, BrowseView},
        command_palette::{build_items, CommandPalette, PaletteCommand},
        detail::{
            helpers::next_unread_index,
            matcher::{AutoMatchModal, BulkMigrateModal, MatcherModalEvent, RetrackUntrackedModal},
            DetailAction, DetailTab, MangaDetailModal,
        },
        downloads::{DownloadsAction, DownloadsAndLocalView},
        extensions::{ExtensionsAction, ExtensionsManager},
        library::{
            state::{pick_entry_title, LayoutMode, READER_PRESETS},
            LibraryAction, LibraryView,
        },
        onboarding::{OnboardingEvent, SetupWizard},
        reader::{state::ReaderSession, MangaReaderView, ReaderAction},
        settings::{SettingsAction, SettingsView},
        Section,
    },
};
use gpui::{
    actions, div, prelude::*, px, AnyElement, Context, Entity, FocusHandle, FontWeight, KeyBinding,
    Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    ActiveTheme, Icon, IconName, Sizable, TitleBar, WindowExt,
};
use koosuto_core::{
    db::{AppSettings, DbHealth},
    engine::EngineStatus,
    events::CoreEvent,
    matching::normalize::NormalizedChapter,
    theme::ThemeTokens,
    trackers::LibraryEntry,
    KoosutoCore,
};
use koosuto_desktop::platform::discord_rpc::DiscordRpcManager;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    runtime::Handle,
    sync::{broadcast, watch},
};

actions!(koosuto, [OpenPalette, FocusSearch, Fullscreen, Dismiss]);

pub struct AppModel {
    pub core: Arc<KoosutoCore>,
    pub rt: Handle,
    pub discord: DiscordRpcManager,
    pub settings: AppSettings,
    pub themes: watch::Sender<ThemeTokens>,
    pub engine: EngineStatus,
    pub stats: DbHealth,
    pub offline: bool,
    pub focus: FocusHandle,
    section: Section,
    library: Entity<LibraryView>,
    browse: Option<Entity<BrowseView>>,
    extensions: Option<Entity<ExtensionsManager>>,
    downloads: Option<Entity<DownloadsAndLocalView>>,
    detail: Option<(i64, Entity<MangaDetailModal>)>,
    auto_match: Option<Entity<AutoMatchModal>>,
    retrack: Option<Entity<RetrackUntrackedModal>>,
    bulk_migrate: Option<Entity<BulkMigrateModal>>,
    palette: Option<Entity<CommandPalette>>,
    wizard: Option<Entity<SetupWizard>>,
    activity: Option<Entity<ActivityStatsDrawer>>,
    settings_view: Option<Entity<SettingsView>>,
    reader: Option<Entity<MangaReaderView>>,
    reader_bench: Option<ReaderBenchConfig>,
    extension_updates: usize,
    pending_downloads: usize,
    saving: bool,
}

impl AppModel {
    pub fn mount(
        session: crate::Session,
        events: broadcast::Receiver<CoreEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let crate::Session {
            core,
            rt,
            discord,
            engine,
            settings,
            stats,
            themes,
            bench,
            reader_bench,
            offline,
            retain_all_cache,
        } = session;

        let bench_active = bench.is_some() || reader_bench.is_some();
        let show_first_run =
            !bench_active && !settings.onboarding_completed && stats.library_count == 0;

        let library = cx.new(|cx| {
            LibraryView::new(
                core.clone(),
                rt.clone(),
                settings.clone(),
                offline,
                retain_all_cache,
                bench,
                window,
                cx,
            )
        });
        cx.subscribe_in(&library, window, Self::on_library_action)
            .detach();

        let mut model = Self {
            core,
            rt,
            discord,
            settings,
            themes,
            engine,
            stats,
            offline,
            focus: cx.focus_handle(),
            section: Section::Library,
            library,
            browse: None,
            extensions: None,
            downloads: None,
            detail: None,
            auto_match: None,
            retrack: None,
            bulk_migrate: None,
            palette: None,
            wizard: None,
            activity: None,
            settings_view: None,
            reader: None,
            reader_bench: reader_bench.clone(),
            extension_updates: 0,
            pending_downloads: 0,
            saving: false,
        };
        if show_first_run {
            model.open_setup_wizard(window, cx);
        }
        if let Some(cfg) = reader_bench {
            model.schedule_reader_bench(cfg, window, cx);
        }
        model.focus.focus(window, cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-k", OpenPalette, Some("KoosutoApp")),
            KeyBinding::new("/", FocusSearch, Some("KoosutoApp")),
            KeyBinding::new("escape", Dismiss, Some("KoosutoApp")),
            KeyBinding::new("f11", Fullscreen, Some("KoosutoApp")),
        ]);
        runtime::subscribe(&model, events, model.themes.subscribe(), window, cx);
        model
    }

    pub fn has_active_reader(&self) -> bool {
        self.reader.is_some()
    }

    fn switch_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.section = section;
        match section {
            Section::Browse if self.browse.is_none() => {
                let browse = cx.new(|cx| {
                    BrowseView::new(self.core.clone(), self.rt.clone(), self.offline, window, cx)
                });
                cx.subscribe_in(
                    &browse,
                    window,
                    |this, _, action: &BrowseAction, window, cx| {
                        let BrowseAction::OpenEntry(entry_id) = action;
                        this.section = Section::Library;
                        this.open_detail_modal(*entry_id, None, window, cx);
                    },
                )
                .detach();
                self.browse = Some(browse);
            }
            Section::Extensions if self.extensions.is_none() => {
                let ext = cx.new(|cx| {
                    ExtensionsManager::new(
                        self.core.clone(),
                        self.rt.clone(),
                        self.settings.clone(),
                        self.engine.clone(),
                        self.offline,
                        window,
                        cx,
                    )
                });
                cx.subscribe_in(
                    &ext,
                    window,
                    |this, _, action: &ExtensionsAction, window, cx| match action {
                        ExtensionsAction::UpdateCount(n) => {
                            this.extension_updates = *n;
                            cx.notify();
                        }
                        ExtensionsAction::OpenBulkMigrate(source_id) => {
                            this.open_bulk_migrate(source_id.clone(), window, cx);
                        }
                    },
                )
                .detach();
                self.extensions = Some(ext);
            }
            Section::Downloads if self.downloads.is_none() => {
                let dl = cx.new(|cx| {
                    DownloadsAndLocalView::new(
                        self.core.clone(),
                        self.rt.clone(),
                        self.settings.clone(),
                        self.offline,
                        window,
                        cx,
                    )
                });
                cx.subscribe_in(
                    &dl,
                    window,
                    |this, _, action: &DownloadsAction, window, cx| match action {
                        DownloadsAction::OpenLocalReader {
                            title,
                            path,
                            chapters,
                        } => {
                            let session = ReaderSession {
                                entry: None,
                                title: title.clone(),
                                provider_type: "local".into(),
                                source_id: "koosuto-local".into(),
                                source_name: "Local CBZ".into(),
                                manga_id: path.clone(),
                                chapters: chapters.clone(),
                                chapter_index: chapters.len().saturating_sub(1),
                                initial_page: Some(0),
                            };
                            this.mount_reader(session, None, "none", window, cx);
                        }
                        DownloadsAction::OpenEntry(entry_id) => {
                            this.section = Section::Library;
                            this.open_detail_modal(*entry_id, None, window, cx);
                        }
                    },
                )
                .detach();
                self.downloads = Some(dl);
            }
            _ => {}
        }
        cx.notify();
    }

    pub fn on_library_updated(
        &mut self,
        stats: DbHealth,
        local_changed: bool,
        cx: &mut Context<Self>,
    ) {
        self.stats = stats;
        let pending = self.stats.pending_syncs;
        self.library.update(cx, |lib, cx| {
            lib.set_pending_syncs(pending, cx);
            lib.reload(cx);
        });
        if local_changed {
            if let Some(dl) = &self.downloads {
                dl.update(cx, |d, cx| d.reload_local(cx));
            }
        }
        if let Some((detail_id, detail_entity)) = self.detail.clone() {
            let core = self.core.clone();
            let task = self.rt.spawn_blocking(move || {
                core.get_library_entries()
                    .ok()
                    .and_then(|rows| rows.into_iter().find(|r| r.entry.id == detail_id))
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Some(fresh_row)) = task.await {
                    let _ = this.update(cx, |model, cx| {
                        let cover = model
                            .library
                            .read(cx)
                            .cover_loader
                            .path_for(detail_id)
                            .cloned();
                        detail_entity.update(cx, |d, cx| d.refresh_row(fresh_row, cover, cx));
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    pub fn on_settings_changed(
        &mut self,
        settings: AppSettings,
        tokens: ThemeTokens,
        cx: &mut Context<Self>,
    ) {
        self.settings = settings.clone();
        self.themes.send_replace(tokens);
        self.library
            .update(cx, |lib, cx| lib.apply_settings(settings.clone(), cx));
        if let Some(ext) = &self.extensions {
            ext.update(cx, |e, cx| e.update_settings(settings.clone(), cx));
        }
        if let Some(dl) = &self.downloads {
            dl.update(cx, |d, cx| d.update_settings(settings.clone(), cx));
        }
        if let Some(wiz) = &self.wizard {
            wiz.update(cx, |w, cx| w.update_settings_snapshot(settings.clone(), cx));
        }
        if let Some(set_v) = &self.settings_view {
            set_v.update(cx, |s, cx| s.update_settings_snapshot(settings.clone(), cx));
        }
        if let Some(reader) = &self.reader {
            reader.update(cx, |r, cx| r.update_settings_snapshot(settings, cx));
        }
        cx.notify();
    }

    pub fn event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::EngineStatus(status) => {
                let became_online = matches!(status.state.as_str(), "running" | "remote")
                    && status.server_version.is_some();
                self.engine = status.clone();
                if let Some(ext) = &self.extensions {
                    ext.update(cx, |e, cx| e.update_engine(status.clone(), cx));
                }
                if became_online {
                    if let Some(browse) = &self.browse {
                        browse.update(cx, |b, cx| b.reload_sources(cx));
                    }
                }
                if let Some(wiz) = &self.wizard {
                    wiz.update(cx, |w, cx| w.update_engine(status.clone(), cx));
                }
                if let Some(set_v) = &self.settings_view {
                    set_v.update(cx, |s, cx| s.update_engine(status, cx));
                }
            }
            CoreEvent::EngineBootstrap(progress) => {
                self.engine.state = progress.stage.clone();
                if let Some(wiz) = &self.wizard {
                    wiz.update(cx, |w, cx| w.update_bootstrap(progress.clone(), cx));
                }
                if let Some(set_v) = &self.settings_view {
                    set_v.update(cx, |s, cx| s.update_bootstrap(progress, cx));
                }
            }
            CoreEvent::FlareSolverrStatus(status) => {
                if let Some(set_v) = &self.settings_view {
                    set_v.update(cx, |s, cx| s.update_flaresolverr(status, cx));
                }
            }
            CoreEvent::AniListAuthenticated(account) => {
                self.library
                    .update(cx, |lib, cx| lib.set_account(Some(account.clone()), cx));
                if let Some(wiz) = &self.wizard {
                    wiz.update(cx, |w, cx| w.update_account(account.clone(), cx));
                }
                if let Some(set_v) = &self.settings_view {
                    set_v.update(cx, |s, cx| s.update_account(account, cx));
                }
            }
            CoreEvent::UpscalerInstall(progress) => {
                if let Some(reader) = &self.reader {
                    reader.update(cx, |r, cx| r.update_upscaler_progress(progress.clone(), cx));
                }
                if let Some(set_v) = &self.settings_view {
                    set_v.update(cx, |s, cx| s.update_upscaler_progress(progress, cx));
                }
            }
            CoreEvent::DownloadQueueUpdated(queue) => {
                self.pending_downloads = queue.queue.len();
                if let Some(dl) = &self.downloads {
                    dl.update(cx, |d, cx| d.update_queue(queue, cx));
                }
            }
            _ => return,
        }
        cx.notify();
    }

    fn on_library_action(
        &mut self,
        _lib: &Entity<LibraryView>,
        action: &LibraryAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            LibraryAction::OpenSetup => self.open_setup_wizard(window, cx),
            LibraryAction::OpenAutoMatch => self.open_auto_match(window, cx),
            LibraryAction::OpenRetrack(focus_id) => self.open_retrack(*focus_id, window, cx),
            LibraryAction::InspectEntry(entry_id) => {
                self.open_detail_modal(*entry_id, None, window, cx);
            }
            LibraryAction::OpenUnread {
                entry_id,
                chapter_id,
            } => {
                self.launch_reader_for_entry(*entry_id, chapter_id.clone(), None, None, window, cx);
            }
        }
    }

    fn open_detail_modal(
        &mut self,
        entry_id: i64,
        initial_tab: Option<DetailTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = {
            let lib = self.library.read(cx);
            lib.rows
                .iter()
                .find(|r| r.entry.id == entry_id)
                .map(|r| (r.clone(), lib.cover_loader.path_for(entry_id).cloned()))
        };
        let Some((row, cover)) = found else {
            // Entry may have just been added from Browse; load asynchronously off the UI thread.
            let core = self.core.clone();
            let task = self.rt.spawn_blocking(move || {
                core.get_library_entries()
                    .ok()
                    .and_then(|rows| rows.into_iter().find(|r| r.entry.id == entry_id))
            });
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Some(row)) = task.await {
                    let _ = this.update_in(cx, |model, window, cx| {
                        model.mount_detail(row, None, initial_tab, window, cx);
                    });
                }
            })
            .detach();
            return;
        };
        self.mount_detail(row, cover, initial_tab, window, cx);
    }

    fn mount_detail(
        &mut self,
        row: koosuto_core::reading::LibraryRow,
        cover: Option<std::path::PathBuf>,
        initial_tab: Option<DetailTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry_id = row.entry.id;
        let detail = cx.new(|cx| {
            MangaDetailModal::new(
                self.core.clone(),
                self.rt.clone(),
                self.settings.clone(),
                row,
                cover,
                initial_tab,
                window,
                cx,
            )
        });
        cx.subscribe_in(
            &detail,
            window,
            |this, _, action: &DetailAction, window, cx| match action {
                DetailAction::Close => {
                    this.detail = None;
                    this.focus.focus(window, cx);
                    cx.notify();
                }
                DetailAction::OpenRetrack(eid) => {
                    this.open_retrack(Some(*eid), window, cx);
                }
                DetailAction::OpenReader {
                    entry_id,
                    chapters,
                    chapter_index,
                } => {
                    this.launch_reader_for_entry(
                        *entry_id,
                        None,
                        Some((chapters.clone(), *chapter_index)),
                        None,
                        window,
                        cx,
                    );
                }
            },
        )
        .detach();
        self.detail = Some((entry_id, detail));
        cx.notify();
    }

    fn launch_reader_for_entry(
        &mut self,
        entry_id: i64,
        target_chapter_id: Option<String>,
        preloaded: Option<(Vec<NormalizedChapter>, usize)>,
        initial_page: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = self
            .library
            .read(cx)
            .rows
            .iter()
            .find(|r| r.entry.id == entry_id)
            .cloned()
            .or_else(|| {
                self.core
                    .get_library_entries()
                    .ok()
                    .and_then(|rows| rows.into_iter().find(|r| r.entry.id == entry_id))
            });
        let Some(row) = row else {
            window.push_notification("Could not find manga entry.", cx);
            return;
        };
        let Some(binding) = row.entry.binding.clone() else {
            window.push_notification("Bind a source before opening the reader.", cx);
            self.open_detail_modal(entry_id, Some(DetailTab::Matcher), window, cx);
            return;
        };
        let title = pick_entry_title(&row.entry, &self.settings.title_language).to_owned();

        if let Some((chapters, chapter_index)) = preloaded {
            let session = ReaderSession {
                entry: Some(row.entry),
                title,
                provider_type: binding.provider_type,
                source_id: binding.source_id,
                source_name: binding.source_name,
                manga_id: binding.manga_id,
                chapters,
                chapter_index,
                initial_page,
            };
            self.mount_reader(session, None, "none", window, cx);
            return;
        }

        // Load chapters asynchronously when launching straight from Library unread/continue.
        let core = self.core.clone();
        let manga_id = binding.manga_id.clone();
        let provider_type = binding.provider_type.clone();
        let known_total = row.entry.total_chapters;
        let scanlator_pref = row.entry.scanlator_preference.clone();
        let resume_hint = row.resume.clone();
        let entry_progress = row.entry.progress;
        let task = self.rt.spawn(async move {
            let chapters = core
                .fetch_manga_chapters(
                    manga_id,
                    Some(provider_type),
                    known_total,
                    scanlator_pref,
                    Some(false),
                )
                .await?;
            let hist: HashMap<String, _> = core
                .get_entry_chapter_history(entry_id)
                .unwrap_or_default()
                .into_iter()
                .map(|h| (h.chapter_id.clone(), h))
                .collect();
            Ok::<_, anyhow::Error>((chapters, hist))
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |model, window, cx| match res {
                Ok((chapters, hist)) => {
                    if chapters.is_empty() {
                        window.push_notification("No chapters available for this title.", cx);
                        return;
                    }
                    let chosen_idx = target_chapter_id
                        .as_deref()
                        .and_then(|cid| chapters.iter().position(|c| c.id == cid))
                        .or_else(|| next_unread_index(&chapters, entry_progress, &hist))
                        .unwrap_or(0);
                    let chosen_ch_id = &chapters[chosen_idx].id;
                    let init_page = initial_page.or_else(|| {
                        resume_hint.as_ref().and_then(|r| {
                            (r.chapter_id == *chosen_ch_id && !r.next_up)
                                .then_some(r.page_index.max(0) as usize)
                        })
                    });
                    let session = ReaderSession {
                        entry: Some(row.entry),
                        title,
                        provider_type: binding.provider_type,
                        source_id: binding.source_id,
                        source_name: binding.source_name,
                        manga_id: binding.manga_id,
                        chapters,
                        chapter_index: chosen_idx,
                        initial_page: init_page,
                    };
                    model.mount_reader(session, None, "none", window, cx);
                }
                Err(e) => {
                    window.push_notification(format!("Could not open reader: {e}"), cx);
                }
            });
        })
        .detach();
    }

    fn mount_reader(
        &mut self,
        session: ReaderSession,
        bench: Option<ScrollBench>,
        filter_tag: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.detail = None;
        self.palette = None;
        self.auto_match = None;
        self.retrack = None;
        self.bulk_migrate = None;
        self.activity = None;
        self.settings_view = None;

        // Reclaim all cover atlas VRAM (up to 64 MiB pinned in WgpuAtlas) and pause library
        // cover downloads while reading so Tailscale bandwidth and GPU memory go 100% to the reader.
        self.library.update(cx, |lib, cx| {
            lib.set_cover_fetching_paused(true);
            lib.trim_vram(0, window, cx);
        });
        // Fullscreen reader draws an opaque backdrop; disable transparent swapchain / compositor
        // alpha-blending on Linux while reading.
        if !matches!(
            crate::theme::appearance(&self.themes.borrow()),
            gpui::WindowBackgroundAppearance::Opaque
        ) {
            window.set_background_appearance(gpui::WindowBackgroundAppearance::Opaque);
        }

        let mut reader_settings = self.settings.clone();
        if bench.is_some() {
            reader_settings.reader_default_mode = "long-strip".into();
            reader_settings.reader_strip_width_pct = 72;
            reader_settings.reader_page_gap_px = 4;
            if filter_tag == "lut+crisp+trim" {
                reader_settings.experimental_auto_trim_margins = true;
                reader_settings.reader_white_dim_enabled = true;
                reader_settings.reader_white_dim_strength = 24;
                reader_settings.reader_warmth = 16;
            }
        }
        let mut session = session;
        if bench.is_some() && filter_tag == "lut+crisp+trim" {
            if let Some(entry) = session.entry.as_mut() {
                entry.upscale_mode = "crisp".into();
            }
        }

        let reader = cx.new(|cx| {
            MangaReaderView::new(
                self.core.clone(),
                self.rt.clone(),
                self.discord.clone(),
                session,
                reader_settings,
                bench,
                filter_tag,
                window,
                cx,
            )
        });
        cx.subscribe_in(
            &reader,
            window,
            |this, _, action: &ReaderAction, window, cx| {
                let ReaderAction::Close = action;
                this.reader = None;
                window.set_background_appearance(crate::theme::appearance(&this.themes.borrow()));
                this.library.update(cx, |lib, cx| {
                    lib.set_cover_fetching_paused(false);
                    lib.reload(cx);
                });
                this.focus.focus(window, cx);
                if let Some(cfg) = this.reader_bench.take() {
                    eprintln!("KOOSUTO_BENCH_READER_CLOSED");
                    if cfg.exit_after_return {
                        let wait = cfg.idle_after_close_secs;
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_secs(wait))
                                .await;
                            cx.update(|cx| cx.quit());
                        })
                        .detach();
                    }
                }
                cx.notify();
            },
        )
        .detach();
        self.reader = Some(reader);
        cx.notify();
    }

    fn schedule_reader_bench(
        &mut self,
        cfg: ReaderBenchConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chapter_path = cfg.chapter_path.clone();
        let delay = cfg.delay_open_secs;
        let with_filters = cfg.with_filters;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(delay))
                .await;
            let _ = this.update_in(cx, |model, window, cx| {
                eprintln!("KOOSUTO_BENCH_LIBRARY_BASELINE");
                let ch_path_str = chapter_path.to_string_lossy().to_string();
                let synthetic_chapter = NormalizedChapter {
                    id: ch_path_str.clone(),
                    manga_id: ch_path_str.clone(),
                    url: String::new(),
                    raw_name: "Benchmark Chapter".into(),
                    chapter_number: Some(1.0),
                    scanlator: Some("Local Bench".into()),
                    upload_date: None,
                    page_count: Some(0),
                    is_read: false,
                    is_downloaded: true,
                    last_page_read: 0,
                    is_outlier: false,
                    alternatives: Vec::new(),
                };
                let mut bench_entry = model.library.read(cx).rows.first().map(|r| r.entry.clone());
                if let Some(ref mut e) = bench_entry {
                    e.reader_mode_override = Some("long-strip".into());
                    e.upscale_mode = if with_filters { "crisp" } else { "off" }.into();
                }
                let session = ReaderSession {
                    entry: bench_entry,
                    title: "Reader 4K Benchmark".into(),
                    provider_type: "local".into(),
                    source_id: "koosuto-local".into(),
                    source_name: "Local Bench".into(),
                    manga_id: ch_path_str,
                    chapters: vec![synthetic_chapter],
                    chapter_index: 0,
                    initial_page: Some(0),
                };
                let tag = if with_filters {
                    "lut+crisp+trim"
                } else {
                    "neutral"
                };
                model.mount_reader(session, Some(ScrollBench::new(true)), tag, window, cx);
            });
        })
        .detach();
    }

    fn open_auto_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unbound: Vec<LibraryEntry> = {
            let lib = self.library.read(cx);
            lib.filtered
                .iter()
                .map(|&i| &lib.rows[i].entry)
                .filter(|e| e.binding.is_none())
                .cloned()
                .collect()
        };
        if unbound.is_empty() {
            window.push_notification("All visible titles already have a bound source.", cx);
            return;
        }
        let modal = cx.new(|cx| {
            AutoMatchModal::new(
                self.core.clone(),
                self.rt.clone(),
                unbound,
                self.settings.title_language.clone(),
                cx,
            )
        });
        cx.subscribe_in(
            &modal,
            window,
            |this, _, _: &MatcherModalEvent, window, cx| {
                this.auto_match = None;
                this.focus.focus(window, cx);
                cx.notify();
            },
        )
        .detach();
        self.auto_match = Some(modal);
        cx.notify();
    }

    fn open_retrack(
        &mut self,
        focus_entry_id: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries: Vec<LibraryEntry> = self
            .library
            .read(cx)
            .rows
            .iter()
            .map(|r| r.entry.clone())
            .collect();
        let modal = cx.new(|cx| {
            RetrackUntrackedModal::new(
                self.core.clone(),
                self.rt.clone(),
                entries,
                focus_entry_id,
                self.settings.title_language.clone(),
                window,
                cx,
            )
        });
        cx.subscribe_in(
            &modal,
            window,
            |this, _, _: &MatcherModalEvent, window, cx| {
                this.retrack = None;
                this.focus.focus(window, cx);
                cx.notify();
            },
        )
        .detach();
        self.retrack = Some(modal);
        cx.notify();
    }

    fn open_bulk_migrate(
        &mut self,
        initial_source_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries: Vec<LibraryEntry> = self
            .library
            .read(cx)
            .rows
            .iter()
            .map(|r| r.entry.clone())
            .collect();
        let health = self.core.list_extension_health().unwrap_or_default();
        let modal = cx.new(|_| {
            BulkMigrateModal::new(
                self.core.clone(),
                self.rt.clone(),
                entries,
                health,
                initial_source_id,
                self.settings.title_language.clone(),
            )
        });
        cx.subscribe_in(
            &modal,
            window,
            |this, _, _: &MatcherModalEvent, window, cx| {
                this.bulk_migrate = None;
                this.focus.focus(window, cx);
                cx.notify();
            },
        )
        .detach();
        self.bulk_migrate = Some(modal);
        cx.notify();
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }
        let items = {
            let lib = self.library.read(cx);
            let covers: HashMap<i64, std::path::PathBuf> = lib
                .rows
                .iter()
                .filter_map(|r| {
                    lib.cover_loader
                        .path_for(r.entry.id)
                        .cloned()
                        .map(|p| (r.entry.id, p))
                })
                .collect();
            build_items(&lib.rows, &covers, &self.settings)
        };
        let palette = cx.new(|cx| CommandPalette::from_items(items, window, cx));
        cx.subscribe_in(&palette, window, Self::on_palette_command)
            .detach();
        self.palette = Some(palette);
        cx.notify();
    }

    fn on_palette_command(
        &mut self,
        _palette: &Entity<CommandPalette>,
        cmd: &PaletteCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette = None;
        self.focus.focus(window, cx);
        match cmd {
            PaletteCommand::Close => {}
            PaletteCommand::SelectEntry(id) => {
                self.section = Section::Library;
                self.open_detail_modal(*id, None, window, cx);
            }
            PaletteCommand::Navigate(section) => {
                self.switch_section(*section, window, cx);
            }
            PaletteCommand::SetLayout(layout) => {
                self.section = Section::Library;
                self.apply_layout_preset(*layout, window, cx);
            }
            PaletteCommand::ApplyReaderPreset(preset_id) => {
                self.apply_reader_preset(preset_id, window, cx);
            }
            PaletteCommand::SyncLibrary => {
                self.section = Section::Library;
                self.library
                    .update(cx, |lib, cx| lib.sync_library(window, cx));
            }
            PaletteCommand::CheckUpdates => {
                self.section = Section::Library;
                self.library
                    .update(cx, |lib, cx| lib.check_updates(window, cx));
            }
            PaletteCommand::OpenAutoMatch => self.open_auto_match(window, cx),
            PaletteCommand::OpenBulkMigrate => self.open_bulk_migrate(None, window, cx),
            PaletteCommand::ToggleIncognito => self.toggle_incognito(window, cx),
            PaletteCommand::ToggleFullscreen => window.toggle_fullscreen(),
            PaletteCommand::OpenActivity => self.toggle_activity_drawer(window, cx),
            PaletteCommand::OpenSettings => self.open_settings_view(window, cx),
            PaletteCommand::OpenSetup => self.open_setup_wizard(window, cx),
        }
        cx.notify();
    }

    fn apply_layout_preset(
        &mut self,
        layout: LayoutMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.settings.clone();
        next.library_layout = layout.as_str().to_owned();
        self.settings = next.clone();
        self.library
            .update(cx, |lib, cx| lib.apply_settings(next.clone(), cx));
        let core = self.core.clone();
        let save = self
            .rt
            .spawn(async move { core.update_settings(next).await });
        let label = layout.label();
        cx.spawn_in(window, async move |_, cx| {
            let msg = match save.await.map_err(anyhow::Error::from).and_then(|r| r) {
                Ok(_) => format!("Switched layout to {label}."),
                Err(e) => format!("Could not save layout: {e}"),
            };
            let _ = cx.update(|window, cx| window.push_notification(msg, cx));
        })
        .detach();
    }

    fn apply_reader_preset(
        &mut self,
        preset_id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preset) = READER_PRESETS.iter().find(|p| p.id == preset_id) else {
            return;
        };
        let mut next = self.settings.clone();
        (preset.apply)(&mut next);
        let name = preset.name;
        let core = self.core.clone();
        let save = self
            .rt
            .spawn(async move { core.update_settings(next).await });
        cx.spawn_in(window, async move |_, cx| {
            let msg = match save.await.map_err(anyhow::Error::from).and_then(|r| r) {
                Ok(_) => format!("Applied preset: {name}."),
                Err(e) => format!("Could not save reader preset: {e}"),
            };
            let _ = cx.update(|window, cx| window.push_notification(msg, cx));
        })
        .detach();
    }

    fn toggle_activity_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.activity.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }
        let drawer = cx.new(|cx| {
            ActivityStatsDrawer::new(
                self.core.clone(),
                self.rt.clone(),
                self.settings.title_language.clone(),
                self.offline,
                ActivityTab::History,
                window,
                cx,
            )
        });
        cx.subscribe_in(
            &drawer,
            window,
            |this, _, action: &ActivityAction, window, cx| match action {
                ActivityAction::Close => {
                    this.activity = None;
                    this.focus.focus(window, cx);
                    cx.notify();
                }
                ActivityAction::OpenReader {
                    entry_id,
                    chapter_id,
                    initial_page,
                } => {
                    this.activity = None;
                    this.launch_reader_for_entry(
                        *entry_id,
                        chapter_id.clone(),
                        None,
                        *initial_page,
                        window,
                        cx,
                    );
                }
                ActivityAction::InspectEntry(eid) => {
                    this.activity = None;
                    this.section = Section::Library;
                    this.open_detail_modal(*eid, None, window, cx);
                }
            },
        )
        .detach();
        self.activity = Some(drawer);
        cx.notify();
    }

    fn open_settings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_view.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }
        let view = cx.new(|cx| {
            SettingsView::new(
                self.core.clone(),
                self.rt.clone(),
                self.discord.clone(),
                self.settings.clone(),
                self.engine.clone(),
                self.stats.pending_syncs,
                window,
                cx,
            )
        });
        cx.subscribe_in(
            &view,
            window,
            |this, _, action: &SettingsAction, window, cx| match action {
                SettingsAction::Close => {
                    this.settings_view = None;
                    this.focus.focus(window, cx);
                    cx.notify();
                }
                SettingsAction::OpenSetupWizard => {
                    this.settings_view = None;
                    this.open_setup_wizard(window, cx);
                }
                SettingsAction::OpenExtensions => {
                    this.settings_view = None;
                    this.switch_section(Section::Extensions, window, cx);
                }
            },
        )
        .detach();
        self.settings_view = Some(view);
        cx.notify();
    }

    fn open_setup_wizard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let account = self.core.get_anilist_account().ok().flatten();
        let wizard = cx.new(|cx| {
            SetupWizard::new(
                self.core.clone(),
                self.rt.clone(),
                self.settings.clone(),
                self.engine.clone(),
                account,
                window,
                cx,
            )
        });
        cx.subscribe_in(&wizard, window, |this, _wiz, ev, window, cx| {
            this.wizard = None;
            this.focus.focus(window, cx);
            if matches!(ev, OnboardingEvent::Completed) {
                this.library.update(cx, |lib, cx| lib.reload(cx));
            }
            cx.notify();
        })
        .detach();
        self.wizard = Some(wizard);
        cx.notify();
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reader.is_some() {
            return;
        }
        if self.palette.take().is_some()
            || self.settings_view.take().is_some()
            || self.activity.take().is_some()
            || self.retrack.take().is_some()
            || self.auto_match.take().is_some()
            || self.bulk_migrate.take().is_some()
            || self.detail.take().is_some()
            || self.wizard.take().is_some()
        {
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }
        if self.library.read(cx).has_overlay() {
            self.library.update(cx, |lib, cx| lib.dismiss_overlay(cx));
        }
    }

    fn toggle_incognito(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        let core = self.core.clone();
        let save = self.rt.spawn(async move {
            let mut cfg = core.db.get_settings()?;
            cfg.incognito_mode = !cfg.incognito_mode;
            core.update_settings(cfg).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = save.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |model, window, cx| {
                model.saving = false;
                let message = match result {
                    Ok(cfg) if cfg.incognito_mode => {
                        "Incognito on · Reading history paused".to_owned()
                    }
                    Ok(_) => "Incognito off · Reading history resumed".to_owned(),
                    Err(e) => format!("Could not save settings: {e}"),
                };
                window.push_notification(message, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn info(title: &'static str, message: String, window: &mut Window, cx: &mut Context<Self>) {
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.title(title).child(message.clone())
        });
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < px(1060.);
        let theme = cx.theme();
        let online = matches!(self.engine.state.as_str(), "running" | "remote")
            && self.engine.server_version.is_some();
        let status = if self.offline {
            "Offline"
        } else if online {
            "Connected"
        } else if self.engine.mode == "remote" {
            "Disconnected"
        } else {
            self.engine.state.as_str()
        };
        let brand = div()
            .flex()
            .items_center()
            .gap_2()
            .text_color(theme.primary)
            .child(Icon::new(IconName::BookOpen).with_size(px(25.)))
            .when(!compact, |el| {
                el.child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.foreground)
                        .child("Koosuto"),
                )
            });
        let nav = div()
            .flex()
            .items_center()
            .p_1()
            .rounded_full()
            .bg(theme.muted)
            .children(Section::ALL.map(|section| {
                let label = match section {
                    Section::Extensions if self.extension_updates > 0 => {
                        format!("Extensions · {}", self.extension_updates)
                    }
                    Section::Downloads if self.pending_downloads > 0 => {
                        format!("Downloads · {}", self.pending_downloads)
                    }
                    _ => section.label().into(),
                };
                Button::new(section.label())
                    .rounded(px(24.))
                    .icon(section.icon())
                    .when_else(
                        compact,
                        |b| b.tooltip(label.clone()),
                        |b| b.label(label.clone()),
                    )
                    .when_else(section == self.section, |b| b.primary(), |b| b.ghost())
                    .on_click(cx.listener(move |model, _, window, cx| {
                        model.switch_section(section, window, cx);
                    }))
            }));
        let controls = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("engine")
                    .ghost()
                    .rounded(px(24.))
                    .child(div().size(px(7.)).rounded_full().bg(if online {
                        theme.success
                    } else {
                        theme.muted_foreground
                    }))
                    .label(status.to_owned())
                    .tooltip("Engine status")
                    .on_click(cx.listener(|model, _, window, cx| {
                        let detail = model
                            .engine
                            .last_error
                            .as_deref()
                            .or(model.engine.server_version.as_deref())
                            .unwrap_or("No connection");
                        Self::info(
                            "Suwayomi",
                            format!("{} · {detail}", model.engine.mode),
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                Button::new("incognito")
                    .icon(if self.settings.incognito_mode {
                        IconName::EyeOff
                    } else {
                        IconName::Eye
                    })
                    .when_else(self.settings.incognito_mode, |b| b.primary(), |b| b.ghost())
                    .tooltip("Toggle incognito")
                    .on_click(cx.listener(|model, _, w, cx| model.toggle_incognito(w, cx))),
            )
            .child(
                Button::new("palette-trigger")
                    .ghost()
                    .icon(IconName::Search)
                    .tooltip("Command Palette · Ctrl+K")
                    .on_click(cx.listener(|model, _, w, cx| model.toggle_palette(w, cx))),
            )
            .child(
                Button::new("activity")
                    .when_else(self.activity.is_some(), |b| b.primary(), |b| b.ghost())
                    .icon(IconName::ChartPie)
                    .tooltip("Activity & Stats")
                    .on_click(cx.listener(|model, _, w, cx| model.toggle_activity_drawer(w, cx))),
            )
            .child(
                Button::new("settings")
                    .when_else(self.settings_view.is_some(), |b| b.primary(), |b| b.ghost())
                    .icon(IconName::Settings)
                    .tooltip("Settings")
                    .on_click(cx.listener(|model, _, w, cx| model.open_settings_view(w, cx))),
            );
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_5()
            .py_3()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.border)
            .child(brand)
            .child(nav)
            .child(controls)
    }
}

impl Render for AppModel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(reader) = self.reader.clone() {
            return div()
                .relative()
                .size_full()
                .child(reader)
                .into_any_element();
        }
        let body: AnyElement = match self.section {
            Section::Library => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    self.library
                        .clone()
                        .cached(gpui::StyleRefinement::default().size_full()),
                )
                .into_any_element(),
            Section::Browse => match &self.browse {
                Some(view) => div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        view.clone()
                            .cached(gpui::StyleRefinement::default().size_full()),
                    )
                    .into_any_element(),
                None => div().flex_1().into_any_element(),
            },
            Section::Extensions => match &self.extensions {
                Some(view) => div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        view.clone()
                            .cached(gpui::StyleRefinement::default().size_full()),
                    )
                    .into_any_element(),
                None => div().flex_1().into_any_element(),
            },
            Section::Downloads => match &self.downloads {
                Some(view) => div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        view.clone()
                            .cached(gpui::StyleRefinement::default().size_full()),
                    )
                    .into_any_element(),
                None => div().flex_1().into_any_element(),
            },
        };

        let shared_cover_cache = self.library.read(cx).cover_cache.clone();

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .image_cache(shared_cover_cache)
            .key_context("KoosutoApp")
            .track_focus(&self.focus)
            .on_action(cx.listener(|model, _: &OpenPalette, window, cx| {
                model.toggle_palette(window, cx);
            }))
            .on_action(cx.listener(|model, _: &FocusSearch, window, cx| {
                if model.palette.is_none()
                    && model.wizard.is_none()
                    && model.detail.is_none()
                    && model.settings_view.is_none()
                    && model.activity.is_none()
                    && model.section == Section::Library
                {
                    model
                        .library
                        .update(cx, |lib, cx| lib.focus_search(window, cx));
                }
            }))
            .on_action(cx.listener(|model, _: &Dismiss, window, cx| {
                model.dismiss(window, cx);
            }))
            .on_action(|_: &Fullscreen, window, _| window.toggle_fullscreen())
            .when(self.settings.custom_titlebar, |el| {
                el.child(TitleBar::new().child("Koosuto"))
            })
            .child(self.header(window, cx))
            .child(body)
            .when_some(self.detail.as_ref().map(|(_, e)| e.clone()), |el, d| {
                el.child(d)
            })
            .when_some(self.auto_match.clone(), |el, m| el.child(m))
            .when_some(self.retrack.clone(), |el, m| el.child(m))
            .when_some(self.bulk_migrate.clone(), |el, m| el.child(m))
            .when_some(self.palette.clone(), |el, pal| el.child(pal))
            .when_some(self.activity.clone(), |el, act| el.child(act))
            .when_some(self.settings_view.clone(), |el, sv| el.child(sv))
            .when_some(self.wizard.clone(), |el, wiz| el.child(wiz))
            .into_any_element()
    }
}
