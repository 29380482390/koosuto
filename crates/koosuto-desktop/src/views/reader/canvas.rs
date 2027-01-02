use super::{
    page_pipeline::DecodedPage,
    state::{
        format_chapter_label, parse_hex_rgb, spread_index_for_page, visible_strip_range, PageDims,
        ReaderMode, ZoomMode,
    },
    MangaReaderView,
};
use gpui::{
    div, img, prelude::*, px, rgb, rgba, AnyElement, Context, FontWeight, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, SharedString, Size, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    ActiveTheme, Icon, IconName, Sizable,
};

pub const END_CARD_HEIGHT: f32 = 300.0;
const STRIP_OVERDRAW_PX: f32 = 700.0;

pub fn render_reader_canvas(
    view: &mut MangaReaderView,
    viewport: Size<Pixels>,
    window: &mut Window,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    let vw = f32::from(viewport.width).max(320.0);
    let vh = f32::from(viewport.height).max(240.0);
    let bg = rgb(parse_hex_rgb(&view.backdrop));

    let content: AnyElement = if view.loading {
        render_loading_state(cx)
    } else if let Some(err) = &view.load_error {
        render_error_state(err.clone(), cx)
    } else if view.pages.is_empty() {
        render_empty_state(cx)
    } else if view.mode.is_long_strip() {
        render_long_strip(view, vw, vh, window, cx)
    } else {
        render_paged(view, vw, vh, window, cx)
    };

    div()
        .id("reader-canvas")
        .relative()
        .size_full()
        .overflow_hidden()
        .bg(bg)
        .on_scroll(cx.listener(move |this, ev: &ScrollEvent, window, cx| {
            this.on_canvas_wheel(ev, vw, vh, window, cx);
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                this.on_canvas_mouse_down(ev, cx);
            }),
        )
        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
            this.on_canvas_mouse_move(ev, vw, vh, window, cx);
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseUpEvent, window, cx| {
                this.on_canvas_mouse_up(ev, vw, window, cx);
            }),
        )
        .child(content)
        .into_any_element()
}

fn render_loading_state(cx: &Context<MangaReaderView>) -> AnyElement {
    let theme = cx.theme();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .text_color(theme.muted_foreground)
        .child(
            Icon::new(IconName::BookOpen)
                .with_size(px(32.0))
                .text_color(theme.primary),
        )
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.foreground)
                .child("Loading chapter pages..."),
        )
        .into_any_element()
}

fn render_error_state(err: String, cx: &mut Context<MangaReaderView>) -> AnyElement {
    let theme = cx.theme();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .px_8()
        .child(
            Icon::new(IconName::CircleAlert)
                .with_size(px(34.0))
                .text_color(theme.danger),
        )
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child("Could not load chapter"),
        )
        .child(
            div()
                .max_w(px(520.0))
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(err),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("reader-retry-ch")
                        .primary()
                        .label("Retry")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reload_current_chapter(window, cx);
                        })),
                )
                .child(
                    Button::new("reader-err-close")
                        .ghost()
                        .label("Back to Library")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_reader(window, cx);
                        })),
                ),
        )
        .into_any_element()
}

fn render_empty_state(cx: &mut Context<MangaReaderView>) -> AnyElement {
    let theme = cx.theme();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .child(
            div()
                .text_base()
                .text_color(theme.muted_foreground)
                .child("No pages returned for this chapter."),
        )
        .child(
            Button::new("reader-empty-close")
                .primary()
                .label("Back to Library")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_reader(window, cx);
                })),
        )
        .into_any_element()
}

fn render_long_strip(
    view: &mut MangaReaderView,
    vw: f32,
    vh: f32,
    window: &mut Window,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    view.refresh_strip_layout(vw);
    let total_pages_h = view.strip_total_height;
    let max_scroll = (total_pages_h + END_CARD_HEIGHT - vh).max(0.0);
    view.strip_scroll_y = view.strip_scroll_y.clamp(0.0, max_scroll);
    let scroll_y = view.strip_scroll_y;
    let pan_x = view.pan_x;

    let visible = visible_strip_range(&view.strip_slots, scroll_y, vh, STRIP_OVERDRAW_PX);
    // Keep prioritized decode window & sliding-window LRU locked to visible pages.
    view.schedule_page_window(visible.clone(), window);

    let scale = window.scale_factor().max(1.0);
    let mut children: Vec<AnyElement> = Vec::with_capacity(8);
    if let Some(range) = visible {
        let range_start = *range.start();
        let range_end = *range.end();
        for idx in range_start..=range_end {
            let Some(slot) = view.strip_slots.get(idx).copied() else {
                continue;
            };
            let top = ((slot.top - scroll_y) * scale).round() / scale;
            let left = (((vw - slot.width) * 0.5 + pan_x) * scale).round() / scale;
            let el = render_strip_slot(view, idx, slot.width, slot.height, cx);
            children.push(
                div()
                    .absolute()
                    .top(px(top))
                    .left(px(left))
                    .w(px(slot.width))
                    .h(px(slot.height))
                    .child(el)
                    .into_any_element(),
            );
        }
    }

    // Inline end-of-chapter card once the bottom of the chapter scrolls into reach.
    let end_top = ((total_pages_h + 24.0 - scroll_y) * scale).round() / scale;
    if end_top < vh + 120.0 {
        children.push(
            div()
                .absolute()
                .top(px(end_top))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .px_6()
                .child(render_end_card(view, false, cx))
                .into_any_element(),
        );
    }

    div()
        .relative()
        .size_full()
        .overflow_hidden()
        .children(children)
        .into_any_element()
}

fn render_strip_slot(
    view: &mut MangaReaderView,
    idx: usize,
    width: f32,
    height: f32,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    if let Some(page) = view.pipeline.get_page(idx).cloned() {
        return render_decoded_tiles(&page, width, height);
    }
    if let Some(err) = view.pipeline.error_for(idx).map(str::to_owned) {
        return render_page_error_box(idx, width, height, err, cx);
    }
    div()
        .w(px(width))
        .h(px(height))
        .bg(rgba(0xffffff08))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(rgba(0xffffff55))
        .child(format!("Page {}", idx + 1))
        .into_any_element()
}

fn render_paged(
    view: &mut MangaReaderView,
    vw: f32,
    vh: f32,
    window: &mut Window,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    let cur_page = view.current_page;
    let group = {
        let spreads = view.cached_spreads();
        let spread_idx = spread_index_for_page(spreads, cur_page);
        spreads
            .get(spread_idx)
            .cloned()
            .unwrap_or_else(|| vec![cur_page])
    };

    let vis_min = *group.iter().min().unwrap_or(&view.current_page);
    let vis_max = *group.iter().max().unwrap_or(&view.current_page);
    view.schedule_page_window(Some(vis_min..=vis_max), window);

    // For RTL spreads, display the higher page index on the left and lower on the right.
    let ordered: Vec<usize> = if view.mode == ReaderMode::SpreadRtl && group.len() == 2 {
        vec![group[1], group[0]]
    } else {
        group
    };

    let count = ordered.len().max(1) as f32;
    let avail_w = (vw - 16.0).max(200.0);
    let avail_h = (vh - 16.0).max(200.0);
    let zoom = view.paged_zoom;

    let mut page_els = Vec::with_capacity(ordered.len());
    for page_idx in ordered {
        let dims = view
            .pipeline
            .known_dims()
            .get(page_idx)
            .and_then(|d| *d)
            .unwrap_or(PageDims {
                width: 1000,
                height: 1450,
            });
        let per_page_w = avail_w / count;
        let (base_w, base_h) = fit_page_dimensions(dims, per_page_w, avail_h, view.zoom_mode);
        let disp_w = (base_w * zoom).round().max(64.0);
        let disp_h = (base_h * zoom).round().max(64.0);

        let tile_el = if let Some(page) = view.pipeline.get_page(page_idx).cloned() {
            render_decoded_tiles(&page, disp_w, disp_h)
        } else if let Some(err) = view.pipeline.error_for(page_idx).map(str::to_owned) {
            render_page_error_box(page_idx, disp_w, disp_h, err, cx)
        } else {
            div()
                .w(px(disp_w))
                .h(px(disp_h))
                .bg(rgba(0xffffff08))
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(rgba(0xffffff66))
                .child(format!("Loading page {}...", page_idx + 1))
                .into_any_element()
        };
        page_els.push(tile_el);
    }

    let pan_x = view.pan_x;
    let pan_y = view.pan_y;

    let mut root = div().relative().size_full().overflow_hidden().child(
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .relative()
                    .left(px(pan_x.round()))
                    .top(px(pan_y.round()))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(if view.mode.is_spread() { 2.0 } else { 0.0 }))
                    .children(page_els),
            ),
    );

    if view.show_paged_end_card {
        root = root.child(
            div()
                .id("paged-end-backdrop")
                .absolute()
                .inset_0()
                .bg(rgba(0x000000b8))
                .flex()
                .items_center()
                .justify_center()
                .px_6()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(render_end_card(view, true, cx)),
        );
    }

    root.into_any_element()
}

pub fn fit_page_dimensions(
    dims: PageDims,
    avail_w: f32,
    avail_h: f32,
    zoom: ZoomMode,
) -> (f32, f32) {
    let nw = dims.width.max(1) as f32;
    let nh = dims.height.max(1) as f32;
    match zoom {
        ZoomMode::Original => (nw, nh),
        ZoomMode::FitWidth => {
            let scale = avail_w / nw;
            (avail_w, nh * scale)
        }
        ZoomMode::FitHeight => {
            let scale = (avail_h / nh).min(avail_w / nw);
            (nw * scale, nh * scale)
        }
    }
}

/// Renders a decoded `DecodedPage` from its `Arc<RenderImage>` BGRA tile(s) using zero-overhead
/// raw GPUI `img(...)` elements.
fn render_decoded_tiles(page: &DecodedPage, width: f32, height: f32) -> AnyElement {
    if page.tiles.len() == 1 {
        return img(page.tiles[0].clone())
            .w(px(width))
            .h(px(height))
            .into_any_element();
    }

    let total_src_h = page.dims.height.max(1) as f32;
    let mut stack = div()
        .w(px(width))
        .h(px(height))
        .flex()
        .flex_col()
        .overflow_hidden();

    let mut used_h = 0.0f32;
    for (i, tile) in page.tiles.iter().enumerate() {
        let th_src = tile.size(0).height.0.max(1) as f32;
        let tile_h = if i + 1 == page.tiles.len() {
            (height - used_h).max(1.0)
        } else {
            let h = (height * (th_src / total_src_h)).round().max(1.0);
            used_h += h;
            h
        };
        stack = stack.child(img(tile.clone()).w(px(width)).h(px(tile_h)));
    }
    stack.into_any_element()
}

fn render_page_error_box(
    idx: usize,
    width: f32,
    height: f32,
    err: String,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .w(px(width))
        .h(px(height.min(420.0)))
        .bg(theme.muted)
        .border_1()
        .border_color(theme.border)
        .rounded_lg()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .p_4()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.danger)
                .child(format!("Page {} failed to load", idx + 1)),
        )
        .child(
            div()
                .max_w(px(360.0))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(err),
        )
        .child(
            Button::new(SharedString::from(format!("retry-page-{idx}")))
                .small()
                .primary()
                .label("Retry Page")
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.retry_page(idx, window, cx);
                })),
        )
        .into_any_element()
}

fn render_end_card(
    view: &MangaReaderView,
    modal_style: bool,
    cx: &mut Context<MangaReaderView>,
) -> AnyElement {
    let theme = cx.theme();
    let cur_label = view
        .session
        .current_chapter()
        .map(format_chapter_label)
        .unwrap_or_else(|| "Chapter".into());
    let next_ch = view.session.next_chapter();
    let has_next = next_ch.is_some();
    let next_label = next_ch.map(|c| {
        let base = format_chapter_label(c);
        if c.raw_name.is_empty() || c.raw_name == base {
            base
        } else {
            format!("{base} · {}", c.raw_name)
        }
    });

    let show_rating = !has_next
        && view
            .session
            .entry
            .as_ref()
            .is_some_and(|e| e.anilist_id.is_some() && !e.local_only);

    let mut card = div()
        .w(px(460.0))
        .max_w(px(460.0))
        .p_6()
        .rounded_xl()
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.primary)
                .child(Icon::new(IconName::CircleCheck).with_size(px(15.0)))
                .child(format!("Finished {cur_label}")),
        )
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::BOLD)
                .text_color(theme.foreground)
                .child(view.session.title.clone()),
        );

    if let Some(ref sync_msg) = view.sync_badge {
        card = card.child(
            div()
                .px_2p5()
                .py_1()
                .rounded_full()
                .bg(theme.muted)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(sync_msg.clone()),
        );
    }

    if let Some(next_lbl) = next_label {
        card = card.child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(format!("Up next: {next_lbl}")),
        );
    } else {
        card = card.child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("You're caught up to the latest available chapter."),
        );
    }

    if show_rating {
        let current_rating = view.finish_rating;
        let saved = view.finish_rating_saved;
        let rating_row = div()
            .flex()
            .flex_col()
            .items_center()
            .gap_1p5()
            .pt_1()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if saved {
                        format!("Saved AniList score: {current_rating}/10")
                    } else {
                        "Rate this series on AniList (1–10):".to_owned()
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children((1..=10).map(|score| {
                        let active = current_rating == score;
                        Button::new(SharedString::from(format!("rate-{score}")))
                            .xsmall()
                            .when_else(active, |b| b.primary(), |b| b.ghost())
                            .label(format!("{score}"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.save_finish_rating(score, window, cx);
                            }))
                    })),
            );
        card = card.child(rating_row);
    }

    let mut actions = div().flex().items_center().gap_2().pt_2();
    if has_next {
        actions = actions.child(
            Button::new("end-next-ch")
                .primary()
                .label("Next Chapter")
                .icon(IconName::ArrowRight)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.go_next_chapter(window, cx);
                })),
        );
    }
    if modal_style {
        actions = actions.child(
            Button::new("end-dismiss")
                .ghost()
                .label("Stay on Page")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_paged_end_card = false;
                    cx.notify();
                })),
        );
    }
    actions = actions.child(
        Button::new("end-library")
            .when_else(has_next, |b| b.ghost(), |b| b.primary())
            .label("Back to Library")
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_reader(window, cx);
            })),
    );

    card.child(actions).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_page_dimensions_scales_fit_height_width_and_original() {
        let page = PageDims {
            width: 1000,
            height: 1500,
        };
        let (w_h, h_h) = fit_page_dimensions(page, 1920.0, 1080.0, ZoomMode::FitHeight);
        assert!((h_h - 1080.0).abs() < 0.5);
        assert!((w_h - 720.0).abs() < 0.5);

        let (w_w, h_w) = fit_page_dimensions(page, 1200.0, 800.0, ZoomMode::FitWidth);
        assert!((w_w - 1200.0).abs() < 0.5);
        assert!((h_w - 1800.0).abs() < 0.5);

        assert_eq!(
            fit_page_dimensions(page, 500.0, 500.0, ZoomMode::Original),
            (1000.0, 1500.0)
        );
    }
}
