use super::{
    state::{pick_continue_title, pick_entry_title, progress_percent, SortKey, SMART_COLLECTIONS},
    ContextMenuState, LibraryView,
};
use gpui::{
    div, img, prelude::*, px, relative, rgb, Anchor, AnyElement, Context, FontWeight, Hsla,
    MouseButton, ObjectFit, SharedString, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    popover::Popover,
    ActiveTheme, Disableable, Icon, IconName, Sizable,
};
use koosuto_core::db::AppSettings;

impl LibraryView {
    pub(super) fn render_continue_shelf(
        &self,
        content_w: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.settings.show_continue_shelf || self.continue_items.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let lang = self.settings.title_language.as_str();
        let card_count = self.continue_items.len().min(3);
        let cards = self.continue_items.iter().take(3).map(|item| {
            let entry_id = item.entry_id;
            let chapter_id = item.chapter_id.clone();
            let title = pick_continue_title(item, lang).to_owned();
            let pct = progress_percent(
                item.page_index + 1,
                (item.total_pages > 0).then_some(item.total_pages),
            );
            let chapter_line = match item.chapter_number {
                Some(n) if (n - n.round()).abs() < 0.001 => format!("Ch. {}", n.round() as i64),
                Some(n) => format!("Ch. {n}"),
                None => item.chapter_title.clone(),
            };
            let status_line = if item.next_up {
                format!("{chapter_line} · Next up")
            } else if item.total_pages > 0 {
                format!(
                    "{chapter_line} · Page {} / {}",
                    item.page_index + 1,
                    item.total_pages
                )
            } else {
                format!("{chapter_line} · Page {}", item.page_index + 1)
            };
            let cover = self.cover_loader.path_for(entry_id).cloned();
            let accent: Hsla = self
                .settings
                .cover_palette_tinting
                .then(|| self.cover_palettes.get(&entry_id).copied())
                .flatten()
                .map(|[r, g, b]| rgb(u32::from_be_bytes([0, r, g, b])).into())
                .unwrap_or(theme.primary);

            div()
                .id(SharedString::from(format!("continue-{entry_id}")))
                .flex_1()
                .min_w_0()
                .p_3()
                .rounded_xl()
                .bg(theme.muted)
                .border_1()
                .border_color(if self.settings.cover_palette_tinting {
                    accent.opacity(0.45)
                } else {
                    theme.border
                })
                .hover(|s| s.border_color(accent))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_3()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_unread_entry(entry_id, Some(chapter_id.clone()), window, cx);
                }))
                .child(
                    div()
                        .w(px(52.0))
                        .h(px(74.0))
                        .rounded_lg()
                        .overflow_hidden()
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                        .flex_shrink_0()
                        .when_some(cover, |el, path| {
                            el.child(img(path).size_full().object_fit(ObjectFit::Cover))
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(accent)
                                .truncate()
                                .child(item.source_name.clone()),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.foreground)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(status_line),
                        )
                        .when(item.total_pages > 0, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .h(px(5.0))
                                            .rounded_full()
                                            .bg(theme.background)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(f32::from(pct) / 100.0))
                                                    .bg(accent),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(format!("{pct}%")),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .px_3()
                        .py_1p5()
                        .rounded_full()
                        .bg(accent)
                        .text_color(theme.primary_foreground)
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .child(Icon::new(IconName::Play).with_size(px(12.0)))
                        .child("Resume"),
                )
        });

        Some(
            div()
                .w(px(content_w))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(
                            Icon::new(IconName::Play)
                                .with_size(px(12.0))
                                .text_color(theme.primary),
                        )
                        .child("CONTINUE READING"),
                )
                .child(
                    div()
                        .w_full()
                        .when(card_count == 1, |d| d.max_w(px(620.0)))
                        .flex()
                        .flex_row()
                        .gap_3()
                        .children(cards),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_badge_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let show_unread = self.settings.show_unread_badges;
        let show_inc = self.settings.show_increment_button;
        let show_adult = self.settings.show_adult_badges;
        let show_country = self.settings.show_country_badges;
        let show_progress = self.settings.show_progress_bars;
        let show_continue = self.settings.show_continue_shelf;
        let anim_thumbs = self.settings.animate_library_thumbnails;
        Popover::new("badge-picker")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("badge-picker-btn")
                    .outline()
                    .small()
                    .icon(IconName::Settings2)
                    .label("Badges")
                    .tooltip("Customize cover badges and library display"),
            )
            .content(move |_, _, _| {
                type BadgeRow = (&'static str, &'static str, bool, fn(&mut AppSettings, bool));
                let items: [BadgeRow; 7] = [
                    ("b-unread", "Unread count", show_unread, |s, v| {
                        s.show_unread_badges = v
                    }),
                    ("b-inc", "+1 · Mark next chapter read", show_inc, |s, v| {
                        s.show_increment_button = v
                    }),
                    ("b-adult", "18+ label", show_adult, |s, v| {
                        s.show_adult_badges = v
                    }),
                    ("b-country", "Country of origin", show_country, |s, v| {
                        s.show_country_badges = v
                    }),
                    ("b-progress", "Progress bars", show_progress, |s, v| {
                        s.show_progress_bars = v
                    }),
                    (
                        "b-continue",
                        "Continue Reading shelf",
                        show_continue,
                        |s, v| s.show_continue_shelf = v,
                    ),
                    ("b-anim", "Animated thumbnails", anim_thumbs, |s, v| {
                        s.animate_library_thumbnails = v
                    }),
                ];
                div()
                    .w(px(248.0))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .children(items.into_iter().map(|(id, label, checked, setter)| {
                        let weak = weak.clone();
                        Checkbox::new(id).checked(checked).label(label).on_click(
                            move |&next, window, cx| {
                                let _ = weak.update(cx, |view, cx| {
                                    view.patch_settings(move |s| setter(s, next), window, cx);
                                });
                            },
                        )
                    }))
            })
    }

    pub(super) fn render_smart_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        Popover::new("smart-picker")
            .anchor(Anchor::TopLeft)
            .trigger(
                Button::new("smart-picker-btn")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Settings2)
                    .tooltip("Customize pinned Smart Collections"),
            )
            .content(move |_, _, cx| {
                let enabled = weak
                    .read_with(cx, |view, _| {
                        view.settings.enabled_smart_collections.clone()
                    })
                    .unwrap_or_default();
                div().w(px(230.0)).flex().flex_col().gap_1p5().children(
                    SMART_COLLECTIONS.iter().map(|col| {
                        let id = col.id;
                        let checked = enabled.iter().any(|s| s == id);
                        let weak = weak.clone();
                        Checkbox::new(SharedString::from(format!("sc-{id}")))
                            .checked(checked)
                            .label(col.label)
                            .on_click(move |&next, window, cx| {
                                let _ = weak.update(cx, |view, cx| {
                                    view.patch_settings(
                                        move |s| {
                                            if next {
                                                if !s
                                                    .enabled_smart_collections
                                                    .iter()
                                                    .any(|x| x == id)
                                                {
                                                    s.enabled_smart_collections.push(id.to_owned());
                                                }
                                            } else {
                                                s.enabled_smart_collections.retain(|x| x != id);
                                            }
                                        },
                                        window,
                                        cx,
                                    );
                                    if !next && view.active_smart_col.as_deref() == Some(id) {
                                        view.active_smart_col = None;
                                        view.recompute_filtered();
                                    }
                                });
                            })
                    }),
                )
            })
    }

    pub(super) fn render_sort_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let current = self.sort_by;
        Popover::new("sort-picker")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("sort-picker-btn")
                    .outline()
                    .small()
                    .icon(IconName::SortDescending)
                    .label(current.label())
                    .tooltip("Sort library"),
            )
            .content(move |_, _, _| {
                div()
                    .w(px(176.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(SortKey::ALL.into_iter().map(|key| {
                        let weak = weak.clone();
                        Button::new(SharedString::from(format!("sort-{}", key.label())))
                            .small()
                            .when_else(key == current, |b| b.primary(), |b| b.ghost())
                            .label(key.label())
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |view, cx| {
                                    view.sort_by = key;
                                    view.recompute_filtered();
                                    view.scroll_to_top();
                                    cx.notify();
                                });
                            })
                    }))
            })
    }

    pub(super) fn render_custom_list_picker(
        &self,
        _lists: &[String],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let label = self
            .custom_list_filter
            .clone()
            .unwrap_or_else(|| "All Lists".to_owned());
        Popover::new("custom-list-picker")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("custom-list-btn")
                    .outline()
                    .small()
                    .icon(IconName::Folder)
                    .label(label)
                    .tooltip("Filter by AniList custom list"),
            )
            .content(move |_, _, cx| {
                let (current, all_lists) = weak
                    .read_with(cx, |view, _| {
                        (
                            view.custom_list_filter.clone(),
                            view.summary.custom_lists.clone(),
                        )
                    })
                    .unwrap_or_default();
                let weak_all = weak.clone();
                div()
                    .w(px(196.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        Button::new("cl-all")
                            .small()
                            .when_else(current.is_none(), |b| b.primary(), |b| b.ghost())
                            .label("All Lists")
                            .on_click(move |_, _, cx| {
                                let _ = weak_all.update(cx, |view, cx| {
                                    view.custom_list_filter = None;
                                    view.recompute_filtered();
                                    view.scroll_to_top();
                                    cx.notify();
                                });
                            }),
                    )
                    .children(all_lists.iter().map(|name| {
                        let weak = weak.clone();
                        let active = current.as_deref() == Some(name.as_str());
                        let chosen = name.clone();
                        Button::new(SharedString::from(format!("cl-{name}")))
                            .small()
                            .when_else(active, |b| b.primary(), |b| b.ghost())
                            .label(name.clone())
                            .on_click(move |_, _, cx| {
                                let chosen = chosen.clone();
                                let _ = weak.update(cx, |view, cx| {
                                    view.custom_list_filter = Some(chosen);
                                    view.recompute_filtered();
                                    view.scroll_to_top();
                                    cx.notify();
                                });
                            })
                    }))
            })
    }

    pub(super) fn render_context_menu(
        &self,
        menu: &ContextMenuState,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let row = self.rows.iter().find(|r| r.entry.id == menu.entry_id)?;
        let entry = &row.entry;
        let entry_id = entry.id;
        let title = pick_entry_title(entry, &self.settings.title_language).to_owned();
        let pinned = entry.pinned;
        let private_mode = entry.private_mode;
        let status_now = entry.status.clone();
        let vp = window.viewport_size();
        let x = f32::from(menu.position.x)
            .min((f32::from(vp.width) - 252.0).max(12.0))
            .max(12.0);
        let y = f32::from(menu.position.y)
            .min((f32::from(vp.height) - 310.0).max(12.0))
            .max(12.0);
        let theme = cx.theme();

        let statuses = [
            ("CURRENT", "Reading"),
            ("PLANNING", "Planning"),
            ("PAUSED", "Paused"),
            ("COMPLETED", "Completed"),
            ("DROPPED", "Dropped"),
        ];

        Some(
            div()
                .id("ctx-backdrop")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.context_menu = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("ctx-menu")
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(236.0))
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
                                .px_2()
                                .py_1()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.foreground)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            Button::new("ctx-pin")
                                .ghost()
                                .small()
                                .icon(IconName::Star)
                                .label(if pinned { "Unpin" } else { "Pin to top" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.quick_toggle_pin(entry_id, !pinned, window, cx);
                                })),
                        )
                        .child(
                            Button::new("ctx-private")
                                .ghost()
                                .small()
                                .icon(if private_mode {
                                    IconName::Eye
                                } else {
                                    IconName::EyeOff
                                })
                                .label(if private_mode {
                                    "Resume AniList sync"
                                } else {
                                    "Make Private (local only)"
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.quick_toggle_private(entry_id, !private_mode, window, cx);
                                })),
                        )
                        .child(
                            div()
                                .px_2()
                                .pt_1()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Move status"),
                        )
                        .child(div().flex().flex_wrap().gap_1().px_1().pb_1().children(
                            statuses.into_iter().map(|(code, label)| {
                                let active = status_now == code;
                                Button::new(SharedString::from(format!("ctx-st-{code}")))
                                    .xsmall()
                                    .when_else(active, |b| b.primary(), |b| b.outline())
                                    .label(label)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.quick_move_status(entry_id, code, window, cx);
                                    }))
                            }),
                        )),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_batch_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.batch_mode && self.selected_ids.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let count = self.selected_ids.len();
        let filtered_len = self.filtered.len();
        let disabled = self.batch_busy || count == 0;
        let statuses = [
            ("CURRENT", "Reading"),
            ("PLANNING", "Planning"),
            ("PAUSED", "Paused"),
            ("COMPLETED", "Done"),
            ("DROPPED", "Dropped"),
        ];

        Some(
            div()
                .absolute()
                .bottom_4()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .px_4()
                        .py_2()
                        .rounded_2xl()
                        .bg(theme.popover)
                        .border_1()
                        .border_color(theme.primary.opacity(0.6))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.primary)
                                .child(format!("{count} selected")),
                        )
                        .child(
                            Button::new("batch-all")
                                .ghost()
                                .xsmall()
                                .label(format!("All ({filtered_len})"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.selected_ids = this
                                        .filtered
                                        .iter()
                                        .map(|&i| this.rows[i].entry.id)
                                        .collect();
                                    cx.notify();
                                })),
                        )
                        .children(statuses.into_iter().map(|(code, label)| {
                            Button::new(SharedString::from(format!("batch-st-{code}")))
                                .outline()
                                .xsmall()
                                .disabled(disabled)
                                .label(label)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.batch_update(
                                        Some(code.to_owned()),
                                        None,
                                        None,
                                        window,
                                        cx,
                                    );
                                }))
                        }))
                        .child(
                            Button::new("batch-pin")
                                .outline()
                                .xsmall()
                                .disabled(disabled)
                                .icon(IconName::Star)
                                .label("Pin")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.batch_update(None, Some(true), None, window, cx);
                                })),
                        )
                        .child(
                            Button::new("batch-private")
                                .outline()
                                .xsmall()
                                .disabled(disabled)
                                .icon(IconName::EyeOff)
                                .label("Private")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.batch_update(None, None, Some(true), window, cx);
                                })),
                        )
                        .child(
                            Button::new("batch-done")
                                .primary()
                                .xsmall()
                                .label("Done")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.batch_mode = false;
                                    this.selected_ids.clear();
                                    this.last_selected_idx = None;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
        )
    }
}
