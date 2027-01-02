use super::{
    state::{
        format_chapter_label, format_key_label, parse_hex_rgb, ReaderMode, ZoomMode,
        BACKDROP_SWATCHES,
    },
    MangaReaderView,
};
use crate::views::library::state::READER_PRESETS;
use gpui::{
    div, prelude::*, px, rgb, rgba, uniform_list, AnyElement, Context, FontWeight, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, SharedString, Size, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::Input,
    ActiveTheme, Disableable, Icon, IconName, Sizable,
};

pub fn render_reader_hud(
    view: &mut MangaReaderView,
    viewport: Size<Pixels>,
    window: &mut Window,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    let vw = f32::from(viewport.width).max(320.0);
    let hud_visible = view.is_hud_visible();
    let mut overlay = div().absolute().inset_0();

    // Subtle page counter pill when HUD is hidden and `reader_show_page_numbers` is enabled.
    if !hud_visible && view.settings.reader_show_page_numbers && !view.pages.is_empty() {
        overlay = overlay.child(
            div()
                .absolute()
                .bottom_3()
                .right_4()
                .px_2p5()
                .py_1()
                .rounded_full()
                .bg(rgba(0x00000099))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(0xffffffd8))
                .child(format!("{} / {}", view.current_page + 1, view.pages.len())),
        );
    }

    // Hold-U comparison badge.
    if view.compare_original && view.upscale_mode != "off" {
        overlay = overlay.child(
            div()
                .absolute()
                .top_16()
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .bg(rgba(0x000000cc))
                        .border_1()
                        .border_color(rgba(0xffffff33))
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xffffff))
                        .child("Comparing Original · Release U for Upscaled"),
                ),
        );
    }

    // Compact Auto-Scroll status pill when active and HUD is hidden.
    if view.auto_scroll_active && !hud_visible {
        let speed = view.auto_scroll_speed;
        overlay = overlay.child(
            div()
                .id("autoscroll-pill")
                .absolute()
                .bottom_3()
                .left_4()
                .px_3()
                .py_1()
                .rounded_full()
                .bg(rgba(0x000000b8))
                .border_1()
                .border_color(rgba(0xffffff26))
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(rgb(0xffffff))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_auto_scroll(window, cx);
                }))
                .child(Icon::new(IconName::Pause).with_size(px(12.0)))
                .child(format!("Auto-Scroll {speed:.1}× · click or G to pause")),
        );
    }

    // Sync toast pill when HUD is hidden.
    if !hud_visible {
        if let Some(ref badge) = view.sync_badge {
            overlay = overlay.child(
                div()
                    .absolute()
                    .top_4()
                    .right_4()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(rgba(0x000000bf))
                    .border_1()
                    .border_color(rgba(0xffffff26))
                    .text_xs()
                    .text_color(rgb(0xffffff))
                    .child(badge.clone()),
            );
        }
    }

    if hud_visible {
        overlay = overlay
            .child(render_top_bar(view, vw, window, cx))
            .child(render_bottom_bar(view, vw, cx));
    }

    if view.show_chapter_picker {
        overlay = overlay.child(render_chapter_picker(view, cx));
    }
    if view.show_bookmarks {
        overlay = overlay.child(render_bookmarks_drawer(view, cx));
    }
    if view.show_settings {
        overlay = overlay.child(render_settings_drawer(view, cx));
    }

    overlay.into_any_element()
}

fn render_top_bar(
    view: &MangaReaderView,
    vw: f32,
    window: &Window,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    let theme = cx.theme();
    let compact = vw < 1180.0;
    let ch_label = view
        .session
        .current_chapter()
        .map(|c| {
            let short = format_chapter_label(c);
            if compact || c.raw_name.is_empty() || c.raw_name == short {
                short
            } else {
                format!("{short} · {}", c.raw_name)
            }
        })
        .unwrap_or_else(|| "Chapter".into());

    let is_bookmarked = view.current_page_bookmark().is_some();
    let is_fs = window.is_fullscreen();
    let current_zoom_pct = if view.mode.is_long_strip() {
        (view.strip_zoom * 100.0).round() as i32
    } else {
        (view.paged_zoom * 100.0).round() as i32
    };

    let left = div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(
            Button::new("reader-back")
                .ghost()
                .small()
                .icon(IconName::ArrowLeft)
                .when(!compact, |b| b.label("Library"))
                .tooltip("Back to Library · Esc")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_reader(window, cx);
                })),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .max_w(px(if compact { 200.0 } else { 320.0 }))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .truncate()
                        .child(view.session.title.clone()),
                )
                .child(
                    div()
                        .id("reader-ch-trigger")
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_chapter_picker = !this.show_chapter_picker;
                            cx.notify();
                        }))
                        .child(div().truncate().child(ch_label))
                        .child(Icon::new(IconName::ChevronDown).with_size(px(12.0))),
                ),
        );

    let mode_pills = div()
        .flex()
        .items_center()
        .gap_0p5()
        .p_0p5()
        .rounded_lg()
        .bg(theme.muted)
        .children(ReaderMode::ALL.map(|m| {
            Button::new(SharedString::from(format!("mode-{}", m.as_str())))
                .xsmall()
                .when_else(view.mode == m, |b| b.primary(), |b| b.ghost())
                .label(m.short_label())
                .tooltip(m.label())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_mode(m, window, cx);
                }))
        }));

    let mut center = div().flex().items_center().gap_2().child(mode_pills);

    if view.mode.is_spread() {
        center = center.child(
            Button::new("reader-cover-offset")
                .xsmall()
                .when_else(view.cover_offset, |b| b.primary(), |b| b.ghost())
                .label("Cover Solo")
                .tooltip("Render page 1 solo in Spread mode · C")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_cover_offset(cx);
                })),
        );
    }

    if !view.mode.is_long_strip() {
        center = center.child(
            div()
                .flex()
                .items_center()
                .gap_0p5()
                .p_0p5()
                .rounded_lg()
                .bg(theme.muted)
                .children(ZoomMode::ALL.map(|z| {
                    Button::new(SharedString::from(format!("zoom-{}", z.as_str())))
                        .xsmall()
                        .when_else(view.zoom_mode == z, |b| b.primary(), |b| b.ghost())
                        .label(z.label())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_zoom_mode(z, cx);
                        }))
                })),
        );
    }

    if current_zoom_pct != 100 {
        center = center.child(
            Button::new("reader-zoom-reset")
                .xsmall()
                .ghost()
                .label(format!("{current_zoom_pct}%"))
                .tooltip("Reset zoom & pan")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reset_zoom_pan(cx);
                })),
        );
    }

    let up_label = match view.upscale_mode.as_str() {
        "crisp" => "Crisp",
        "ai" => "AI 2×",
        _ => "Upscale",
    };

    let right = div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            Button::new("reader-upscale-cycle")
                .xsmall()
                .icon(IconName::Cpu)
                .label(up_label)
                .when_else(view.upscale_mode != "off", |b| b.primary(), |b| b.ghost())
                .tooltip("Cycle Upscaler (Off / Crisp / AI 2×) · Hold U to compare")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.cycle_upscale_mode(window, cx);
                })),
        )
        .child(
            Button::new("reader-bookmark-toggle")
                .small()
                .icon(if is_bookmarked {
                    IconName::StarFill
                } else {
                    IconName::Star
                })
                .when_else(
                    is_bookmarked || view.show_bookmarks,
                    |b| b.primary(),
                    |b| b.ghost(),
                )
                .tooltip("Bookmarks · B")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_bookmarks_drawer(cx);
                })),
        )
        .child(
            Button::new("reader-clip")
                .small()
                .ghost()
                .icon(IconName::Frame)
                .tooltip("Save Page Clip to ./data/clips/ · Ctrl+S")
                .disabled(view.saving_clip || view.pages.is_empty())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.save_current_page_clip(window, cx);
                })),
        )
        .child(
            Button::new("reader-settings-toggle")
                .small()
                .icon(IconName::Settings2)
                .when_else(view.show_settings, |b| b.primary(), |b| b.ghost())
                .tooltip("Reader Settings")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_settings_drawer(cx);
                })),
        )
        .child(
            Button::new("reader-fullscreen")
                .small()
                .ghost()
                .icon(if is_fs {
                    IconName::Minimize
                } else {
                    IconName::Maximize
                })
                .tooltip("Toggle Fullscreen · F / F11")
                .on_click(cx.listener(|_, _, window, _| {
                    window.toggle_fullscreen();
                })),
        );

    div()
        .id("reader-top-bar")
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(56.0))
        .px_4()
        .bg(theme.title_bar.opacity(0.95))
        .border_b_1()
        .border_color(theme.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(left)
        .child(center)
        .child(right)
        .into_any_element()
}

fn render_bottom_bar(
    view: &MangaReaderView,
    vw: f32,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    let theme = cx.theme();
    let total = view.pages.len();
    let cur = view.current_page;
    let progress_ratio = if total > 1 {
        (cur as f32 / (total - 1) as f32).clamp(0.0, 1.0)
    } else if total == 1 {
        1.0
    } else {
        0.0
    };
    let track_w = (vw - 540.0).clamp(160.0, 760.0);

    let prev_ch = Button::new("reader-prev-ch")
        .small()
        .ghost()
        .icon(IconName::ChevronLeft)
        .label("Prev Ch")
        .disabled(!view.session.has_prev_chapter())
        .tooltip("Previous Chapter · P")
        .on_click(cx.listener(|this, _, window, cx| {
            this.go_prev_chapter(window, cx);
        }));

    let next_ch = Button::new("reader-next-ch")
        .small()
        .ghost()
        .icon(IconName::ChevronRight)
        .label("Next Ch")
        .disabled(!view.session.has_next_chapter())
        .tooltip("Next Chapter · N")
        .on_click(cx.listener(|this, _, window, cx| {
            this.go_next_chapter(window, cx);
        }));

    let scrubber = div()
        .id("reader-scrubber")
        .relative()
        .w(px(track_w))
        .h(px(28.0))
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.scrubber_dragging = true;
                this.jump_from_scrubber(ev.position.x, vw, track_w, window, cx);
            }),
        )
        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
            if this.scrubber_dragging && ev.pressed_button == Some(MouseButton::Left) {
                this.jump_from_scrubber(ev.position.x, vw, track_w, window, cx);
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, _| {
                this.scrubber_dragging = false;
            }),
        )
        .child(
            div()
                .w_full()
                .h(px(6.0))
                .rounded_full()
                .bg(theme.muted)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(px((track_w * progress_ratio).round()))
                        .bg(theme.primary),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(((track_w - 14.0) * progress_ratio).round()))
                .size(px(14.0))
                .rounded_full()
                .bg(theme.primary)
                .border_2()
                .border_color(theme.background),
        );

    let mut right = div().flex().items_center().gap_1p5();
    if view.mode.is_long_strip() {
        right = right
            .child(
                Button::new("autoscroll-slower")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Minus)
                    .tooltip("Slower · [")
                    .on_click(cx.listener(|this, _, _, cx| this.adjust_auto_scroll(-0.5, cx))),
            )
            .child(
                Button::new("autoscroll-toggle")
                    .xsmall()
                    .icon(if view.auto_scroll_active {
                        IconName::Pause
                    } else {
                        IconName::Play
                    })
                    .label(format!("{:.1}×", view.auto_scroll_speed))
                    .when_else(view.auto_scroll_active, |b| b.primary(), |b| b.ghost())
                    .tooltip("Toggle Smooth Auto-Scroll · G")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_auto_scroll(window, cx);
                    })),
            )
            .child(
                Button::new("autoscroll-faster")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Plus)
                    .tooltip("Faster · ]")
                    .on_click(cx.listener(|this, _, _, cx| this.adjust_auto_scroll(0.5, cx))),
            );
    }

    if view.settings.incognito_mode {
        right = right.child(
            div()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(theme.muted)
                .text_xs()
                .text_color(theme.warning)
                .child("Incognito"),
        );
    } else if view.session.is_private() {
        right = right.child(
            div()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(theme.muted)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Private"),
        );
    } else if let Some(ref badge) = view.sync_badge {
        right = right.child(
            div()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(theme.muted)
                .text_xs()
                .text_color(theme.primary)
                .child(badge.clone()),
        );
    }

    div()
        .id("reader-bottom-bar")
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(56.0))
        .px_4()
        .bg(theme.title_bar.opacity(0.95))
        .border_t_1()
        .border_color(theme.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(prev_ch)
                .child(next_ch),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .min_w(px(64.0))
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(if total > 0 {
                            format!("{} / {}", cur + 1, total)
                        } else {
                            "0 / 0".into()
                        }),
                )
                .child(scrubber),
        )
        .child(right)
        .into_any_element()
}

fn render_chapter_picker(view: &MangaReaderView, cx: &mut Context<MangaReaderView>) -> AnyElement {
    let theme = cx.theme();
    let count = view.session.chapters.len();
    let current_idx = view.session.chapter_index;

    let list = uniform_list(
        "reader-chapter-list",
        count,
        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            let t = cx.theme();
            let mut items = Vec::with_capacity(range.len());
            for idx in range {
                let Some(ch) = this.session.chapters.get(idx) else {
                    continue;
                };
                let active = idx == current_idx;
                let title = format_chapter_label(ch);
                let sub = if ch.raw_name.is_empty() || ch.raw_name == title {
                    ch.scanlator.clone().unwrap_or_default()
                } else {
                    ch.raw_name.clone()
                };
                items.push(
                    div()
                        .id(SharedString::from(format!("rch-{idx}")))
                        .h(px(40.0))
                        .px_3()
                        .rounded_md()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .cursor_pointer()
                        .bg(if active {
                            t.primary.opacity(0.18)
                        } else {
                            rgba(0x00000000).into()
                        })
                        .hover(|s| s.bg(t.muted))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.show_chapter_picker = false;
                            this.switch_to_chapter(idx, None, window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(if active {
                                            FontWeight::BOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(if active { t.primary } else { t.foreground })
                                        .truncate()
                                        .child(title),
                                )
                                .when(!sub.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(t.muted_foreground)
                                            .truncate()
                                            .child(sub),
                                    )
                                }),
                        )
                        .when(ch.is_read, |el| {
                            el.child(
                                Icon::new(IconName::Check)
                                    .with_size(px(13.0))
                                    .text_color(t.muted_foreground),
                            )
                        })
                        .into_any_element(),
                );
            }
            items
        }),
    )
    .h(px(360.0))
    .w_full();

    div()
        .id("reader-chapter-popover")
        .absolute()
        .top(px(62.0))
        .left(px(56.0))
        .w(px(340.0))
        .p_2()
        .rounded_xl()
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .flex()
        .flex_col()
        .gap_1()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_2()
                .py_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(format!("Chapters ({count})")),
                )
                .child(
                    Button::new("close-ch-picker")
                        .xsmall()
                        .ghost()
                        .icon(IconName::Close)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_chapter_picker = false;
                            cx.notify();
                        })),
                ),
        )
        .child(list)
        .into_any_element()
}

fn render_bookmarks_drawer(
    view: &MangaReaderView,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    let theme = cx.theme();
    let existing = view.current_page_bookmark().cloned();

    let mut list = div()
        .id("reader-bookmarks-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_2()
        .pr_1();

    if view.bookmarks.is_empty() {
        list = list.child(
            div()
                .py_8()
                .text_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("No bookmarks saved for this manga yet."),
        );
    } else {
        for bm in &view.bookmarks {
            let bm_id = bm.id;
            let bm_ch_id = bm.chapter_id.clone();
            let bm_page = bm.page_index.max(0) as usize;
            let ch_tag = match bm.chapter_number {
                Some(n) if (n - n.round()).abs() < 0.01 => format!("Ch. {}", n.round() as i64),
                Some(n) => format!("Ch. {n}"),
                None => bm.chapter_title.clone(),
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("bm-{bm_id}")))
                    .p_2p5()
                    .rounded_lg()
                    .bg(theme.muted)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.jump_to_bookmark(&bm_ch_id, bm_page, window, cx);
                    }))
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
                                    .child(format!("{ch_tag} · Page {}", bm.page_index + 1)),
                            )
                            .when(!bm.note.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(bm.note.clone()),
                                )
                            }),
                    )
                    .child(
                        Button::new(SharedString::from(format!("del-bm-{bm_id}")))
                            .xsmall()
                            .ghost()
                            .icon(IconName::Delete)
                            .tooltip("Delete bookmark")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.delete_bookmark(bm_id, window, cx);
                            })),
                    ),
            );
        }
    }

    div()
        .id("reader-bookmarks-drawer")
        .absolute()
        .top(px(64.0))
        .bottom(px(64.0))
        .right_3()
        .w(px(340.0))
        .p_4()
        .rounded_xl()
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
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.foreground)
                        .child("Page Bookmarks"),
                )
                .child(
                    Button::new("close-bm-drawer")
                        .xsmall()
                        .ghost()
                        .icon(IconName::Close)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_bookmarks = false;
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2p5()
                .rounded_lg()
                .bg(theme.muted)
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child(format!("Current: Page {}", view.current_page + 1)),
                )
                .child(Input::new(&view.bookmark_note_input).small())
                .child(
                    Button::new("save-current-bm")
                        .small()
                        .primary()
                        .icon(IconName::StarFill)
                        .label(if existing.is_some() {
                            "Update Bookmark Note"
                        } else {
                            "Save Bookmark"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_current_bookmark(window, cx);
                        })),
                ),
        )
        .child(list)
        .into_any_element()
}

fn render_settings_drawer(view: &MangaReaderView, cx: &mut Context<MangaReaderView>) -> AnyElement {
    let (popover_col, muted_col, border_col, fg_col, muted_fg, primary_col) = {
        let t = cx.theme();
        (
            t.popover,
            t.muted,
            t.border,
            t.foreground,
            t.muted_foreground,
            t.primary,
        )
    };
    let ai_installed = view.upscaler_status.as_ref().is_some_and(|s| s.installed);
    let kb = &view.keybinds;

    type StepperAction =
        Box<dyn Fn(&mut MangaReaderView, &mut Window, &mut Context<MangaReaderView>)>;
    let stepper = |id: &'static str,
                   label: &'static str,
                   val_text: String,
                   on_dec: StepperAction,
                   on_inc: StepperAction,
                   cx: &mut Context<MangaReaderView>| {
        let t = cx.theme();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(t.foreground).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new(SharedString::from(format!("{id}-dec")))
                            .xsmall()
                            .ghost()
                            .icon(IconName::Minus)
                            .on_click(cx.listener(move |this, _, w, cx| on_dec(this, w, cx))),
                    )
                    .child(
                        div()
                            .min_w(px(48.0))
                            .text_center()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.foreground)
                            .child(val_text),
                    )
                    .child(
                        Button::new(SharedString::from(format!("{id}-inc")))
                            .xsmall()
                            .ghost()
                            .icon(IconName::Plus)
                            .on_click(cx.listener(move |this, _, w, cx| on_inc(this, w, cx))),
                    ),
            )
    };

    let section_title = |label: &'static str, cx: &Context<MangaReaderView>| {
        div()
            .text_xs()
            .font_weight(FontWeight::BOLD)
            .text_color(cx.theme().muted_foreground)
            .pt_2()
            .child(label)
    };

    let presets = div()
        .flex()
        .flex_col()
        .gap_1()
        .children(READER_PRESETS.iter().map(|p| {
            let pid = p.id;
            Button::new(SharedString::from(format!("rpreset-{pid}")))
                .xsmall()
                .ghost()
                .label(p.name.trim_start_matches("Reader: "))
                .tooltip(p.description)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_reader_preset(pid, window, cx);
                }))
        }));

    let swatches = div()
        .flex()
        .items_center()
        .gap_1p5()
        .children(BACKDROP_SWATCHES.iter().map(|&(hex, _name)| {
            let active = view.backdrop.eq_ignore_ascii_case(hex);
            div()
                .id(SharedString::from(format!("swatch-{hex}")))
                .size(px(24.0))
                .rounded_full()
                .bg(rgb(parse_hex_rgb(hex)))
                .border_2()
                .border_color(if active { primary_col } else { border_col })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.backdrop = hex.to_owned();
                    this.settings.reader_backdrop = hex.to_owned();
                    cx.notify();
                }))
        }));

    let tint_pills =
        div()
            .flex()
            .items_center()
            .gap_1()
            .children(["neutral", "warm", "sepia"].into_iter().map(|tint| {
                let active = view.settings.reader_white_dim_tint == tint;
                Button::new(SharedString::from(format!("tint-{tint}")))
                    .xsmall()
                    .when_else(active, |b| b.primary(), |b| b.ghost())
                    .label(tint)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings.reader_white_dim_tint = tint.to_owned();
                        this.invalidate_filters(window, cx);
                    }))
            }));

    let upscale_pills = div().flex().items_center().gap_1().children(
        [("off", "Off"), ("crisp", "Crisp"), ("ai", "AI 2×")]
            .into_iter()
            .map(|(mode_id, lbl)| {
                let active = view.upscale_mode == mode_id;
                Button::new(SharedString::from(format!("up-mode-{mode_id}")))
                    .xsmall()
                    .when_else(active, |b| b.primary(), |b| b.ghost())
                    .label(lbl)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_upscale_mode(mode_id, window, cx);
                    }))
            }),
    );

    let strength_pills = div().flex().items_center().gap_1().children(
        ["subtle", "balanced", "strong"].into_iter().map(|st| {
            let active = view.settings.upscaler_shader_strength == st;
            Button::new(SharedString::from(format!("up-str-{st}")))
                .xsmall()
                .when_else(active, |b| b.primary(), |b| b.ghost())
                .label(st)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.settings.upscaler_shader_strength = st.to_owned();
                    this.invalidate_filters(window, cx);
                }))
        }),
    );

    let kb_rows = [
        (
            "Next / Prev Page",
            format!(
                "{} / {}",
                format_key_label(&kb.next_page),
                format_key_label(&kb.prev_page)
            ),
        ),
        (
            "Next / Prev Ch.",
            format!(
                "{} / {}",
                format_key_label(&kb.next_chapter),
                format_key_label(&kb.prev_chapter)
            ),
        ),
        (
            "HUD / Fullscreen",
            format!(
                "{} / {}",
                format_key_label(&kb.toggle_hud),
                format_key_label(&kb.toggle_fullscreen)
            ),
        ),
        (
            "Auto-Scroll / Speed",
            format!(
                "{} · {} {}",
                format_key_label(&kb.toggle_auto_scroll),
                format_key_label(&kb.auto_scroll_slower),
                format_key_label(&kb.auto_scroll_faster)
            ),
        ),
        (
            "Bookmark / Cover Solo",
            format!(
                "{} / {}",
                format_key_label(&kb.bookmark_page),
                format_key_label(&kb.toggle_cover_offset)
            ),
        ),
        ("Clip / Compare Orig.", "Ctrl+S / Hold U".into()),
    ];

    let mut body = div()
        .id("reader-settings-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_2()
        .pr_1()
        .child(section_title("PRESETS", cx))
        .child(presets)
        .child(section_title("LAYOUT & BACKDROP", cx))
        .child(stepper(
            "strip-w",
            "Strip Width",
            format!("{}%", view.strip_width_pct),
            Box::new(|v, _, cx| {
                v.strip_width_pct = v.strip_width_pct.saturating_sub(4).max(30);
                v.settings.reader_strip_width_pct = v.strip_width_pct;
                cx.notify();
            }),
            Box::new(|v, _, cx| {
                v.strip_width_pct = (v.strip_width_pct + 4).min(100);
                v.settings.reader_strip_width_pct = v.strip_width_pct;
                cx.notify();
            }),
            cx,
        ))
        .child(stepper(
            "page-gap",
            "Page Gap",
            format!("{} px", view.page_gap_px),
            Box::new(|v, _, cx| {
                v.page_gap_px = v.page_gap_px.saturating_sub(4);
                v.settings.reader_page_gap_px = v.page_gap_px;
                cx.notify();
            }),
            Box::new(|v, _, cx| {
                v.page_gap_px = (v.page_gap_px + 4).min(32);
                v.settings.reader_page_gap_px = v.page_gap_px;
                cx.notify();
            }),
            cx,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_xs().text_color(fg_col).child("Backdrop"))
                .child(swatches),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new("toggle-smooth")
                        .xsmall()
                        .when_else(
                            view.settings.smooth_scroll_enabled,
                            |b| b.primary(),
                            |b| b.ghost(),
                        )
                        .label("Smooth Wheel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.smooth_scroll_enabled =
                                !this.settings.smooth_scroll_enabled;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("toggle-pgnum")
                        .xsmall()
                        .when_else(
                            view.settings.reader_show_page_numbers,
                            |b| b.primary(),
                            |b| b.ghost(),
                        )
                        .label("Page Pill")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.reader_show_page_numbers =
                                !this.settings.reader_show_page_numbers;
                            cx.notify();
                        })),
                ),
        )
        .child(section_title("IMAGE, COLOR & CROP (RUST LUT)", cx))
        .child(stepper(
            "brightness",
            "Brightness",
            format!("{}%", view.settings.reader_brightness),
            Box::new(|v, w, cx| {
                v.settings.reader_brightness =
                    v.settings.reader_brightness.saturating_sub(5).max(50);
                v.invalidate_filters(w, cx);
            }),
            Box::new(|v, w, cx| {
                v.settings.reader_brightness = (v.settings.reader_brightness + 5).min(140);
                v.invalidate_filters(w, cx);
            }),
            cx,
        ))
        .child(stepper(
            "contrast",
            "Contrast",
            format!("{}%", view.settings.reader_contrast),
            Box::new(|v, w, cx| {
                v.settings.reader_contrast = v.settings.reader_contrast.saturating_sub(5).max(60);
                v.invalidate_filters(w, cx);
            }),
            Box::new(|v, w, cx| {
                v.settings.reader_contrast = (v.settings.reader_contrast + 5).min(150);
                v.invalidate_filters(w, cx);
            }),
            cx,
        ))
        .child(stepper(
            "warmth",
            "Warmth",
            format!("{}%", view.settings.reader_warmth),
            Box::new(|v, w, cx| {
                v.settings.reader_warmth = v.settings.reader_warmth.saturating_sub(5);
                v.invalidate_filters(w, cx);
            }),
            Box::new(|v, w, cx| {
                v.settings.reader_warmth = (v.settings.reader_warmth + 5).min(60);
                v.invalidate_filters(w, cx);
            }),
            cx,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    Button::new("toggle-white-dim")
                        .xsmall()
                        .when_else(
                            view.settings.reader_white_dim_enabled,
                            |b| b.primary(),
                            |b| b.ghost(),
                        )
                        .icon(IconName::Moon)
                        .label("White-Page Dim")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.settings.reader_white_dim_enabled =
                                !this.settings.reader_white_dim_enabled;
                            this.invalidate_filters(window, cx);
                        })),
                )
                .child(tint_pills),
        )
        .when(view.settings.reader_white_dim_enabled, |el| {
            el.child(stepper(
                "wdim-str",
                "Dim Strength",
                format!("{}%", view.settings.reader_white_dim_strength),
                Box::new(|v, w, cx| {
                    v.settings.reader_white_dim_strength = v
                        .settings
                        .reader_white_dim_strength
                        .saturating_sub(6)
                        .max(6);
                    v.invalidate_filters(w, cx);
                }),
                Box::new(|v, w, cx| {
                    v.settings.reader_white_dim_strength =
                        (v.settings.reader_white_dim_strength + 6).min(60);
                    v.invalidate_filters(w, cx);
                }),
                cx,
            ))
        })
        .child(stepper(
            "crop-pct",
            "Crop Margin",
            format!("{}%", view.settings.reader_crop_margin_pct),
            Box::new(|v, w, cx| {
                v.settings.reader_crop_margin_pct =
                    v.settings.reader_crop_margin_pct.saturating_sub(1);
                v.invalidate_filters(w, cx);
            }),
            Box::new(|v, w, cx| {
                v.settings.reader_crop_margin_pct = (v.settings.reader_crop_margin_pct + 1).min(15);
                v.invalidate_filters(w, cx);
            }),
            cx,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    Button::new("toggle-autotrim")
                        .xsmall()
                        .when_else(
                            view.settings.experimental_auto_trim_margins,
                            |b| b.primary(),
                            |b| b.ghost(),
                        )
                        .label("Auto-Trim Scanner Margins")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.settings.experimental_auto_trim_margins =
                                !this.settings.experimental_auto_trim_margins;
                            this.invalidate_filters(window, cx);
                        })),
                )
                .child(
                    Button::new("reset-filters")
                        .xsmall()
                        .ghost()
                        .label("Reset")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reset_visual_filters(window, cx);
                        })),
                ),
        )
        .child(section_title("UPSCALER (PER MANGA)", cx))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(upscale_pills)
                .child(strength_pills),
        );

    if view.upscale_mode == "ai" && !ai_installed {
        let prog_msg = view
            .upscaler_progress
            .as_ref()
            .map(|p| p.message.clone())
            .unwrap_or_else(|| "Real-CUGAN not installed (falling back to Crisp)".into());
        body = body.child(
            div()
                .p_2()
                .rounded_lg()
                .bg(muted_col)
                .flex()
                .flex_col()
                .gap_1p5()
                .child(div().text_xs().text_color(muted_fg).child(prog_msg))
                .child(
                    Button::new("install-ai-up")
                        .xsmall()
                        .primary()
                        .disabled(view.upscaler_installing)
                        .label(if view.upscaler_installing {
                            "Installing Real-CUGAN..."
                        } else {
                            "Install Real-CUGAN AI (46 MB)"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.install_ai_upscaler(window, cx);
                        })),
                ),
        );
    }

    body = body
        .child(section_title("PERSISTENCE", cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .when(view.session.entry.is_some(), |el| {
                    el.child(
                        Button::new("save-entry-mode")
                            .xsmall()
                            .ghost()
                            .label("Pin Mode for Manga")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_entry_reader_mode(window, cx);
                            })),
                    )
                })
                .child(
                    Button::new("save-global-defaults")
                        .xsmall()
                        .primary()
                        .label("Save as Defaults")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_settings_as_defaults(window, cx);
                        })),
                ),
        )
        .child(section_title("SHORTCUTS", cx))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(kb_rows.into_iter().map(|(name, keys)| {
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .child(div().text_color(muted_fg).child(name))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg_col)
                                .child(keys),
                        )
                })),
        );

    div()
        .id("reader-settings-drawer")
        .absolute()
        .top(px(64.0))
        .bottom(px(64.0))
        .right_3()
        .w(px(360.0))
        .p_4()
        .rounded_xl()
        .bg(popover_col)
        .border_1()
        .border_color(border_col)
        .flex()
        .flex_col()
        .gap_2()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg_col)
                        .child("Reader Settings"),
                )
                .child(
                    Button::new("close-settings-drawer")
                        .xsmall()
                        .ghost()
                        .icon(IconName::Close)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_settings = false;
                            cx.notify();
                        })),
                ),
        )
        .child(body)
        .into_any_element()
}
