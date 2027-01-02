use gpui::{
    div, img, prelude::*, px, uniform_list, AnyElement, Context, Entity, EventEmitter, FontWeight,
    MouseButton, ObjectFit, SharedString, UniformListScrollHandle, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
};
use koosuto_core::{
    matching::matcher::GlobalSearchHit,
    media::MediaSource,
    providers::{RemoteManga, SourceInfo},
    trackers::AniListSearchHit,
    KoosutoCore,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, Semaphore},
};

#[derive(Debug, Clone)]
pub enum BrowseAction {
    OpenEntry(i64),
}

#[derive(Clone, PartialEq, Eq)]
enum BrowseOrigin {
    AniList,
    GlobalSearch,
    Source(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FeedMode {
    Popular,
    Latest,
    Top,
    Search,
}

#[derive(Clone)]
enum BrowseCard {
    AniList(AniListSearchHit),
    Remote {
        manga: RemoteManga,
        source_name: String,
        source_lang: String,
    },
}

impl BrowseCard {
    fn key(&self) -> String {
        match self {
            Self::AniList(h) => format!("al:{}", h.anilist_id),
            Self::Remote { manga, .. } => format!("rm:{}:{}", manga.source_id, manga.id),
        }
    }

    fn title(&self) -> String {
        match self {
            Self::AniList(h) => h
                .title_english
                .clone()
                .unwrap_or_else(|| h.title_romaji.clone()),
            Self::Remote { manga, .. } => manga.title.clone(),
        }
    }

    fn cover_url(&self) -> Option<&str> {
        match self {
            Self::AniList(h) => h.cover_url.as_deref(),
            Self::Remote { manga, .. } => manga.thumbnail_url.as_deref(),
        }
    }

    fn subtitle(&self) -> String {
        match self {
            Self::AniList(h) => {
                let mut parts = Vec::new();
                if let Some(s) = h.average_score {
                    parts.push(format!("★ {s}%"));
                }
                if let Some(c) = h.chapters {
                    parts.push(format!("{c} ch"));
                }
                if let Some(cc) = &h.country_of_origin {
                    parts.push(cc.clone());
                }
                parts.join(" · ")
            }
            Self::Remote {
                source_name,
                source_lang,
                ..
            } => format!("{source_name} · {}", source_lang.to_uppercase()),
        }
    }
}

struct PendingAddRemote {
    manga: RemoteManga,
    source_name: String,
    anilist_hits: Vec<AniListSearchHit>,
    searching: bool,
    status: &'static str,
}

pub struct BrowseView {
    core: Arc<KoosutoCore>,
    rt: Handle,
    offline: bool,
    sources: Vec<SourceInfo>,
    sources_loading: bool,
    origin: BrowseOrigin,
    feed_mode: FeedMode,
    page: u32,
    has_next_page: bool,
    cards: Vec<BrowseCard>,
    loading: bool,
    error: Option<String>,

    query_input: Entity<InputState>,
    source_filter_input: Entity<InputState>,
    source_filter: String,
    lang_filter: Option<String>,

    // Async cover downloader (shares AppModel's root CoverImageCache to prevent duplicate VRAM)
    resolved_covers: HashMap<String, PathBuf>,
    in_flight_covers: HashSet<String>,
    cover_tx: mpsc::UnboundedSender<(String, Option<PathBuf>)>,
    cover_sem: Arc<Semaphore>,
    scroll_handle: UniformListScrollHandle,

    // Add-remote-with-AniList-match dialog state
    pending_add: Option<PendingAddRemote>,
    added_keys: HashMap<String, i64>,
}

impl EventEmitter<BrowseAction> for BrowseView {}

impl BrowseView {
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        offline: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search AniList, active source, or all extensions...")
        });
        let source_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter sources..."));
        cx.subscribe_in(&query_input, window, |this, _, ev, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.submit_search(window, cx);
            }
        })
        .detach();
        cx.subscribe_in(&source_filter_input, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.source_filter = state.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();

        let (cover_tx, mut cover_rx) = mpsc::unbounded_channel::<(String, Option<PathBuf>)>();
        cx.spawn(async move |this, cx| {
            while let Some(first) = cover_rx.recv().await {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(48))
                    .await;
                let mut batch = vec![first];
                while let Ok(more) = cover_rx.try_recv() {
                    batch.push(more);
                    if batch.len() >= 32 {
                        break;
                    }
                }
                if this
                    .update(cx, |view, cx| {
                        let mut changed = false;
                        for (k, p) in batch {
                            view.in_flight_covers.remove(&k);
                            if let Some(path) = p {
                                view.resolved_covers.insert(k, path);
                                changed = true;
                            }
                        }
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let mut view = Self {
            core,
            rt,
            offline,
            sources: Vec::new(),
            sources_loading: false,
            origin: BrowseOrigin::AniList,
            feed_mode: FeedMode::Popular,
            page: 1,
            has_next_page: false,
            cards: Vec::new(),
            loading: false,
            error: None,
            query_input,
            source_filter_input,
            source_filter: String::new(),
            lang_filter: None,
            resolved_covers: HashMap::new(),
            in_flight_covers: HashSet::new(),
            cover_tx,
            cover_sem: Arc::new(Semaphore::new(4)),
            scroll_handle: UniformListScrollHandle::new(),
            pending_add: None,
            added_keys: HashMap::new(),
        };
        view.reload_sources(cx);
        if !offline {
            view.load_feed(window, cx);
        }
        view
    }

    pub fn reload_sources(&mut self, cx: &mut Context<Self>) {
        self.sources_loading = true;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.list_installed_sources().await });
        cx.spawn(async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |view, cx| {
                view.sources_loading = false;
                if let Ok(list) = res {
                    view.sources = list;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn submit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let q = self.query_input.read(cx).value().trim().to_owned();
        if q.is_empty() {
            self.feed_mode = FeedMode::Popular;
        } else {
            self.feed_mode = FeedMode::Search;
        }
        self.page = 1;
        self.load_feed(window, cx);
    }

    fn load_feed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offline {
            self.error = Some("Offline mode is active (--offline).".into());
            cx.notify();
            return;
        }
        let query = self.query_input.read(cx).value().trim().to_owned();
        let origin = self.origin.clone();
        let mode = self.feed_mode;
        let page = self.page;
        let sources_snapshot = self.sources.clone();

        if matches!(origin, BrowseOrigin::GlobalSearch) && query.len() < 2 {
            self.error = Some("Enter at least 2 characters for Global Extension Search.".into());
            cx.notify();
            return;
        }

        self.loading = true;
        self.error = None;
        cx.notify();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            match origin {
                BrowseOrigin::AniList => {
                    if mode == FeedMode::Search && !query.is_empty() {
                        let hits = core.search_anilist_manga(query).await?;
                        Ok::<_, anyhow::Error>((
                            hits.into_iter()
                                .map(BrowseCard::AniList)
                                .collect::<Vec<_>>(),
                            false,
                        ))
                    } else {
                        let disc = match mode {
                            FeedMode::Latest => "trending",
                            FeedMode::Top => "top",
                            _ => "popular",
                        };
                        let (hits, next) = core.discover_anilist_manga(disc.into(), page).await?;
                        Ok((hits.into_iter().map(BrowseCard::AniList).collect(), next))
                    }
                }
                BrowseOrigin::GlobalSearch => {
                    let hits: Vec<GlobalSearchHit> = core.search_all_extensions(query).await?;
                    let cards = hits
                        .into_iter()
                        .map(|h| BrowseCard::Remote {
                            manga: h.manga,
                            source_name: h.source_name,
                            source_lang: h.source_lang,
                        })
                        .collect();
                    Ok((cards, false))
                }
                BrowseOrigin::Source(source_id) => {
                    let src_meta = sources_snapshot
                        .iter()
                        .find(|s| s.id == source_id)
                        .map(|s| (s.name.clone(), s.lang.clone()))
                        .unwrap_or_else(|| (source_id.clone(), "en".into()));
                    let mode_str = match mode {
                        FeedMode::Latest => "latest",
                        FeedMode::Search => "search",
                        _ => "popular",
                    };
                    let res = core
                        .browse_source_manga(
                            source_id,
                            mode_str.into(),
                            (mode == FeedMode::Search).then_some(query),
                            page,
                        )
                        .await?;
                    let cards = res
                        .items
                        .into_iter()
                        .map(|manga| BrowseCard::Remote {
                            manga,
                            source_name: src_meta.0.clone(),
                            source_lang: src_meta.1.clone(),
                        })
                        .collect();
                    Ok((cards, res.has_next_page))
                }
            }
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, _window, cx| {
                view.loading = false;
                match res {
                    Ok((cards, has_next)) => {
                        view.cards = cards;
                        view.has_next_page = has_next;
                        // Prune cover path map across feed switches so it never grows unbounded.
                        if view.resolved_covers.len() > 200 {
                            let active: HashSet<String> =
                                view.cards.iter().map(BrowseCard::key).collect();
                            view.resolved_covers.retain(|k, _| active.contains(k));
                            view.in_flight_covers.retain(|k| active.contains(k));
                        }
                        view.enqueue_card_covers();
                    }
                    Err(e) => view.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn enqueue_card_covers(&mut self) {
        let mut jobs = Vec::new();
        for card in &self.cards {
            let key = card.key();
            if self.resolved_covers.contains_key(&key) || self.in_flight_covers.contains(&key) {
                continue;
            }
            let Some(url) = card.cover_url() else {
                continue;
            };
            let norm = if url.contains("anilistcdn/media/manga/cover/") {
                url.replace("/cover/extraLarge/", "/cover/medium/")
                    .replace("/cover/large/", "/cover/medium/")
            } else {
                url.to_owned()
            };
            if let Ok(source) = MediaSource::cover(0, norm, 280) {
                self.in_flight_covers.insert(key.clone());
                jobs.push((key, source));
            }
        }
        if jobs.is_empty() {
            return;
        }
        let core = self.core.clone();
        let sem = self.cover_sem.clone();
        let tx = self.cover_tx.clone();
        let rt_h = self.rt.clone();
        self.rt.spawn(async move {
            for (key, source) in jobs {
                let Ok(permit) = sem.clone().acquire_owned().await else {
                    break;
                };
                let core = core.clone();
                let tx = tx.clone();
                rt_h.spawn(async move {
                    let _permit = permit;
                    let path = core.media.resolve_path(&source).await.ok();
                    let _ = tx.send((key, path));
                });
            }
        });
    }

    fn add_anilist_hit(
        &mut self,
        hit: AniListSearchHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = format!("al:{}", hit.anilist_id);
        let title = hit
            .title_english
            .clone()
            .unwrap_or_else(|| hit.title_romaji.clone());
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.add_anilist_manga_to_library(
                hit.anilist_id,
                hit.title_romaji,
                hit.title_english,
                hit.cover_url,
                hit.chapters,
                hit.is_adult,
                "PLANNING".into(),
            )
            .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(entry_id) => {
                    view.added_keys.insert(key, entry_id);
                    window.push_notification(format!("Added \"{title}\" to Library."), cx);
                    cx.notify();
                }
                Err(e) => window.push_notification(format!("Add failed: {e}"), cx),
            });
        })
        .detach();
    }

    fn open_add_remote(
        &mut self,
        manga: RemoteManga,
        source_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = manga.title.clone();
        self.pending_add = Some(PendingAddRemote {
            manga,
            source_name,
            anilist_hits: Vec::new(),
            searching: true,
            status: "PLANNING",
        });
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.search_anilist_manga(query).await });
        cx.spawn_in(window, async move |this, cx| {
            let hits = task.await.ok().and_then(Result::ok).unwrap_or_default();
            let _ = this.update(cx, |view, cx| {
                if let Some(pending) = &mut view.pending_add {
                    pending.searching = false;
                    pending.anilist_hits = hits;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_add_remote(
        &mut self,
        anilist_hit: Option<AniListSearchHit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pending_add.take() else {
            return;
        };
        let key = format!("rm:{}:{}", pending.manga.source_id, pending.manga.id);
        let label = anilist_hit
            .as_ref()
            .and_then(|h| h.title_english.clone().or(Some(h.title_romaji.clone())))
            .unwrap_or_else(|| pending.manga.title.clone());
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.add_remote_manga_to_library(
                pending.manga,
                pending.source_name,
                anilist_hit,
                pending.status.into(),
            )
            .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| match res {
                Ok(entry_id) => {
                    view.added_keys.insert(key, entry_id);
                    window.push_notification(format!("Added \"{label}\" to Library."), cx);
                    cx.notify();
                }
                Err(e) => window.push_notification(format!("Add failed: {e}"), cx),
            });
        })
        .detach();
    }
}

impl Render for BrowseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let vp_w = f32::from(window.viewport_size().width).max(600.0);
        let sidebar_w = 240.0_f32;
        let grid_avail = (vp_w - sidebar_w - 48.0).max(260.0);
        let cols = if grid_avail >= 1600.0 {
            6
        } else if grid_avail >= 1200.0 {
            5
        } else if grid_avail >= 900.0 {
            4
        } else if grid_avail >= 600.0 {
            3
        } else {
            2
        };
        let gap = 14.0_f32;
        let card_w = ((grid_avail - gap * (cols as f32 - 1.0)) / cols as f32).max(120.0);
        let cover_h = (card_w * 1.45).round();
        let card_h = cover_h + 78.0;
        let row_count = self.cards.len().div_ceil(cols);

        let src_q = self.source_filter.trim().to_ascii_lowercase();
        let langs: Vec<String> = {
            let mut set = std::collections::BTreeSet::new();
            for s in &self.sources {
                set.insert(s.lang.clone());
            }
            set.into_iter().collect()
        };
        let visible_sources: Vec<SourceInfo> = self
            .sources
            .iter()
            .filter(|s| {
                self.lang_filter
                    .as_deref()
                    .is_none_or(|l| s.lang.eq_ignore_ascii_case(l))
                    && (src_q.is_empty() || s.name.to_ascii_lowercase().contains(&src_q))
            })
            .cloned()
            .collect();

        let is_anilist = self.origin == BrowseOrigin::AniList;
        let is_global = self.origin == BrowseOrigin::GlobalSearch;

        let sidebar = div()
            .w(px(sidebar_w))
            .h_full()
            .p_3()
            .border_r_1()
            .border_color(theme.border)
            .bg(theme.title_bar)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Button::new("br-anilist")
                    .small()
                    .icon(IconName::Star)
                    .when_else(is_anilist, |b| b.primary(), |b| b.ghost())
                    .label("AniList Discovery")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.origin = BrowseOrigin::AniList;
                        this.feed_mode = FeedMode::Popular;
                        this.page = 1;
                        this.load_feed(window, cx);
                    })),
            )
            .child(
                Button::new("br-global")
                    .small()
                    .icon(IconName::Search)
                    .when_else(is_global, |b| b.primary(), |b| b.ghost())
                    .label("Global Extension Search")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.origin = BrowseOrigin::GlobalSearch;
                        this.feed_mode = FeedMode::Search;
                        this.page = 1;
                        if !this.query_input.read(cx).value().trim().is_empty() {
                            this.load_feed(window, cx);
                        } else {
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .child(format!("SOURCES ({})", self.sources.len())),
                    )
                    .child(
                        Button::new("br-refresh-src")
                            .ghost()
                            .xsmall()
                            .disabled(self.sources_loading)
                            .icon(IconName::RefreshCw)
                            .on_click(cx.listener(|this, _, _, cx| this.reload_sources(cx))),
                    ),
            )
            .child(
                Input::new(&self.source_filter_input)
                    .xsmall()
                    .cleanable(true),
            )
            .when(langs.len() > 1, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            Button::new("br-lang-all")
                                .xsmall()
                                .when_else(
                                    self.lang_filter.is_none(),
                                    |b| b.primary(),
                                    |b| b.ghost(),
                                )
                                .label("All")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.lang_filter = None;
                                    cx.notify();
                                })),
                        )
                        .children(langs.into_iter().take(6).map(|l| {
                            let active = self.lang_filter.as_deref() == Some(l.as_str());
                            let chosen = l.clone();
                            Button::new(SharedString::from(format!("br-lang-{l}")))
                                .xsmall()
                                .when_else(active, |b| b.primary(), |b| b.ghost())
                                .label(l.to_uppercase())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.lang_filter = Some(chosen.clone());
                                    cx.notify();
                                }))
                        })),
                )
            })
            .child(
                div()
                    .id("br-src-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(visible_sources.into_iter().map(|s| {
                        let active = self.origin == BrowseOrigin::Source(s.id.clone());
                        let sid = s.id.clone();
                        Button::new(SharedString::from(format!("br-src-{}", s.id)))
                            .small()
                            .when_else(active, |b| b.primary(), |b| b.ghost())
                            .label(format!("{} ({})", s.name, s.lang.to_uppercase()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.origin = BrowseOrigin::Source(sid.clone());
                                this.feed_mode = FeedMode::Popular;
                                this.page = 1;
                                this.load_feed(window, cx);
                            }))
                    })),
            );

        let top_bar = div()
            .px_5()
            .py_3()
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when(!is_global, |el| {
                        el.child(
                            Button::new("br-mode-pop")
                                .small()
                                .when_else(
                                    self.feed_mode == FeedMode::Popular,
                                    |b| b.primary(),
                                    |b| b.outline(),
                                )
                                .label("Popular")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.feed_mode = FeedMode::Popular;
                                    this.page = 1;
                                    this.load_feed(window, cx);
                                })),
                        )
                        .child(
                            Button::new("br-mode-lat")
                                .small()
                                .when_else(
                                    self.feed_mode == FeedMode::Latest,
                                    |b| b.primary(),
                                    |b| b.outline(),
                                )
                                .label(if is_anilist { "Trending" } else { "Latest" })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.feed_mode = FeedMode::Latest;
                                    this.page = 1;
                                    this.load_feed(window, cx);
                                })),
                        )
                        .when(is_anilist, |el| {
                            el.child(
                                Button::new("br-mode-top")
                                    .small()
                                    .when_else(
                                        self.feed_mode == FeedMode::Top,
                                        |b| b.primary(),
                                        |b| b.outline(),
                                    )
                                    .label("Top Rated")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.feed_mode = FeedMode::Top;
                                        this.page = 1;
                                        this.load_feed(window, cx);
                                    })),
                            )
                        })
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div().w(px(280.0)).child(
                            Input::new(&self.query_input)
                                .small()
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).with_size(px(14.0))),
                        ),
                    )
                    .child(
                        Button::new("br-search-go")
                            .primary()
                            .small()
                            .disabled(self.loading)
                            .label(if self.loading { "Loading…" } else { "Search" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_search(window, cx);
                            })),
                    )
                    .when(self.page > 1 || self.has_next_page, |el| {
                        el.child(
                            Button::new("br-prev")
                                .outline()
                                .small()
                                .disabled(self.page <= 1 || self.loading)
                                .icon(IconName::ChevronLeft)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.page = this.page.saturating_sub(1).max(1);
                                    this.load_feed(window, cx);
                                })),
                        )
                        .child(div().text_xs().px_1().child(format!("P.{}", self.page)))
                        .child(
                            Button::new("br-next")
                                .outline()
                                .small()
                                .disabled(!self.has_next_page || self.loading)
                                .icon(IconName::ChevronRight)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.page += 1;
                                    this.load_feed(window, cx);
                                })),
                        )
                    }),
            );

        let grid: AnyElement = if let Some(err) = &self.error {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_xs()
                .text_color(theme.danger)
                .child(err.clone())
                .into_any_element()
        } else if self.loading && self.cards.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Fetching catalog…")
                .into_any_element()
        } else if self.cards.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("No manga results found.")
                .into_any_element()
        } else {
            uniform_list(
                "browse-grid-rows",
                row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                    let t = cx.theme();
                    let surface = t.muted;
                    let bg = t.background;
                    let border = t.border;
                    let fg = t.foreground;
                    let muted = t.muted_foreground;
                    let accent = t.primary;
                    let accent_fg = t.primary_foreground;
                    let success = t.success;

                    let mut rows = Vec::with_capacity(range.len());
                    for row_idx in range {
                        let start = row_idx * cols;
                        let end = (start + cols).min(this.cards.len());
                        let mut row_cards = Vec::with_capacity(cols);
                        for slot in 0..cols {
                            let idx = start + slot;
                            if idx >= end {
                                row_cards
                                    .push(div().w(px(card_w)).h(px(card_h)).into_any_element());
                                continue;
                            }
                            let card = &this.cards[idx];
                            let key = card.key();
                            let title = card.title();
                            let sub = card.subtitle();
                            let cover = this.resolved_covers.get(&key).cloned();
                            let added_entry = this.added_keys.get(&key).copied();
                            let card_clone = card.clone();

                            row_cards.push(
                                div()
                                    .id(SharedString::from(format!("br-c-{idx}")))
                                    .w(px(card_w))
                                    .h(px(card_h))
                                    .rounded_xl()
                                    .overflow_hidden()
                                    .bg(surface)
                                    .border_1()
                                    .border_color(border)
                                    .hover(|s| s.border_color(accent))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .relative()
                                            .w_full()
                                            .h(px(cover_h))
                                            .bg(bg)
                                            .overflow_hidden()
                                            .when_some(cover, |el, path| {
                                                el.child(
                                                    img(path)
                                                        .size_full()
                                                        .object_fit(ObjectFit::Cover),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .p_2()
                                            .flex()
                                            .flex_col()
                                            .justify_between()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(fg)
                                                    .truncate()
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .flex_1()
                                                            .text_xs()
                                                            .text_color(muted)
                                                            .truncate()
                                                            .child(sub),
                                                    )
                                                    .child(if let Some(eid) = added_entry {
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "br-open-{idx}"
                                                            )))
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .bg(success.opacity(0.2))
                                                            .text_color(success)
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(
                                                                move |_, _, _, cx| {
                                                                    cx.emit(
                                                                        BrowseAction::OpenEntry(
                                                                            eid,
                                                                        ),
                                                                    );
                                                                },
                                                            ))
                                                            .child("Open")
                                                    } else {
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "br-add-{idx}"
                                                            )))
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_md()
                                                            .bg(accent)
                                                            .text_color(accent_fg)
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    match card_clone.clone() {
                                                                        BrowseCard::AniList(h) => {
                                                                            this.add_anilist_hit(
                                                                                h, window, cx,
                                                                            );
                                                                        }
                                                                        BrowseCard::Remote {
                                                                            manga,
                                                                            source_name,
                                                                            ..
                                                                        } => {
                                                                            this.open_add_remote(
                                                                                manga,
                                                                                source_name,
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        }
                                                                    }
                                                                },
                                                            ))
                                                            .child("+ Add")
                                                    }),
                                            ),
                                    )
                                    .into_any_element(),
                            );
                        }
                        rows.push(
                            div()
                                .w_full()
                                .px_5()
                                .pb(px(gap))
                                .flex()
                                .flex_row()
                                .gap(px(gap))
                                .children(row_cards),
                        );
                    }
                    rows
                }),
            )
            .track_scroll(&self.scroll_handle)
            .size_full()
            .into_any_element()
        };

        let add_overlay = self.pending_add.as_ref().map(|p| {
            let title = p.manga.title.clone();
            let source_name = p.source_name.clone();
            let searching = p.searching;
            let status_now = p.status;
            let hits = p.anilist_hits.clone();
            div()
                .id("br-add-backdrop")
                .absolute()
                .inset_0()
                .bg(gpui::rgba(0x00000099))
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.pending_add = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("br-add-modal")
                        .w(px(560.0))
                        .max_w_full()
                        .p_4()
                        .rounded_2xl()
                        .bg(theme.popover)
                        .border_1()
                        .border_color(theme.border)
                        .flex()
                        .flex_col()
                        .gap_3()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::BOLD)
                                .child(format!("Add \"{title}\" ({source_name})")),
                        )
                        .child(div().flex().gap_1().children(
                            [("PLANNING", "Planning"), ("CURRENT", "Reading")].map(
                                |(code, lbl)| {
                                    Button::new(SharedString::from(format!("add-st-{code}")))
                                        .xsmall()
                                        .when_else(
                                            status_now == code,
                                            |b| b.primary(),
                                            |b| b.outline(),
                                        )
                                        .label(lbl)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(p) = &mut this.pending_add {
                                                p.status = code;
                                                cx.notify();
                                            }
                                        }))
                                },
                            ),
                        ))
                        .when(searching, |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("Finding AniList matches…"),
                            )
                        })
                        .child(
                            div()
                                .max_h(px(260.0))
                                .id("br-add-hits")
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(hits.into_iter().take(6).enumerate().map(|(i, h)| {
                                    let label = h
                                        .title_english
                                        .clone()
                                        .unwrap_or_else(|| h.title_romaji.clone());
                                    let h_c = h.clone();
                                    div()
                                        .p_2()
                                        .rounded_lg()
                                        .bg(theme.background)
                                        .border_1()
                                        .border_color(theme.border)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(div().text_xs().truncate().child(format!(
                                                "{label}{}",
                                                h.chapters
                                                    .map(|c| format!(" · {c} ch"))
                                                    .unwrap_or_default()
                                            )))
                                        .child(
                                            Button::new(SharedString::from(format!("add-al-{i}")))
                                                .primary()
                                                .xsmall()
                                                .label("Match & Add")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.confirm_add_remote(
                                                            Some(h_c.clone()),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    Button::new("br-add-local")
                                        .outline()
                                        .small()
                                        .label("Add as Local / Untracked")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm_add_remote(None, window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("br-add-cancel")
                                        .ghost()
                                        .small()
                                        .label("Cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.pending_add = None;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
        });

        div()
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .bg(theme.background)
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(top_bar)
                    .child(div().flex_1().min_h_0().pt_4().child(grid)),
            )
            .when_some(add_overlay, |el, ov| el.child(ov))
    }
}
