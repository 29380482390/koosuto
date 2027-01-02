mod chrome;
pub mod cover_loader;
pub mod grid;
pub mod state;

use self::{
    cover_loader::{CoverImageCache, CoverLoader, DEFAULT_MAX_CACHED_COVERS},
    grid::{render_grid_row, CardDisplayOpts},
    state::{
        continue_reading_items, custom_lists, filter_and_sort_indices, pick_entry_title,
        smart_collection_matches, tab_counts, FilterParams, LayoutMode, QuickFilter, SortKey,
        SMART_COLLECTIONS, STATUS_TABS,
    },
};
use crate::bench::LibraryBench;
use gpui::{
    div, point, prelude::*, px, uniform_list, AnyElement, App, Bounds, Context, Entity,
    EventEmitter, FontWeight, Modifiers, Pixels, Point, SharedString, UniformListDecoration,
    UniformListScrollHandle, WeakEntity, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
};
use koosuto_core::{
    db::AppSettings,
    image_ops::cover_accent,
    reading::{ContinueReadingItem, LibraryRow},
    trackers::{suwayomi, TrackerAccount},
    KoosutoCore,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::runtime::Handle;

#[derive(Debug, Clone)]
pub enum LibraryAction {
    OpenSetup,
    OpenAutoMatch,
    OpenRetrack(Option<i64>),
    InspectEntry(i64),
    OpenUnread {
        entry_id: i64,
        chapter_id: Option<String>,
    },
}

pub(super) struct ContextMenuState {
    pub(super) entry_id: i64,
    pub(super) position: Point<Pixels>,
}

#[derive(Default)]
struct LibrarySummary {
    tabs: Vec<(String, String)>,
    tab_counts: HashMap<String, usize>,
    custom_lists: Vec<String>,
    smart_counts: HashMap<&'static str, usize>,
    unread_total: usize,
    unbound_count: usize,
    untracked_suwayomi_count: usize,
}

pub struct LibraryView {
    core: Arc<KoosutoCore>,
    rt: Handle,
    offline: bool,
    pub settings: AppSettings,
    pub rows: Vec<LibraryRow>,
    pub filtered: Vec<usize>,
    summary: LibrarySummary,
    continue_items: Vec<ContinueReadingItem>,
    downloaded_ids: HashSet<i64>,
    server_library: Option<suwayomi::LibraryInfo>,
    account: Option<TrackerAccount>,

    // Filters & sorting
    group_by_server: bool,
    status_tab: String,
    category_tab: String,
    active_smart_col: Option<String>,
    custom_list_filter: Option<String>,
    quick_filter: QuickFilter,
    only_unread: bool,
    sort_by: SortKey,
    search_query: String,
    search_input: Entity<InputState>,

    // Inline "+ Local" bar
    show_add_local: bool,
    local_input: Entity<InputState>,

    // Multi-select & context menu
    batch_mode: bool,
    pub selected_ids: HashSet<i64>,
    last_selected_idx: Option<usize>,
    batch_busy: bool,
    context_menu: Option<ContextMenuState>,

    // Sync / updates status
    syncing: bool,
    checking_updates: bool,
    pending_syncs: i64,

    // GPU image cache, cover pipeline & optional cover palette tinting
    pub cover_cache: CoverImageCache,
    pub cover_loader: CoverLoader,
    cover_palettes: HashMap<i64, [u8; 3]>,
    scroll_handle: UniformListScrollHandle,
    last_visible_rows: Option<(usize, usize)>,
    smooth_scroll_vel: f32,
    smooth_scroll_active: bool,
    smooth_scroll_y: f32,
    last_applied_scroll_y: f32,
    last_scroll_tick: Option<Instant>,

    // Optional library scroll benchmark runner (--bench / --bench-exit)
    bench: Option<LibraryBench>,
}

impl EventEmitter<LibraryAction> for LibraryView {}

impl LibraryView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        settings: AppSettings,
        offline: bool,
        retain_all_cache: bool,
        bench: Option<LibraryBench>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter library (/)..."));
        let local_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Title for Local / Untracked manga (never synced to AniList)...")
        });
        cx.subscribe_in(&search_input, window, |this, state, event, _window, cx| {
            if matches!(event, InputEvent::Change) {
                let next = state.read(cx).value().to_string();
                if this.search_query != next {
                    this.search_query = next;
                    this.recompute_filtered();
                    this.scroll_to_top();
                    cx.notify();
                }
            }
        })
        .detach();
        cx.subscribe_in(&local_input, window, |this, _state, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.create_local_entry(window, cx);
            }
        })
        .detach();

        let (cover_loader, mut cover_rx) = CoverLoader::new(offline);
        let cover_cache = CoverImageCache::new(retain_all_cache, DEFAULT_MAX_CACHED_COVERS, cx);

        // Coalesce cover completions into 48ms batches so trickling Tailscale covers never spam
        // full-window redraws while scrolling.
        cx.spawn(async move |this, cx| {
            while let Some(first) = cover_rx.recv().await {
                cx.background_executor()
                    .timer(Duration::from_millis(48))
                    .await;
                let mut batch = vec![first];
                while let Ok(more) = cover_rx.try_recv() {
                    batch.push(more);
                    if batch.len() >= 48 {
                        break;
                    }
                }
                let ok = this.update(cx, |view, cx| {
                    let mut changed = false;
                    for item in batch {
                        if view.cover_loader.apply_update(item) {
                            changed = true;
                        }
                    }
                    if changed {
                        view.refresh_continue_palettes(cx);
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        let mut view = Self {
            core,
            rt,
            offline,
            settings,
            rows: Vec::new(),
            filtered: Vec::new(),
            summary: LibrarySummary::default(),
            continue_items: Vec::new(),
            downloaded_ids: HashSet::new(),
            server_library: None,
            account: None,
            group_by_server: true,
            status_tab: "ALL".into(),
            category_tab: "ALL".into(),
            active_smart_col: None,
            custom_list_filter: None,
            quick_filter: QuickFilter::All,
            only_unread: false,
            sort_by: SortKey::Updated,
            search_query: String::new(),
            search_input,
            show_add_local: false,
            local_input,
            batch_mode: false,
            selected_ids: HashSet::new(),
            last_selected_idx: None,
            batch_busy: false,
            context_menu: None,
            syncing: false,
            checking_updates: false,
            pending_syncs: 0,
            cover_cache,
            cover_loader,
            cover_palettes: HashMap::new(),
            scroll_handle: UniformListScrollHandle::new(),
            last_visible_rows: None,
            smooth_scroll_vel: 0.0,
            smooth_scroll_active: false,
            smooth_scroll_y: 0.0,
            last_applied_scroll_y: 0.0,
            last_scroll_tick: None,
            bench,
        };
        view.reload(cx);
        if view.bench.is_some() {
            cx.on_next_frame(window, Self::bench_tick);
        }
        view
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input
            .update(cx, |state, cx| state.focus(window, cx));
    }

    pub fn has_overlay(&self) -> bool {
        self.context_menu.is_some() || self.batch_mode || !self.selected_ids.is_empty()
    }

    pub fn dismiss_overlay(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
            return;
        }
        if self.batch_mode || !self.selected_ids.is_empty() {
            self.batch_mode = false;
            self.selected_ids.clear();
            self.last_selected_idx = None;
            cx.notify();
        }
    }

    pub fn trim_vram(&mut self, max_entries: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.cover_cache.trim_to(max_entries, window, cx);
    }

    pub fn set_cover_fetching_paused(&mut self, paused: bool) {
        self.cover_loader.set_paused(paused);
        if !paused {
            self.last_visible_rows = None;
            self.cover_loader.clear_failures();
        }
    }

    fn hydrate_initial_covers(&mut self) {
        let layout = self.layout();
        let mut wanted: Vec<usize> = Vec::with_capacity(48);
        // Always hydrate the Continue Reading shelf first, then top visible window (~42 cards).
        for item in self.continue_items.iter().take(3) {
            if let Some(pos) = self.rows.iter().position(|r| r.entry.id == item.entry_id) {
                wanted.push(pos);
            }
        }
        for &row_idx in self.filtered.iter().take(42) {
            if !wanted.contains(&row_idx) {
                wanted.push(row_idx);
            }
        }
        self.cover_loader
            .ensure_loaded(&self.rows, &wanted, layout, &self.core, &self.rt);
    }

    fn hydrate_visible_range(&mut self, row_start: usize, row_end: usize, cols: usize) {
        let key = (row_start, row_end);
        if self.last_visible_rows == Some(key) {
            return;
        }
        self.last_visible_rows = Some(key);
        let overscan_start = row_start.saturating_sub(1) * cols;
        let overscan_end = ((row_end + 3) * cols).min(self.filtered.len());
        let grid_slice = if overscan_start < overscan_end {
            &self.filtered[overscan_start..overscan_end]
        } else {
            &[]
        };
        let mut wanted: Vec<usize> = Vec::with_capacity(grid_slice.len() + 3);
        // Keep visible Continue Reading shelf covers in `active_visible` so switching tabs or
        // scrolling the grid never cancels their cover downloads mid-flight.
        if self.settings.show_continue_shelf {
            for item in self.continue_items.iter().take(3) {
                if let Some(pos) = self.rows.iter().position(|r| r.entry.id == item.entry_id) {
                    wanted.push(pos);
                }
            }
        }
        for &row_idx in grid_slice {
            if !wanted.contains(&row_idx) {
                wanted.push(row_idx);
            }
        }
        if wanted.is_empty() {
            return;
        }
        let layout = self.layout();
        self.cover_loader
            .ensure_loaded(&self.rows, &wanted, layout, &self.core, &self.rt);
    }

    pub fn apply_settings(&mut self, settings: AppSettings, cx: &mut Context<Self>) {
        let tint_changed = self.settings.cover_palette_tinting != settings.cover_palette_tinting
            || self.settings.theme_override != settings.theme_override;
        let layout_changed = self.settings.library_layout != settings.library_layout;
        let lang_changed = self.settings.title_language != settings.title_language;
        let remote_changed = self.settings.engine_mode != settings.engine_mode
            || self.settings.remote_suwayomi_url != settings.remote_suwayomi_url;
        self.settings = settings;
        if lang_changed || remote_changed {
            self.recompute_filtered();
        }
        if layout_changed {
            self.last_visible_rows = None;
            self.hydrate_initial_covers();
        }
        if tint_changed {
            self.cover_palettes.clear();
            self.refresh_continue_palettes(cx);
        }
        cx.notify();
    }

    pub fn set_account(&mut self, account: Option<TrackerAccount>, cx: &mut Context<Self>) {
        self.account = account;
        cx.notify();
    }

    pub fn set_pending_syncs(&mut self, pending: i64, cx: &mut Context<Self>) {
        if self.pending_syncs != pending {
            self.pending_syncs = pending;
            cx.notify();
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self.rt.spawn_blocking(move || {
            let rows = core.get_library_entries()?;
            let downloaded: HashSet<i64> = core
                .list_downloaded_entry_ids()
                .unwrap_or_default()
                .into_iter()
                .collect();
            let server_lib = core.get_suwayomi_library().ok().flatten();
            let account = core.get_anilist_account().ok().flatten();
            let pending = core.db.stats().map(|s| s.pending_syncs).unwrap_or(0);
            Ok::<_, anyhow::Error>((rows, downloaded, server_lib, account, pending))
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok((rows, downloaded, server_lib, account, pending))) = task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                view.rows = rows;
                view.downloaded_ids = downloaded;
                view.server_library = server_lib;
                view.account = account;
                view.pending_syncs = pending;
                view.continue_items = continue_reading_items(&view.rows, 3);
                view.last_visible_rows = None;
                view.recompute_filtered();
                view.hydrate_initial_covers();
                view.refresh_continue_palettes(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn layout(&self) -> LayoutMode {
        LayoutMode::from_str(&self.settings.library_layout)
    }

    fn remote_configured(&self) -> bool {
        self.settings.engine_mode == "remote"
            && !self.settings.remote_suwayomi_url.trim().is_empty()
    }

    fn use_categories(&self) -> bool {
        self.remote_configured()
            && self.group_by_server
            && self
                .server_library
                .as_ref()
                .is_some_and(|s| !s.categories.is_empty())
    }

    fn tabs(&self) -> Vec<(String, String)> {
        if !self.use_categories() {
            return STATUS_TABS
                .iter()
                .map(|&(id, label)| (id.to_owned(), label.to_owned()))
                .collect();
        }
        let mut tabs = vec![("ALL".to_owned(), "All".to_owned())];
        if let Some(lib) = &self.server_library {
            for c in &lib.categories {
                let name = c.name.trim();
                let label = if !name.is_empty() {
                    name.to_owned()
                } else if c.is_default_category {
                    "Default".to_owned()
                } else {
                    "Untitled".to_owned()
                };
                tabs.push((format!("category:{}", c.id), label));
            }
        }
        if self.rows.iter().any(|r| r.entry.suwayomi.is_none()) {
            tabs.push(("OTHER".to_owned(), "Outside server".to_owned()));
        }
        tabs
    }

    fn active_tab(&self) -> String {
        if self.use_categories() {
            let tabs = self.tabs();
            if tabs.iter().any(|(id, _)| id == &self.category_tab) {
                self.category_tab.clone()
            } else {
                "ALL".to_owned()
            }
        } else {
            self.status_tab.clone()
        }
    }

    fn set_active_tab(&mut self, tab: String) {
        if self.use_categories() {
            self.category_tab = tab;
        } else {
            self.status_tab = tab;
        }
    }

    fn recompute_summary(&mut self) {
        let tabs = self.tabs();
        let tab_ids: Vec<String> = tabs.iter().map(|(id, _)| id.clone()).collect();
        let counts = tab_counts(&self.rows, &tab_ids);
        let lists = custom_lists(&self.rows);
        let now_utc = chrono::Utc::now();
        let smart_counts: HashMap<&'static str, usize> = SMART_COLLECTIONS
            .iter()
            .map(|col| {
                let c = self
                    .rows
                    .iter()
                    .filter(|r| smart_collection_matches(r, col.id, &self.downloaded_ids, now_utc))
                    .count();
                (col.id, c)
            })
            .collect();
        let unread_total = self
            .rows
            .iter()
            .filter(|r| r.unread_count.unwrap_or(0) > 0)
            .count();
        let unbound_count = self
            .filtered
            .iter()
            .filter(|&&i| self.rows[i].entry.binding.is_none())
            .count();
        let untracked_suwayomi_count = self
            .rows
            .iter()
            .filter(|r| {
                r.entry
                    .suwayomi
                    .as_ref()
                    .is_some_and(|s| !s.tracked && !s.track_ignored)
            })
            .count();
        self.summary = LibrarySummary {
            tabs,
            tab_counts: counts,
            custom_lists: lists,
            smart_counts,
            unread_total,
            unbound_count,
            untracked_suwayomi_count,
        };
    }

    fn recompute_filtered(&mut self) {
        let active_tab = self.active_tab();
        let use_categories = self.use_categories();
        self.filtered = filter_and_sort_indices(
            &self.rows,
            &FilterParams {
                active_tab: &active_tab,
                active_smart_collection: self.active_smart_col.as_deref(),
                use_categories,
                custom_list: self.custom_list_filter.as_deref(),
                quick_filter: self.quick_filter,
                only_unread: self.only_unread,
                search: &self.search_query,
                sort_by: self.sort_by,
                title_lang: &self.settings.title_language,
                downloaded_ids: &self.downloaded_ids,
                now_utc: chrono::Utc::now(),
            },
        );
        self.last_visible_rows = None;
        self.recompute_summary();
    }

    fn scroll_to_top(&mut self) {
        self.smooth_scroll_vel = 0.0;
        self.smooth_scroll_active = false;
        self.last_scroll_tick = None;
        self.smooth_scroll_y = 0.0;
        self.last_applied_scroll_y = 0.0;
        self.scroll_handle
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.0), px(0.0)));
    }

    fn refresh_continue_palettes(&mut self, cx: &mut Context<Self>) {
        if !self.settings.cover_palette_tinting || self.continue_items.is_empty() {
            return;
        }
        let light = self.settings.theme_override == "light";
        let mut jobs: Vec<(i64, PathBuf)> = Vec::new();
        for item in &self.continue_items {
            if self.cover_palettes.contains_key(&item.entry_id) {
                continue;
            }
            if let Some(path) = self.cover_loader.path_for(item.entry_id) {
                jobs.push((item.entry_id, path.clone()));
            }
        }
        if jobs.is_empty() {
            return;
        }
        let task = self.rt.spawn_blocking(move || {
            let mut out = Vec::with_capacity(jobs.len());
            for (id, path) in jobs {
                if let Ok(img) = image::open(&path) {
                    if let Some(rgb) = cover_accent(&img.to_rgba8(), light) {
                        out.push((id, rgb));
                    }
                }
            }
            out
        });
        cx.spawn(async move |this, cx| {
            let Ok(palettes) = task.await else {
                return;
            };
            if palettes.is_empty() {
                return;
            }
            let _ = this.update(cx, |view, cx| {
                for (id, rgb) in palettes {
                    view.cover_palettes.insert(id, rgb);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn patch_settings(
        &mut self,
        mutate: impl FnOnce(&mut AppSettings) + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut optimistic = self.settings.clone();
        mutate(&mut optimistic);
        self.apply_settings(optimistic.clone(), cx);
        let core = self.core.clone();
        let save = self
            .rt
            .spawn(async move { core.update_settings(optimistic).await });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Err(e)) = save.await {
                let _ = cx.update(|window, cx| {
                    window.push_notification(format!("Could not save settings: {e}"), cx);
                });
            }
        })
        .detach();
    }

    pub fn on_card_click(
        &mut self,
        entry_id: i64,
        filtered_idx: usize,
        modifiers: Modifiers,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let is_toggle = modifiers.control || modifiers.platform;
        let is_range = modifiers.shift && (self.batch_mode || !self.selected_ids.is_empty());
        if is_toggle || is_range || self.batch_mode {
            self.batch_mode = true;
            if is_range {
                if let Some(last) = self.last_selected_idx {
                    let (lo, hi) = if last <= filtered_idx {
                        (last, filtered_idx)
                    } else {
                        (filtered_idx, last)
                    };
                    for i in lo..=hi {
                        if let Some(&row_idx) = self.filtered.get(i) {
                            self.selected_ids.insert(self.rows[row_idx].entry.id);
                        }
                    }
                } else {
                    self.selected_ids.insert(entry_id);
                }
            } else if !self.selected_ids.remove(&entry_id) {
                self.selected_ids.insert(entry_id);
            }
            self.last_selected_idx = Some(filtered_idx);
            cx.notify();
            return;
        }
        cx.emit(LibraryAction::InspectEntry(entry_id));
    }

    pub fn open_context_menu(
        &mut self,
        entry_id: i64,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = Some(ContextMenuState { entry_id, position });
        cx.notify();
    }

    pub fn open_unread_entry(
        &mut self,
        entry_id: i64,
        chapter_id: Option<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(LibraryAction::OpenUnread {
            entry_id,
            chapter_id,
        });
    }

    pub fn increment_entry(&mut self, entry_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| r.entry.id == entry_id) else {
            return;
        };
        let next_prog = row.entry.progress + 1;
        let title = pick_entry_title(&row.entry, &self.settings.title_language).to_owned();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.update_entry_progress(entry_id, next_prog, None).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(out) => {
                    view.reload(cx);
                    let msg = if out.synced_remote {
                        format!("Synced {title} Ch. {} to AniList.", out.applied_progress)
                    } else if out.queued_offline {
                        format!(
                            "Saved Ch. {} locally (queued for AniList).",
                            out.applied_progress
                        )
                    } else if let Some(reason) = out.skipped_reason {
                        format!("{title}: {reason}")
                    } else {
                        format!("Updated {title} to Ch. {}.", out.applied_progress)
                    };
                    window.push_notification(msg, cx);
                }
                Err(e) => window.push_notification(format!("Could not update progress: {e}"), cx),
            });
        })
        .detach();
    }

    fn quick_move_status(
        &mut self,
        entry_id: i64,
        status: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.update_entry_metadata(entry_id, Some(status.into()), None)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(_) => {
                    view.reload(cx);
                    window.push_notification(format!("Moved entry to {status}."), cx);
                }
                Err(e) => window.push_notification(format!("Status update failed: {e}"), cx),
            });
        })
        .detach();
    }

    fn quick_toggle_pin(
        &mut self,
        entry_id: i64,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.set_entry_pinned(entry_id, pinned));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(()) => {
                    view.reload(cx);
                    window.push_notification(
                        if pinned {
                            "Pinned to top."
                        } else {
                            "Unpinned."
                        },
                        cx,
                    );
                }
                Err(e) => window.push_notification(format!("Pin failed: {e}"), cx),
            });
        })
        .detach();
    }

    fn quick_toggle_private(
        &mut self,
        entry_id: i64,
        private_mode: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.set_entry_private_mode(entry_id, private_mode));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(()) => {
                    view.reload(cx);
                    window.push_notification(
                        if private_mode {
                            "Private mode enabled (local-only)."
                        } else {
                            "Progress sync resumed."
                        },
                        cx,
                    );
                }
                Err(e) => window.push_notification(format!("Update failed: {e}"), cx),
            });
        })
        .detach();
    }

    fn batch_update(
        &mut self,
        status: Option<String>,
        pinned: Option<bool>,
        private_mode: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_ids.is_empty() || self.batch_busy {
            return;
        }
        self.batch_busy = true;
        let ids: Vec<i64> = self.selected_ids.iter().copied().collect();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.batch_update_library_entries(ids, status, pinned, private_mode)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.batch_busy = false;
                match res {
                    Ok(count) => {
                        view.selected_ids.clear();
                        view.batch_mode = false;
                        view.last_selected_idx = None;
                        view.reload(cx);
                        window.push_notification(format!("Updated {count} selected titles."), cx);
                    }
                    Err(e) => window.push_notification(format!("Batch update failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn create_local_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.local_input.read(cx).value().trim().to_owned();
        if title.is_empty() {
            return;
        }
        self.local_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.show_add_local = false;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.add_local_library_entry(title, None, false));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(_) => {
                    view.active_smart_col = None;
                    let next_tab = if view.use_categories() {
                        "OTHER"
                    } else {
                        "LOCAL"
                    };
                    view.set_active_tab(next_tab.into());
                    view.reload(cx);
                    window.push_notification("Added local manga entry.", cx);
                }
                Err(e) => window.push_notification(format!("Could not add entry: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn sync_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.syncing {
            return;
        }
        if self.offline {
            window.push_notification("Offline mode is active (--offline).", cx);
            return;
        }
        self.syncing = true;
        cx.notify();
        let core = self.core.clone();
        let remote = self.remote_configured();
        let has_direct_account = self
            .account
            .as_ref()
            .is_some_and(|a| a.source != "suwayomi");
        let pending = self.pending_syncs;
        let incog = self.settings.incognito_mode;
        let task = self.rt.spawn(async move {
            let mut notes = Vec::new();
            if remote {
                let info = core.sync_suwayomi_library(true).await?;
                notes.push(format!(
                    "{} server manga · {} linked",
                    info.total, info.tracked
                ));
            }
            if has_direct_account {
                if pending > 0 && !incog {
                    let _ = core.flush_anilist_sync_queue().await;
                }
                let count = core.anilist_pull_library().await?;
                notes.push(format!("{count} manga from AniList"));
            }
            if notes.is_empty() {
                notes.push("No AniList or remote Suwayomi account configured.".into());
            }
            Ok::<_, anyhow::Error>(notes.join(" · "))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.syncing = false;
                view.cover_loader.clear_failures();
                view.reload(cx);
                match res {
                    Ok(msg) => window.push_notification(msg, cx),
                    Err(e) => window.push_notification(format!("Sync failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn check_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking_updates {
            return;
        }
        if self.offline {
            window.push_notification("Offline mode is active (--offline).", cx);
            return;
        }
        self.checking_updates = true;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.check_reading_updates(false).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.checking_updates = false;
                view.reload(cx);
                match res {
                    Ok(items) => {
                        let new_count = items.iter().filter(|i| i.unread_count > 0).count();
                        window.push_notification(
                            if new_count > 0 {
                                format!("{new_count} title(s) have new unread chapters.")
                            } else {
                                "All bound titles are up to date.".into()
                            },
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(format!("Update check failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_grid_wheel(
        &mut self,
        ev: &gpui::ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.smooth_scroll_enabled || ev.delta.precise() || ev.modifiers.control {
            // Let trackpads, Ctrl+wheel, or smooth-scroll-disabled mice use native GPUI scrolling 1:1.
            self.smooth_scroll_vel = 0.0;
            return;
        }
        let delta_y = f32::from(ev.delta.pixel_delta(px(36.0)).y);
        if delta_y.abs() < 0.1 {
            return;
        }
        cx.stop_propagation();
        if !self.smooth_scroll_active {
            let cur_y = -f32::from(self.scroll_handle.0.borrow().base_handle.offset().y);
            self.smooth_scroll_y = cur_y;
            self.last_applied_scroll_y = cur_y;
        }
        // Negative delta_y scrolls down (increases positive scroll_y).
        self.smooth_scroll_vel = (self.smooth_scroll_vel - delta_y * 12.0).clamp(-7500.0, 7500.0);
        if !self.smooth_scroll_active {
            self.smooth_scroll_active = true;
            self.last_scroll_tick = Some(Instant::now());
            cx.on_next_frame(window, Self::smooth_scroll_tick);
        }
    }

    fn smooth_scroll_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = self
            .last_scroll_tick
            .replace(now)
            .map(|prev| now.duration_since(prev).as_secs_f32().clamp(0.001, 0.05))
            .unwrap_or(1.0 / 120.0);

        if self.smooth_scroll_vel.abs() <= 15.0 {
            self.smooth_scroll_vel = 0.0;
            self.smooth_scroll_active = false;
            self.last_scroll_tick = None;
            return;
        }

        let (handle_y, max_y) = {
            let borrowed = self.scroll_handle.0.borrow();
            (
                -f32::from(borrowed.base_handle.offset().y),
                f32::from(borrowed.base_handle.max_offset().y).max(0.0),
            )
        };
        // Re-sync float accumulator if user dragged the scrollbar or jumped externally.
        if (handle_y - self.last_applied_scroll_y).abs() > 1.5 {
            self.smooth_scroll_y = handle_y;
            self.last_applied_scroll_y = handle_y;
        }

        let (next_y, next_vel) =
            advance_smooth_scroll(self.smooth_scroll_y, self.smooth_scroll_vel, dt, max_y);
        self.smooth_scroll_y = next_y;
        self.smooth_scroll_vel = next_vel;

        let scale = window.scale_factor().max(1.0);
        let snapped_y = (next_y * scale).round() / scale;
        let offset_changed = (snapped_y - self.last_applied_scroll_y).abs() > 0.001;
        if offset_changed {
            self.last_applied_scroll_y = snapped_y;
            self.scroll_handle
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.0), px(-snapped_y)));
        }

        if self.smooth_scroll_vel.abs() > 15.0 {
            cx.on_next_frame(window, Self::smooth_scroll_tick);
        } else {
            self.smooth_scroll_vel = 0.0;
            self.smooth_scroll_active = false;
            self.last_scroll_tick = None;
        }
        if offset_changed {
            cx.notify();
        }
    }

    fn bench_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout_name = self.layout().as_str();
        let cache_name = self.cover_cache.mode_name();
        let Some(bench) = self.bench.as_mut() else {
            return;
        };
        let now = Instant::now();
        let dt = bench.step_dt(now);
        let max_y = f32::from(self.scroll_handle.0.borrow().base_handle.max_offset().y).max(1.0);
        let next_y = bench.advance_scroll(dt, max_y);
        self.scroll_handle
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.0), px(-next_y)));

        if bench.record_and_maybe_report(now, window, layout_name, cache_name) {
            if bench.exit {
                // Stop requesting frames before exit so the same run measures idle GPU use.
                let idle = cx.background_executor().timer(Duration::from_secs(4));
                cx.spawn(async move |_, cx| {
                    idle.await;
                    cx.update(|cx| cx.quit());
                })
                .detach();
            }
            self.bench = None;
        } else {
            cx.on_next_frame(window, Self::bench_tick);
            cx.notify();
        }
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = window.viewport_size();
        let vp_w = f32::from(vp.width).max(360.0);
        let pad_x = if vp_w >= 900.0 { 32.0 } else { 16.0 };
        let content_w = (vp_w - pad_x * 2.0).clamp(280.0, 1920.0);
        let layout = self.layout();
        let geom = layout.row_geometry(vp_w, content_w);
        let row_count = self.filtered.len().div_ceil(geom.cols);

        let active_tab = self.active_tab();
        let enabled_smart = &self.settings.enabled_smart_collections;
        let tabs = self.summary.tabs.clone();
        let counts = &self.summary.tab_counts;
        let lists = &self.summary.custom_lists;
        let smart_counts = &self.summary.smart_counts;
        let unread_total = self.summary.unread_total;
        let unbound_count = self.summary.unbound_count;
        let untracked_suwayomi_count = self.summary.untracked_suwayomi_count;
        let title_lang_label = match self.settings.title_language.as_str() {
            "romaji" => "RO",
            "native" => "JP",
            _ => "EN",
        };
        let remote = self.remote_configured();
        let use_cats = self.use_categories();
        let (bg_col, muted_col, border_col, fg_col, muted_fg_col, primary_col) = {
            let t = cx.theme();
            (
                t.background,
                t.muted,
                t.border,
                t.foreground,
                t.muted_foreground,
                t.primary,
            )
        };
        let custom_list_picker = (!use_cats && !lists.is_empty())
            .then(|| self.render_custom_list_picker(lists, cx).into_any_element());
        let sort_picker = self.render_sort_picker(cx).into_any_element();
        let badge_picker = self.render_badge_picker(cx).into_any_element();
        let smart_picker = self.render_smart_picker(cx).into_any_element();
        let continue_shelf = self.render_continue_shelf(content_w, cx);
        let context_menu = self
            .context_menu
            .as_ref()
            .and_then(|m| self.render_context_menu(m, window, cx));
        let batch_bar = self.render_batch_bar(cx);

        let header = div()
            .w(px(content_w))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg_col)
                            .child("Library"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(muted_col)
                            .text_xs()
                            .text_color(muted_fg_col)
                            .child(format!("{} / {}", self.filtered.len(), self.rows.len())),
                    )
                    .when(self.settings.incognito_mode, |el| {
                        el.child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(primary_col.opacity(0.16))
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(primary_col)
                                .child("Incognito"),
                        )
                    })
                    .when_some(self.account.as_ref(), |el, acct| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(muted_fg_col)
                                .child(format!("AniList · {}", acct.username)),
                        )
                    })
                    .when(self.account.is_none() && !remote, |el| {
                        el.child(
                            Button::new("lib-open-setup")
                                .ghost()
                                .xsmall()
                                .label("Setup / Connect AniList")
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(LibraryAction::OpenSetup);
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when(unbound_count > 0, |el| {
                        el.child(
                            Button::new("lib-auto-match")
                                .outline()
                                .small()
                                .icon(IconName::Search)
                                .label(format!("Auto-Match · {unbound_count}"))
                                .tooltip("Batch-match unbound titles to installed extensions")
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(LibraryAction::OpenAutoMatch);
                                })),
                        )
                    })
                    .when(remote && untracked_suwayomi_count > 0, |el| {
                        el.child(
                            Button::new("lib-retrack")
                                .outline()
                                .small()
                                .label(format!("Retrack · {untracked_suwayomi_count}"))
                                .tooltip("Link untracked remote Suwayomi titles to AniList")
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(LibraryAction::OpenRetrack(None));
                                })),
                        )
                    })
                    .child(
                        Button::new("lib-updates")
                            .outline()
                            .small()
                            .disabled(self.checking_updates)
                            .icon(IconName::RefreshCw)
                            .label(if self.checking_updates {
                                "Checking…".to_owned()
                            } else if unread_total > 0 {
                                format!("Updates · {unread_total}")
                            } else {
                                "Updates".to_owned()
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.check_updates(window, cx);
                            })),
                    )
                    .child(
                        Button::new("lib-sync")
                            .primary()
                            .small()
                            .disabled(self.syncing)
                            .icon(IconName::RefreshCw)
                            .label(if self.syncing {
                                "Syncing…".to_owned()
                            } else if self.pending_syncs > 0 {
                                format!("Sync · {}", self.pending_syncs)
                            } else {
                                "Sync".to_owned()
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.sync_library(window, cx);
                            })),
                    )
                    .child(
                        Button::new("lib-add-local")
                            .outline()
                            .small()
                            .icon(IconName::Plus)
                            .label("Local")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_add_local = !this.show_add_local;
                                if this.show_add_local {
                                    this.local_input.update(cx, |s, cx| s.focus(window, cx));
                                }
                                cx.notify();
                            })),
                    ),
            );

        let add_local_bar = self.show_add_local.then(|| {
            div()
                .w(px(content_w))
                .p_2p5()
                .rounded_xl()
                .bg(muted_col)
                .border_1()
                .border_color(border_col)
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(Input::new(&self.local_input).small()))
                .child(
                    Button::new("local-submit")
                        .primary()
                        .small()
                        .label("Add")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.create_local_entry(window, cx);
                        })),
                )
        });

        let tabs_and_controls = div()
            .w(px(content_w))
            .pb_2p5()
            .border_b_1()
            .border_color(border_col)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            // Left: status/category tabs + optional server grouping toggle
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .when(
                        remote
                            && self
                                .server_library
                                .as_ref()
                                .is_some_and(|s| !s.categories.is_empty()),
                        |el| {
                            el.child(
                                Button::new("toggle-group-mode")
                                    .outline()
                                    .xsmall()
                                    .label(if use_cats {
                                        "Categories"
                                    } else {
                                        "AniList Status"
                                    })
                                    .tooltip("Switch between Suwayomi categories and AniList status tabs")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.group_by_server = !this.group_by_server;
                                        this.recompute_filtered();
                                        this.scroll_to_top();
                                        cx.notify();
                                    })),
                            )
                        },
                    )
                    .children(tabs.into_iter().map(|(id, label)| {
                        let active = self.active_smart_col.is_none() && active_tab == id;
                        let count = counts.get(&id).copied().unwrap_or(0);
                        let tab_id = id.clone();
                        Button::new(SharedString::from(format!("tab-{id}")))
                            .small()
                            .rounded(px(20.0))
                            .when_else(active, |b| b.primary(), |b| b.ghost())
                            .label(format!("{label}  {count}"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_smart_col = None;
                                this.set_active_tab(tab_id.clone());
                                this.quick_filter = QuickFilter::All;
                                this.only_unread = false;
                                this.recompute_filtered();
                                this.scroll_to_top();
                                cx.notify();
                            }))
                    })),
            )
            // Right: custom lists, sort, language, 6 layouts, select, search, badge picker
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .when_some(custom_list_picker, |el, picker| el.child(picker))
                    .child(sort_picker)
                    .child(
                        Button::new("title-lang-btn")
                            .outline()
                            .small()
                            .label(title_lang_label)
                            .tooltip("Cycle title language (English / Romaji / Native)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let next = match this.settings.title_language.as_str() {
                                    "english" => "romaji",
                                    "romaji" => "native",
                                    _ => "english",
                                };
                                this.patch_settings(
                                    move |s| s.title_language = next.to_owned(),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    // 6-layout switcher group
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded_lg()
                            .bg(muted_col)
                            .child(
                                Button::new("layout-grid")
                                    .xsmall()
                                    .icon(IconName::LayoutDashboard)
                                    .when_else(
                                        layout.is_card_grid(),
                                        |b| b.primary(),
                                        |b| b.ghost(),
                                    )
                                    .tooltip(format!(
                                        "Card Grid ({}) · click to cycle Comfortable / Compact / Large",
                                        layout.label()
                                    ))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let next = this.layout().cycle_card_density();
                                        this.patch_settings(
                                            move |s| s.library_layout = next.as_str().to_owned(),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("layout-poster")
                                    .xsmall()
                                    .icon(IconName::Frame)
                                    .when_else(
                                        layout == LayoutMode::Poster,
                                        |b| b.primary(),
                                        |b| b.ghost(),
                                    )
                                    .tooltip("Cover Wall (Poster)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.patch_settings(
                                            |s| s.library_layout = "poster".to_owned(),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("layout-detailed")
                                    .xsmall()
                                    .icon(IconName::GalleryVerticalEnd)
                                    .when_else(
                                        layout == LayoutMode::Detailed,
                                        |b| b.primary(),
                                        |b| b.ghost(),
                                    )
                                    .tooltip("Wide Cards (Detailed)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.patch_settings(
                                            |s| s.library_layout = "detailed".to_owned(),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("layout-list")
                                    .xsmall()
                                    .icon(IconName::Menu)
                                    .when_else(
                                        layout == LayoutMode::List,
                                        |b| b.primary(),
                                        |b| b.ghost(),
                                    )
                                    .tooltip("Minimalist List")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.patch_settings(
                                            |s| s.library_layout = "list".to_owned(),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        Button::new("select-mode-btn")
                            .small()
                            .icon(IconName::Check)
                            .when_else(
                                self.batch_mode || !self.selected_ids.is_empty(),
                                |b| b.primary(),
                                |b| b.outline(),
                            )
                            .label(if self.selected_ids.is_empty() {
                                "Select".to_owned()
                            } else {
                                format!("{}", self.selected_ids.len())
                            })
                            .tooltip("Multi-select (or Ctrl+Click / Shift+Click cards)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.batch_mode {
                                    this.batch_mode = false;
                                    this.selected_ids.clear();
                                    this.last_selected_idx = None;
                                } else {
                                    this.batch_mode = true;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div().w(px(210.0)).child(
                            Input::new(&self.search_input)
                                .small()
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).with_size(px(14.0))),
                        ),
                    )
                    .child(badge_picker),
            );

        let smart_and_quick = div()
            .w(px(content_w))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg_col)
                            .pr_1()
                            .child("Smart"),
                    )
                    .children(
                        SMART_COLLECTIONS
                            .iter()
                            .filter(|c| enabled_smart.iter().any(|e| e == c.id))
                            .map(|col| {
                                let id = col.id;
                                let active = self.active_smart_col.as_deref() == Some(id);
                                let count = smart_counts.get(id).copied().unwrap_or(0);
                                Button::new(SharedString::from(format!("smart-{id}")))
                                    .xsmall()
                                    .rounded(px(16.0))
                                    .when_else(active, |b| b.primary(), |b| b.outline())
                                    .tooltip(col.hint)
                                    .label(format!("{}  {count}", col.label))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.active_smart_col.as_deref() == Some(id) {
                                            this.active_smart_col = None;
                                        } else {
                                            this.active_smart_col = Some(id.to_owned());
                                        }
                                        this.recompute_filtered();
                                        this.scroll_to_top();
                                        cx.notify();
                                    }))
                            }),
                    )
                    .child(smart_picker),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .children(
                        [
                            QuickFilter::Pinned,
                            QuickFilter::Unbound,
                            QuickFilter::Private,
                            QuickFilter::Adult,
                        ]
                        .into_iter()
                        .map(|qf| {
                            let active = self.quick_filter == qf;
                            Button::new(SharedString::from(format!("qf-{}", qf.label())))
                                .xsmall()
                                .rounded(px(16.0))
                                .when_else(active, |b| b.primary(), |b| b.ghost())
                                .label(qf.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.quick_filter = if this.quick_filter == qf {
                                        QuickFilter::All
                                    } else {
                                        qf
                                    };
                                    this.recompute_filtered();
                                    this.scroll_to_top();
                                    cx.notify();
                                }))
                        }),
                    )
                    .when(unread_total > 0 || self.only_unread, |el| {
                        el.child(
                            Button::new("qf-unread")
                                .xsmall()
                                .rounded(px(16.0))
                                .when_else(self.only_unread, |b| b.primary(), |b| b.ghost())
                                .label(format!("Unread ({unread_total})"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.only_unread = !this.only_unread;
                                    this.recompute_filtered();
                                    this.scroll_to_top();
                                    cx.notify();
                                })),
                        )
                    }),
            );

        let grid_or_empty: AnyElement = if self.filtered.is_empty() {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_color(muted_fg_col)
                .child(
                    Icon::new(IconName::BookOpen)
                        .with_size(px(32.0))
                        .text_color(primary_col),
                )
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg_col)
                        .child(if !self.search_query.trim().is_empty() {
                            format!("No titles matching \"{}\"", self.search_query.trim())
                        } else if self.rows.is_empty() {
                            "Your library is empty".to_owned()
                        } else {
                            "No titles match these filters".to_owned()
                        }),
                )
                .when(self.rows.is_empty(), |el| {
                    el.child(
                        Button::new("empty-setup-btn")
                            .primary()
                            .small()
                            .label("Open Setup Wizard")
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(LibraryAction::OpenSetup);
                            })),
                    )
                })
                .into_any_element()
        } else {
            let show_unread = self.settings.show_unread_badges;
            let show_country = self.settings.show_country_badges;
            let show_adult = self.settings.show_adult_badges;
            let show_increment = self.settings.show_increment_button;
            let show_progress_bars = self.settings.show_progress_bars;
            let batch_mode = self.batch_mode;
            let title_lang = self.settings.title_language.clone();

            uniform_list(
                "library-grid-rows",
                row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                    // UniformList calls `render_items(0..1)` during layout/prepaint to measure
                    // item height; ignore that probe when scrolled past row 0 so we don't
                    // invalidate `last_visible_rows` and invoke `ensure_loaded` twice per frame.
                    let scrolled_y =
                        -f32::from(this.scroll_handle.0.borrow().base_handle.offset().y);
                    let is_measure_probe =
                        range.start == 0 && range.end == 1 && row_count > 1 && scrolled_y > 40.0;
                    if !is_measure_probe {
                        this.hydrate_visible_range(range.start, range.end, geom.cols);
                    }
                    let opts = CardDisplayOpts {
                        layout,
                        geom,
                        title_lang: &title_lang,
                        show_unread,
                        show_country,
                        show_adult,
                        show_increment,
                        show_progress_bars,
                        batch_mode,
                    };
                    let mut out = Vec::with_capacity(range.len());
                    for row_idx in range {
                        out.push(render_grid_row(this, row_idx, content_w, &opts, cx));
                    }
                    out
                }),
            )
            .track_scroll(&self.scroll_handle)
            .with_decoration(GridWheelOverlay(cx.weak_entity()))
            .size_full()
            .into_any_element()
        };

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(bg_col)
            // Fixed top library chrome (never re-layouts during uniform_list scroll!)
            .child(
                div()
                    .w_full()
                    .px(px(pad_x))
                    .pt_4()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .child(header)
                    .when_some(continue_shelf, |el, shelf| el.child(shelf))
                    .when_some(add_local_bar, |el, bar| el.child(bar))
                    .child(tabs_and_controls)
                    .child(smart_and_quick),
            )
            // GPU-virtualized library grid (with optional smooth mouse-wheel inertia)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(grid_or_empty),
            )
            .when_some(batch_bar, |el, bar| el.child(bar))
            .when_some(context_menu, |el, menu| el.child(menu))
    }
}

/// Transparent viewport overlay painted inside `uniform_list` (after `uniform_list`'s built-in
/// scroll listener) so Bubble dispatch routes discrete wheel events to `LibraryView::on_grid_wheel`
/// BEFORE `uniform_list` jumps its scroll offset. Uses `HitboxBehavior::Normal` so clicks,
/// hovers, and tooltips on cards underneath are unaffected.
struct GridWheelOverlay(WeakEntity<LibraryView>);

impl UniformListDecoration for GridWheelOverlay {
    fn compute(
        &self,
        _visible_range: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        scroll_offset: Point<Pixels>,
        _item_height: Pixels,
        _item_count: usize,
        _window: &mut Window,
        _cx: &mut App,
    ) -> AnyElement {
        let weak = self.0.clone();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .absolute()
                    .top(-scroll_offset.y)
                    .left(-scroll_offset.x)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .on_scroll(move |ev, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.on_grid_wheel(ev, window, cx);
                        });
                    }),
            )
            .into_any_element()
    }
}

fn advance_smooth_scroll(y: f32, vel: f32, dt: f32, max_y: f32) -> (f32, f32) {
    let next_y = (y + vel * dt).clamp(0.0, max_y);
    let next_vel = if (next_y <= 0.0 && vel < 0.0) || (next_y >= max_y && vel > 0.0) {
        0.0
    } else {
        // Frame-rate independent exponential friction (silky at 60Hz, 144Hz, 180Hz, 240Hz).
        vel * (-10.5 * dt).exp()
    };
    (next_y, next_vel)
}

#[cfg(test)]
mod tests {
    use super::advance_smooth_scroll;

    #[test]
    fn smooth_scroll_accumulator_does_not_stall_at_240hz() {
        // At 240Hz (dt ≈ 4.16ms) with 100% scale, vel=60 px/s moves only 0.25 px/frame.
        // Keeping a float accumulator must still advance smoothly across pixels until stopping.
        let dt = 1.0 / 240.0;
        let mut y = 100.0f32;
        let mut vel = 80.0f32;
        let start_y = y;
        while vel.abs() > 15.0 {
            let (ny, nv) = advance_smooth_scroll(y, vel, dt, 10_000.0);
            y = ny;
            vel = nv;
        }
        assert!(
            y - start_y > 5.0,
            "expected smooth tail glide > 5px, got {}",
            y - start_y
        );
    }
}
