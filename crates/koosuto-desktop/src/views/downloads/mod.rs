use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, Context, Entity, EventEmitter, FontWeight,
    PathPromptOptions, SharedString, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
};
use koosuto_core::{
    cache::DownloadedCbzItem,
    db::AppSettings,
    matching::normalize::NormalizedChapter,
    providers::{local_cbz::LocalSeriesSummary, suwayomi::DownloadQueueStatus},
    trackers::AniListSearchHit,
    KoosutoCore,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::runtime::Handle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DownloadsTab {
    Queue,
    Downloaded,
    Local,
}

#[derive(Debug, Clone)]
pub enum DownloadsAction {
    OpenLocalReader {
        title: String,
        path: String,
        chapters: Vec<NormalizedChapter>,
    },
    OpenEntry(i64),
}

pub struct DownloadsAndLocalView {
    core: Arc<KoosutoCore>,
    rt: Handle,
    settings: AppSettings,
    offline: bool,
    tab: DownloadsTab,

    // Download queue & CBZ downloads
    queue: DownloadQueueStatus,
    queue_loading: bool,
    downloads: Vec<DownloadedCbzItem>,
    filter_input: Entity<InputState>,
    filter_query: String,

    // Local library (`./data/local/`)
    local_series: Vec<LocalSeriesSummary>,
    local_loading: bool,
    importing_local: bool,

    // Inline AniList matcher for a selected local series
    matching_series: Option<LocalSeriesSummary>,
    match_input: Entity<InputState>,
    match_hits: Vec<AniListSearchHit>,
    match_busy: bool,
}

impl EventEmitter<DownloadsAction> for DownloadsAndLocalView {}

impl DownloadsAndLocalView {
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        settings: AppSettings,
        offline: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter downloaded chapters..."));
        let match_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search AniList title to link..."));

        cx.subscribe_in(&filter_input, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.filter_query = state.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&match_input, window, |this, _, ev, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.search_anilist_for_local(window, cx);
            }
        })
        .detach();

        let mut view = Self {
            core,
            rt,
            settings,
            offline,
            tab: DownloadsTab::Downloaded,
            queue: DownloadQueueStatus {
                state: "STOPPED".into(),
                queue: Vec::new(),
            },
            queue_loading: false,
            downloads: Vec::new(),
            filter_input,
            filter_query: String::new(),
            local_series: Vec::new(),
            local_loading: false,
            importing_local: false,
            matching_series: None,
            match_input,
            match_hits: Vec::new(),
            match_busy: false,
        };
        view.refresh_all(window, cx);
        view
    }

    pub fn update_settings(&mut self, settings: AppSettings, cx: &mut Context<Self>) {
        self.settings = settings;
        cx.notify();
    }

    pub fn update_queue(&mut self, status: DownloadQueueStatus, cx: &mut Context<Self>) {
        self.queue = status;
        cx.notify();
    }

    pub fn reload_local(&mut self, cx: &mut Context<Self>) {
        self.local_loading = true;
        let core = self.core.clone();
        let task = self.rt.spawn_blocking(move || {
            let local = core.scan_local_library().unwrap_or_default();
            let dls = core.list_downloaded_cbz().unwrap_or_default();
            (local, dls)
        });
        cx.spawn(async move |this, cx| {
            if let Ok((local, dls)) = task.await {
                let _ = this.update(cx, |v, cx| {
                    v.local_loading = false;
                    v.local_series = local;
                    v.downloads = dls;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn refresh_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_local(cx);
        if self.offline {
            return;
        }
        self.queue_loading = true;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.get_download_queue_status().await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |v, cx| {
                v.queue_loading = false;
                if let Ok(q) = res {
                    v.queue = q;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn clear_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.clear_download_queue().await?;
            core.get_download_queue_status().await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(q) => {
                        v.queue = q;
                        window.push_notification("Cleared download queue.", cx);
                    }
                    Err(e) => window.push_notification(format!("Clear queue failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_auto_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut next = self.settings.clone();
        next.auto_delete_read_downloads = !next.auto_delete_read_downloads;
        let enabled = next.auto_delete_read_downloads;
        self.settings = next.clone();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.update_settings(next).await });
        cx.spawn_in(window, async move |_, cx| {
            let msg = match task.await.map_err(anyhow::Error::from).and_then(|r| r) {
                Ok(_) if enabled => "Auto-delete unpinned read downloads enabled.".to_owned(),
                Ok(_) => "Auto-delete read downloads disabled.".to_owned(),
                Err(e) => format!("Could not save setting: {e}"),
            };
            let _ = cx.update(|w, cx| w.push_notification(msg, cx));
        })
        .detach();
        cx.notify();
    }

    fn toggle_pin(
        &mut self,
        path: String,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let p = path.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.set_download_pinned(p, pinned));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(()) => {
                        if let Some(item) = v.downloads.iter_mut().find(|d| d.path == path) {
                            item.pinned = pinned;
                        }
                        window.push_notification(
                            if pinned {
                                "Pinned chapter (protected from pruning)."
                            } else {
                                "Unpinned chapter."
                            },
                            cx,
                        );
                    }
                    Err(e) => window.push_notification(format!("Pin update failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_download(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let p = path.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.delete_downloaded_cbz(p));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(()) => {
                        v.downloads.retain(|d| d.path != path);
                        window.push_notification("Deleted downloaded chapter.", cx);
                    }
                    Err(e) => window.push_notification(format!("Delete failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_local_files(
        &mut self,
        directories: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.importing_local {
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: true,
            prompt: Some(
                if directories {
                    "Select Manga Folder(s) to Import into ./data/local/"
                } else {
                    "Select .cbz / .zip Archive(s) to Import into ./data/local/"
                }
                .into(),
            ),
        });
        let dest_root = self.core.paths.local_library_dir.clone();
        let core = self.core.clone();
        let rt = self.rt.clone();
        self.importing_local = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let selected = receiver.await.ok().and_then(|r| r.ok()).flatten();
            let outcome = match selected {
                Some(paths) if !paths.is_empty() => {
                    let count = rt
                        .spawn_blocking(move || copy_paths_into_local(&paths, &dest_root))
                        .await
                        .map_err(anyhow::Error::from)
                        .and_then(|r| r);
                    if count.is_ok() {
                        core.local_library_changed();
                    }
                    Some(count)
                }
                _ => None,
            };
            let _ = this.update_in(cx, |v, window, cx| {
                v.importing_local = false;
                if let Some(res) = outcome {
                    match res {
                        Ok(n) => {
                            window.push_notification(
                                format!("Imported {n} item(s) into local library."),
                                cx,
                            );
                            v.reload_local(cx);
                        }
                        Err(e) => window.push_notification(format!("Import failed: {e}"), cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_local_in_reader(
        &mut self,
        series: LocalSeriesSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let path = series.path.clone();
        let title = series.title.clone();
        let path_for_emit = series.path.clone();
        let task = self
            .rt
            .spawn(async move { core.fetch_local_chapters(path).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |_, window, cx| match res {
                Ok(chapters) if !chapters.is_empty() => {
                    cx.emit(DownloadsAction::OpenLocalReader {
                        title,
                        path: path_for_emit,
                        chapters,
                    });
                }
                Ok(_) => window.push_notification("No readable pages found in local series.", cx),
                Err(e) => window.push_notification(format!("Could not open local series: {e}"), cx),
            });
        })
        .detach();
    }

    fn add_local_as_untracked(
        &mut self,
        series: LocalSeriesSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let title = series.title.clone();
        let path = series.path.clone();
        let task = self.rt.spawn_blocking(move || {
            let id = core.add_local_library_entry(title.clone(), None, false)?;
            core.bind_manga_source(
                id,
                koosuto_core::trackers::SourceBindingInfo {
                    provider_type: "local".into(),
                    source_id: "koosuto-local".into(),
                    source_name: "Local CBZ".into(),
                    manga_id: path.clone(),
                    manga_url: path,
                    manga_title: title,
                    bound_at: chrono::Utc::now().to_rfc3339(),
                },
            )?;
            Ok::<_, anyhow::Error>(id)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |_, window, cx| match res {
                Ok(id) => {
                    window.push_notification("Added local series to Library.", cx);
                    cx.emit(DownloadsAction::OpenEntry(id));
                }
                Err(e) => window.push_notification(format!("Add failed: {e}"), cx),
            });
        })
        .detach();
    }

    fn start_match_local(
        &mut self,
        series: LocalSeriesSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = series.title.clone();
        self.matching_series = Some(series);
        self.match_hits.clear();
        self.match_input
            .update(cx, |input, cx| input.set_value(title, window, cx));
        self.search_anilist_for_local(window, cx);
    }

    fn search_anilist_for_local(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.match_input.read(cx).value().trim().to_owned();
        if query.is_empty() {
            return;
        }
        self.match_busy = true;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.search_anilist_manga(query).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.match_busy = false;
                match res {
                    Ok(hits) => v.match_hits = hits,
                    Err(e) => window.push_notification(format!("AniList search failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn bind_local_to_anilist(
        &mut self,
        hit: AniListSearchHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(series) = self.matching_series.clone() else {
            return;
        };
        let core = self.core.clone();
        let task = self.rt.spawn_blocking(move || {
            core.match_local_series_to_anilist(
                series.path,
                series.title,
                hit.anilist_id,
                hit.title_romaji,
                hit.title_english,
                hit.cover_url,
                hit.chapters,
                hit.country_of_origin,
                hit.is_adult,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                match res {
                    Ok(id) => {
                        v.matching_series = None;
                        v.match_hits.clear();
                        window.push_notification("Matched local series to AniList!", cx);
                        cx.emit(DownloadsAction::OpenEntry(id));
                    }
                    Err(e) => window.push_notification(format!("Match failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn filtered_downloads(&self) -> Vec<usize> {
        let q = self.filter_query.trim().to_ascii_lowercase();
        self.downloads
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                q.is_empty()
                    || d.series_name.to_ascii_lowercase().contains(&q)
                    || d.file_name.to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn render_queue_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let items = &self.queue.queue;
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .p_3()
            .rounded_lg()
            .bg(theme.muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(format!("Downloader: {}", self.queue.state)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} queued", items.len())),
                    ),
            )
            .child(
                Button::new("dl-clear-queue")
                    .small()
                    .ghost()
                    .icon(IconName::Delete)
                    .label("Clear Queue")
                    .disabled(items.is_empty())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.clear_queue(window, cx);
                    })),
            );

        if items.is_empty() {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_4()
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::HardDrive).with_size(px(30.0)))
                        .child(div().text_sm().child("Download queue is empty."))
                        .child(
                            div()
                                .text_xs()
                                .child("Queue chapter .cbz downloads from any Manga Detail modal."),
                        ),
                )
                .into_any_element();
        }

        let rows: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let pct = (item.progress * 100.0).clamp(0.0, 100.0).round() as i32;
                div()
                    .id(SharedString::from(format!("q-item-{idx}")))
                    .p_3()
                    .rounded_lg()
                    .bg(theme.muted)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child(format!("{} — {}", item.manga_title, item.chapter_name)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.primary)
                                    .child(format!("{} · {pct}%", item.state)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(5.0))
                            .rounded_full()
                            .bg(theme.background)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((item.progress as f32).clamp(0.0, 1.0)))
                                    .bg(theme.primary),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(header)
            .child(
                div()
                    .id("dl-queue-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_downloaded_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let indices = self.filtered_downloads();
        let total_bytes: u64 = self.downloads.iter().map(|d| d.size_bytes).sum();
        let pinned_count = self.downloads.iter().filter(|d| d.pinned).count();

        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .w(px(320.0))
                    .child(Input::new(&self.filter_input).small()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} files · {} · {} pinned",
                                self.downloads.len(),
                                format_bytes(total_bytes),
                                pinned_count
                            )),
                    )
                    .child(
                        Button::new("dl-autodelete-toggle")
                            .xsmall()
                            .when_else(
                                self.settings.auto_delete_read_downloads,
                                |b| b.primary(),
                                |b| b.ghost(),
                            )
                            .label("Auto-Delete Read")
                            .tooltip(
                                "Automatically delete unpinned .cbz chapters after finishing them",
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_auto_delete(window, cx);
                            })),
                    ),
            );

        if indices.is_empty() {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_4()
                .child(toolbar)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::FolderOpen).with_size(px(30.0)))
                        .child(div().text_sm().child(if self.downloads.is_empty() {
                            "No downloaded .cbz chapters yet."
                        } else {
                            "No downloaded chapters match your filter."
                        }))
                        .child(div().text_xs().child(format!(
                            "Folder: {}",
                            self.core.paths.downloads_dir.display()
                        ))),
                )
                .into_any_element();
        }

        let count = indices.len();
        let list = uniform_list(
            "downloaded-cbz-list",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let t = cx.theme();
                let mut out = Vec::with_capacity(range.len());
                for slot in range {
                    let Some(&idx) = indices.get(slot) else {
                        continue;
                    };
                    let Some(item) = this.downloads.get(idx) else {
                        continue;
                    };
                    let path_pin = item.path.clone();
                    let path_del = item.path.clone();
                    let next_pin = !item.pinned;
                    out.push(
                        div()
                            .id(SharedString::from(format!("dl-cbz-{idx}")))
                            .h(px(58.0))
                            .pb_1p5()
                            .child(
                                div()
                                    .size_full()
                                    .px_3()
                                    .rounded_lg()
                                    .bg(t.muted)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(t.foreground)
                                                    .truncate()
                                                    .child(item.series_name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(t.muted_foreground)
                                                    .truncate()
                                                    .child(format!(
                                                        "{} · {}",
                                                        item.file_name,
                                                        format_bytes(item.size_bytes)
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "pin-dl-{idx}"
                                                )))
                                                .xsmall()
                                                .icon(if item.pinned {
                                                    IconName::StarFill
                                                } else {
                                                    IconName::Star
                                                })
                                                .when_else(
                                                    item.pinned,
                                                    |b| b.primary(),
                                                    |b| b.ghost(),
                                                )
                                                .label(if item.pinned { "Pinned" } else { "Pin" })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.toggle_pin(
                                                            path_pin.clone(),
                                                            next_pin,
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                            )
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "del-dl-{idx}"
                                                )))
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::Delete)
                                                .tooltip("Delete .cbz file")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.delete_download(
                                                            path_del.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                            ),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
                out
            }),
        )
        .flex_1()
        .w_full();

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(toolbar)
            .child(list)
            .into_any_element()
    }

    fn render_local_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} local series in {}",
                        self.local_series.len(),
                        self.core.paths.local_library_dir.display()
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("local-import-cbz")
                            .small()
                            .primary()
                            .icon(IconName::Plus)
                            .label("Import .cbz")
                            .disabled(self.importing_local)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.import_local_files(false, window, cx);
                            })),
                    )
                    .child(
                        Button::new("local-import-dir")
                            .small()
                            .ghost()
                            .icon(IconName::FolderOpen)
                            .label("Import Folder")
                            .disabled(self.importing_local)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.import_local_files(true, window, cx);
                            })),
                    )
                    .child(
                        Button::new("local-open-folder")
                            .small()
                            .ghost()
                            .icon(IconName::ExternalLink)
                            .label("Open Folder")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let dir = &this.core.paths.local_library_dir;
                                let _ = std::fs::create_dir_all(dir);
                                if let Err(e) = open::that(dir) {
                                    window.push_notification(
                                        format!("Could not open folder: {e}"),
                                        cx,
                                    );
                                }
                            })),
                    ),
            );

        let matcher_panel: Option<AnyElement> = self.matching_series.as_ref().map(|series| {
            let mut hits_col = div().flex().flex_col().gap_1p5();
            if self.match_busy {
                hits_col = hits_col.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Searching AniList..."),
                );
            } else if self.match_hits.is_empty() {
                hits_col = hits_col.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("No AniList matches yet. Edit the title and press Enter."),
                );
            } else {
                for (i, hit) in self.match_hits.iter().take(6).enumerate() {
                    let hit_clone = hit.clone();
                    let label = hit
                        .title_english
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&hit.title_romaji)
                        .to_owned();
                    let meta = format!(
                        "{} · {} ch",
                        hit.country_of_origin.as_deref().unwrap_or("JP"),
                        hit.chapters
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "?".into())
                    );
                    hits_col = hits_col.child(
                        div()
                            .p_2()
                            .rounded_md()
                            .bg(theme.background)
                            .border_1()
                            .border_color(theme.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.foreground)
                                            .truncate()
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(meta),
                                    ),
                            )
                            .child(
                                Button::new(SharedString::from(format!("bind-local-al-{i}")))
                                    .xsmall()
                                    .primary()
                                    .label("Link & Track")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.bind_local_to_anilist(hit_clone.clone(), window, cx);
                                    })),
                            ),
                    );
                }
            }

            div()
                .p_3()
                .rounded_xl()
                .bg(theme.muted)
                .border_1()
                .border_color(theme.primary)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.foreground)
                                .child(format!("Match \"{}\" to AniList", series.title)),
                        )
                        .child(
                            Button::new("close-local-matcher")
                                .xsmall()
                                .ghost()
                                .icon(IconName::Close)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.matching_series = None;
                                    this.match_hits.clear();
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.match_input).small()))
                        .child(
                            Button::new("local-match-search")
                                .small()
                                .primary()
                                .label("Search")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.search_anilist_for_local(window, cx);
                                })),
                        ),
                )
                .child(hits_col)
                .into_any_element()
        });

        let list_body: AnyElement = if self.local_series.is_empty() {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_color(theme.muted_foreground)
                .child(Icon::new(IconName::Folder).with_size(px(30.0)))
                .child(
                    div()
                        .text_sm()
                        .child("No local .cbz archives or manga folders found."),
                )
                .child(
                    div()
                        .text_xs()
                        .child("Import .cbz files or drop series folders inside ./data/local/."),
                )
                .into_any_element()
        } else {
            let cards: Vec<AnyElement> = self
                .local_series
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let s_read = s.clone();
                    let s_match = s.clone();
                    let s_add = s.clone();
                    let kind = if s.is_single_archive {
                        "Single .cbz"
                    } else {
                        "Series Folder"
                    };
                    div()
                        .id(SharedString::from(format!("loc-series-{i}")))
                        .p_3()
                        .rounded_lg()
                        .bg(theme.muted)
                        .border_1()
                        .border_color(theme.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.foreground)
                                        .truncate()
                                        .child(s.title.clone()),
                                )
                                .child(
                                    div().text_xs().text_color(theme.muted_foreground).child(
                                        format!("{} · {} chapter(s)", kind, s.chapter_count),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Button::new(SharedString::from(format!("loc-read-{i}")))
                                        .xsmall()
                                        .primary()
                                        .icon(IconName::BookOpen)
                                        .label("Read")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_local_in_reader(s_read.clone(), window, cx);
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("loc-match-{i}")))
                                        .xsmall()
                                        .ghost()
                                        .label("Match AniList")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.start_match_local(s_match.clone(), window, cx);
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("loc-add-{i}")))
                                        .xsmall()
                                        .ghost()
                                        .label("+ Library")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.add_local_as_untracked(s_add.clone(), window, cx);
                                        })),
                                ),
                        )
                        .into_any_element()
                })
                .collect();
            div()
                .id("local-series-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2()
                .children(cards)
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(toolbar)
            .when_some(matcher_panel, |el, panel| el.child(panel))
            .child(list_body)
            .into_any_element()
    }
}

impl Render for DownloadsAndLocalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let tabs = [
            (
                DownloadsTab::Downloaded,
                format!("Downloaded ({})", self.downloads.len()),
            ),
            (
                DownloadsTab::Local,
                format!("Local Library ({})", self.local_series.len()),
            ),
            (
                DownloadsTab::Queue,
                format!("Queue ({})", self.queue.queue.len()),
            ),
        ];

        let top = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .p_1()
                    .rounded_lg()
                    .bg(theme.muted)
                    .children(tabs.into_iter().map(|(t, label)| {
                        Button::new(SharedString::from(format!("dl-tab-{t:?}")))
                            .small()
                            .when_else(self.tab == t, |b| b.primary(), |b| b.ghost())
                            .label(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tab = t;
                                cx.notify();
                            }))
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("dl-open-dir")
                            .small()
                            .ghost()
                            .icon(IconName::FolderOpen)
                            .label("Downloads Folder")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let dir = &this.core.paths.downloads_dir;
                                let _ = std::fs::create_dir_all(dir);
                                if let Err(e) = open::that(dir) {
                                    window.push_notification(
                                        format!("Could not open folder: {e}"),
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(
                        Button::new("dl-refresh")
                            .small()
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .label("Refresh")
                            .disabled(self.queue_loading || self.local_loading)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.refresh_all(window, cx);
                            })),
                    ),
            );

        let body = match self.tab {
            DownloadsTab::Queue => self.render_queue_tab(cx),
            DownloadsTab::Downloaded => self.render_downloaded_tab(cx),
            DownloadsTab::Local => self.render_local_tab(cx),
        };

        div()
            .size_full()
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .child(top)
            .child(body)
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn copy_paths_into_local(sources: &[PathBuf], dest_root: &Path) -> anyhow::Result<usize> {
    std::fs::create_dir_all(dest_root)?;
    let mut imported = 0usize;
    for src in sources {
        let Some(name) = src.file_name() else {
            continue;
        };
        let target = dest_root.join(name);
        if src.is_dir() {
            copy_dir_recursive(src, &target)?;
            imported += 1;
        } else if src.is_file() {
            std::fs::copy(src, &target)?;
            imported += 1;
        }
    }
    Ok(imported)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &target)?;
        } else if p.is_file() {
            std::fs::copy(&p, &target)?;
        }
    }
    Ok(())
}
