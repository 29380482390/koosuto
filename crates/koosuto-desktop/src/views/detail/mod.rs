pub mod helpers;
pub mod matcher;
mod tabs;

use self::helpers::{next_unread_index, ChapterFilter};
use crate::views::library::state::{pick_entry_title, total_chapter_cap};
use gpui::{
    div, img, prelude::*, px, rgb, Context, Entity, EventEmitter, FontWeight, Hsla, MouseButton,
    ObjectFit, PathPromptOptions, SharedString, UniformListScrollHandle, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::{InputEvent, InputState},
    ActiveTheme, Icon, IconName, Sizable, WindowExt,
};
use koosuto_core::{
    db::AppSettings,
    image_ops::cover_accent,
    matching::{
        matcher::{ChapterFallbackHit, CoverCandidate, SourceMatchCandidate},
        normalize::NormalizedChapter,
    },
    media::MediaSource,
    reading::LibraryRow,
    service::reader::ChapterHistoryState,
    trackers::{
        anilist::AniListMediaDetails,
        secondary::{SecondarySearchHit, SecondaryTrackerAccount, SecondaryTrackerLink},
        SourceBindingInfo,
    },
    KoosutoCore,
};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tokio::runtime::Handle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    Chapters,
    Matcher,
    Trackers,
    Cover,
    Related,
}

#[derive(Debug, Clone)]
pub enum DetailAction {
    Close,
    OpenRetrack(i64),
    OpenReader {
        entry_id: i64,
        chapters: Vec<NormalizedChapter>,
        chapter_index: usize,
    },
}

pub struct MangaDetailModal {
    pub(super) core: Arc<KoosutoCore>,
    pub(super) rt: Handle,
    pub(super) settings: AppSettings,
    pub(super) row: LibraryRow,
    pub(super) cover_path: Option<PathBuf>,
    pub(super) cover_palette: Option<[u8; 3]>,
    pub(super) tab: DetailTab,

    // Chapters
    pub(super) chapters: Vec<NormalizedChapter>,
    pub(super) filtered_chapters: Vec<usize>,
    pub(super) cached_scanlators: Vec<String>,
    pub(super) chapters_rev: u64,
    pub(super) cached_filter_key: Option<(u64, i32, ChapterFilter, Option<String>, String, bool)>,
    pub(super) chapters_loading: bool,
    pub(super) history_map: HashMap<String, ChapterHistoryState>,
    pub(super) chapter_filter: ChapterFilter,
    pub(super) scanlator_filter: Option<String>,
    pub(super) chapter_search: String,
    pub(super) chapter_search_input: Entity<InputState>,
    pub(super) sort_asc: bool,
    pub(super) chapters_scroll: UniformListScrollHandle,

    // Dead-source fallback
    pub(super) fallback_for_chapter: Option<f64>,
    pub(super) fallback_hits: Vec<ChapterFallbackHit>,
    pub(super) fallback_loading: bool,

    // Source matcher
    pub(super) matcher_input: Entity<InputState>,
    pub(super) candidates: Vec<SourceMatchCandidate>,
    pub(super) matcher_searching: bool,

    // AniList metadata & custom lists
    pub(super) media_details: Option<AniListMediaDetails>,
    pub(super) available_custom_lists: Vec<String>,
    pub(super) custom_list_input: Entity<InputState>,

    // Secondary trackers (MAL & MangaUpdates)
    pub(super) sec_accounts: Vec<SecondaryTrackerAccount>,
    pub(super) sec_links: Vec<SecondaryTrackerLink>,
    pub(super) sec_hits: Vec<SecondarySearchHit>,
    pub(super) sec_busy: bool,

    // Cover picker
    pub(super) cover_url_input: Entity<InputState>,
    pub(super) cover_candidates: Vec<CoverCandidate>,
    pub(super) candidate_cover_paths: HashMap<String, PathBuf>,
    pub(super) covers_loading: bool,
}

impl EventEmitter<DetailAction> for MangaDetailModal {}

impl MangaDetailModal {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        settings: AppSettings,
        row: LibraryRow,
        cover_path: Option<PathBuf>,
        initial_tab: Option<DetailTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tab = initial_tab.unwrap_or_else(|| {
            if row.entry.binding.is_some() {
                DetailTab::Chapters
            } else {
                DetailTab::Matcher
            }
        });
        let chapter_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter chapters..."));
        let matcher_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Custom query or paste manga URL (https://...)...")
        });
        let custom_list_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("New custom list name..."));
        let cover_url_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("Paste image URL or local path..."));

        cx.subscribe_in(&chapter_search_input, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.chapter_search = state.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&matcher_input, window, |this, state, ev, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let q = state.read(cx).value().trim().to_owned();
                let arg = (!q.is_empty()).then_some(q);
                this.run_source_search(arg, window, cx);
            }
        })
        .detach();

        let scanlator_filter = row.entry.scanlator_preference.clone();
        let mut modal = Self {
            core,
            rt,
            settings,
            row,
            cover_path,
            cover_palette: None,
            tab,
            chapters: Vec::new(),
            filtered_chapters: Vec::new(),
            cached_scanlators: Vec::new(),
            chapters_rev: 0,
            cached_filter_key: None,
            chapters_loading: false,
            history_map: HashMap::new(),
            chapter_filter: ChapterFilter::All,
            scanlator_filter,
            chapter_search: String::new(),
            chapter_search_input,
            sort_asc: false,
            chapters_scroll: UniformListScrollHandle::new(),
            fallback_for_chapter: None,
            fallback_hits: Vec::new(),
            fallback_loading: false,
            matcher_input,
            candidates: Vec::new(),
            matcher_searching: false,
            media_details: None,
            available_custom_lists: Vec::new(),
            custom_list_input,
            sec_accounts: Vec::new(),
            sec_links: Vec::new(),
            sec_hits: Vec::new(),
            sec_busy: false,
            cover_url_input,
            cover_candidates: Vec::new(),
            candidate_cover_paths: HashMap::new(),
            covers_loading: false,
        };
        modal.bootstrap_loads(window, cx);
        modal
    }

    pub fn refresh_row(
        &mut self,
        row: LibraryRow,
        cover_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.row = row;
        if cover_path.is_some() {
            self.cover_path = cover_path;
        }
        cx.notify();
    }

    fn bootstrap_loads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entry_id = self.row.entry.id;
        let anilist_id = self.row.entry.anilist_id;
        let core = self.core.clone();

        // Load secondary tracker accounts/links + custom lists + AniList metadata off-thread.
        let meta_task = self.rt.spawn(async move {
            let sec_accounts = core.list_secondary_accounts().unwrap_or_default();
            let sec_links = core.get_entry_secondary_links(entry_id).unwrap_or_default();
            let lists = core.get_anilist_custom_lists().await.unwrap_or_default();
            let details = match anilist_id {
                Some(aid) => core.get_anilist_media_details(aid, Some(false)).await.ok(),
                None => None,
            };
            (sec_accounts, sec_links, lists, details)
        });
        cx.spawn(async move |this, cx| {
            if let Ok((accts, links, lists, details)) = meta_task.await {
                let _ = this.update(cx, |m, cx| {
                    m.sec_accounts = accts;
                    m.sec_links = links;
                    m.available_custom_lists = lists;
                    m.media_details = details;
                    cx.notify();
                });
            }
        })
        .detach();

        // Extract optional cover palette tinting off-thread.
        if self.settings.cover_palette_tinting {
            if let Some(path) = self.cover_path.clone() {
                let light = self.settings.theme_override == "light";
                let pal_task = self.rt.spawn_blocking(move || {
                    image::open(&path)
                        .ok()
                        .and_then(|im| cover_accent(&im.to_rgba8(), light))
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Some(rgb)) = pal_task.await {
                        let _ = this.update(cx, |m, cx| {
                            m.cover_palette = Some(rgb);
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }

        if self.row.entry.binding.is_some() {
            self.load_chapters(false, window, cx);
        }
    }

    pub(super) fn load_chapters(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(binding) = self.row.entry.binding.clone() else {
            return;
        };
        self.chapters_loading = true;
        cx.notify();
        let entry_id = self.row.entry.id;
        let known_total = self.row.entry.total_chapters;
        let pref = self.row.entry.scanlator_preference.clone();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            let chapters = core
                .fetch_manga_chapters(
                    binding.manga_id,
                    Some(binding.provider_type),
                    known_total,
                    pref,
                    Some(force),
                )
                .await?;
            let hist = core.get_entry_chapter_history(entry_id).unwrap_or_default();
            Ok::<_, anyhow::Error>((chapters, hist))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| {
                m.chapters_loading = false;
                match res {
                    Ok((chapters, hist)) => {
                        m.chapters = chapters;
                        m.history_map = hist
                            .into_iter()
                            .map(|h| (h.chapter_id.clone(), h))
                            .collect();
                        m.chapters_rev = m.chapters_rev.wrapping_add(1);
                        m.cached_scanlators = helpers::distinct_scanlators(&m.chapters);
                        m.cached_filter_key = None;
                    }
                    Err(e) => window.push_notification(format!("Chapters failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn run_source_search(
        &mut self,
        query: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.matcher_searching {
            return;
        }
        self.matcher_searching = true;
        cx.notify();
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            if let Some(q) = query.as_deref() {
                if q.starts_with("http://") || q.starts_with("https://") {
                    return core.resolve_manga_url(entry_id, q.to_owned()).await;
                }
            }
            core.search_sources_for_entry(entry_id, query).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| {
                m.matcher_searching = false;
                match res {
                    Ok(cands) => m.candidates = cands,
                    Err(e) => window.push_notification(format!("Source search failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn bind_source(
        &mut self,
        binding: SourceBindingInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry_id = self.row.entry.id;
        let source_name = binding.source_name.clone();
        let core = self.core.clone();
        let b_clone = binding.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.bind_manga_source(entry_id, b_clone));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| match res {
                Ok(()) => {
                    m.row.entry.binding = Some(binding);
                    m.fallback_for_chapter = None;
                    m.fallback_hits.clear();
                    m.tab = DetailTab::Chapters;
                    window.push_notification(format!("Bound source to {source_name}."), cx);
                    m.load_chapters(false, window, cx);
                }
                Err(e) => window.push_notification(format!("Bind failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn unbind_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.unbind_manga_source(entry_id));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| match res {
                Ok(()) => {
                    m.row.entry.binding = None;
                    m.chapters.clear();
                    m.filtered_chapters.clear();
                    m.history_map.clear();
                    m.cached_scanlators.clear();
                    m.chapters_rev = m.chapters_rev.wrapping_add(1);
                    m.cached_filter_key = None;
                    window.push_notification("Unbound reading source.", cx);
                    cx.notify();
                }
                Err(e) => window.push_notification(format!("Unbind failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn set_scanlator_preference(
        &mut self,
        pref: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry_id = self.row.entry.id;
        self.row.entry.scanlator_preference = pref.clone();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.set_scanlator_preference(entry_id, pref));
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Err(e)) = task.await {
                let _ =
                    cx.update(|w, cx| w.push_notification(format!("Preference error: {e}"), cx));
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn set_progress(
        &mut self,
        progress: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clamped = progress.max(0);
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.update_entry_progress(entry_id, clamped, None).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| match res {
                Ok(out) => {
                    m.row.entry.progress = out.applied_progress;
                    m.row.entry.status = out.applied_status;
                    window.push_notification(
                        format!("Progress set to Ch. {}.", out.applied_progress),
                        cx,
                    );
                    cx.notify();
                }
                Err(e) => window.push_notification(format!("Progress update failed: {e}"), cx),
            });
        })
        .detach();
    }

    fn set_status(&mut self, status: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.update_entry_metadata(entry_id, Some(status.into()), None)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| match res {
                Ok(out) => {
                    m.row.entry.status = out.applied_status;
                    cx.notify();
                }
                Err(e) => window.push_notification(format!("Status update failed: {e}"), cx),
            });
        })
        .detach();
    }

    fn step_score(&mut self, delta: f64, window: &mut Window, cx: &mut Context<Self>) {
        let next = (self.row.entry.score.unwrap_or(0.0) + delta).clamp(0.0, 10.0);
        let rounded = (next * 2.0).round() / 2.0;
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.update_entry_metadata(entry_id, None, Some(rounded))
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(_)) = task.await {
                let _ = this.update(cx, |m, cx| {
                    m.row.entry.score = Some(rounded);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn toggle_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.row.entry.pinned;
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.set_entry_pinned(entry_id, next));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update(cx, |m, cx| {
                    m.row.entry.pinned = next;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn toggle_private(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.row.entry.private_mode;
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.set_entry_private_mode(entry_id, next));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update(cx, |m, cx| {
                    m.row.entry.private_mode = next;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn cycle_reader_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.row.entry.reader_mode_override.as_deref() {
            None => Some("long-strip".to_owned()),
            Some("long-strip") => Some("single-ltr".to_owned()),
            Some("single-ltr") => Some("single-rtl".to_owned()),
            Some("single-rtl") => Some("spread-ltr".to_owned()),
            Some("spread-ltr") => Some("spread-rtl".to_owned()),
            _ => None,
        };
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let send_next = next.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.set_entry_reader_mode(entry_id, send_next));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update(cx, |m, cx| {
                    m.row.entry.reader_mode_override = next;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn cycle_upscale_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.row.entry.upscale_mode.as_str() {
            "off" => "crisp",
            "crisp" => "ai",
            _ => "off",
        }
        .to_owned();
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.set_entry_upscale_mode(entry_id, next));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(applied)) = task.await {
                let _ = this.update(cx, |m, cx| {
                    m.row.entry.upscale_mode = applied;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn download_chapter(
        &mut self,
        chapter_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.enqueue_chapter_download(chapter_id).await });
        cx.spawn_in(window, async move |_, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = cx.update(|window, cx| match res {
                Ok(()) => window.push_notification("Queued chapter for .cbz download.", cx),
                Err(e) => window.push_notification(format!("Download failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn find_fallback(
        &mut self,
        chapter_num: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fallback_for_chapter = Some(chapter_num);
        self.fallback_loading = true;
        self.fallback_hits.clear();
        cx.notify();
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.find_chapter_fallback(entry_id, chapter_num).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| {
                m.fallback_loading = false;
                match res {
                    Ok(hits) => m.fallback_hits = hits,
                    Err(e) => window.push_notification(format!("Fallback search failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_custom_list(
        &mut self,
        list_name: String,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut lists = self.row.entry.custom_lists.clone();
        if enabled {
            if !lists.iter().any(|l| l == &list_name) {
                lists.push(list_name.clone());
            }
            if !self.available_custom_lists.iter().any(|l| l == &list_name) {
                self.available_custom_lists.push(list_name);
            }
        } else {
            lists.retain(|l| l != &list_name);
        }
        self.row.entry.custom_lists = lists.clone();
        cx.notify();
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.update_entry_custom_lists(entry_id, lists).await });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Err(e)) = task.await {
                let _ =
                    cx.update(|w, cx| w.push_notification(format!("List save failed: {e}"), cx));
            }
        })
        .detach();
    }

    pub(super) fn search_secondary(
        &mut self,
        provider: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sec_busy = true;
        self.sec_hits.clear();
        cx.notify();
        let query = pick_entry_title(&self.row.entry, &self.settings.title_language).to_owned();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.search_secondary_tracker(provider.into(), query).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| {
                m.sec_busy = false;
                match res {
                    Ok(hits) => m.sec_hits = hits,
                    Err(e) => window.push_notification(format!("Tracker search failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn link_secondary(
        &mut self,
        hit: SecondarySearchHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self.rt.spawn_blocking(move || {
            core.link_secondary_tracker(
                entry_id,
                hit.provider,
                hit.remote_id,
                hit.title,
                hit.remote_url,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| match res {
                Ok(link) => {
                    m.sec_links.retain(|l| l.provider != link.provider);
                    m.sec_links.push(link);
                    m.sec_hits.clear();
                    window.push_notification("Linked secondary tracker.", cx);
                    cx.notify();
                }
                Err(e) => window.push_notification(format!("Link failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn unlink_secondary(
        &mut self,
        provider: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.unlink_secondary_tracker(entry_id, provider.into()));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update(cx, |m, cx| {
                    m.sec_links.retain(|l| l.provider != provider);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn sync_secondary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sec_busy = true;
        cx.notify();
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.sync_entry_secondary_trackers(entry_id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| {
                m.sec_busy = false;
                match res {
                    Ok(reports) => {
                        let summary = reports
                            .into_iter()
                            .map(|r| r.message)
                            .collect::<Vec<_>>()
                            .join(" · ");
                        window.push_notification(
                            if summary.is_empty() {
                                "Secondary trackers up to date (or paused in Private/Incognito)."
                                    .into()
                            } else {
                                summary
                            },
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(format!("Secondary sync failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn pick_local_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select Custom Cover Image".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let chosen = path.to_string_lossy().into_owned();
                    let _ = this.update_in(cx, |m, window, cx| {
                        m.set_custom_cover(Some(chosen), window, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn load_cover_candidates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.covers_loading = true;
        cx.notify();
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.fetch_cover_candidates(entry_id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| {
                m.covers_loading = false;
                match res {
                    Ok(cands) => {
                        let urls: Vec<String> = cands.iter().map(|c| c.cover_url.clone()).collect();
                        m.cover_candidates = cands;
                        m.resolve_candidate_covers(urls, cx);
                    }
                    Err(e) => window.push_notification(format!("Cover search failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn resolve_candidate_covers(&self, urls: Vec<String>, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let entry_id = self.row.entry.id;
        let task = self.rt.spawn(async move {
            let mut out = Vec::new();
            for url in urls.into_iter().take(12) {
                if let Ok(src) = MediaSource::cover(entry_id, url.clone(), 240) {
                    if let Ok(path) = core.media.resolve_path(&src).await {
                        out.push((url, path));
                    }
                }
            }
            out
        });
        cx.spawn(async move |this, cx| {
            if let Ok(pairs) = task.await {
                let _ = this.update(cx, |m, cx| {
                    for (url, path) in pairs {
                        m.candidate_cover_paths.insert(url, path);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn set_custom_cover(
        &mut self,
        cover_url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry_id = self.row.entry.id;
        let core = self.core.clone();
        let url_clone = cover_url.clone();
        let task = self.rt.spawn(async move {
            core.set_entry_custom_cover(entry_id, url_clone.clone())?;
            let resolved = match url_clone {
                Some(u) => match MediaSource::cover(entry_id, u, 320) {
                    Ok(src) => core.media.resolve_path(&src).await.ok(),
                    Err(_) => None,
                },
                None => None,
            };
            Ok::<_, anyhow::Error>(resolved)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| match res {
                Ok(path) => {
                    m.row.entry.has_custom_cover = cover_url.is_some();
                    if path.is_some() {
                        m.cover_path = path;
                    }
                    window.push_notification(
                        if cover_url.is_some() {
                            "Custom cover updated."
                        } else {
                            "Restored default cover."
                        },
                        cx,
                    );
                    cx.notify();
                }
                Err(e) => window.push_notification(format!("Cover update failed: {e}"), cx),
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_anilist_related(
        &mut self,
        anilist_id: i64,
        title_romaji: String,
        title_english: Option<String>,
        cover_url: Option<String>,
        chapters: Option<i32>,
        is_adult: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let label = title_english
            .clone()
            .unwrap_or_else(|| title_romaji.clone());
        let task = self.rt.spawn(async move {
            core.add_anilist_manga_to_library(
                anilist_id,
                title_romaji,
                title_english,
                cover_url,
                chapters,
                is_adult,
                "PLANNING".into(),
            )
            .await
        });
        cx.spawn_in(window, async move |_, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = cx.update(|window, cx| match res {
                Ok(_) => window.push_notification(format!("Added \"{label}\" to Planning."), cx),
                Err(e) => window.push_notification(format!("Add failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn open_chapter_in_reader(
        &mut self,
        chapter_idx: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if chapter_idx >= self.chapters.len() {
            return;
        }
        cx.emit(DetailAction::OpenReader {
            entry_id: self.row.entry.id,
            chapters: self.chapters.clone(),
            chapter_index: chapter_idx,
        });
    }

    fn read_next_unread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(idx) =
            next_unread_index(&self.chapters, self.row.entry.progress, &self.history_map)
        {
            self.open_chapter_in_reader(idx, window, cx);
        } else if !self.chapters.is_empty() {
            self.open_chapter_in_reader(0, window, cx);
        } else {
            window.push_notification("Bind a source or load chapters first.", cx);
        }
    }
}

impl Render for MangaDetailModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (
            popover_col,
            bg_col,
            border_col,
            fg_col,
            muted_fg,
            primary_col,
            accent_fg,
            warning_col,
        ) = {
            let t = cx.theme();
            (
                t.popover,
                t.background,
                t.border,
                t.foreground,
                t.muted_foreground,
                t.primary,
                t.primary_foreground,
                t.warning,
            )
        };
        let accent: Hsla = self
            .settings
            .cover_palette_tinting
            .then_some(self.cover_palette)
            .flatten()
            .map(|[r, g, b]| rgb(u32::from_be_bytes([0, r, g, b])).into())
            .unwrap_or(primary_col);

        let entry = &self.row.entry;
        let entry_id = entry.id;
        let title = pick_entry_title(entry, &self.settings.title_language).to_owned();
        let subtitle = if entry.title_romaji != title {
            Some(entry.title_romaji.clone())
        } else {
            entry.title_native.clone()
        };
        let cap = total_chapter_cap(&self.row);
        let progress = entry.progress;
        let status_now = entry.status.clone();
        let score = entry.score.unwrap_or(0.0);
        let pinned = entry.pinned;
        let private_mode = entry.private_mode;
        let reader_mode = entry
            .reader_mode_override
            .as_deref()
            .unwrap_or("Default")
            .to_owned();
        let upscale_mode = entry.upscale_mode.clone();
        let anilist_id = entry.anilist_id;
        let is_suwayomi_untracked = entry.suwayomi.as_ref().is_some_and(|s| !s.tracked);

        let genres: Vec<String> = self
            .media_details
            .as_ref()
            .map(|d| d.genres.iter().take(6).cloned().collect())
            .unwrap_or_default();
        let meta_line = self.media_details.as_ref().map(|d| {
            let mut parts = Vec::new();
            if let Some(f) = &d.format {
                parts.push(f.clone());
            }
            if let Some(st) = &d.publication_status {
                parts.push(st.clone());
            }
            if let Some(yr) = d.start_year {
                parts.push(yr.to_string());
            }
            if let Some(avg) = d.average_score {
                parts.push(format!("★ {avg}%"));
            }
            parts.join(" · ")
        });

        let tab_body = self.render_active_tab(window, cx);
        let tabs = [
            (
                DetailTab::Chapters,
                format!("Chapters ({})", self.chapters.len()),
            ),
            (DetailTab::Matcher, "Source & Matcher".into()),
            (DetailTab::Trackers, "Trackers & Lists".into()),
            (DetailTab::Cover, "Cover Art".into()),
            (DetailTab::Related, "Related & Info".into()),
        ];
        let statuses = [
            ("CURRENT", "Reading"),
            ("PLANNING", "Planning"),
            ("PAUSED", "Paused"),
            ("COMPLETED", "Completed"),
            ("DROPPED", "Dropped"),
            ("REPEATING", "Repeating"),
        ];

        div()
            .id("detail-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x000000a6))
            .flex()
            .items_center()
            .justify_center()
            .p_5()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(DetailAction::Close)),
            )
            .child(
                div()
                    .id("detail-modal")
                    .w(px(980.0))
                    .max_w_full()
                    .h(px(760.0))
                    .max_h_full()
                    .p_5()
                    .rounded_2xl()
                    .bg(popover_col)
                    .border_1()
                    .border_color(if self.settings.cover_palette_tinting {
                        accent.opacity(0.6)
                    } else {
                        border_col
                    })
                    .flex()
                    .flex_col()
                    .gap_3p5()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // Hero Row
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .child(
                                div()
                                    .w(px(122.0))
                                    .h(px(178.0))
                                    .rounded_xl()
                                    .overflow_hidden()
                                    .bg(bg_col)
                                    .border_1()
                                    .border_color(border_col)
                                    .flex_shrink_0()
                                    .when_some(self.cover_path.clone(), |el, path| {
                                        el.child(img(path).size_full().object_fit(ObjectFit::Cover))
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_start()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .text_lg()
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(fg_col)
                                                            .truncate()
                                                            .child(title),
                                                    )
                                                    .when_some(subtitle, |el, sub| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(muted_fg)
                                                                .truncate()
                                                                .child(sub),
                                                        )
                                                    })
                                                    .when_some(
                                                        meta_line.filter(|s| !s.is_empty()),
                                                        |el, line| {
                                                            el.child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(accent)
                                                                    .child(line),
                                                            )
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .when_some(anilist_id, |el, aid| {
                                                        el.child(
                                                            Button::new("det-open-al")
                                                                .ghost()
                                                                .xsmall()
                                                                .icon(IconName::ExternalLink)
                                                                .tooltip("Open on AniList")
                                                                .on_click(move |_, _, _| {
                                                                    let _ = open::that(format!(
                                                                        "https://anilist.co/manga/{aid}"
                                                                    ));
                                                                }),
                                                        )
                                                    })
                                                    .when(is_suwayomi_untracked, |el| {
                                                        el.child(
                                                            Button::new("det-retrack")
                                                                .outline()
                                                                .xsmall()
                                                                .label("Link AniList")
                                                                .on_click(cx.listener(
                                                                    move |_, _, _, cx| {
                                                                        cx.emit(
                                                                            DetailAction::OpenRetrack(
                                                                                entry_id,
                                                                            ),
                                                                        );
                                                                    },
                                                                )),
                                                        )
                                                    })
                                                    .child(
                                                        Button::new("det-close")
                                                            .ghost()
                                                            .xsmall()
                                                            .icon(IconName::Close)
                                                            .on_click(cx.listener(
                                                                |_, _, _, cx| {
                                                                    cx.emit(DetailAction::Close);
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    )
                                    .when(!genres.is_empty(), |el| {
                                        el.child(
                                            div().flex().flex_wrap().gap_1().children(
                                                genres.into_iter().map(|g| {
                                                    div()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(bg_col)
                                                        .border_1()
                                                        .border_color(border_col)
                                                        .text_xs()
                                                        .text_color(muted_fg)
                                                        .child(g)
                                                }),
                                            ),
                                        )
                                    })
                                    // Status & Primary Action Row
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .id("det-read-btn")
                                                    .px_3()
                                                    .py_1p5()
                                                    .rounded_lg()
                                                    .bg(accent)
                                                    .text_color(accent_fg)
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.read_next_unread(window, cx);
                                                        },
                                                    ))
                                                    .child(
                                                        Icon::new(IconName::Play)
                                                            .with_size(px(12.0)),
                                                    )
                                                    .child("Read / Continue"),
                                            )
                                            .child(
                                                Button::new("det-prog-dec")
                                                    .outline()
                                                    .xsmall()
                                                    .icon(IconName::Minus)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.set_progress(
                                                                progress.saturating_sub(1),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(match cap {
                                                        Some(c) => format!("Ch. {progress}/{c}"),
                                                        None => format!("Ch. {progress}"),
                                                    }),
                                            )
                                            .child(
                                                Button::new("det-prog-inc")
                                                    .outline()
                                                    .xsmall()
                                                    .icon(IconName::Plus)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.set_progress(
                                                                progress + 1,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new("det-score-dec")
                                                    .ghost()
                                                    .xsmall()
                                                    .label("−")
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.step_score(-0.5, window, cx);
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(warning_col)
                                                    .child(format!("★ {score:.1}")),
                                            )
                                            .child(
                                                Button::new("det-score-inc")
                                                    .ghost()
                                                    .xsmall()
                                                    .label("+")
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.step_score(0.5, window, cx);
                                                        },
                                                    )),
                                            ),
                                    )
                                    // Status & Per-Manga Overrides
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1()
                                            .children(statuses.into_iter().map(|(code, lbl)| {
                                                Button::new(SharedString::from(format!(
                                                    "det-st-{code}"
                                                )))
                                                .xsmall()
                                                .when_else(
                                                    status_now == code,
                                                    |b| b.primary(),
                                                    |b| b.outline(),
                                                )
                                                .label(lbl)
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.set_status(code, window, cx);
                                                    },
                                                ))
                                            }))
                                            .child(
                                                Button::new("det-pin")
                                                    .xsmall()
                                                    .icon(IconName::Star)
                                                    .when_else(pinned, |b| b.primary(), |b| b.ghost())
                                                    .label(if pinned { "Pinned" } else { "Pin" })
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.toggle_pin(window, cx);
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new("det-priv")
                                                    .xsmall()
                                                    .icon(if private_mode {
                                                        IconName::EyeOff
                                                    } else {
                                                        IconName::Eye
                                                    })
                                                    .when_else(
                                                        private_mode,
                                                        |b| b.primary(),
                                                        |b| b.ghost(),
                                                    )
                                                    .label(if private_mode {
                                                        "Private"
                                                    } else {
                                                        "Sync On"
                                                    })
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.toggle_private(window, cx);
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new("det-reader-mode")
                                                    .outline()
                                                    .xsmall()
                                                    .label(format!("Mode: {reader_mode}"))
                                                    .tooltip("Cycle per-manga reader mode override")
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.cycle_reader_mode(window, cx);
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new("det-upscale")
                                                    .outline()
                                                    .xsmall()
                                                    .label(format!(
                                                        "Upscale: {}",
                                                        upscale_mode.to_uppercase()
                                                    ))
                                                    .tooltip("Cycle per-manga upscaler (Off / Crisp / AI)")
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.cycle_upscale_mode(window, cx);
                                                        },
                                                    )),
                                            ),
                                    ),
                            ),
                    )
                    // Tab Switcher
                    .child(
                        div()
                            .pb_2()
                            .border_b_1()
                            .border_color(border_col)
                            .flex()
                            .flex_wrap()
                            .gap_1p5()
                            .children(tabs.into_iter().map(|(t, label)| {
                                Button::new(SharedString::from(format!("det-tab-{t:?}")))
                                    .small()
                                    .when_else(self.tab == t, |b| b.primary(), |b| b.ghost())
                                    .label(label)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.tab = t;
                                        if t == DetailTab::Matcher && this.candidates.is_empty() {
                                            this.run_source_search(None, window, cx);
                                        }
                                        if t == DetailTab::Cover && this.cover_candidates.is_empty()
                                        {
                                            this.load_cover_candidates(window, cx);
                                        }
                                        cx.notify();
                                    }))
                            })),
                    )
                    // Active Tab Content
                    .child(tab_body),
            )
    }
}
