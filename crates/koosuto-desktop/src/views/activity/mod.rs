use crate::views::library::state::pick_continue_title;
use gpui::{
    div, prelude::*, px, relative, rgba, AnyElement, Context, EventEmitter, FontWeight,
    MouseButton, SharedString, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
};
use koosuto_core::{
    reading::ContinueReadingItem, service::activity::StatsDashboardPayload,
    updates::UpdateFeedItem, KoosutoCore,
};
use std::sync::Arc;
use tokio::runtime::Handle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityTab {
    History,
    Updates,
    Stats,
}

#[derive(Debug, Clone)]
pub enum ActivityAction {
    Close,
    OpenReader {
        entry_id: i64,
        chapter_id: Option<String>,
        initial_page: Option<usize>,
    },
    InspectEntry(i64),
}

pub struct ActivityStatsDrawer {
    core: Arc<KoosutoCore>,
    rt: Handle,
    title_lang: String,
    offline: bool,
    tab: ActivityTab,

    history: Vec<ContinueReadingItem>,
    history_loading: bool,
    confirm_clear: bool,

    updates: Vec<UpdateFeedItem>,
    updates_loading: bool,
    updates_checked: bool,

    stats: Option<StatsDashboardPayload>,
    stats_loading: bool,
}

impl EventEmitter<ActivityAction> for ActivityStatsDrawer {}

impl ActivityStatsDrawer {
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        title_lang: String,
        offline: bool,
        initial_tab: ActivityTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut drawer = Self {
            core,
            rt,
            title_lang,
            offline,
            tab: initial_tab,
            history: Vec::new(),
            history_loading: false,
            confirm_clear: false,
            updates: Vec::new(),
            updates_loading: false,
            updates_checked: false,
            stats: None,
            stats_loading: false,
        };
        drawer.load_history(cx);
        drawer.load_stats(false, window, cx);
        drawer
    }

    fn load_history(&mut self, cx: &mut Context<Self>) {
        self.history_loading = true;
        let core = self.core.clone();
        let task = self
            .rt
            .spawn_blocking(move || core.get_reading_history(Some(100)));
        cx.spawn(async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |v, cx| {
                v.history_loading = false;
                if let Ok(items) = res {
                    v.history = items;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self.rt.spawn_blocking(move || core.clear_reading_history());
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.confirm_clear = false;
                match res {
                    Ok(()) => {
                        v.history.clear();
                        window.push_notification("Cleared reading history.", cx);
                        v.load_stats(false, window, cx);
                    }
                    Err(e) => window.push_notification(format!("Clear failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.updates_loading || self.offline {
            return;
        }
        self.updates_loading = true;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.check_reading_updates(true).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.updates_loading = false;
                v.updates_checked = true;
                match res {
                    Ok(items) => {
                        let unread_total: usize = items.iter().map(|i| i.unread_count).sum();
                        v.updates = items;
                        window.push_notification(
                            if unread_total > 0 {
                                format!(
                                    "Found {unread_total} unread chapter(s) across Reading titles."
                                )
                            } else {
                                "All Reading titles are up to date.".to_owned()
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

    fn load_stats(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.stats_loading {
            return;
        }
        self.stats_loading = true;
        cx.notify();
        let core = self.core.clone();
        let offline = self.offline;
        let task = self
            .rt
            .spawn(async move { core.get_anilist_manga_stats(Some(force && !offline)).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |v, window, cx| {
                v.stats_loading = false;
                match res {
                    Ok(payload) => v.stats = Some(payload),
                    Err(e) => window.push_notification(format!("Stats failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_history_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{} recent chapter sessions", self.history.len())),
            )
            .child(if self.confirm_clear {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("hist-clear-confirm")
                            .xsmall()
                            .danger()
                            .label("Confirm Clear")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.clear_history(window, cx);
                            })),
                    )
                    .child(
                        Button::new("hist-clear-cancel")
                            .xsmall()
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_clear = false;
                                cx.notify();
                            })),
                    )
            } else {
                div().child(
                    Button::new("hist-clear-btn")
                        .xsmall()
                        .ghost()
                        .icon(IconName::Delete)
                        .label("Clear History")
                        .disabled(self.history.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.confirm_clear = true;
                            cx.notify();
                        })),
                )
            });

        if self.history_loading {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Loading reading history...")
                .into_any_element();
        }

        if self.history.is_empty() {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_3()
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .text_color(theme.muted_foreground)
                        .child(div().text_sm().child("No reading history yet."))
                        .child(div().text_xs().child("Chapters you read will appear here.")),
                )
                .into_any_element();
        }

        let rows: Vec<AnyElement> = self
            .history
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let title = pick_continue_title(item, &self.title_lang).to_owned();
                let ch_lbl = match item.chapter_number {
                    Some(n) if (n - n.round()).abs() < 0.01 => format!("Ch. {}", n.round() as i64),
                    Some(n) => format!("Ch. {n}"),
                    None => item.chapter_title.clone(),
                };
                let page_txt = if item.completed {
                    "Finished".to_owned()
                } else if item.total_pages > 0 {
                    format!("Page {} / {}", item.page_index + 1, item.total_pages)
                } else {
                    format!("Page {}", item.page_index + 1)
                };
                let day_short = item.read_at.get(0..10).unwrap_or(&item.read_at).to_owned();
                let entry_id = item.entry_id;
                let ch_id = item.chapter_id.clone();
                let init_page = (!item.completed).then_some(item.page_index.max(0) as usize);

                div()
                    .id(SharedString::from(format!("hist-row-{idx}")))
                    .p_2p5()
                    .rounded_lg()
                    .bg(theme.muted)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ActivityAction::OpenReader {
                            entry_id,
                            chapter_id: Some(ch_id.clone()),
                            initial_page: init_page,
                        });
                    }))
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
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(format!("{ch_lbl} · {page_txt} · {day_short}")),
                            ),
                    )
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .with_size(px(14.0))
                            .text_color(theme.muted_foreground),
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
                    .id("activity-history-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .pr_1()
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_updates_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                if self.updates_checked {
                    format!("{} title(s) with updates", self.updates.len())
                } else {
                    "Check bound Reading titles for new chapters".into()
                },
            ))
            .child(
                Button::new("act-check-updates")
                    .xsmall()
                    .primary()
                    .icon(IconName::RefreshCw)
                    .label(if self.updates_loading {
                        "Checking..."
                    } else {
                        "Check Now"
                    })
                    .disabled(self.updates_loading || self.offline)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.check_updates(window, cx);
                    })),
            );

        if self.updates.is_empty() {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_3()
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .text_color(theme.muted_foreground)
                        .child(div().text_sm().child(if self.updates_checked {
                            "No unread chapter updates found."
                        } else {
                            "Click \"Check Now\" to scan Reading titles."
                        })),
                )
                .into_any_element();
        }

        let rows: Vec<AnyElement> =
            self.updates
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let entry_id = item.entry_id;
                    let latest = item
                        .latest_validated_chapter
                        .map(|n| format!("Latest Ch. {n:.0}"))
                        .unwrap_or_else(|| "Updated".into());
                    let better = item.better_source_hint.as_ref().map(|h| {
                        format!("Ahead on {} (Ch. {:.0})", h.source_name, h.latest_chapter)
                    });
                    div()
                        .id(SharedString::from(format!("upd-item-{i}")))
                        .p_2p5()
                        .rounded_lg()
                        .bg(theme.muted)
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
                                .gap_0p5()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.foreground)
                                        .truncate()
                                        .child(item.title.clone()),
                                )
                                .child(div().text_xs().text_color(theme.muted_foreground).child(
                                    format!(
                                        "{} · {} · +{} unread",
                                        item.bound_source_name, latest, item.unread_count
                                    ),
                                ))
                                .when_some(better, |el, hint| {
                                    el.child(div().text_xs().text_color(theme.primary).child(hint))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new(SharedString::from(format!("upd-read-{i}")))
                                        .xsmall()
                                        .primary()
                                        .label("Read")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(ActivityAction::OpenReader {
                                                entry_id,
                                                chapter_id: None,
                                                initial_page: None,
                                            });
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("upd-info-{i}")))
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::Info)
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(ActivityAction::InspectEntry(entry_id));
                                        })),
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
                    .id("activity-updates-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .pr_1()
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_stats_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Local reading telemetry & AniList manga statistics"),
            )
            .child(
                Button::new("stats-refresh")
                    .xsmall()
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .label("Refresh")
                    .disabled(self.stats_loading)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.load_stats(true, window, cx);
                    })),
            );

        let Some(payload) = &self.stats else {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_3()
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Loading statistics..."),
                )
                .into_any_element();
        };

        let loc = &payload.local;
        let stat_card = |label: &'static str, value: String, sub: String| {
            div()
                .flex_1()
                .min_w(px(135.0))
                .p_2p5()
                .rounded_lg()
                .bg(theme.muted)
                .border_1()
                .border_color(theme.border)
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.foreground)
                        .child(value),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(sub),
                )
        };

        let total_time = format_duration(loc.total_reading_seconds);
        let week_time = format_duration(loc.reading_seconds_last_7_days);

        // 14-day sparkline
        let max_ch = loc
            .daily_activity
            .iter()
            .map(|d| d.chapters)
            .max()
            .unwrap_or(1)
            .max(1);
        let spark_bars = div()
            .h(px(76.0))
            .px_2()
            .pt_2()
            .pb_1()
            .rounded_lg()
            .bg(theme.muted)
            .border_1()
            .border_color(theme.border)
            .flex()
            .items_end()
            .justify_between()
            .gap_1()
            .children(loc.daily_activity.iter().map(|pt| {
                let h = if pt.chapters == 0 {
                    4.0
                } else {
                    ((pt.chapters as f32 / max_ch as f32) * 44.0).max(8.0)
                };
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .child(div().w_full().h(px(h)).rounded_sm().bg(if pt.chapters > 0 {
                        theme.primary
                    } else {
                        theme.border
                    }))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(pt.label.chars().take(1).collect::<String>()),
                    )
            }));

        // Compact recent 16-week (112-day) activity heatmap from `heatmap_365`
        let recent_days = if loc.heatmap_365.len() > 112 {
            &loc.heatmap_365[loc.heatmap_365.len() - 112..]
        } else {
            &loc.heatmap_365
        };
        let heatmap_cols = div()
            .p_2()
            .rounded_lg()
            .bg(theme.muted)
            .border_1()
            .border_color(theme.border)
            .flex()
            .flex_row()
            .justify_between()
            .gap_1()
            .children(recent_days.chunks(7).map(|week| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(week.iter().map(|day| {
                        let score = day.chapters + (day.active_minutes / 15);
                        let color = match score {
                            0 => theme.background,
                            1 => theme.primary.opacity(0.32),
                            2..=4 => theme.primary.opacity(0.62),
                            _ => theme.primary,
                        };
                        div().size(px(10.0)).rounded_xs().bg(color)
                    }))
            }));

        let mut content = div()
            .id("activity-stats-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .pr_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(stat_card(
                        "Chapters Read",
                        loc.chapters_logged.to_string(),
                        format!(
                            "{} last 7d · {} done",
                            loc.chapters_last_7_days, loc.chapters_completed
                        ),
                    ))
                    .child(stat_card(
                        "Reading Streak",
                        format!("{}d", loc.current_streak_days),
                        format!("Best: {}d", loc.longest_streak_days),
                    ))
                    .child(stat_card(
                        "Active Reading Time",
                        total_time,
                        format!("{week_time} last 7d"),
                    ))
                    .child(stat_card(
                        "Pace & Bookmarks",
                        if loc.avg_pages_per_minute > 0.0 {
                            format!("{:.1} pg/m", loc.avg_pages_per_minute)
                        } else {
                            "—".into()
                        },
                        format!("{} bookmarks", loc.bookmarks_count),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .child("LAST 14 DAYS"),
                    )
                    .child(spark_bars),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .child("16-WEEK ACTIVITY HEATMAP"),
                    )
                    .child(heatmap_cols),
            );

        if let Some(al) = &payload.anilist {
            let max_genre = al.genres.iter().map(|g| g.count).max().unwrap_or(1).max(1);
            content = content
                .child(
                    div()
                        .pt_2()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.primary)
                        .child(format!("ANILIST STATS · @{}", al.username)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(stat_card(
                            "AniList Entries",
                            al.count.to_string(),
                            format!("Mean {:.1}", al.mean_score),
                        ))
                        .child(stat_card(
                            "AniList Chapters",
                            al.chapters_read.to_string(),
                            format!("{} volumes", al.volumes_read),
                        )),
                )
                .when(!al.statuses.is_empty(), |el| {
                    el.child(
                        div()
                            .p_2p5()
                            .rounded_lg()
                            .bg(theme.muted)
                            .border_1()
                            .border_color(theme.border)
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(al.statuses.iter().map(|st| {
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(theme.background)
                                    .text_xs()
                                    .text_color(theme.foreground)
                                    .child(format!("{}: {}", st.status, st.count))
                            })),
                    )
                })
                .when(!al.genres.is_empty(), |el| {
                    el.child(
                        div()
                            .p_3()
                            .rounded_lg()
                            .bg(theme.muted)
                            .border_1()
                            .border_color(theme.border)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child("TOP GENRES"),
                            )
                            .children(al.genres.iter().take(8).map(|g| {
                                let ratio = (g.count as f32 / max_genre as f32).clamp(0.05, 1.0);
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .text_xs()
                                            .child(
                                                div()
                                                    .text_color(theme.foreground)
                                                    .child(g.genre.clone()),
                                            )
                                            .child(div().text_color(theme.muted_foreground).child(
                                                format!("{} · {:.1}★", g.count, g.mean_score),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(4.0))
                                            .rounded_full()
                                            .bg(theme.background)
                                            .overflow_hidden()
                                            .child(
                                                div().h_full().w(relative(ratio)).bg(theme.primary),
                                            ),
                                    )
                            })),
                    )
                });
        }

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(header)
            .child(content)
            .into_any_element()
    }
}

impl Render for ActivityStatsDrawer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = [
            (ActivityTab::History, "History"),
            (ActivityTab::Updates, "Updates"),
            (ActivityTab::Stats, "Stats"),
        ];

        let body = match self.tab {
            ActivityTab::History => self.render_history_tab(cx),
            ActivityTab::Updates => self.render_updates_tab(cx),
            ActivityTab::Stats => self.render_stats_tab(cx),
        };
        let (popover, muted, border, fg, primary) = {
            let t = cx.theme();
            (t.popover, t.muted, t.border, t.foreground, t.primary)
        };

        div()
            .id("activity-drawer-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x0000007a))
            .flex()
            .justify_end()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(ActivityAction::Close)),
            )
            .child(
                div()
                    .id("activity-drawer-panel")
                    .w(px(520.0))
                    .h_full()
                    .p_5()
                    .bg(popover)
                    .border_l_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .gap_4()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(IconName::ChartPie)
                                            .with_size(px(18.0))
                                            .text_color(primary),
                                    )
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(fg)
                                            .child("Activity & Stats"),
                                    ),
                            )
                            .child(
                                Button::new("activity-close")
                                    .small()
                                    .ghost()
                                    .icon(IconName::Close)
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(ActivityAction::Close);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded_lg()
                            .bg(muted)
                            .children(tabs.into_iter().map(|(t, lbl)| {
                                Button::new(SharedString::from(format!("act-tab-{t:?}")))
                                    .small()
                                    .when_else(self.tab == t, |b| b.primary(), |b| b.ghost())
                                    .label(lbl)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.tab = t;
                                        if t == ActivityTab::Updates && !this.updates_checked {
                                            this.check_updates(window, cx);
                                        }
                                        cx.notify();
                                    }))
                            })),
                    )
                    .child(body),
            )
    }
}

pub fn format_duration(seconds: i64) -> String {
    let secs = seconds.max(0);
    let mins = secs / 60;
    let hours = mins / 60;
    let rem_mins = mins % 60;
    if hours > 0 {
        format!("{hours}h {rem_mins}m")
    } else if mins > 0 {
        format!("{mins}m")
    } else {
        format!("{secs}s")
    }
}
