mod canvas;
mod hud;
pub mod page_pipeline;
pub mod state;

use self::{
    canvas::{render_reader_canvas, END_CARD_HEIGHT},
    hud::render_reader_hud,
    page_pipeline::{encode_page_clip_png, PagePipeline},
    state::{
        build_spreads, compute_strip_layout, default_keybinds_merged, find_strip_page_at_y,
        format_chapter_label, keystroke_matches_bind, resolve_initial_mode,
        resolve_initial_upscale_mode, should_trigger_sync, spread_index_for_page, FilterConfig,
        ReaderMode, ReaderSession, SlotBounds, ZoomMode,
    },
};
use crate::{bench::ScrollBench, views::library::state::READER_PRESETS};
use gpui::{
    div, prelude::*, px, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollEvent, Window,
};
use gpui_component::{
    input::{InputEvent, InputState},
    WindowExt,
};
use koosuto_core::{
    db::{AppSettings, ReaderKeybinds},
    media::MediaSource,
    service::reader::PageBookmark,
    upscaler::{UpscalerProgressEvent, UpscalerStatus},
    KoosutoCore,
};
use koosuto_desktop::platform::discord_rpc::{now_unix_secs, DiscordRpcManager, PresenceUpdate};
use std::{
    collections::HashSet,
    ops::RangeInclusive,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::runtime::Handle;

const AUTO_SCROLL_BASE_PX_PER_SEC: f32 = 160.0;

#[derive(Debug, Clone)]
pub enum ReaderAction {
    Close,
}

struct DragState {
    origin: Point<Pixels>,
    start_pan_x: f32,
    start_pan_y: f32,
    start_scroll_y: f32,
    moved: bool,
}

type WindowScheduleKey = (usize, Option<(usize, usize)>, u64);

pub struct MangaReaderView {
    core: Arc<KoosutoCore>,
    rt: Handle,
    discord: DiscordRpcManager,
    pub(super) session: ReaderSession,
    pub(super) settings: AppSettings,
    pub(super) keybinds: ReaderKeybinds,
    pub(super) focus: FocusHandle,

    // Chapter & pages
    pub(super) pages: Vec<MediaSource>,
    pub(super) current_page: usize,
    pub(super) loading: bool,
    pub(super) load_error: Option<String>,
    chapter_load_seq: u64,
    pending_initial_anchor: Option<usize>,

    // Pipeline & layout
    pub(super) pipeline: PagePipeline,
    pub(super) strip_slots: Vec<SlotBounds>,
    pub(super) strip_total_height: f32,
    last_strip_layout_w: f32,
    last_strip_width_pct: u8,
    last_page_gap_px: u8,
    last_strip_zoom: f32,
    last_window_key: Option<WindowScheduleKey>,
    chapter_load_seq_atomic: Arc<std::sync::atomic::AtomicU64>,
    cached_spreads: Vec<Vec<usize>>,
    cached_spreads_key: Option<(usize, ReaderMode, bool, u64)>,
    dims_rev: u64,

    // Reading mode, zoom & pan
    pub(super) mode: ReaderMode,
    pub(super) zoom_mode: ZoomMode,
    pub(super) strip_width_pct: u8,
    pub(super) page_gap_px: u8,
    pub(super) backdrop: String,
    pub(super) cover_offset: bool,
    pub(super) strip_scroll_y: f32,
    pub(super) strip_zoom: f32,
    pub(super) paged_zoom: f32,
    pub(super) pan_x: f32,
    pub(super) pan_y: f32,
    drag: Option<DragState>,
    last_paged_wheel: Option<Instant>,

    // 240 Hz Auto-Scroll & Smooth Wheel Inertia
    pub(super) auto_scroll_active: bool,
    pub(super) auto_scroll_speed: f32,
    smooth_scroll_vel: f32,
    last_anim_tick: Option<Instant>,
    anim_frame_pending: bool,

    // HUD & Drawers
    pub(super) hud_pinned: bool,
    pub(super) edge_hover: bool,
    pub(super) show_settings: bool,
    pub(super) show_bookmarks: bool,
    pub(super) show_chapter_picker: bool,
    pub(super) show_paged_end_card: bool,
    pub(super) scrubber_dragging: bool,

    // Bookmarks & Clips
    pub(super) bookmarks: Vec<PageBookmark>,
    pub(super) bookmark_note_input: Entity<InputState>,
    pub(super) saving_clip: bool,

    // Upscaler
    pub(super) upscale_mode: String,
    pub(super) compare_original: bool,
    pub(super) upscaler_status: Option<UpscalerStatus>,
    pub(super) upscaler_progress: Option<UpscalerProgressEvent>,
    pub(super) upscaler_installing: bool,

    // Progress tracking, heartbeat & Discord RPC
    synced_chapters: HashSet<String>,
    highest_progress: i32,
    pub(super) sync_badge: Option<String>,
    pub(super) finish_rating: i32,
    pub(super) finish_rating_saved: bool,
    last_history_flush: Instant,
    last_remote_progress_flush: Instant,
    history_dirty: bool,
    remote_progress_dirty: bool,
    last_recorded_page: Option<(String, usize)>,
    last_activity: Instant,
    active_seconds: i64,
    pages_turned: i64,
    last_counted_page: usize,
    session_start_unix: u64,
    last_rpc_sent: Option<(String, usize)>,

    // Optional automated 4K reader benchmark
    reader_bench: Option<ScrollBench>,
    bench_filter_tag: &'static str,
}

impl EventEmitter<ReaderAction> for MangaReaderView {}

impl MangaReaderView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        discord: DiscordRpcManager,
        session: ReaderSession,
        settings: AppSettings,
        reader_bench: Option<ScrollBench>,
        bench_filter_tag: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mode = resolve_initial_mode(session.entry.as_ref(), &settings);
        let upscale_mode = resolve_initial_upscale_mode(session.entry.as_ref());
        let zoom_mode = ZoomMode::from_str(&settings.reader_default_zoom);
        let keybinds = default_keybinds_merged(&settings.reader_keybinds);
        let highest_progress = session.entry.as_ref().map(|e| e.progress).unwrap_or(0);
        let finish_rating = session
            .entry
            .as_ref()
            .and_then(|e| e.score)
            .map(|s| s.round() as i32)
            .unwrap_or(0);
        let strip_width_pct = settings.reader_strip_width_pct.clamp(30, 100);
        let page_gap_px = settings.reader_page_gap_px.min(32);
        let backdrop = settings.reader_backdrop.clone();
        let cover_offset = settings.reader_cover_offset;

        let (pipeline, mut page_rx) = PagePipeline::new();

        let bookmark_note_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Optional note for this page..."));
        cx.subscribe_in(&bookmark_note_input, window, |this, _, ev, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.save_current_bookmark(window, cx);
            }
        })
        .detach();

        // Receive completed background page decodes without polling.
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = page_rx.recv().await {
                let mut batch = vec![first];
                while let Ok(more) = page_rx.try_recv() {
                    batch.push(more);
                    if batch.len() >= 6 {
                        break;
                    }
                }
                let ok = this.update_in(cx, |view, window, cx| {
                    let mut changed = false;
                    for ev in batch {
                        if view.handle_page_decoded(ev, window) {
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        // Active reading-time heartbeat timer (1s tick; pauses after 60s idle; flushes every 30s).
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let keep_going = this.update(cx, |view, _| {
                view.tick_heartbeat();
            });
            if keep_going.is_err() {
                break;
            }
        })
        .detach();

        let focus = cx.focus_handle();
        let mut view = Self {
            core,
            rt,
            discord,
            session,
            settings,
            keybinds,
            focus,
            pages: Vec::new(),
            current_page: 0,
            loading: true,
            load_error: None,
            chapter_load_seq: 0,
            pending_initial_anchor: None,
            pipeline,
            strip_slots: Vec::new(),
            strip_total_height: 0.0,
            last_strip_layout_w: 0.0,
            last_strip_width_pct: 0,
            last_page_gap_px: u8::MAX,
            last_strip_zoom: 0.0,
            last_window_key: None,
            chapter_load_seq_atomic: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            cached_spreads: Vec::new(),
            cached_spreads_key: None,
            dims_rev: 0,
            mode,
            zoom_mode,
            strip_width_pct,
            page_gap_px,
            backdrop,
            cover_offset,
            strip_scroll_y: 0.0,
            strip_zoom: 1.0,
            paged_zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            drag: None,
            last_paged_wheel: None,
            auto_scroll_active: false,
            auto_scroll_speed: 1.5,
            smooth_scroll_vel: 0.0,
            last_anim_tick: None,
            anim_frame_pending: false,
            hud_pinned: false,
            edge_hover: false,
            show_settings: false,
            show_bookmarks: false,
            show_chapter_picker: false,
            show_paged_end_card: false,
            scrubber_dragging: false,
            bookmarks: Vec::new(),
            bookmark_note_input,
            saving_clip: false,
            upscale_mode,
            compare_original: false,
            upscaler_status: None,
            upscaler_progress: None,
            upscaler_installing: false,
            synced_chapters: HashSet::new(),
            highest_progress,
            sync_badge: None,
            finish_rating,
            finish_rating_saved: false,
            last_history_flush: Instant::now(),
            last_remote_progress_flush: Instant::now(),
            history_dirty: false,
            remote_progress_dirty: false,
            last_recorded_page: None,
            last_activity: Instant::now(),
            active_seconds: 0,
            pages_turned: 0,
            last_counted_page: 0,
            session_start_unix: now_unix_secs(),
            last_rpc_sent: None,
            reader_bench,
            bench_filter_tag,
        };

        // Ensure GPU textures are released even if the reader entity is dropped unexpectedly.
        cx.on_release(|this, cx| {
            this.pipeline.drop_all_on_app(cx);
            this.discord.clear();
        })
        .detach();

        view.focus.focus(window, cx);
        view.load_upscaler_status(cx);
        view.load_bookmarks(cx);
        view.load_current_chapter(window, cx);
        view
    }

    pub fn update_settings_snapshot(&mut self, settings: AppSettings, cx: &mut Context<Self>) {
        self.keybinds = default_keybinds_merged(&settings.reader_keybinds);
        self.settings = settings;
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

    pub(super) fn is_hud_visible(&self) -> bool {
        if self.reader_bench.is_some() {
            return false;
        }
        self.hud_pinned
            || self.edge_hover
            || self.show_settings
            || self.show_bookmarks
            || self.show_chapter_picker
            || self.loading
    }

    pub(super) fn current_filter_config(&self) -> FilterConfig {
        FilterConfig::from_settings(
            &self.settings,
            self.upscale_mode.clone(),
            self.compare_original,
        )
    }

    fn load_upscaler_status(&mut self, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self.rt.spawn(async move { core.upscaler.status().await });
        cx.spawn(async move |this, cx| {
            if let Ok(st) = task.await {
                let _ = this.update(cx, |v, cx| {
                    v.upscaler_status = Some(st);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_bookmarks(&mut self, cx: &mut Context<Self>) {
        let entry_id = self.session.entry.as_ref().map(|e| e.id);
        let core = self.core.clone();
        let manga_id = self.session.manga_id.clone();
        let task = self.rt.spawn_blocking(move || {
            let all = core.list_page_bookmarks(entry_id)?;
            if entry_id.is_some() {
                Ok::<_, anyhow::Error>(all)
            } else {
                Ok(all.into_iter().filter(|b| b.manga_id == manga_id).collect())
            }
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(bms)) = task.await {
                let _ = this.update(cx, |v, cx| {
                    v.bookmarks = bms;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn current_page_bookmark(&self) -> Option<&PageBookmark> {
        let ch_id = self.session.current_chapter()?.id.as_str();
        let page_i32 = self.current_page as i32;
        self.bookmarks
            .iter()
            .find(|b| b.chapter_id == ch_id && b.page_index == page_i32)
    }

    pub(super) fn reload_current_chapter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_current_chapter(window, cx);
    }

    fn load_current_chapter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chapter) = self.session.current_chapter().cloned() else {
            self.loading = false;
            self.load_error = Some("No chapter selected.".into());
            cx.notify();
            return;
        };

        self.chapter_load_seq = self.chapter_load_seq.wrapping_add(1);
        let seq = self.chapter_load_seq;
        self.chapter_load_seq_atomic
            .store(seq, std::sync::atomic::Ordering::Relaxed);
        self.loading = true;
        self.load_error = None;
        self.pages.clear();
        self.strip_slots.clear();
        self.strip_total_height = 0.0;
        self.strip_scroll_y = 0.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.show_paged_end_card = false;
        self.smooth_scroll_vel = 0.0;
        self.history_dirty = false;
        self.remote_progress_dirty = false;
        self.last_window_key = None;
        self.cached_spreads.clear();
        self.cached_spreads_key = None;
        self.pipeline.reset_chapter(0, window);
        cx.notify();

        let core = self.core.clone();
        let provider_type = self.session.provider_type.clone();
        let chapter_id = chapter.id.clone();
        let entry_id = self.session.entry.as_ref().map(|e| e.id);
        let explicit_initial = self.session.initial_page.take();
        let ch_is_read = chapter.is_read;
        let ch_last_page = chapter.last_page_read.max(0) as usize;

        // Next chapters to warm into `./data/cache/` disk cache (never decoded to GPU).
        // Respect explicit 0 setting so Tailscale links aren't burdened when disabled.
        let preload_chapters = self.settings.auto_preload_next_chapters as usize;
        let mut next_ch_ids = Vec::new();
        for offset in 1..=preload_chapters {
            if let Some(idx) = self.session.chapter_index.checked_sub(offset) {
                if let Some(next_ch) = self.session.chapters.get(idx) {
                    next_ch_ids.push((offset, next_ch.id.clone()));
                }
            }
        }
        let warm_provider = self.session.provider_type.clone();
        let is_bench = self.reader_bench.is_some();
        let seq_atomic = self.chapter_load_seq_atomic.clone();

        let task = self.rt.spawn(async move {
            let pages = core
                .fetch_chapter_pages(provider_type, chapter_id.clone(), entry_id)
                .await?;
            let resume_page = if let Some(p) = explicit_initial {
                p
            } else if let Some(eid) = entry_id {
                match core.get_chapter_resume_page(eid, chapter_id.clone()) {
                    Ok(Some(saved)) => saved.max(0) as usize,
                    _ => {
                        if ch_is_read {
                            0
                        } else {
                            ch_last_page
                        }
                    }
                }
            } else if ch_is_read {
                0
            } else {
                ch_last_page
            };

            // Pre-warm next chapters into disk cache in background after giving the current
            // chapter's first pages priority over Tailscale bandwidth; cancel on chapter switch.
            if !is_bench && !next_ch_ids.is_empty() && warm_provider != "local" {
                let warm_core = core.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    for (offset, next_id) in next_ch_ids {
                        if seq_atomic.load(std::sync::atomic::Ordering::Relaxed) != seq {
                            return;
                        }
                        if let Ok(next_pages) = warm_core
                            .fetch_chapter_pages(warm_provider.clone(), next_id, entry_id)
                            .await
                        {
                            let limit = if offset == 1 { 4 } else { 2 };
                            for src in next_pages.into_iter().take(limit) {
                                if seq_atomic.load(std::sync::atomic::Ordering::Relaxed) != seq {
                                    return;
                                }
                                let _ = warm_core.media.resolve_path(&src).await;
                            }
                        }
                    }
                });
            }

            Ok::<_, anyhow::Error>((pages, resume_page))
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                if view.chapter_load_seq != seq {
                    return;
                }
                view.loading = false;
                match res {
                    Ok((pages, resume_idx)) => {
                        let clamped = if pages.is_empty() {
                            0
                        } else {
                            resume_idx.min(pages.len() - 1)
                        };
                        view.pipeline.reset_chapter(pages.len(), window);
                        view.pages = pages;
                        view.current_page = clamped;
                        view.last_counted_page = clamped;
                        view.pending_initial_anchor = (clamped > 0).then_some(clamped);
                        view.last_strip_layout_w = 0.0;
                        let vw = f32::from(window.viewport_size().width).max(320.0);
                        view.refresh_strip_layout(vw);
                        if clamped > 0 {
                            if let Some(slot) = view.strip_slots.get(clamped) {
                                view.strip_scroll_y = slot.top;
                            }
                        }
                        view.on_page_changed(window, cx);
                        view.update_discord_rpc();
                        if view.reader_bench.is_some() {
                            view.kick_animation_frame(window, cx);
                        }
                    }
                    Err(e) => {
                        view.load_error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn refresh_strip_layout(&mut self, vw: f32) {
        let strip_px =
            (vw * f32::from(self.strip_width_pct) / 100.0 * self.strip_zoom).clamp(240.0, vw * 3.5);
        let unchanged = (self.last_strip_layout_w - strip_px).abs() < 0.5
            && self.last_strip_width_pct == self.strip_width_pct
            && self.last_page_gap_px == self.page_gap_px
            && (self.last_strip_zoom - self.strip_zoom).abs() < 0.001
            && self.strip_slots.len() == self.pages.len();
        if unchanged {
            return;
        }
        let (slots, total_h) = compute_strip_layout(
            self.pages.len(),
            self.pipeline.known_dims(),
            strip_px,
            f32::from(self.page_gap_px),
        );
        self.strip_slots = slots;
        self.strip_total_height = total_h;
        self.last_strip_layout_w = strip_px;
        self.last_strip_width_pct = self.strip_width_pct;
        self.last_page_gap_px = self.page_gap_px;
        self.last_strip_zoom = self.strip_zoom;
    }

    fn handle_page_decoded(
        &mut self,
        ev: page_pipeline::PageLoadEvent,
        window: &mut Window,
    ) -> bool {
        let vw = f32::from(window.viewport_size().width).max(320.0);
        let vh = f32::from(window.viewport_size().height).max(240.0);
        let visible = if self.mode.is_long_strip() {
            self.refresh_strip_layout(vw);
            state::visible_strip_range(&self.strip_slots, self.strip_scroll_y, vh, 600.0)
        } else {
            Some(self.current_page..=self.current_page.saturating_add(1))
        };

        let old_slot_height = self.strip_slots.get(ev.page_idx).map(|s| s.height);
        let (changed, dims_change) = self.pipeline.apply_event(ev, visible, self.current_page);

        // Drain deferred GPU evictions immediately when not actively scrolling (or gently cap backlog).
        let is_scrolling = self.smooth_scroll_vel.abs() > 15.0
            || self.auto_scroll_active
            || self.reader_bench.is_some();
        if !is_scrolling {
            self.pipeline.flush_pending_drops(window, usize::MAX);
        } else if self.pipeline.pending_drop_count() > 12 {
            self.pipeline.flush_pending_drops(window, 1);
        }

        if let Some((idx, _prev_dims, _new_dims)) = dims_change {
            self.dims_rev = self.dims_rev.wrapping_add(1);
            // Force strip layout recomputation and keep current reading viewport pixel-locked.
            self.last_strip_layout_w = 0.0;
            self.refresh_strip_layout(vw);
            if self.mode.is_long_strip() {
                if let Some(target) = self.pending_initial_anchor {
                    if let Some(slot) = self.strip_slots.get(target) {
                        self.strip_scroll_y = slot.top;
                    }
                    if idx == target {
                        self.pending_initial_anchor = None;
                    }
                } else if let (Some(old_h), Some(new_slot)) =
                    (old_slot_height, self.strip_slots.get(idx))
                {
                    if idx < self.current_page {
                        let delta = new_slot.height - old_h;
                        if delta.abs() > 0.5 {
                            self.strip_scroll_y = (self.strip_scroll_y + delta).max(0.0);
                        }
                    }
                }
            }
        }
        changed
    }

    pub(super) fn cached_spreads(&mut self) -> &[Vec<usize>] {
        let key = (
            self.pages.len(),
            self.mode,
            self.cover_offset,
            self.dims_rev,
        );
        if self.cached_spreads_key != Some(key) {
            self.cached_spreads = state::build_spreads(
                self.pages.len(),
                self.mode,
                self.cover_offset,
                self.pipeline.known_dims(),
            );
            self.cached_spreads_key = Some(key);
        }
        &self.cached_spreads
    }

    pub(super) fn schedule_page_window(
        &mut self,
        visible_range: Option<RangeInclusive<usize>>,
        window: &mut Window,
    ) {
        if self.pages.is_empty() {
            return;
        }
        let bounds = visible_range.as_ref().map(|r| (*r.start(), *r.end()));
        let key = (self.current_page, bounds, self.pipeline.generation());
        if self.last_window_key == Some(key) {
            if self.smooth_scroll_vel.abs() <= 15.0
                && !self.auto_scroll_active
                && self.reader_bench.is_none()
                && self.pipeline.pending_drop_count() > 0
            {
                self.pipeline.flush_pending_drops(window, usize::MAX);
            }
            return;
        }
        self.last_window_key = Some(key);

        let filter = self.current_filter_config();
        let entry_id = self.session.entry.as_ref().map(|e| e.id);
        let chapter_id = self.session.current_chapter().map(|c| c.id.as_str());
        let preload = usize::from(self.settings.reader_preload_pages.clamp(2, 8));
        self.pipeline.ensure_window(
            self.current_page,
            visible_range,
            &self.pages,
            preload,
            &filter,
            entry_id,
            chapter_id,
            &self.core,
            &self.rt,
        );
        let is_scrolling = self.smooth_scroll_vel.abs() > 15.0
            || self.auto_scroll_active
            || self.reader_bench.is_some();
        if !is_scrolling {
            self.pipeline.flush_pending_drops(window, usize::MAX);
        } else if self.pipeline.pending_drop_count() > 12 {
            self.pipeline.flush_pending_drops(window, 1);
        }
    }

    pub(super) fn retry_page(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.pipeline.retry_page(idx);
        self.last_window_key = None;
        self.schedule_page_window(Some(idx..=idx), window);
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // Navigation, Scrolling, Zoom, Pan & 240 Hz Animation Loop
    // -------------------------------------------------------------------------

    pub(super) fn on_canvas_wheel(
        &mut self,
        ev: &ScrollEvent,
        _vw: f32,
        vh: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bump_activity();
        let delta = ev.delta.pixel_delta(px(48.0));
        let dy = f32::from(delta.y);
        let dx = f32::from(delta.x);

        // Ctrl+Wheel zooms in both Long-Strip and Single/Spread modes.
        if ev.modifiers.control || ev.modifiers.platform {
            let factor = if dy > 0.0 { 1.12 } else { 1.0 / 1.12 };
            if self.mode.is_long_strip() {
                self.strip_zoom = (self.strip_zoom * factor).clamp(0.5, 3.0);
                if (self.strip_zoom - 1.0).abs() < 0.04 {
                    self.strip_zoom = 1.0;
                    self.pan_x = 0.0;
                }
            } else {
                self.paged_zoom = (self.paged_zoom * factor).clamp(0.5, 4.0);
                if (self.paged_zoom - 1.0).abs() < 0.04 {
                    self.paged_zoom = 1.0;
                    self.pan_x = 0.0;
                    self.pan_y = 0.0;
                }
            }
            cx.notify();
            return;
        }

        if self.mode.is_long_strip() {
            self.pending_initial_anchor = None;
            if self.settings.smooth_scroll_enabled && !ev.delta.precise() {
                // Smooth 240 Hz velocity burst for discrete mouse-wheel clicks.
                self.smooth_scroll_vel =
                    (self.smooth_scroll_vel - dy * 10.5).clamp(-6500.0, 6500.0);
                self.kick_animation_frame(window, cx);
            } else {
                self.scroll_strip_by(-dy, vh, window, cx);
            }
            return;
        }

        // Paged modes: pan when zoomed, otherwise step page.
        if self.paged_zoom > 1.02 {
            self.pan_x = (self.pan_x + dx).clamp(-1600.0, 1600.0);
            self.pan_y = (self.pan_y + dy).clamp(-1600.0, 1600.0);
            cx.notify();
            return;
        }

        let now = Instant::now();
        if self
            .last_paged_wheel
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(90))
        {
            return;
        }
        if dy < -4.0 {
            self.last_paged_wheel = Some(now);
            self.next_page_step(window, cx);
        } else if dy > 4.0 {
            self.last_paged_wheel = Some(now);
            self.prev_page_step(window, cx);
        }
    }

    pub(super) fn on_canvas_mouse_down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        self.bump_activity();
        self.drag = Some(DragState {
            origin: ev.position,
            start_pan_x: self.pan_x,
            start_pan_y: self.pan_y,
            start_scroll_y: self.strip_scroll_y,
            moved: false,
        });
        cx.stop_propagation();
    }

    pub(super) fn on_canvas_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        _vw: f32,
        vh: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_activity = Instant::now();

        // Update edge-hover HUD visibility ONLY on state transitions (zero idle redraws).
        let y = f32::from(ev.position.y);
        let in_edge = y <= 72.0 || y >= (vh - 84.0);
        if in_edge != self.edge_hover && self.reader_bench.is_none() {
            self.edge_hover = in_edge;
            cx.notify();
        }

        if ev.pressed_button == Some(MouseButton::Left) {
            if let Some(drag) = self.drag.as_mut() {
                let dx = f32::from(ev.position.x - drag.origin.x);
                let dy = f32::from(ev.position.y - drag.origin.y);
                if dx.abs() > 5.0 || dy.abs() > 5.0 {
                    drag.moved = true;
                }
                if drag.moved {
                    if self.mode.is_long_strip() {
                        let max_scroll = (self.strip_total_height + END_CARD_HEIGHT - vh).max(0.0);
                        self.strip_scroll_y = (drag.start_scroll_y - dy).clamp(0.0, max_scroll);
                        if self.strip_zoom > 1.01 {
                            self.pan_x = (drag.start_pan_x + dx).clamp(-1600.0, 1600.0);
                        }
                        self.sync_page_from_strip_scroll(vh, window, cx);
                    } else if self.paged_zoom > 1.01 || self.zoom_mode == ZoomMode::Original {
                        self.pan_x = (drag.start_pan_x + dx).clamp(-1600.0, 1600.0);
                        self.pan_y = (drag.start_pan_y + dy).clamp(-1600.0, 1600.0);
                        cx.notify();
                    }
                }
            }
        }
    }

    pub(super) fn on_canvas_mouse_up(
        &mut self,
        ev: &MouseUpEvent,
        vw: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_moved = self.drag.take().is_some_and(|d| d.moved);
        if was_moved {
            return;
        }
        // Clicking canvas dismisses open popovers/drawers first.
        if self.show_chapter_picker || self.show_settings || self.show_bookmarks {
            self.show_chapter_picker = false;
            self.show_settings = false;
            self.show_bookmarks = false;
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }

        if self.mode.is_long_strip() {
            self.hud_pinned = !self.hud_pinned;
            cx.notify();
            return;
        }

        // 3-zone click navigation for Single/Spread modes.
        let x_ratio = (f32::from(ev.position.x) / vw.max(1.0)).clamp(0.0, 1.0);
        if x_ratio < 0.28 {
            if self.mode.is_rtl() {
                self.next_page_step(window, cx);
            } else {
                self.prev_page_step(window, cx);
            }
        } else if x_ratio > 0.72 {
            if self.mode.is_rtl() {
                self.prev_page_step(window, cx);
            } else {
                self.next_page_step(window, cx);
            }
        } else {
            self.hud_pinned = !self.hud_pinned;
            cx.notify();
        }
    }

    fn scroll_strip_by(
        &mut self,
        delta_y: f32,
        vh: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let max_scroll = (self.strip_total_height + END_CARD_HEIGHT - vh).max(0.0);
        let next = (self.strip_scroll_y + delta_y).clamp(0.0, max_scroll);
        if (next - self.strip_scroll_y).abs() < 0.1 {
            return;
        }
        self.strip_scroll_y = next;
        self.sync_page_from_strip_scroll(vh, window, cx);
    }

    fn sync_page_from_strip_scroll(
        &mut self,
        vh: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.strip_slots.is_empty() {
            let probe_y = self.strip_scroll_y + vh * 0.35;
            let idx = find_strip_page_at_y(&self.strip_slots, probe_y);
            if idx != self.current_page {
                self.current_page = idx;
                self.on_page_changed(window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn jump_to_page(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.pages.is_empty() {
            return;
        }
        let target = idx.min(self.pages.len() - 1);
        self.pending_initial_anchor = None;
        self.show_paged_end_card = false;
        self.current_page = target;
        if self.mode.is_long_strip() {
            let vw = f32::from(window.viewport_size().width).max(320.0);
            self.refresh_strip_layout(vw);
            if let Some(slot) = self.strip_slots.get(target) {
                self.strip_scroll_y = slot.top;
            }
        } else {
            self.pan_x = 0.0;
            self.pan_y = 0.0;
        }
        self.on_page_changed(window, cx);
        cx.notify();
    }

    pub(super) fn jump_from_scrubber(
        &mut self,
        mouse_x: Pixels,
        vw: f32,
        track_w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pages.is_empty() {
            return;
        }
        // Bottom bar centers the scrubber track horizontally.
        let track_left = (vw - track_w) * 0.5;
        let ratio = ((f32::from(mouse_x) - track_left) / track_w.max(1.0)).clamp(0.0, 1.0);
        let target = ((self.pages.len() - 1) as f32 * ratio).round() as usize;
        if target != self.current_page {
            self.jump_to_page(target, window, cx);
        }
    }

    pub(super) fn next_page_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bump_activity();
        if self.pages.is_empty() {
            return;
        }
        if self.mode.is_long_strip() {
            let vh = f32::from(window.viewport_size().height).max(240.0);
            self.scroll_strip_by(vh * 0.85, vh, window, cx);
            return;
        }
        let spreads = build_spreads(
            self.pages.len(),
            self.mode,
            self.cover_offset,
            self.pipeline.known_dims(),
        );
        let cur_sp = spread_index_for_page(&spreads, self.current_page);
        if cur_sp + 1 < spreads.len() {
            let next_page = spreads[cur_sp + 1][0];
            self.jump_to_page(next_page, window, cx);
        } else {
            self.show_paged_end_card = true;
            cx.notify();
        }
    }

    pub(super) fn prev_page_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bump_activity();
        if self.pages.is_empty() {
            return;
        }
        if self.show_paged_end_card {
            self.show_paged_end_card = false;
            cx.notify();
            return;
        }
        if self.mode.is_long_strip() {
            let vh = f32::from(window.viewport_size().height).max(240.0);
            self.scroll_strip_by(-vh * 0.85, vh, window, cx);
            return;
        }
        let spreads = build_spreads(
            self.pages.len(),
            self.mode,
            self.cover_offset,
            self.pipeline.known_dims(),
        );
        let cur_sp = spread_index_for_page(&spreads, self.current_page);
        if cur_sp > 0 {
            let prev_page = spreads[cur_sp - 1][0];
            self.jump_to_page(prev_page, window, cx);
        }
    }

    pub(super) fn go_next_chapter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(next_idx) = self.session.chapter_index.checked_sub(1) {
            self.switch_to_chapter(next_idx, None, window, cx);
        }
    }

    pub(super) fn go_prev_chapter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next_idx = self.session.chapter_index + 1;
        if next_idx < self.session.chapters.len() {
            self.switch_to_chapter(next_idx, None, window, cx);
        }
    }

    pub(super) fn switch_to_chapter(
        &mut self,
        chapter_index: usize,
        initial_page: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if chapter_index >= self.session.chapters.len() {
            return;
        }
        self.flush_history_progress(false, true);
        self.auto_scroll_active = false;
        self.session.chapter_index = chapter_index;
        self.session.initial_page = initial_page;
        self.load_current_chapter(window, cx);
    }

    pub(super) fn toggle_auto_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.mode.is_long_strip() {
            return;
        }
        self.auto_scroll_active = !self.auto_scroll_active;
        self.last_anim_tick = None;
        if self.auto_scroll_active {
            self.kick_animation_frame(window, cx);
        }
        cx.notify();
    }

    pub(super) fn adjust_auto_scroll(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.auto_scroll_speed =
            ((self.auto_scroll_speed + delta).clamp(0.5, 5.0) * 10.0).round() / 10.0;
        cx.notify();
    }

    fn needs_animation_frame(&self) -> bool {
        self.reader_bench.is_some()
            || (self.auto_scroll_active && self.mode.is_long_strip())
            || self.smooth_scroll_vel.abs() > 15.0
    }

    fn kick_animation_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.anim_frame_pending || !self.needs_animation_frame() {
            return;
        }
        if self.last_anim_tick.is_none() {
            self.last_anim_tick = Some(Instant::now());
        }
        self.anim_frame_pending = true;
        let entity = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            let _ = entity.update(cx, |view, cx| {
                view.anim_frame_pending = false;
                view.step_animation_frame(window, cx);
            });
        });
    }

    fn step_animation_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let vh = f32::from(window.viewport_size().height).max(240.0);
        let vw = f32::from(window.viewport_size().width).max(320.0);

        // Automated 4K Long-Strip Reader Benchmark driver (`--bench-reader`).
        if let Some(mut bench) = self.reader_bench.take() {
            if self.loading || self.pages.is_empty() {
                self.reader_bench = Some(bench);
                self.kick_animation_frame(window, cx);
                return;
            }
            self.refresh_strip_layout(vw);
            let max_y = (self.strip_total_height - vh).max(1.0);
            let dt = bench.step_dt(now);
            let next_y = bench.advance_scroll(dt, max_y);
            self.strip_scroll_y = next_y;
            self.sync_page_from_strip_scroll(vh, window, cx);
            let done = bench.record_reader_and_maybe_report(
                now,
                window,
                self.mode.as_str(),
                self.pages.len(),
                self.pipeline.resident_count(),
                self.bench_filter_tag,
            );
            if done {
                if bench.exit {
                    self.close_reader(window, cx);
                    return;
                }
            } else {
                self.reader_bench = Some(bench);
                self.kick_animation_frame(window, cx);
            }
            return;
        }

        let dt = self
            .last_anim_tick
            .replace(now)
            .map(|prev| now.duration_since(prev).as_secs_f32())
            .unwrap_or(1.0 / 120.0)
            .clamp(0.0005, 0.05);

        let mut moved = false;
        if self.mode.is_long_strip() {
            let max_scroll = (self.strip_total_height + END_CARD_HEIGHT - vh).max(0.0);
            if self.auto_scroll_active {
                let speed = AUTO_SCROLL_BASE_PX_PER_SEC * self.auto_scroll_speed;
                let next = (self.strip_scroll_y + speed * dt).min(max_scroll);
                if (next - self.strip_scroll_y).abs() > 0.05 {
                    self.strip_scroll_y = next;
                    moved = true;
                } else {
                    // Reached bottom of chapter — pause automatically so idle GPU drops to 0%.
                    self.auto_scroll_active = false;
                }
            }
            if self.smooth_scroll_vel.abs() > 15.0 {
                let next =
                    (self.strip_scroll_y + self.smooth_scroll_vel * dt).clamp(0.0, max_scroll);
                self.strip_scroll_y = next;
                if (next <= 0.0 && self.smooth_scroll_vel < 0.0)
                    || (next >= max_scroll && self.smooth_scroll_vel > 0.0)
                {
                    self.smooth_scroll_vel = 0.0;
                } else {
                    self.smooth_scroll_vel *= (-14.0 * dt).exp();
                    if self.smooth_scroll_vel.abs() <= 15.0 {
                        self.smooth_scroll_vel = 0.0;
                    }
                }
                moved = true;
            }
            if moved {
                self.sync_page_from_strip_scroll(vh, window, cx);
            }
        } else {
            self.smooth_scroll_vel = 0.0;
            self.auto_scroll_active = false;
        }

        if self.needs_animation_frame() {
            self.kick_animation_frame(window, cx);
        } else {
            self.last_anim_tick = None;
            // Scroll just settled — safely reclaim any deferred GPU evictions while idle.
            self.pipeline.flush_pending_drops(window, usize::MAX);
        }
    }

    // -------------------------------------------------------------------------
    // Modes, Visual Filters, Upscaler, Bookmarks & Clips
    // -------------------------------------------------------------------------

    pub(super) fn set_mode(
        &mut self,
        mode: ReaderMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.auto_scroll_active = false;
        self.smooth_scroll_vel = 0.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.show_paged_end_card = false;
        if mode.is_long_strip() {
            let vw = f32::from(window.viewport_size().width).max(320.0);
            self.last_strip_layout_w = 0.0;
            self.refresh_strip_layout(vw);
            if let Some(slot) = self.strip_slots.get(self.current_page) {
                self.strip_scroll_y = slot.top;
            }
        }
        cx.notify();
    }

    pub(super) fn set_zoom_mode(&mut self, zoom: ZoomMode, cx: &mut Context<Self>) {
        self.zoom_mode = zoom;
        self.paged_zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        cx.notify();
    }

    pub(super) fn reset_zoom_pan(&mut self, cx: &mut Context<Self>) {
        self.strip_zoom = 1.0;
        self.paged_zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        cx.notify();
    }

    pub(super) fn toggle_cover_offset(&mut self, cx: &mut Context<Self>) {
        self.cover_offset = !self.cover_offset;
        self.settings.reader_cover_offset = self.cover_offset;
        cx.notify();
    }

    pub(super) fn toggle_bookmarks_drawer(&mut self, cx: &mut Context<Self>) {
        self.show_bookmarks = !self.show_bookmarks;
        if self.show_bookmarks {
            self.show_settings = false;
            self.show_chapter_picker = false;
        }
        cx.notify();
    }

    pub(super) fn toggle_settings_drawer(&mut self, cx: &mut Context<Self>) {
        self.show_settings = !self.show_settings;
        if self.show_settings {
            self.show_bookmarks = false;
            self.show_chapter_picker = false;
        }
        cx.notify();
    }

    pub(super) fn invalidate_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pipeline.invalidate_for_filter_change(window);
        cx.notify();
    }

    pub(super) fn reset_visual_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.reader_brightness = 100;
        self.settings.reader_contrast = 100;
        self.settings.reader_warmth = 0;
        self.settings.reader_white_dim_enabled = false;
        self.settings.reader_white_dim_strength = 24;
        self.settings.reader_crop_margin_pct = 0;
        self.settings.experimental_auto_trim_margins = false;
        self.invalidate_filters(window, cx);
    }

    pub(super) fn apply_reader_preset(
        &mut self,
        preset_id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preset) = READER_PRESETS.iter().find(|p| p.id == preset_id) else {
            return;
        };
        (preset.apply)(&mut self.settings);
        self.mode = ReaderMode::from_str(&self.settings.reader_default_mode);
        self.zoom_mode = ZoomMode::from_str(&self.settings.reader_default_zoom);
        self.strip_width_pct = self.settings.reader_strip_width_pct.clamp(30, 100);
        self.page_gap_px = self.settings.reader_page_gap_px.min(32);
        self.backdrop = self.settings.reader_backdrop.clone();
        self.cover_offset = self.settings.reader_cover_offset;
        self.invalidate_filters(window, cx);
        window.push_notification(format!("Applied {}", preset.name), cx);
    }

    pub(super) fn cycle_upscale_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.upscale_mode.as_str() {
            "off" => "crisp",
            "crisp" => "ai",
            _ => "off",
        };
        self.set_upscale_mode(next, window, cx);
    }

    pub(super) fn set_upscale_mode(
        &mut self,
        mode: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.upscale_mode == mode {
            return;
        }
        self.upscale_mode = mode.to_owned();
        self.compare_original = false;
        self.invalidate_filters(window, cx);

        if let Some(entry_id) = self.session.entry.as_ref().map(|e| e.id) {
            let core = self.core.clone();
            let m = self.upscale_mode.clone();
            self.rt.spawn_blocking(move || {
                let _ = core.set_entry_upscale_mode(entry_id, m);
            });
        }
        let msg = match mode {
            "crisp" => "Crisp sharpening enabled · Hold U to compare",
            "ai" => {
                if self.upscaler_status.as_ref().is_some_and(|s| s.installed) {
                    "Real-CUGAN AI 2× enabled · Hold U to compare"
                } else {
                    "AI 2× selected (using Crisp until Real-CUGAN is installed)"
                }
            }
            _ => "Upscaler disabled for this manga",
        };
        window.push_notification(msg, cx);
    }

    pub(super) fn install_ai_upscaler(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.upscaler_installing {
            return;
        }
        self.upscaler_installing = true;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.install_ai_upscaler().await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.upscaler_installing = false;
                v.upscaler_progress = None;
                match res {
                    Ok(st) => {
                        v.upscaler_status = Some(st);
                        v.invalidate_filters(window, cx);
                        window.push_notification("Real-CUGAN AI 2× installed!", cx);
                    }
                    Err(e) => window.push_notification(format!("AI install failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_entry_reader_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry_id) = self.session.entry.as_ref().map(|e| e.id) else {
            return;
        };
        let core = self.core.clone();
        let mode_str = self.mode.as_str().to_owned();
        let label = self.mode.label();
        let task = self
            .rt
            .spawn_blocking(move || core.set_entry_reader_mode(entry_id, Some(mode_str)));
        cx.spawn_in(window, async move |_, cx| {
            let msg = match task.await.map_err(anyhow::Error::from).and_then(|r| r) {
                Ok(_) => format!("Pinned {label} for this manga."),
                Err(e) => format!("Could not save mode: {e}"),
            };
            let _ = cx.update(|w, cx| w.push_notification(msg, cx));
        })
        .detach();
    }

    pub(super) fn save_settings_as_defaults(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.settings.clone();
        next.reader_default_mode = self.mode.as_str().to_owned();
        next.reader_default_zoom = self.zoom_mode.as_str().to_owned();
        next.reader_strip_width_pct = self.strip_width_pct;
        next.reader_page_gap_px = self.page_gap_px;
        next.reader_backdrop = self.backdrop.clone();
        next.reader_cover_offset = self.cover_offset;
        self.settings = next.clone();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.update_settings(next).await });
        cx.spawn_in(window, async move |_, cx| {
            let msg = match task.await.map_err(anyhow::Error::from).and_then(|r| r) {
                Ok(_) => "Saved current reader settings as global defaults.".to_owned(),
                Err(e) => format!("Could not save defaults: {e}"),
            };
            let _ = cx.update(|w, cx| w.push_notification(msg, cx));
        })
        .detach();
    }

    pub(super) fn save_current_bookmark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chapter) = self.session.current_chapter().cloned() else {
            return;
        };
        let note = self.bookmark_note_input.read(cx).value().to_string();
        let core = self.core.clone();
        let entry_id = self.session.entry.as_ref().map(|e| e.id);
        let manga_title = self.session.title.clone();
        let cover_url = self
            .session
            .entry
            .as_ref()
            .and_then(|e| e.cover_url.clone());
        let provider_type = self.session.provider_type.clone();
        let source_id = self.session.source_id.clone();
        let source_name = self.session.source_name.clone();
        let manga_id = self.session.manga_id.clone();
        let page_index = self.current_page as i32;
        let total_pages = self.pages.len() as i32;

        let task = self.rt.spawn_blocking(move || {
            core.upsert_page_bookmark(
                entry_id,
                manga_title,
                cover_url,
                provider_type,
                source_id,
                source_name,
                manga_id,
                chapter.id,
                chapter.raw_name,
                chapter.chapter_number,
                page_index,
                total_pages,
                note,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(bm) => {
                        v.bookmarks.retain(|b| b.id != bm.id);
                        v.bookmarks.insert(0, bm);
                        v.bookmark_note_input
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        window.push_notification(
                            format!("Bookmarked Page {}", v.current_page + 1),
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(format!("Bookmark failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn delete_bookmark(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.delete_page_bookmark(id));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update_in(cx, |v, window, cx| {
                    v.bookmarks.retain(|b| b.id != id);
                    window.push_notification("Deleted bookmark.", cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn jump_to_bookmark(
        &mut self,
        chapter_id: &str,
        page_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_bookmarks = false;
        if self
            .session
            .current_chapter()
            .is_some_and(|c| c.id == chapter_id)
        {
            self.jump_to_page(page_index, window, cx);
            return;
        }
        if let Some(ch_idx) = self
            .session
            .chapters
            .iter()
            .position(|c| c.id == chapter_id)
        {
            self.switch_to_chapter(ch_idx, Some(page_index), window, cx);
        }
    }

    pub(super) fn save_current_page_clip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving_clip {
            return;
        }
        let Some(source) = self.pages.get(self.current_page).cloned() else {
            return;
        };
        self.saving_clip = true;
        cx.notify();

        let core = self.core.clone();
        let filter = self.current_filter_config();
        let manga_title = self.session.title.clone();
        let ch_label = self
            .session
            .current_chapter()
            .map(format_chapter_label)
            .unwrap_or_else(|| "chapter".into());
        let page_num = self.current_page + 1;

        let task = self.rt.spawn(async move {
            let png = encode_page_clip_png(&core, source, filter).await?;
            tokio::task::spawn_blocking(move || {
                core.save_reader_clip(manga_title, ch_label, page_num, png, Some("png".into()))
            })
            .await?
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.saving_clip = false;
                match res {
                    Ok(saved) => window.push_notification(
                        format!(
                            "Saved clip to ./data/clips/ ({} KB)",
                            (saved.size_bytes / 1024).max(1)
                        ),
                        cx,
                    ),
                    Err(e) => window.push_notification(format!("Save clip failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_finish_rating(
        &mut self,
        score: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry_id) = self.session.entry.as_ref().map(|e| e.id) else {
            return;
        };
        self.finish_rating = score;
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.update_entry_metadata(entry_id, None, Some(f64::from(score)))
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(_) => {
                        v.finish_rating_saved = true;
                        window.push_notification(format!("Saved rating {score}/10."), cx);
                    }
                    Err(e) => window.push_notification(format!("Rating failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -------------------------------------------------------------------------
    // Progress History, Auto-Tracking Sync, Heartbeat & Discord Rich Presence
    // -------------------------------------------------------------------------

    fn on_page_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bump_activity();
        if self.current_page != self.last_counted_page {
            self.last_counted_page = self.current_page;
            self.pages_turned += 1;
        }

        if self.reader_bench.is_some() {
            return;
        }

        self.history_dirty = true;
        self.remote_progress_dirty = true;
        let is_last = !self.pages.is_empty() && self.current_page + 1 >= self.pages.len();
        if is_last || self.last_history_flush.elapsed() >= Duration::from_secs(2) {
            self.flush_history_progress(is_last, is_last);
        }

        self.maybe_trigger_auto_sync(window, cx);
        self.update_discord_rpc();
    }

    fn flush_history_progress(&mut self, force_completed: bool, force_remote: bool) {
        if self.reader_bench.is_some() || self.settings.incognito_mode || self.pages.is_empty() {
            return;
        }
        let Some(entry_id) = self.session.entry.as_ref().map(|e| e.id) else {
            return;
        };
        let Some(chapter) = self.session.current_chapter().cloned() else {
            return;
        };

        let total_pages = self.pages.len() as i32;
        let page_index = self.current_page as i32;
        let completed = force_completed
            || (total_pages > 0 && page_index >= total_pages - 1)
            || should_trigger_sync(
                self.current_page,
                self.pages.len(),
                self.settings.sync_trigger_percent,
            );
        let needs_local = (self.history_dirty || force_completed)
            && !self.last_recorded_page.as_ref().is_some_and(|(cid, pg)| {
                cid == &chapter.id && *pg == self.current_page && !force_completed
            });
        // Debounce remote Suwayomi `updateChapter` GraphQL mutations to once every 12s while
        // actively reading, flushing immediately on completion, chapter switch, or close —
        // but never writing if no page change occurred since the last remote sync.
        let sync_remote = force_completed
            || (self.remote_progress_dirty
                && (completed
                    || force_remote
                    || self.last_remote_progress_flush.elapsed() >= Duration::from_secs(12)));
        if !needs_local && !sync_remote {
            return;
        }

        self.history_dirty = false;
        self.last_history_flush = Instant::now();
        self.last_recorded_page = Some((chapter.id.clone(), self.current_page));
        if sync_remote {
            self.remote_progress_dirty = false;
            self.last_remote_progress_flush = Instant::now();
        }
        let last_page_url = match self.pages.get(self.current_page) {
            Some(MediaSource::Remote { url, .. }) => Some(url.clone()),
            _ => None,
        };
        let core = self.core.clone();
        let source_id = self.session.source_id.clone();

        self.rt.spawn(async move {
            let _ = core
                .record_chapter_read_progress_with_remote(
                    entry_id,
                    source_id,
                    chapter.id,
                    chapter.chapter_number,
                    chapter.raw_name,
                    chapter.scanlator,
                    page_index,
                    total_pages,
                    completed,
                    last_page_url,
                    sync_remote,
                )
                .await;
        });
    }

    fn maybe_trigger_auto_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.incognito_mode || self.pages.is_empty() {
            return;
        }
        let Some(entry_id) = self.session.entry.as_ref().map(|e| e.id) else {
            return;
        };
        let Some(chapter) = self.session.current_chapter() else {
            return;
        };
        let Some(ch_num) = chapter.chapter_number else {
            return;
        };
        let target_prog = ch_num.floor() as i32;
        if target_prog <= self.highest_progress {
            return;
        }
        if self.synced_chapters.contains(&chapter.id) {
            return;
        }
        if !should_trigger_sync(
            self.current_page,
            self.pages.len(),
            self.settings.sync_trigger_percent,
        ) {
            return;
        }

        self.synced_chapters.insert(chapter.id.clone());
        self.highest_progress = target_prog;
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.update_entry_progress(entry_id, target_prog, None)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |v, cx| {
                match res {
                    Ok(out) if out.synced_remote => {
                        v.sync_badge = Some(format!("Synced Ch. {target_prog}"));
                    }
                    Ok(out) if out.queued_offline => {
                        v.sync_badge = Some(format!("Queued Ch. {target_prog} (offline)"));
                    }
                    Ok(_) => {
                        v.sync_badge = Some(format!("Saved Ch. {target_prog} locally"));
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn bump_activity(&mut self) {
        self.last_activity = Instant::now();
    }

    fn tick_heartbeat(&mut self) {
        if self.reader_bench.is_some() || self.settings.incognito_mode {
            return;
        }
        if self.last_activity.elapsed() < Duration::from_secs(60) {
            self.active_seconds += 1;
        }
        if self.active_seconds >= 30 {
            self.flush_heartbeat();
        }
    }

    fn flush_heartbeat(&mut self) {
        if self.reader_bench.is_some() || self.settings.incognito_mode {
            self.active_seconds = 0;
            self.pages_turned = 0;
            return;
        }
        let secs = self.active_seconds;
        let pages = self.pages_turned;
        if secs <= 0 && pages <= 0 {
            return;
        }
        self.active_seconds = 0;
        self.pages_turned = 0;
        let core = self.core.clone();
        self.rt.spawn_blocking(move || {
            let _ = core.record_reading_heartbeat(secs, pages);
        });
    }

    fn update_discord_rpc(&mut self) {
        if self.reader_bench.is_some() {
            return;
        }
        if !self.settings.discord_rpc_enabled
            || self.settings.incognito_mode
            || self.session.is_private()
        {
            self.discord.clear();
            return;
        }
        let Some(chapter) = self.session.current_chapter() else {
            return;
        };
        if self
            .last_rpc_sent
            .as_ref()
            .is_some_and(|(cid, pg)| cid == &chapter.id && *pg == self.current_page)
        {
            return;
        }
        self.last_rpc_sent = Some((chapter.id.clone(), self.current_page));

        let client_id = self.settings.discord_client_id.clone();
        if client_id.trim().is_empty() {
            return;
        }
        let ch_lbl = format_chapter_label(chapter);
        let state = if self.pages.is_empty() {
            ch_lbl
        } else {
            format!(
                "{ch_lbl} · Page {} / {}",
                self.current_page + 1,
                self.pages.len()
            )
        };
        let presence = PresenceUpdate {
            details: self.session.title.clone(),
            state,
            large_image: self
                .session
                .entry
                .as_ref()
                .and_then(|e| e.cover_url.clone()),
            large_text: Some("Koosuto".into()),
            start_timestamp: Some(self.session_start_unix),
        };
        let discord = self.discord.clone();
        self.rt.spawn_blocking(move || {
            let _ = discord.set_activity(&client_id, &presence);
        });
    }

    /// Cleanly flushes progress/heartbeat, clears Discord RPC, drops ALL GPU page textures
    /// immediately via `window.drop_image`, and returns control to the shell.
    pub fn close_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.auto_scroll_active = false;
        self.smooth_scroll_vel = 0.0;
        self.flush_history_progress(false, true);
        self.flush_heartbeat();
        self.discord.clear();
        self.chapter_load_seq_atomic
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.pipeline.evict_all(window);
        cx.emit(ReaderAction::Close);
    }

    // -------------------------------------------------------------------------
    // Keyboard Handling (`ReaderKeybinds` + `U` compare + `Ctrl+S` + `Esc`)
    // -------------------------------------------------------------------------

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.bump_activity();
        // Do not hijack keys when typing a bookmark note.
        if self.show_bookmarks && self.bookmark_note_input.focus_handle(cx).is_focused(window) {
            if ev.keystroke.key == "escape" {
                self.show_bookmarks = false;
                self.focus.focus(window, cx);
                cx.notify();
            }
            return;
        }

        let key = ev.keystroke.key.as_str();
        let mods = &ev.keystroke.modifiers;

        if key == "escape" {
            cx.stop_propagation();
            if self.show_paged_end_card {
                self.show_paged_end_card = false;
            } else if self.show_chapter_picker {
                self.show_chapter_picker = false;
            } else if self.show_bookmarks {
                self.show_bookmarks = false;
            } else if self.show_settings {
                self.show_settings = false;
            } else if window.is_fullscreen() {
                window.toggle_fullscreen();
            } else {
                self.close_reader(window, cx);
            }
            cx.notify();
            return;
        }

        if (mods.control || mods.platform) && key.eq_ignore_ascii_case("s") {
            cx.stop_propagation();
            self.save_current_page_clip(window, cx);
            return;
        }

        if key == "enter" && self.show_paged_end_card && self.session.has_next_chapter() {
            cx.stop_propagation();
            self.go_next_chapter(window, cx);
            return;
        }

        // Hold U to flash-compare original vs upscaled.
        if key.eq_ignore_ascii_case("u") && !mods.control && !mods.alt && self.upscale_mode != "off"
        {
            if !self.compare_original {
                self.compare_original = true;
                self.invalidate_filters(window, cx);
            }
            cx.stop_propagation();
            return;
        }

        if mods.control || mods.alt || mods.platform {
            return;
        }

        let kb = self.keybinds.clone();
        if keystroke_matches_bind(key, &kb.toggle_fullscreen) || key == "f11" {
            cx.stop_propagation();
            window.toggle_fullscreen();
        } else if keystroke_matches_bind(key, &kb.toggle_hud) || key == "tab" {
            cx.stop_propagation();
            self.hud_pinned = !self.hud_pinned;
            cx.notify();
        } else if keystroke_matches_bind(key, &kb.next_chapter) {
            cx.stop_propagation();
            self.go_next_chapter(window, cx);
        } else if keystroke_matches_bind(key, &kb.prev_chapter) {
            cx.stop_propagation();
            self.go_prev_chapter(window, cx);
        } else if keystroke_matches_bind(key, &kb.toggle_cover_offset) {
            cx.stop_propagation();
            self.toggle_cover_offset(cx);
        } else if keystroke_matches_bind(key, &kb.toggle_auto_scroll) {
            cx.stop_propagation();
            self.toggle_auto_scroll(window, cx);
        } else if keystroke_matches_bind(key, &kb.auto_scroll_faster) {
            cx.stop_propagation();
            self.adjust_auto_scroll(0.5, cx);
        } else if keystroke_matches_bind(key, &kb.auto_scroll_slower) {
            cx.stop_propagation();
            self.adjust_auto_scroll(-0.5, cx);
        } else if keystroke_matches_bind(key, &kb.bookmark_page) {
            cx.stop_propagation();
            self.toggle_bookmarks_drawer(cx);
        } else if keystroke_matches_bind(key, &kb.next_page)
            || key == "down"
            || key == "pagedown"
            || (key == "space" && !mods.shift)
        {
            cx.stop_propagation();
            if self.mode.is_rtl() && keystroke_matches_bind(key, &kb.next_page) && key == "right" {
                self.prev_page_step(window, cx);
            } else {
                self.next_page_step(window, cx);
            }
        } else if keystroke_matches_bind(key, &kb.prev_page)
            || key == "up"
            || key == "pageup"
            || (key == "space" && mods.shift)
        {
            cx.stop_propagation();
            if self.mode.is_rtl() && keystroke_matches_bind(key, &kb.prev_page) && key == "left" {
                self.next_page_step(window, cx);
            } else {
                self.prev_page_step(window, cx);
            }
        } else if key == "home" {
            cx.stop_propagation();
            self.jump_to_page(0, window, cx);
        } else if key == "end" && !self.pages.is_empty() {
            cx.stop_propagation();
            self.jump_to_page(self.pages.len() - 1, window, cx);
        }
    }

    fn on_key_up(&mut self, ev: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key.eq_ignore_ascii_case("u") && self.compare_original {
            self.compare_original = false;
            self.invalidate_filters(window, cx);
        }
    }
}

impl Render for MangaReaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let canvas = render_reader_canvas(self, viewport, window, cx);
        let hud = render_reader_hud(self, viewport, window, cx);

        div()
            .id("manga-reader-root")
            .relative()
            .size_full()
            .overflow_hidden()
            .key_context("MangaReader")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_key_up(cx.listener(Self::on_key_up))
            .child(canvas)
            .child(hud)
    }
}
