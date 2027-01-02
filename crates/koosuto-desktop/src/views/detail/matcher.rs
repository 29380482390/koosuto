use crate::views::library::state::pick_entry_title;
use gpui::{
    div, prelude::*, px, relative, Context, Entity, EventEmitter, FontWeight, MouseButton,
    SharedString, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
    ActiveTheme, Disableable, IconName, Sizable, WindowExt,
};
use koosuto_core::{
    matching::matcher::SourceMatchCandidate,
    trackers::{suwayomi::TrackSearchHit, LibraryEntry, SourceBindingInfo},
    updates::ExtensionHealthItem,
    KoosutoCore,
};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, Semaphore},
};

#[derive(Debug, Clone)]
pub enum MatcherModalEvent {
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowStatus {
    Pending,
    Searching,
    Matched,
    NoneFound,
    Error,
}

struct AutoMatchRow {
    entry: LibraryEntry,
    status: RowStatus,
    candidates: Vec<SourceMatchCandidate>,
    selected_idx: usize,
    checked: bool,
    error: Option<String>,
}

pub struct AutoMatchModal {
    core: Arc<KoosutoCore>,
    rt: Handle,
    title_lang: String,
    rows: Vec<AutoMatchRow>,
    done_count: usize,
    running: bool,
    binding: bool,
    cancelled: Arc<AtomicBool>,
}

impl EventEmitter<MatcherModalEvent> for AutoMatchModal {}

impl Drop for AutoMatchModal {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl AutoMatchModal {
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        unbound_entries: Vec<LibraryEntry>,
        title_lang: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let rows: Vec<AutoMatchRow> = unbound_entries
            .into_iter()
            .map(|entry| AutoMatchRow {
                entry,
                status: RowStatus::Pending,
                candidates: Vec::new(),
                selected_idx: 0,
                checked: false,
                error: None,
            })
            .collect();
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut modal = Self {
            core,
            rt,
            title_lang,
            rows,
            done_count: 0,
            running: false,
            binding: false,
            cancelled,
        };
        modal.start_scan(cx);
        modal
    }

    fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        self.running = true;
        let ids: Vec<(usize, i64)> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (i, r.entry.id))
            .collect();
        let (tx, mut rx) =
            mpsc::unbounded_channel::<(usize, Result<Vec<SourceMatchCandidate>, String>)>();
        let sem = Arc::new(Semaphore::new(3));
        let core = self.core.clone();
        let cancel = self.cancelled.clone();
        let rt_h = self.rt.clone();
        self.rt.spawn(async move {
            for (idx, entry_id) in ids {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(permit) = sem.clone().acquire_owned().await else {
                    break;
                };
                let core = core.clone();
                let tx = tx.clone();
                let cancel = cancel.clone();
                rt_h.spawn(async move {
                    let _permit = permit;
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let res = core
                        .search_sources_for_entry(entry_id, None)
                        .await
                        .map(|mut c| {
                            c.truncate(6);
                            c
                        })
                        .map_err(|e| e.to_string());
                    let _ = tx.send((idx, res));
                });
            }
        });
        for r in &mut self.rows {
            r.status = RowStatus::Searching;
        }
        cx.spawn(async move |this, cx| {
            while let Some((idx, res)) = rx.recv().await {
                let ok = this.update(cx, |m, cx| {
                    m.done_count += 1;
                    if let Some(row) = m.rows.get_mut(idx) {
                        match res {
                            Ok(cands) if !cands.is_empty() => {
                                row.checked = cands[0].similarity_score >= 0.65;
                                row.candidates = cands;
                                row.selected_idx = 0;
                                row.status = RowStatus::Matched;
                            }
                            Ok(_) => row.status = RowStatus::NoneFound,
                            Err(e) => {
                                row.status = RowStatus::Error;
                                row.error = Some(e);
                            }
                        }
                    }
                    if m.done_count >= m.rows.len() {
                        m.running = false;
                    }
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
            let _ = this.update(cx, |m, cx| {
                m.running = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn bind_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.binding {
            return;
        }
        let pairs: Vec<(i64, SourceBindingInfo)> = self
            .rows
            .iter()
            .filter_map(|r| {
                if !r.checked {
                    return None;
                }
                let c = r.candidates.get(r.selected_idx)?;
                Some((
                    r.entry.id,
                    SourceBindingInfo {
                        provider_type: c.provider_type.clone(),
                        source_id: c.source_id.clone(),
                        source_name: c.source_name.clone(),
                        manga_id: c.manga_id.clone(),
                        manga_url: c.manga_url.clone(),
                        manga_title: c.manga_title.clone(),
                        bound_at: chrono::Utc::now().to_rfc3339(),
                    },
                ))
            })
            .collect();
        if pairs.is_empty() {
            return;
        }
        self.binding = true;
        cx.notify();
        let count = pairs.len();
        let core = self.core.clone();
        let task = self.rt.spawn_blocking(move || {
            for (id, b) in pairs {
                let _ = core.bind_manga_source(id, b);
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let _ = task.await;
            let _ = this.update_in(cx, |m, window, cx| {
                m.binding = false;
                window.push_notification(format!("Bound {count} manga source(s)."), cx);
                cx.emit(MatcherModalEvent::Close);
            });
        })
        .detach();
    }
}

impl Render for AutoMatchModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let total = self.rows.len();
        let selected_count = self
            .rows
            .iter()
            .filter(|r| r.checked && r.candidates.get(r.selected_idx).is_some())
            .count();
        let pct = if total > 0 {
            (self.done_count as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };

        div()
            .id("automatch-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x000000a0))
            .flex()
            .items_center()
            .justify_center()
            .p_5()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(MatcherModalEvent::Close)),
            )
            .child(
                div()
                    .id("automatch-panel")
                    .w(px(760.0))
                    .max_w_full()
                    .h(px(620.0))
                    .max_h_full()
                    .p_5()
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
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .child(format!("Auto-Match Unbound Titles ({total})")),
                            )
                            .child(
                                Button::new("am-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(MatcherModalEvent::Close);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(theme.muted_foreground).child(
                                if self.running {
                                    format!(
                                        "Scanning installed sources… {} / {total}",
                                        self.done_count
                                    )
                                } else {
                                    format!("Scan complete · {selected_count} selected to bind")
                                },
                            ))
                            .child(
                                div()
                                    .w_full()
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(theme.background)
                                    .overflow_hidden()
                                    .child(div().h_full().w(relative(pct)).bg(theme.primary)),
                            ),
                    )
                    .child(
                        div()
                            .id("automatch-rows")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .rounded_xl()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .flex()
                            .flex_col()
                            .children(self.rows.iter().enumerate().map(|(idx, row)| {
                                let title =
                                    pick_entry_title(&row.entry, &self.title_lang).to_owned();
                                let cand_count = row.candidates.len();
                                let selected_label =
                                    row.candidates.get(row.selected_idx).map(|c| {
                                        format!(
                                            "{} ({:.0}%{})",
                                            c.source_name,
                                            c.similarity_score * 100.0,
                                            c.latest_chapter
                                                .map(|n| format!(" · Ch. {n}"))
                                                .unwrap_or_default()
                                        )
                                    });
                                div()
                                    .px_3()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(theme.border)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                Checkbox::new(SharedString::from(format!(
                                                    "am-chk-{idx}"
                                                )))
                                                .checked(row.checked)
                                                .disabled(cand_count == 0)
                                                .on_click(cx.listener(move |this, &v, _, cx| {
                                                    if let Some(r) = this.rows.get_mut(idx) {
                                                        r.checked = v;
                                                        cx.notify();
                                                    }
                                                })),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .truncate()
                                                    .child(title),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(match row.status {
                                                        RowStatus::Matched => theme.primary,
                                                        RowStatus::Error => theme.danger,
                                                        _ => theme.muted_foreground,
                                                    })
                                                    .child(match row.status {
                                                        RowStatus::Pending => "Queued".into(),
                                                        RowStatus::Searching => "Searching…".into(),
                                                        RowStatus::NoneFound => "No match".into(),
                                                        RowStatus::Error => row
                                                            .error
                                                            .clone()
                                                            .unwrap_or_else(|| "Error".into()),
                                                        RowStatus::Matched => selected_label
                                                            .unwrap_or_else(|| "Matched".into()),
                                                    }),
                                            )
                                            .when(cand_count > 1, |el| {
                                                el.child(
                                                    Button::new(SharedString::from(format!(
                                                        "am-next-{idx}"
                                                    )))
                                                    .ghost()
                                                    .xsmall()
                                                    .label(format!(
                                                        "{}/{cand_count}",
                                                        row.selected_idx + 1
                                                    ))
                                                    .tooltip("Cycle alternate match candidate")
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(r) = this.rows.get_mut(idx) {
                                                            r.selected_idx = (r.selected_idx + 1)
                                                                % r.candidates.len();
                                                            cx.notify();
                                                        }
                                                    })),
                                                )
                                            }),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                Button::new("am-cancel")
                                    .outline()
                                    .small()
                                    .label("Close")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(MatcherModalEvent::Close);
                                    })),
                            )
                            .child(
                                Button::new("am-bind")
                                    .primary()
                                    .small()
                                    .disabled(self.binding || selected_count == 0)
                                    .label(if self.binding {
                                        "Binding…".to_owned()
                                    } else {
                                        format!("Bind {selected_count} Selected")
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.bind_selected(window, cx);
                                    })),
                            ),
                    ),
            )
    }
}

pub struct RetrackUntrackedModal {
    core: Arc<KoosutoCore>,
    rt: Handle,
    title_lang: String,
    entries: Vec<LibraryEntry>,
    selected_entry_id: Option<i64>,
    show_ignored: bool,
    query_input: Entity<InputState>,
    hits: Vec<TrackSearchHit>,
    searching: bool,
    busy: bool,
}

impl EventEmitter<MatcherModalEvent> for RetrackUntrackedModal {}

impl RetrackUntrackedModal {
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        all_entries: Vec<LibraryEntry>,
        focus_entry_id: Option<i64>,
        title_lang: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let entries: Vec<LibraryEntry> = all_entries
            .into_iter()
            .filter(|e| e.suwayomi.as_ref().is_some_and(|s| !s.tracked))
            .collect();
        let initial_id = focus_entry_id.or_else(|| {
            entries
                .iter()
                .find(|e| e.suwayomi.as_ref().is_some_and(|s| !s.track_ignored))
                .or_else(|| entries.first())
                .map(|e| e.id)
        });
        let initial_q = initial_id
            .and_then(|id| entries.iter().find(|e| e.id == id))
            .map(|e| pick_entry_title(e, &title_lang).to_owned())
            .unwrap_or_default();
        let query_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("Alternate AniList title...");
            if !initial_q.is_empty() {
                s.set_value(initial_q.clone(), window, cx);
            }
            s
        });
        cx.subscribe_in(&query_input, window, |this, _, ev, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.run_search(window, cx);
            }
        })
        .detach();
        let mut modal = Self {
            core,
            rt,
            title_lang,
            entries,
            selected_entry_id: initial_id,
            show_ignored: false,
            query_input,
            hits: Vec::new(),
            searching: false,
            busy: false,
        };
        if modal.selected_entry_id.is_some() {
            modal.run_search(window, cx);
        }
        modal
    }

    fn select_entry(&mut self, entry_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_entry_id = Some(entry_id);
        if let Some(e) = self.entries.iter().find(|e| e.id == entry_id) {
            let title = pick_entry_title(e, &self.title_lang).to_owned();
            self.query_input
                .update(cx, |s, cx| s.set_value(title, window, cx));
        }
        self.run_search(window, cx);
    }

    fn run_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query_input.read(cx).value().trim().to_owned();
        if query.is_empty() {
            return;
        }
        let ref_title = self
            .selected_entry_id
            .and_then(|id| self.entries.iter().find(|e| e.id == id))
            .map(|e| pick_entry_title(e, &self.title_lang).to_owned());
        self.searching = true;
        self.hits.clear();
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.suwayomi_search_anilist_tracker(query, ref_title).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| {
                m.searching = false;
                match res {
                    Ok(hits) => m.hits = hits,
                    Err(e) => window.push_notification(format!("Tracker search failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn bind_hit(&mut self, remote_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry_id) = self.selected_entry_id else {
            return;
        };
        self.busy = true;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.suwayomi_bind_anilist_track(entry_id, remote_id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |m, window, cx| {
                m.busy = false;
                match res {
                    Ok(()) => {
                        m.entries.retain(|e| e.id != entry_id);
                        m.hits.clear();
                        window.push_notification("Linked Suwayomi manga to AniList.", cx);
                        if let Some(next_id) = m.entries.first().map(|e| e.id) {
                            m.select_entry(next_id, window, cx);
                        } else {
                            cx.emit(MatcherModalEvent::Close);
                        }
                    }
                    Err(e) => window.push_notification(format!("Track link failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_ignore(&mut self, ignored: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry_id) = self.selected_entry_id else {
            return;
        };
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.suwayomi_set_track_ignored(entry_id, ignored));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(())) = task.await {
                let _ = this.update_in(cx, |m, window, cx| {
                    if let Some(e) = m.entries.iter_mut().find(|e| e.id == entry_id) {
                        if let Some(s) = &mut e.suwayomi {
                            s.track_ignored = ignored;
                        }
                    }
                    window.push_notification(
                        if ignored {
                            "Marked as not on AniList."
                        } else {
                            "Restored to untracked queue."
                        },
                        cx,
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for RetrackUntrackedModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let visible: Vec<&LibraryEntry> = self
            .entries
            .iter()
            .filter(|e| {
                let ignored = e.suwayomi.as_ref().is_some_and(|s| s.track_ignored);
                self.show_ignored || !ignored
            })
            .collect();
        let selected_ignored = self
            .selected_entry_id
            .and_then(|id| self.entries.iter().find(|e| e.id == id))
            .and_then(|e| e.suwayomi.as_ref())
            .is_some_and(|s| s.track_ignored);

        div()
            .id("retrack-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x000000a0))
            .flex()
            .items_center()
            .justify_center()
            .p_5()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(MatcherModalEvent::Close)),
            )
            .child(
                div()
                    .id("retrack-panel")
                    .w(px(860.0))
                    .max_w_full()
                    .h(px(600.0))
                    .max_h_full()
                    .p_5()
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
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Retrack Untracked Suwayomi Manga"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Checkbox::new("rt-show-ignored")
                                            .checked(self.show_ignored)
                                            .label("Show ignored")
                                            .on_click(cx.listener(|this, &v, _, cx| {
                                                this.show_ignored = v;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("rt-close")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Close)
                                            .on_click(cx.listener(|_, _, _, cx| {
                                                cx.emit(MatcherModalEvent::Close);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .gap_3()
                            // Left list of untracked entries
                            .child(
                                div()
                                    .id("rt-left")
                                    .w(px(260.0))
                                    .h_full()
                                    .overflow_y_scroll()
                                    .rounded_xl()
                                    .border_1()
                                    .border_color(theme.border)
                                    .bg(theme.background)
                                    .p_1p5()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(visible.into_iter().map(|e| {
                                        let id = e.id;
                                        let active = self.selected_entry_id == Some(id);
                                        let title =
                                            pick_entry_title(e, &self.title_lang).to_owned();
                                        Button::new(SharedString::from(format!("rt-e-{id}")))
                                            .small()
                                            .when_else(active, |b| b.primary(), |b| b.ghost())
                                            .label(title)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.select_entry(id, window, cx);
                                            }))
                                    })),
                            )
                            // Right AniList tracker search results
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .child(Input::new(&self.query_input).small()),
                                            )
                                            .child(
                                                Button::new("rt-search")
                                                    .primary()
                                                    .small()
                                                    .disabled(self.searching)
                                                    .icon(IconName::Search)
                                                    .label("Search")
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.run_search(window, cx);
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new("rt-ignore")
                                                    .outline()
                                                    .small()
                                                    .label(if selected_ignored {
                                                        "Restore"
                                                    } else {
                                                        "Not on AniList"
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.toggle_ignore(
                                                                !selected_ignored,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("rt-hits")
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_y_scroll()
                                            .flex()
                                            .flex_col()
                                            .gap_1p5()
                                            .when(self.searching, |el| {
                                                el.child(
                                                    div()
                                                        .py_6()
                                                        .text_center()
                                                        .text_xs()
                                                        .text_color(theme.muted_foreground)
                                                        .child("Searching AniList tracker…"),
                                                )
                                            })
                                            .children(self.hits.iter().enumerate().map(
                                                |(i, hit)| {
                                                    let rid = hit.remote_id.clone();
                                                    let conf =
                                                        (hit.confidence * 100.0).round() as u32;
                                                    div()
                                                        .p_2p5()
                                                        .rounded_xl()
                                                        .bg(theme.background)
                                                        .border_1()
                                                        .border_color(theme.border)
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .flex_1()
                                                                .flex()
                                                                .flex_col()
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(
                                                                            FontWeight::SEMIBOLD,
                                                                        )
                                                                        .truncate()
                                                                        .child(format!(
                                                                            "{} ({conf}%)",
                                                                            hit.title
                                                                        )),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(
                                                                            theme.muted_foreground,
                                                                        )
                                                                        .truncate()
                                                                        .child(format!(
                                                                            "{} · {} ch",
                                                                            hit.publishing_status
                                                                                .as_deref()
                                                                                .unwrap_or("MANGA"),
                                                                            hit.total_chapters
                                                                                .map(|c| c
                                                                                    .to_string())
                                                                                .unwrap_or_else(
                                                                                    || "?".into()
                                                                                )
                                                                        )),
                                                                ),
                                                        )
                                                        .child(
                                                            Button::new(SharedString::from(
                                                                format!("rt-link-{i}"),
                                                            ))
                                                            .primary()
                                                            .xsmall()
                                                            .disabled(self.busy)
                                                            .label("Link")
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.bind_hit(
                                                                        rid.clone(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            )),
                                                        )
                                                },
                                            )),
                                    ),
                            ),
                    ),
            )
    }
}

struct MigrateProposal {
    entry: LibraryEntry,
    candidates: Vec<SourceMatchCandidate>,
    selected_idx: usize,
    checked: bool,
}

pub struct BulkMigrateModal {
    core: Arc<KoosutoCore>,
    rt: Handle,
    title_lang: String,
    all_entries: Vec<LibraryEntry>,
    sources: Vec<(String, String, usize, i64)>, // (source_id, name, entry_count, error_count)
    selected_source_id: Option<String>,
    proposals: Vec<MigrateProposal>,
    scanning: bool,
    migrating: bool,
}

impl EventEmitter<MatcherModalEvent> for BulkMigrateModal {}

impl BulkMigrateModal {
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        all_entries: Vec<LibraryEntry>,
        health: Vec<ExtensionHealthItem>,
        initial_source_id: Option<String>,
        title_lang: String,
    ) -> Self {
        let mut by_source: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for e in &all_entries {
            if let Some(b) = &e.binding {
                if b.provider_type != "local" {
                    let entry = by_source
                        .entry(b.source_id.clone())
                        .or_insert_with(|| (b.source_name.clone(), 0));
                    entry.1 += 1;
                }
            }
        }
        let mut sources: Vec<(String, String, usize, i64)> = by_source
            .into_iter()
            .map(|(sid, (name, count))| {
                let errs = health
                    .iter()
                    .find(|h| h.source_id == sid)
                    .map(|h| h.error_count)
                    .unwrap_or(0);
                (sid, name, count, errs)
            })
            .collect();
        sources.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| b.2.cmp(&a.2)));
        let selected_source_id = initial_source_id
            .filter(|id| sources.iter().any(|s| &s.0 == id))
            .or_else(|| sources.first().map(|s| s.0.clone()));
        Self {
            core,
            rt,
            title_lang,
            all_entries,
            sources,
            selected_source_id,
            proposals: Vec::new(),
            scanning: false,
            migrating: false,
        }
    }

    fn scan_replacements(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old_source_id) = self.selected_source_id.clone() else {
            return;
        };
        let affected: Vec<LibraryEntry> = self
            .all_entries
            .iter()
            .filter(|e| {
                e.binding
                    .as_ref()
                    .is_some_and(|b| b.source_id == old_source_id)
            })
            .cloned()
            .collect();
        if affected.is_empty() {
            return;
        }
        self.scanning = true;
        self.proposals.clear();
        cx.notify();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            let mut out = Vec::with_capacity(affected.len());
            for entry in affected {
                let cands: Vec<SourceMatchCandidate> = core
                    .search_sources_for_entry(entry.id, None)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| c.source_id != old_source_id)
                    .take(5)
                    .collect();
                let checked = cands.first().is_some_and(|c| c.similarity_score >= 0.65);
                out.push(MigrateProposal {
                    entry,
                    candidates: cands,
                    selected_idx: 0,
                    checked,
                });
            }
            out
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(props) = task.await {
                let _ = this.update(cx, |m, cx| {
                    m.scanning = false;
                    m.proposals = props;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn apply_migration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let jobs: Vec<(i64, SourceBindingInfo)> = self
            .proposals
            .iter()
            .filter_map(|p| {
                if !p.checked {
                    return None;
                }
                let c = p.candidates.get(p.selected_idx)?;
                Some((
                    p.entry.id,
                    SourceBindingInfo {
                        provider_type: c.provider_type.clone(),
                        source_id: c.source_id.clone(),
                        source_name: c.source_name.clone(),
                        manga_id: c.manga_id.clone(),
                        manga_url: c.manga_url.clone(),
                        manga_title: c.manga_title.clone(),
                        bound_at: chrono::Utc::now().to_rfc3339(),
                    },
                ))
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        self.migrating = true;
        cx.notify();
        let count = jobs.len();
        let core = self.core.clone();
        let task = self.rt.spawn_blocking(move || {
            for (id, b) in jobs {
                let _ = core.bind_manga_source(id, b);
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let _ = task.await;
            let _ = this.update_in(cx, |m, window, cx| {
                m.migrating = false;
                window.push_notification(format!("Migrated {count} title(s) to new sources."), cx);
                cx.emit(MatcherModalEvent::Close);
            });
        })
        .detach();
    }
}

impl Render for BulkMigrateModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let ready_count = self
            .proposals
            .iter()
            .filter(|p| p.checked && p.candidates.get(p.selected_idx).is_some())
            .count();

        div()
            .id("migrate-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x000000a0))
            .flex()
            .items_center()
            .justify_center()
            .p_5()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(MatcherModalEvent::Close)),
            )
            .child(
                div()
                    .id("migrate-panel")
                    .w(px(780.0))
                    .max_w_full()
                    .h(px(620.0))
                    .max_h_full()
                    .p_5()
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
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Bulk Migrate Source"),
                            )
                            .child(
                                Button::new("mig-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(MatcherModalEvent::Close);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .children(self.sources.iter().map(|(sid, name, count, errs)| {
                                let active =
                                    self.selected_source_id.as_deref() == Some(sid.as_str());
                                let chosen = sid.clone();
                                let label = if *errs > 0 {
                                    format!("{name} ({count}) · {errs} err")
                                } else {
                                    format!("{name} ({count})")
                                };
                                Button::new(SharedString::from(format!("mig-src-{sid}")))
                                    .xsmall()
                                    .when_else(active, |b| b.primary(), |b| b.outline())
                                    .label(label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected_source_id = Some(chosen.clone());
                                        this.proposals.clear();
                                        cx.notify();
                                    }))
                            }))
                            .child(
                                Button::new("mig-scan")
                                    .primary()
                                    .small()
                                    .disabled(self.scanning || self.selected_source_id.is_none())
                                    .icon(IconName::Search)
                                    .label(if self.scanning {
                                        "Scanning…"
                                    } else {
                                        "Scan Replacements"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.scan_replacements(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("mig-rows")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .rounded_xl()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .flex()
                            .flex_col()
                            .when(self.proposals.is_empty(), |el| {
                                el.child(
                                    div()
                                        .py_8()
                                        .text_center()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(if self.scanning {
                                            "Searching healthy replacement sources…"
                                        } else {
                                            "Pick a source above and click Scan Replacements."
                                        }),
                                )
                            })
                            .children(self.proposals.iter().enumerate().map(|(idx, p)| {
                                let title = pick_entry_title(&p.entry, &self.title_lang).to_owned();
                                let count = p.candidates.len();
                                let chosen = p.candidates.get(p.selected_idx).map(|c| {
                                    format!(
                                        "{}{}",
                                        c.source_name,
                                        c.latest_chapter
                                            .map(|n| format!(" · Ch. {n}"))
                                            .unwrap_or_default()
                                    )
                                });
                                div()
                                    .px_3()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(theme.border)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                Checkbox::new(SharedString::from(format!(
                                                    "mig-chk-{idx}"
                                                )))
                                                .checked(p.checked)
                                                .disabled(count == 0)
                                                .on_click(cx.listener(move |this, &v, _, cx| {
                                                    if let Some(row) = this.proposals.get_mut(idx) {
                                                        row.checked = v;
                                                        cx.notify();
                                                    }
                                                })),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .truncate()
                                                    .child(format!(
                                                        "{title} (Ch. {})",
                                                        p.entry.progress
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if count > 0 {
                                                        theme.primary
                                                    } else {
                                                        theme.warning
                                                    })
                                                    .child(chosen.unwrap_or_else(|| {
                                                        "No replacement found".into()
                                                    })),
                                            )
                                            .when(count > 1, |el| {
                                                el.child(
                                                    Button::new(SharedString::from(format!(
                                                        "mig-next-{idx}"
                                                    )))
                                                    .ghost()
                                                    .xsmall()
                                                    .label(format!(
                                                        "{}/{count}",
                                                        p.selected_idx + 1
                                                    ))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(row) =
                                                            this.proposals.get_mut(idx)
                                                        {
                                                            row.selected_idx = (row.selected_idx
                                                                + 1)
                                                                % row.candidates.len();
                                                            cx.notify();
                                                        }
                                                    })),
                                                )
                                            }),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                Button::new("mig-cancel")
                                    .outline()
                                    .small()
                                    .label("Close")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(MatcherModalEvent::Close);
                                    })),
                            )
                            .child(
                                Button::new("mig-apply")
                                    .primary()
                                    .small()
                                    .disabled(self.migrating || ready_count == 0)
                                    .label(if self.migrating {
                                        "Migrating…".to_owned()
                                    } else {
                                        format!("Migrate {ready_count} Selected")
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_migration(window, cx);
                                    })),
                            ),
                    ),
            )
    }
}
