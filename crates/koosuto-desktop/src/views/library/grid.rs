use super::{
    state::{
        can_increment, pick_entry_title, progress_percent, total_chapter_cap, LayoutMode,
        RowGeometry,
    },
    LibraryView,
};
use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb, rgba, AnyElement,
    ClickEvent, Context, FontWeight, Hsla, MouseButton, MouseDownEvent, ObjectFit, SharedString,
};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable};
use koosuto_core::reading::LibraryRow;
use std::path::PathBuf;

pub struct CardDisplayOpts<'a> {
    pub layout: LayoutMode,
    pub geom: RowGeometry,
    pub title_lang: &'a str,
    pub show_unread: bool,
    pub show_country: bool,
    pub show_adult: bool,
    pub show_increment: bool,
    pub show_progress_bars: bool,
    pub batch_mode: bool,
}

#[derive(Clone, Copy)]
struct CardColors {
    surface: Hsla,
    window_bg: Hsla,
    border: Hsla,
    accent: Hsla,
    accent_fg: Hsla,
    fg: Hsla,
    muted_fg: Hsla,
    danger: Hsla,
    warning: Hsla,
}

impl CardColors {
    fn from_cx(cx: &Context<LibraryView>) -> Self {
        let t = cx.theme();
        Self {
            surface: t.muted,
            window_bg: t.background,
            border: t.border,
            accent: t.primary,
            accent_fg: t.primary_foreground,
            fg: t.foreground,
            muted_fg: t.muted_foreground,
            danger: t.danger,
            warning: t.warning,
        }
    }
}

/// Renders one virtualized `uniform_list` row across all 6 library layouts using raw GPUI
/// primitives so 4K 240 Hz scrolling stays within frame budget.
pub fn render_grid_row(
    view: &LibraryView,
    row_idx: usize,
    content_w: f32,
    opts: &CardDisplayOpts<'_>,
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let colors = CardColors::from_cx(cx);
    let cols = opts.geom.cols;
    let start = row_idx * cols;
    let end = (start + cols).min(view.filtered.len());

    if opts.layout == LayoutMode::List {
        let Some(&entry_idx) = view.filtered.get(start) else {
            return div().h(px(opts.geom.card_h)).into_any_element();
        };
        let row = &view.rows[entry_idx];
        let cover = view.cover_loader.path_for(row.entry.id).cloned();
        let selected = view.selected_ids.contains(&row.entry.id);
        let is_first = row_idx == 0;
        let is_last = start + 1 >= view.filtered.len();
        return div()
            .w_full()
            .flex()
            .justify_center()
            .child(render_list_row(
                row, start, content_w, cover, selected, is_first, is_last, opts, colors, cx,
            ))
            .into_any_element();
    }

    let mut cards = Vec::with_capacity(cols);
    for slot in 0..cols {
        let filtered_idx = start + slot;
        if filtered_idx >= end {
            cards.push(
                div()
                    .w(px(opts.geom.card_w))
                    .h(px(opts.geom.card_h))
                    .into_any_element(),
            );
            continue;
        }
        let row = &view.rows[view.filtered[filtered_idx]];
        let cover = view.cover_loader.path_for(row.entry.id).cloned();
        let selected = view.selected_ids.contains(&row.entry.id);
        let card = match opts.layout {
            LayoutMode::Poster => {
                render_poster_card(row, filtered_idx, cover, selected, opts, colors, cx)
            }
            LayoutMode::Detailed => {
                render_detailed_card(row, filtered_idx, cover, selected, opts, colors, cx)
            }
            LayoutMode::Comfortable | LayoutMode::Compact | LayoutMode::Large => {
                render_standard_card(row, filtered_idx, cover, selected, opts, colors, cx)
            }
            LayoutMode::List => unreachable!(),
        };
        cards.push(card);
    }

    div()
        .w_full()
        .pb(px(opts.geom.gap))
        .flex()
        .justify_center()
        .child(
            div()
                .w(px(content_w))
                .flex()
                .flex_row()
                .gap(px(opts.geom.gap))
                .children(cards),
        )
        .into_any_element()
}

fn cover_element(path: Option<PathBuf>, bg: Hsla) -> AnyElement {
    if let Some(path) = path {
        img(path)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    } else {
        div().size_full().bg(bg).into_any_element()
    }
}

fn render_top_badges(
    row: &LibraryRow,
    opts: &CardDisplayOpts<'_>,
    colors: CardColors,
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let entry = &row.entry;
    let entry_id = entry.id;
    let unread = row.unread_count.unwrap_or(0);
    let mut badges = div()
        .absolute()
        .top_2()
        .left_2()
        .max_w(relative(0.84))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1();

    if entry.pinned {
        badges = badges.child(
            div()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .bg(rgba(0x000000c0))
                .text_color(colors.accent)
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .child("★"),
        );
    }
    if opts.show_unread && unread > 0 {
        badges = badges.child(
            div()
                .id(SharedString::from(format!("unread-{entry_id}")))
                .px_1p5()
                .py_0p5()
                .rounded_md()
                .bg(colors.accent)
                .text_color(colors.accent_fg)
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_unread_entry(entry_id, None, window, cx);
                }))
                .child(format!("+{unread} UNREAD")),
        );
    }
    if opts.show_country {
        if let Some(cc) = &entry.country_of_origin {
            badges = badges.child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(rgba(0x000000bf))
                    .text_color(rgb(0xffffff))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(cc.clone()),
            );
        }
    }
    if opts.show_adult && entry.is_adult {
        badges = badges.child(
            div()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .bg(colors.danger)
                .text_color(rgb(0xffffff))
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .child("18+"),
        );
    }
    badges.into_any_element()
}

fn render_selection_badge(selected: bool, colors: CardColors) -> AnyElement {
    div()
        .absolute()
        .top_2()
        .right_2()
        .size(px(22.0))
        .rounded_md()
        .bg(if selected {
            colors.accent
        } else {
            rgba(0x000000b8).into()
        })
        .border_1()
        .border_color(if selected {
            colors.accent
        } else {
            rgba(0xffffff66).into()
        })
        .flex()
        .items_center()
        .justify_center()
        .text_color(if selected {
            colors.accent_fg
        } else {
            rgb(0xffffff).into()
        })
        .when(selected, |el| {
            el.child(Icon::new(IconName::Check).with_size(px(13.0)))
        })
        .into_any_element()
}

fn format_chapter_text(progress: i32, total: Option<i32>) -> String {
    match total.filter(|&t| t > 0) {
        Some(t) => format!("Ch. {progress}/{t}"),
        None => format!("Ch. {progress}"),
    }
}

fn render_poster_card(
    row: &LibraryRow,
    filtered_idx: usize,
    cover: Option<PathBuf>,
    selected: bool,
    opts: &CardDisplayOpts<'_>,
    colors: CardColors,
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let entry = &row.entry;
    let entry_id = entry.id;
    let title = pick_entry_title(entry, opts.title_lang).to_owned();
    let total = total_chapter_cap(row);
    let pct = progress_percent(entry.progress, total);
    let ch_text = format_chapter_text(entry.progress, total);
    let has_new = opts.show_unread && row.unread_count.unwrap_or(0) > 0;
    let source = entry
        .binding
        .as_ref()
        .map(|b| b.source_name.clone())
        .unwrap_or_else(|| "Unbound".to_owned());
    let border_col = if selected || has_new {
        colors.accent
    } else {
        colors.border
    };

    div()
        .id(SharedString::from(format!("card-p-{entry_id}")))
        .relative()
        .w(px(opts.geom.card_w))
        .h(px(opts.geom.card_h))
        .rounded_xl()
        .overflow_hidden()
        .bg(colors.surface)
        .border_1()
        .border_color(border_col)
        .when(selected, |el| el.border_2())
        .hover(|s| s.border_color(colors.accent))
        .cursor_pointer()
        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
            this.on_card_click(entry_id, filtered_idx, ev.modifiers(), window, cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.open_context_menu(entry_id, ev.position, cx);
            }),
        )
        .child(cover_element(cover, colors.surface))
        .child(render_top_badges(row, opts, colors, cx))
        .when(opts.batch_mode || selected, |el| {
            el.child(render_selection_badge(selected, colors))
        })
        .when(
            opts.show_increment && !opts.batch_mode && !selected && can_increment(row),
            |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!("inc-p-{entry_id}")))
                        .absolute()
                        .top_2()
                        .right_2()
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(colors.accent)
                        .text_color(colors.accent_fg)
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.increment_entry(entry_id, window, cx);
                        }))
                        .child("+1"),
                )
            },
        )
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .pt(px(44.0))
                .pb_2p5()
                .px_3()
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(rgba(0x00000000), 0.0),
                    linear_color_stop(rgba(0x000000eb), 1.0),
                ))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xffffff))
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(rgba(0xffffffcc))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(if entry.private_mode {
                                    format!("Private · {source}")
                                } else {
                                    source
                                }),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xffffff))
                                .child(ch_text),
                        ),
                )
                .when(
                    opts.show_progress_bars && total.is_some_and(|t| t > 0),
                    |el| {
                        el.child(
                            div()
                                .w_full()
                                .h(px(4.0))
                                .rounded_full()
                                .bg(rgba(0xffffff33))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(f32::from(pct) / 100.0))
                                        .bg(colors.accent),
                                ),
                        )
                    },
                ),
        )
        .into_any_element()
}

fn render_standard_card(
    row: &LibraryRow,
    filtered_idx: usize,
    cover: Option<PathBuf>,
    selected: bool,
    opts: &CardDisplayOpts<'_>,
    colors: CardColors,
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let entry = &row.entry;
    let entry_id = entry.id;
    let title = pick_entry_title(entry, opts.title_lang).to_owned();
    let total = total_chapter_cap(row);
    let pct = progress_percent(entry.progress, total);
    let ch_text = format_chapter_text(entry.progress, total);
    let has_new = opts.show_unread && row.unread_count.unwrap_or(0) > 0;
    let is_large = opts.layout == LayoutMode::Large;
    let is_compact = opts.layout == LayoutMode::Compact;
    let source = entry
        .binding
        .as_ref()
        .map(|b| b.source_name.clone())
        .unwrap_or_else(|| "Click to match source".to_owned());
    let subtitle = if is_large {
        if entry.title_romaji != title {
            Some(entry.title_romaji.clone())
        } else {
            entry.title_native.clone()
        }
    } else {
        None
    };
    let border_col = if selected || has_new {
        colors.accent
    } else {
        colors.border
    };

    div()
        .id(SharedString::from(format!("card-s-{entry_id}")))
        .w(px(opts.geom.card_w))
        .h(px(opts.geom.card_h))
        .rounded_xl()
        .overflow_hidden()
        .bg(colors.surface)
        .border_1()
        .border_color(border_col)
        .when(selected, |el| el.border_2())
        .hover(|s| s.border_color(colors.accent))
        .cursor_pointer()
        .flex()
        .flex_col()
        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
            this.on_card_click(entry_id, filtered_idx, ev.modifiers(), window, cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.open_context_menu(entry_id, ev.position, cx);
            }),
        )
        .child(
            div()
                .relative()
                .w_full()
                .h(px(opts.geom.cover_h))
                .overflow_hidden()
                .bg(colors.window_bg)
                .child(cover_element(cover, colors.window_bg))
                .child(render_top_badges(row, opts, colors, cx))
                .when(opts.batch_mode || selected, |el| {
                    el.child(render_selection_badge(selected, colors))
                })
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .pt(px(28.0))
                        .pb_2()
                        .px_2p5()
                        .bg(linear_gradient(
                            180.0,
                            linear_color_stop(rgba(0x00000000), 0.0),
                            linear_color_stop(rgba(0x000000dc), 1.0),
                        ))
                        .flex()
                        .items_end()
                        .justify_between()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xffffff))
                                .child(ch_text),
                        )
                        .when(opts.show_increment && can_increment(row), |el| {
                            el.child(
                                div()
                                    .id(SharedString::from(format!("inc-s-{entry_id}")))
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(colors.accent)
                                    .text_color(colors.accent_fg)
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.increment_entry(entry_id, window, cx);
                                    }))
                                    .child("+1"),
                            )
                        }),
                ),
        )
        .when(
            opts.show_progress_bars && total.is_some_and(|t| t > 0),
            |el| {
                el.child(
                    div().w_full().h(px(4.0)).bg(colors.window_bg).child(
                        div()
                            .h_full()
                            .w(relative(f32::from(pct) / 100.0))
                            .bg(colors.accent),
                    ),
                )
            },
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .when_else(is_large, |d| d.p_3(), |d| d.p_2p5())
                .flex()
                .flex_col()
                .justify_between()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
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
                                        .when_else(
                                            is_large,
                                            |d| d.text_sm().font_weight(FontWeight::BOLD),
                                            |d| {
                                                d.when_else(
                                                    is_compact,
                                                    |d| d.text_xs(),
                                                    |d| d.text_xs(),
                                                )
                                                .font_weight(FontWeight::SEMIBOLD)
                                            },
                                        )
                                        .text_color(colors.fg)
                                        .truncate()
                                        .child(title),
                                )
                                .when(is_large, |el| {
                                    el.when_some(entry.score.filter(|&s| s > 0.0), |el, score| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(colors.warning)
                                                .child(format!("★ {score:.1}")),
                                        )
                                    })
                                }),
                        )
                        .when_some(subtitle, |el, sub| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_fg)
                                    .truncate()
                                    .child(sub),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .text_color(colors.muted_fg)
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(if entry.private_mode {
                                    format!("Private · {source}")
                                } else {
                                    source
                                }),
                        )
                        .when(is_large && total.is_some_and(|t| t > 0), |el| {
                            el.child(div().text_xs().child(format!("{pct}%")))
                        }),
                ),
        )
        .into_any_element()
}

fn render_detailed_card(
    row: &LibraryRow,
    filtered_idx: usize,
    cover: Option<PathBuf>,
    selected: bool,
    opts: &CardDisplayOpts<'_>,
    colors: CardColors,
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let entry = &row.entry;
    let entry_id = entry.id;
    let title = pick_entry_title(entry, opts.title_lang).to_owned();
    let subtitle = if entry.title_romaji != title {
        Some(entry.title_romaji.clone())
    } else {
        entry.title_native.clone()
    };
    let total = total_chapter_cap(row);
    let pct = progress_percent(entry.progress, total);
    let ch_text = format_chapter_text(entry.progress, total);
    let unread = row.unread_count.unwrap_or(0);
    let has_new = opts.show_unread && unread > 0;
    let source = entry
        .binding
        .as_ref()
        .map(|b| b.source_name.clone())
        .unwrap_or_else(|| "Unbound".to_owned());
    let border_col = if selected || has_new {
        colors.accent
    } else {
        colors.border
    };

    div()
        .id(SharedString::from(format!("card-d-{entry_id}")))
        .relative()
        .w(px(opts.geom.card_w))
        .h(px(opts.geom.card_h))
        .p_3()
        .rounded_xl()
        .bg(colors.surface)
        .border_1()
        .border_color(border_col)
        .when(selected, |el| el.border_2())
        .hover(|s| s.border_color(colors.accent))
        .cursor_pointer()
        .flex()
        .gap_3()
        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
            this.on_card_click(entry_id, filtered_idx, ev.modifiers(), window, cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.open_context_menu(entry_id, ev.position, cx);
            }),
        )
        .when(opts.batch_mode || selected, |el| {
            el.child(render_selection_badge(selected, colors))
        })
        // Left cover thumbnail
        .child(
            div()
                .relative()
                .w(px(96.0))
                .h(px(144.0))
                .rounded_lg()
                .overflow_hidden()
                .bg(colors.window_bg)
                .flex_shrink_0()
                .child(cover_element(cover, colors.window_bg))
                .when(has_new, |el| {
                    el.child(
                        div()
                            .id(SharedString::from(format!("unread-d-{entry_id}")))
                            .absolute()
                            .top_1p5()
                            .left_1p5()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(colors.accent)
                            .text_color(colors.accent_fg)
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_unread_entry(entry_id, None, window, cx);
                            }))
                            .child(format!("+{unread}")),
                    )
                })
                .when(entry.pinned, |el| {
                    el.child(
                        div()
                            .absolute()
                            .bottom_1p5()
                            .right_1p5()
                            .px_1()
                            .rounded_sm()
                            .bg(rgba(0x000000c0))
                            .text_color(colors.accent)
                            .text_xs()
                            .child("★"),
                    )
                }),
        )
        // Right metadata & progress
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
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.fg)
                                        .truncate()
                                        .child(title),
                                )
                                .when_some(entry.score.filter(|&s| s > 0.0), |el, score| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(colors.warning)
                                            .child(format!("★ {score:.1}")),
                                    )
                                }),
                        )
                        .when_some(subtitle, |el, sub| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_fg)
                                    .truncate()
                                    .child(sub),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .child(div().text_color(colors.muted_fg).truncate().child(source))
                                .when(opts.show_country, |el| {
                                    el.when_some(entry.country_of_origin.clone(), |el, cc| {
                                        el.child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .bg(colors.window_bg)
                                                .text_color(colors.muted_fg)
                                                .child(cc),
                                        )
                                    })
                                })
                                .when(entry.private_mode, |el| {
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(colors.danger.opacity(0.18))
                                            .text_color(colors.danger)
                                            .child("Private"),
                                    )
                                })
                                .when(opts.show_adult && entry.is_adult, |el| {
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(colors.danger.opacity(0.22))
                                            .text_color(colors.danger)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("18+"),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.fg)
                                        .child(ch_text),
                                )
                                .when(total.is_some_and(|t| t > 0), |el| {
                                    el.child(
                                        div().text_color(colors.muted_fg).child(format!("{pct}%")),
                                    )
                                }),
                        )
                        .when(
                            opts.show_progress_bars && (total.is_some() || entry.progress > 0),
                            |el| {
                                let width = if total.is_some_and(|t| t > 0) {
                                    f32::from(pct) / 100.0
                                } else {
                                    0.18
                                };
                                el.child(
                                    div()
                                        .w_full()
                                        .h(px(5.0))
                                        .rounded_full()
                                        .bg(colors.window_bg)
                                        .overflow_hidden()
                                        .child(div().h_full().w(relative(width)).bg(colors.accent)),
                                )
                            },
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(div().text_xs().text_color(colors.muted_fg).child(
                                    if entry.binding.is_some() {
                                        "Chapters"
                                    } else {
                                        "Click to match"
                                    },
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .when(opts.show_increment && can_increment(row), |el| {
                                            el.child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "inc-d-{entry_id}"
                                                    )))
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(colors.window_bg)
                                                    .border_1()
                                                    .border_color(colors.border)
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.increment_entry(
                                                                entry_id, window, cx,
                                                            );
                                                        },
                                                    ))
                                                    .child("+1"),
                                            )
                                        })
                                        .when(unread > 0, |el| {
                                            el.child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "read-d-{entry_id}"
                                                    )))
                                                    .px_2p5()
                                                    .py_0p5()
                                                    .rounded_md()
                                                    .bg(colors.accent)
                                                    .text_color(colors.accent_fg)
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.open_unread_entry(
                                                                entry_id, None, window, cx,
                                                            );
                                                        },
                                                    ))
                                                    .child("Read"),
                                            )
                                        }),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_list_row(
    row: &LibraryRow,
    filtered_idx: usize,
    content_w: f32,
    cover: Option<PathBuf>,
    selected: bool,
    is_first: bool,
    is_last: bool,
    opts: &CardDisplayOpts<'_>,
    colors: CardColors,
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let entry = &row.entry;
    let entry_id = entry.id;
    let title = pick_entry_title(entry, opts.title_lang).to_owned();
    let total = total_chapter_cap(row);
    let ch_text = format_chapter_text(entry.progress, total);
    let unread = row.unread_count.unwrap_or(0);
    let has_new = opts.show_unread && unread > 0;
    let mut meta = entry
        .binding
        .as_ref()
        .map(|b| b.source_name.clone())
        .unwrap_or_else(|| "Unbound — click to match".to_owned());
    if opts.show_country {
        if let Some(cc) = &entry.country_of_origin {
            meta.push_str(" · ");
            meta.push_str(cc);
        }
    }
    if entry.private_mode {
        meta.push_str(" · Private");
    }

    div()
        .id(SharedString::from(format!("row-l-{entry_id}")))
        .w(px(content_w))
        .h(px(opts.geom.card_h))
        .px_3()
        .bg(if selected {
            colors.accent.opacity(0.14)
        } else if has_new {
            colors.accent.opacity(0.05)
        } else {
            colors.surface
        })
        .border_x_1()
        .border_t_1()
        .when(is_last, |d| d.border_b_1().rounded_b_xl())
        .when(is_first, |d| d.rounded_t_xl())
        .border_color(colors.border)
        .when(selected || has_new, |d| {
            d.border_l_2().border_color(colors.accent)
        })
        .hover(|s| s.bg(colors.window_bg.opacity(0.7)))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
            this.on_card_click(entry_id, filtered_idx, ev.modifiers(), window, cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.open_context_menu(entry_id, ev.position, cx);
            }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_3()
                .when(opts.batch_mode || selected, |el| {
                    el.child(
                        div()
                            .size(px(18.0))
                            .rounded_sm()
                            .border_1()
                            .border_color(if selected {
                                colors.accent
                            } else {
                                colors.border
                            })
                            .bg(if selected {
                                colors.accent
                            } else {
                                colors.window_bg
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(colors.accent_fg)
                            .when(selected, |d| {
                                d.child(Icon::new(IconName::Check).with_size(px(11.0)))
                            }),
                    )
                })
                .child(
                    div()
                        .w(px(32.0))
                        .h(px(44.0))
                        .rounded_sm()
                        .overflow_hidden()
                        .bg(colors.window_bg)
                        .border_1()
                        .border_color(colors.border)
                        .flex_shrink_0()
                        .child(cover_element(cover, colors.window_bg)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .when(entry.pinned, |el| {
                                    el.child(div().text_xs().text_color(colors.accent).child("★"))
                                })
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.fg)
                                        .child(title),
                                )
                                .when(has_new, |el| {
                                    el.child(
                                        div()
                                            .id(SharedString::from(format!("unread-l-{entry_id}")))
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(colors.accent)
                                            .text_color(colors.accent_fg)
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.open_unread_entry(entry_id, None, window, cx);
                                            }))
                                            .child(format!("+{unread} UNREAD")),
                                    )
                                })
                                .when(opts.show_adult && entry.is_adult, |el| {
                                    el.child(
                                        div()
                                            .px_1()
                                            .rounded_sm()
                                            .bg(colors.danger.opacity(0.22))
                                            .text_color(colors.danger)
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .child("18+"),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_fg)
                                .truncate()
                                .child(meta),
                        ),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.fg)
                        .child(ch_text),
                )
                .when(opts.show_increment && can_increment(row), |el| {
                    el.child(
                        div()
                            .id(SharedString::from(format!("inc-l-{entry_id}")))
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(colors.accent)
                            .text_color(colors.accent_fg)
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.increment_entry(entry_id, window, cx);
                            }))
                            .child("+1"),
                    )
                }),
        )
        .into_any_element()
}
