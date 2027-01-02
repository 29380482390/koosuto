use super::{KeybindField, SettingsView};
use crate::views::{
    library::state::{LayoutMode, READER_PRESETS},
    reader::state::{format_key_label, parse_hex_rgb, ReaderMode, ZoomMode, BACKDROP_SWATCHES},
};
use gpui::{div, prelude::*, px, rgb, AnyElement, Context, FontWeight, SharedString, Window};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::Input,
    ActiveTheme, Disableable, IconName, Sizable,
};
use koosuto_core::db::{AppSettings, ReaderKeybinds};

type StepFn = Box<dyn Fn(&mut SettingsView, &mut Window, &mut Context<SettingsView>)>;

fn card_box(title: &'static str, subtitle: &'static str, cx: &Context<SettingsView>) -> gpui::Div {
    let t = cx.theme();
    div()
        .p_4()
        .rounded_xl()
        .bg(t.muted)
        .border_1()
        .border_color(t.border)
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.foreground)
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(t.muted_foreground)
                        .child(subtitle),
                ),
        )
}

fn stepper_row(
    id: &'static str,
    label: &'static str,
    value: String,
    dec: StepFn,
    inc: StepFn,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let fg = cx.theme().foreground;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(div().text_xs().text_color(fg).child(label))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    Button::new(SharedString::from(format!("st-{id}-dec")))
                        .xsmall()
                        .ghost()
                        .icon(IconName::Minus)
                        .on_click(cx.listener(move |v, _, w, cx| dec(v, w, cx))),
                )
                .child(
                    div()
                        .min_w(px(64.0))
                        .text_center()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(value),
                )
                .child(
                    Button::new(SharedString::from(format!("st-{id}-inc")))
                        .xsmall()
                        .ghost()
                        .icon(IconName::Plus)
                        .on_click(cx.listener(move |v, _, w, cx| inc(v, w, cx))),
                ),
        )
        .into_any_element()
}

pub fn render_appearance_section(
    view: &SettingsView,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let (fg, muted_fg, border) = {
        let t = cx.theme();
        (t.foreground, t.muted_foreground, t.border)
    };

    let themes: &[(&str, &str)] = if cfg!(target_os = "linux") {
        &[
            ("system", "System GTK"),
            ("matugen", "Matugen"),
            ("dark", "Warm Espresso"),
            ("light", "Warm Paper"),
            ("amoled", "AMOLED"),
            ("custom", "Custom"),
        ]
    } else {
        &[
            ("system", "System"),
            ("dark", "Warm Espresso"),
            ("light", "Warm Paper"),
            ("amoled", "AMOLED"),
            ("custom", "Custom"),
        ]
    };

    let theme_card = card_box(
        "Theme & Palette",
        "Applies live across all surfaces. Linux System & Matugen hot-reload automatically.",
        cx,
    )
    .child(
        div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .children(themes.iter().map(|&(id, label)| {
                let active = view.settings.theme_override == id;
                Button::new(SharedString::from(format!("th-{id}")))
                    .small()
                    .when_else(active, |b| b.primary(), |b| b.ghost())
                    .label(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings.theme_override = id.to_owned();
                        this.persist_settings(None, window, cx);
                    }))
            })),
    )
    .when(
        cfg!(target_os = "linux") && view.settings.theme_override == "matugen",
        |el| {
            el.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_xs().text_color(muted_fg).child("Matugen Path:"))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&view.matugen_input).small()),
                    )
                    .child(
                        Button::new("save-matugen")
                            .small()
                            .primary()
                            .label("Apply")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_appearance_inputs(window, cx);
                            })),
                    ),
            )
        },
    )
    .child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(div().text_xs().text_color(muted_fg).child("Accent Hex:"))
            .child(
                div()
                    .w(px(160.0))
                    .child(Input::new(&view.accent_input).small()),
            )
            .when(view.settings.theme_override == "custom", |el| {
                el.child(div().text_xs().text_color(muted_fg).child("Window:"))
                    .child(
                        div()
                            .w(px(110.0))
                            .child(Input::new(&view.win_bg_input).small()),
                    )
                    .child(div().text_xs().text_color(muted_fg).child("Surface:"))
                    .child(
                        div()
                            .w(px(110.0))
                            .child(Input::new(&view.surf_bg_input).small()),
                    )
                    .child(div().text_xs().text_color(muted_fg).child("Text:"))
                    .child(
                        div()
                            .w(px(110.0))
                            .child(Input::new(&view.win_fg_input).small()),
                    )
            })
            .child(
                Button::new("apply-palette-hex")
                    .small()
                    .primary()
                    .label("Apply Colors")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_appearance_inputs(window, cx);
                    })),
            ),
    );

    let opacity_pct = (view.settings.window_opacity.clamp(0.55, 1.0) * 100.0).round() as i32;
    let window_card = card_box(
        "Window, Typography & Scale",
        "Keep Window Opacity at 100% (Opaque) for lowest 4K 240 Hz GPU usage.",
        cx,
    )
    .when(cfg!(target_os = "linux"), |el| {
        el.child(stepper_row(
            "opacity",
            "Linux Window Opacity",
            format!("{opacity_pct}%"),
            Box::new(|v, w, cx| {
                v.settings.window_opacity =
                    ((v.settings.window_opacity - 0.05) * 100.0).round() / 100.0;
                v.settings.window_opacity = v.settings.window_opacity.clamp(0.55, 1.0);
                v.persist_settings(None, w, cx);
            }),
            Box::new(|v, w, cx| {
                v.settings.window_opacity =
                    ((v.settings.window_opacity + 0.05) * 100.0).round() / 100.0;
                v.settings.window_opacity = v.settings.window_opacity.clamp(0.55, 1.0);
                v.persist_settings(None, w, cx);
            }),
            cx,
        ))
    })
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(fg).child("UI Roundness"))
            .child(
                div().flex().items_center().gap_1().children(
                    ["sharp", "subtle", "default", "rounded", "pill"]
                        .into_iter()
                        .map(|r| {
                            let active = view.settings.ui_roundness == r;
                            Button::new(SharedString::from(format!("rnd-{r}")))
                                .xsmall()
                                .when_else(active, |b| b.primary(), |b| b.ghost())
                                .label(r)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.settings.ui_roundness = r.to_owned();
                                    this.persist_settings(None, window, cx);
                                }))
                        }),
                ),
            ),
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(fg).child("UI Scale"))
            .child(
                div().flex().items_center().gap_1().children(
                    ["auto", "85", "95", "100", "110", "120", "130"]
                        .into_iter()
                        .map(|sc| {
                            let active = view.settings.ui_scale == sc;
                            Button::new(SharedString::from(format!("scale-{sc}")))
                                .xsmall()
                                .when_else(active, |b| b.primary(), |b| b.ghost())
                                .label(if sc == "auto" {
                                    "Auto".into()
                                } else {
                                    format!("{sc}%")
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.settings.ui_scale = sc.to_owned();
                                    this.persist_settings(None, window, cx);
                                }))
                        }),
                ),
            ),
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(fg).child("Font Mode"))
            .child(
                div().flex().items_center().gap_1().children(
                    [("app", "App"), ("system", "System"), ("custom", "Custom")]
                        .into_iter()
                        .map(|(fm, lbl)| {
                            let active = view.settings.font_mode == fm;
                            Button::new(SharedString::from(format!("font-{fm}")))
                                .xsmall()
                                .when_else(active, |b| b.primary(), |b| b.ghost())
                                .label(lbl)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.settings.font_mode = fm.to_owned();
                                    this.persist_settings(None, window, cx);
                                }))
                        }),
                ),
            ),
    )
    .when(view.settings.font_mode == "custom", |el| {
        el.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(Input::new(&view.font_input).small()))
                .child(
                    Button::new("apply-font")
                        .small()
                        .primary()
                        .label("Apply Font")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_appearance_inputs(window, cx);
                        })),
                ),
        )
    })
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(fg)
                    .child("Custom GPUI Titlebar (applies on next launch)"),
            )
            .child(
                Button::new("toggle-custom-tb")
                    .xsmall()
                    .when_else(
                        view.settings.custom_titlebar,
                        |b| b.primary(),
                        |b| b.ghost(),
                    )
                    .label(if view.settings.custom_titlebar {
                        "On"
                    } else {
                        "Off"
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.custom_titlebar = !this.settings.custom_titlebar;
                        this.persist_settings(
                            Some("Titlebar preference saved (restart to apply)."),
                            window,
                            cx,
                        );
                    })),
            ),
    );

    let toggle_chip = |id: &'static str,
                       label: &'static str,
                       active: bool,
                       on_toggle: Box<dyn Fn(&mut AppSettings)>,
                       cx: &mut Context<SettingsView>| {
        Button::new(SharedString::from(format!("lib-tog-{id}")))
            .xsmall()
            .when_else(active, |b| b.primary(), |b| b.ghost())
            .label(label)
            .on_click(cx.listener(move |this, _, window, cx| {
                on_toggle(&mut this.settings);
                this.persist_settings(None, window, cx);
            }))
    };

    let library_card = card_box(
        "Library Layout & Cards",
        "Choose default grid density and visible badges.",
        cx,
    )
    .child(
        div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .children(LayoutMode::ALL.into_iter().map(|mode| {
                let active = view.settings.library_layout == mode.as_str();
                Button::new(SharedString::from(format!("lay-{}", mode.as_str())))
                    .small()
                    .when_else(active, |b| b.primary(), |b| b.ghost())
                    .label(mode.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings.library_layout = mode.as_str().to_owned();
                        this.persist_settings(None, window, cx);
                    }))
            })),
    )
    .child(
        div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .child(toggle_chip(
                "continue",
                "Continue Shelf",
                view.settings.show_continue_shelf,
                Box::new(|s| s.show_continue_shelf = !s.show_continue_shelf),
                cx,
            ))
            .child(toggle_chip(
                "unread",
                "Unread Badges",
                view.settings.show_unread_badges,
                Box::new(|s| s.show_unread_badges = !s.show_unread_badges),
                cx,
            ))
            .child(toggle_chip(
                "country",
                "Country Badges",
                view.settings.show_country_badges,
                Box::new(|s| s.show_country_badges = !s.show_country_badges),
                cx,
            ))
            .child(toggle_chip(
                "adult",
                "18+ Badges",
                view.settings.show_adult_badges,
                Box::new(|s| s.show_adult_badges = !s.show_adult_badges),
                cx,
            ))
            .child(toggle_chip(
                "prog",
                "Progress Bars",
                view.settings.show_progress_bars,
                Box::new(|s| s.show_progress_bars = !s.show_progress_bars),
                cx,
            ))
            .child(toggle_chip(
                "inc",
                "+1 Button",
                view.settings.show_increment_button,
                Box::new(|s| s.show_increment_button = !s.show_increment_button),
                cx,
            ))
            .child(toggle_chip(
                "tint",
                "Cover Palette Tinting",
                view.settings.cover_palette_tinting,
                Box::new(|s| s.cover_palette_tinting = !s.cover_palette_tinting),
                cx,
            ))
            .child(toggle_chip(
                "anim",
                "Animated Thumbnails",
                view.settings.animate_library_thumbnails,
                Box::new(|s| s.animate_library_thumbnails = !s.animate_library_thumbnails),
                cx,
            )),
    )
    .child(
        div()
            .pt_1()
            .border_t_1()
            .border_color(border)
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_xs().text_color(fg).child("Title Language"))
            .child(
                div().flex().items_center().gap_1().children(
                    [
                        ("english", "English"),
                        ("romaji", "Romaji"),
                        ("native", "Native"),
                    ]
                    .into_iter()
                    .map(|(lang, lbl)| {
                        let active = view.settings.title_language == lang;
                        Button::new(SharedString::from(format!("tlang-{lang}")))
                            .xsmall()
                            .when_else(active, |b| b.primary(), |b| b.ghost())
                            .label(lbl)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.settings.title_language = lang.to_owned();
                                this.persist_settings(None, window, cx);
                            }))
                    }),
                ),
            ),
    );

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(theme_card)
        .child(window_card)
        .child(library_card)
        .into_any_element()
}

pub fn render_reader_section(view: &SettingsView, cx: &mut Context<SettingsView>) -> AnyElement {
    let (fg, muted_fg, border, primary) = {
        let t = cx.theme();
        (t.foreground, t.muted_foreground, t.border, t.primary)
    };
    let ai_installed = view.upscaler_status.as_ref().is_some_and(|s| s.installed);

    let presets_card = card_box(
        "Reader Presets",
        "One-click default configurations for webtoons, manga, spreads, or night reading.",
        cx,
    )
    .child(
        div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .children(READER_PRESETS.iter().map(|p| {
                let pid = p.id;
                Button::new(SharedString::from(format!("set-rp-{pid}")))
                    .small()
                    .ghost()
                    .label(p.name.trim_start_matches("Reader: "))
                    .tooltip(p.description)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        (p.apply)(&mut this.settings);
                        this.persist_settings(Some("Applied reader preset."), window, cx);
                    }))
            })),
    );

    let defaults_card =
        card_box(
            "Default Reading Mode, Layout & Preload",
            "Per-manga reader mode overrides still take priority over these global defaults.",
            cx,
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(ReaderMode::ALL.into_iter().map(|m| {
                    let active = view.settings.reader_default_mode == m.as_str();
                    Button::new(SharedString::from(format!("rmode-{}", m.as_str())))
                        .xsmall()
                        .when_else(active, |b| b.primary(), |b| b.ghost())
                        .label(m.label())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.settings.reader_default_mode = m.as_str().to_owned();
                            this.persist_settings(None, window, cx);
                        }))
                })),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_xs().text_color(fg).child("Default Paged Zoom"))
                .child(div().flex().items_center().gap_1().children(
                    ZoomMode::ALL.into_iter().map(|z| {
                        let active = view.settings.reader_default_zoom == z.as_str();
                        Button::new(SharedString::from(format!("rzoom-{}", z.as_str())))
                            .xsmall()
                            .when_else(active, |b| b.primary(), |b| b.ghost())
                            .label(z.label())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.settings.reader_default_zoom = z.as_str().to_owned();
                                this.persist_settings(None, window, cx);
                            }))
                    }),
                )),
        )
        .child(stepper_row(
            "strip-width",
            "Strip Width",
            format!("{}%", view.settings.reader_strip_width_pct),
            Box::new(|v, w, cx| {
                v.settings.reader_strip_width_pct =
                    v.settings.reader_strip_width_pct.saturating_sub(4).max(30);
                v.persist_settings(None, w, cx);
            }),
            Box::new(|v, w, cx| {
                v.settings.reader_strip_width_pct =
                    (v.settings.reader_strip_width_pct + 4).min(100);
                v.persist_settings(None, w, cx);
            }),
            cx,
        ))
        .child(stepper_row(
            "page-gap",
            "Page Gap",
            format!("{} px", view.settings.reader_page_gap_px),
            Box::new(|v, w, cx| {
                v.settings.reader_page_gap_px = v.settings.reader_page_gap_px.saturating_sub(4);
                v.persist_settings(None, w, cx);
            }),
            Box::new(|v, w, cx| {
                v.settings.reader_page_gap_px = (v.settings.reader_page_gap_px + 4).min(32);
                v.persist_settings(None, w, cx);
            }),
            cx,
        ))
        .child(stepper_row(
            "preload",
            "Preload Ahead Pages",
            format!("{} pages", view.settings.reader_preload_pages),
            Box::new(|v, w, cx| {
                v.settings.reader_preload_pages =
                    v.settings.reader_preload_pages.saturating_sub(1).max(2);
                v.persist_settings(None, w, cx);
            }),
            Box::new(|v, w, cx| {
                v.settings.reader_preload_pages = (v.settings.reader_preload_pages + 1).min(8);
                v.persist_settings(None, w, cx);
            }),
            cx,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_xs().text_color(fg).child("Backdrop Color"))
                .child(div().flex().items_center().gap_1p5().children(
                    BACKDROP_SWATCHES.iter().map(|&(hex, _)| {
                        let active = view.settings.reader_backdrop.eq_ignore_ascii_case(hex);
                        div()
                            .id(SharedString::from(format!("set-bd-{hex}")))
                            .size(px(22.0))
                            .rounded_full()
                            .bg(rgb(parse_hex_rgb(hex)))
                            .border_2()
                            .border_color(if active { primary } else { border })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.settings.reader_backdrop = hex.to_owned();
                                this.persist_settings(None, window, cx);
                            }))
                    }),
                )),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1p5()
                .child(
                    Button::new("set-cover-off")
                        .xsmall()
                        .when_else(
                            view.settings.reader_cover_offset,
                            |b| b.primary(),
                            |b| b.ghost(),
                        )
                        .label("Cover Solo in Spreads")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.settings.reader_cover_offset = !this.settings.reader_cover_offset;
                            this.persist_settings(None, window, cx);
                        })),
                )
                .child(
                    Button::new("set-smooth-sc")
                        .xsmall()
                        .when_else(
                            view.settings.smooth_scroll_enabled,
                            |b| b.primary(),
                            |b| b.ghost(),
                        )
                        .label("Smooth Wheel")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.settings.smooth_scroll_enabled =
                                !this.settings.smooth_scroll_enabled;
                            this.persist_settings(None, window, cx);
                        })),
                )
                .child(
                    Button::new("set-pgnum")
                        .xsmall()
                        .when_else(
                            view.settings.reader_show_page_numbers,
                            |b| b.primary(),
                            |b| b.ghost(),
                        )
                        .label("Page Number Pill")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.settings.reader_show_page_numbers =
                                !this.settings.reader_show_page_numbers;
                            this.persist_settings(None, window, cx);
                        })),
                )
                .child(
                    Button::new("set-autotrim")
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
                            this.persist_settings(None, window, cx);
                        })),
                )
                .child(
                    Button::new("set-wdim")
                        .xsmall()
                        .when_else(
                            view.settings.reader_white_dim_enabled,
                            |b| b.primary(),
                            |b| b.ghost(),
                        )
                        .label("White-Page Dimming")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.settings.reader_white_dim_enabled =
                                !this.settings.reader_white_dim_enabled;
                            this.persist_settings(None, window, cx);
                        })),
                ),
        );

    let upscaler_card = card_box(
        "Crisp & Real-CUGAN Vulkan AI 2× Upscaler",
        "Runs off-thread during page decode with portable disk caching in ./data/cache/up/.",
        cx,
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(fg)
                    .child("Crisp Sharpen Strength"),
            )
            .child(div().flex().items_center().gap_1().children(
                ["subtle", "balanced", "strong"].into_iter().map(|s| {
                    let active = view.settings.upscaler_shader_strength == s;
                    Button::new(SharedString::from(format!("up-s-{s}")))
                        .xsmall()
                        .when_else(active, |b| b.primary(), |b| b.ghost())
                        .label(s)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.settings.upscaler_shader_strength = s.to_owned();
                            this.persist_settings(None, window, cx);
                        }))
                }),
            )),
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_xs().text_color(fg).child("AI Denoise Model"))
            .child(
                div().flex().flex_wrap().gap_1().children(
                    [
                        "conservative",
                        "no-denoise",
                        "denoise1x",
                        "denoise2x",
                        "denoise3x",
                    ]
                    .into_iter()
                    .map(|d| {
                        let active = view.settings.upscaler_ai_denoise == d;
                        Button::new(SharedString::from(format!("up-d-{d}")))
                            .xsmall()
                            .when_else(active, |b| b.primary(), |b| b.ghost())
                            .label(d)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.settings.upscaler_ai_denoise = d.to_owned();
                                this.persist_settings(None, window, cx);
                            }))
                    }),
                ),
            ),
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(fg)
                    .child("Skip Already-HD Pages (width ≥)"),
            )
            .child(
                div().flex().items_center().gap_1().children(
                    [
                        (0u32, "Never"),
                        (1200, "1200px"),
                        (1600, "1600px"),
                        (2000, "2000px"),
                    ]
                    .into_iter()
                    .map(|(w, lbl)| {
                        let active = view.settings.upscaler_max_input_width == w;
                        Button::new(SharedString::from(format!("up-w-{w}")))
                            .xsmall()
                            .when_else(active, |b| b.primary(), |b| b.ghost())
                            .label(lbl)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.settings.upscaler_max_input_width = w;
                                this.persist_settings(None, window, cx);
                            }))
                    }),
                ),
            ),
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(muted_fg).child(
                if let Some(ref prog) = view.upscaler_progress {
                    prog.message.clone()
                } else if ai_installed {
                    "Real-CUGAN Vulkan AI runtime is installed.".into()
                } else {
                    "Real-CUGAN Vulkan (~46 MB portable download) is not installed.".into()
                },
            ))
            .child(if ai_installed {
                Button::new("set-remove-ai")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Delete)
                    .label("Remove AI")
                    .disabled(view.upscaler_busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.install_or_remove_upscaler(false, window, cx);
                    }))
            } else {
                Button::new("set-install-ai")
                    .xsmall()
                    .primary()
                    .label(if view.upscaler_busy {
                        "Installing..."
                    } else {
                        "Install Real-CUGAN AI"
                    })
                    .disabled(view.upscaler_busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.install_or_remove_upscaler(true, window, cx);
                    }))
            }),
    );

    let keybinds_card = card_box(
        "Reader Keybind Remapper",
        "Click any binding and press a key to remap (Esc cancels).",
        cx,
    )
    .children(KeybindField::ALL.into_iter().map(|(field, label)| {
        let capturing = view.capturing_keybind == Some(field);
        let current = format_key_label(field.get(&view.settings.reader_keybinds));
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_xs().text_color(fg).child(label))
            .child(
                Button::new(SharedString::from(format!("kb-{field:?}")))
                    .xsmall()
                    .when_else(capturing, |b| b.primary(), |b| b.ghost())
                    .label(if capturing {
                        "Press any key...".into()
                    } else {
                        current
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.capturing_keybind = Some(field);
                        this.focus.focus(window, cx);
                        cx.notify();
                    })),
            )
    }))
    .child(
        div().pt_1().flex().justify_end().child(
            Button::new("kb-reset-all")
                .xsmall()
                .ghost()
                .label("Reset Keybinds to Defaults")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.settings.reader_keybinds = ReaderKeybinds::default();
                    this.capturing_keybind = None;
                    this.persist_settings(Some("Reset reader keybinds to defaults."), window, cx);
                })),
        ),
    );

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(presets_card)
        .child(defaults_card)
        .child(upscaler_card)
        .child(keybinds_card)
        .into_any_element()
}
