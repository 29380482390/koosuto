use super::{
    helpers::{
        filter_and_sort_chapters, format_chapter_number, format_relative_date, has_read_chapter,
        strip_html_synopsis, ChapterFilter,
    },
    DetailTab, MangaDetailModal,
};
use gpui::{
    div, img, prelude::*, px, uniform_list, AnyElement, Context, FontWeight, ObjectFit,
    SharedString, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::Input,
    ActiveTheme, Disableable, IconName, Sizable,
};
use koosuto_core::trackers::SourceBindingInfo;

impl MangaDetailModal {
    pub(super) fn render_active_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.tab {
            DetailTab::Chapters => self.render_chapters_tab(cx),
            DetailTab::Matcher => self.render_matcher_tab(cx),
            DetailTab::Trackers => self.render_trackers_tab(cx),
            DetailTab::Cover => self.render_cover_tab(window, cx),
            DetailTab::Related => self.render_related_tab(cx),
        }
    }

    fn render_chapters_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let progress = self.row.entry.progress;
        let filter_key = (
            self.chapters_rev,
            progress,
            self.chapter_filter,
            self.scanlator_filter.clone(),
            self.chapter_search.clone(),
            self.sort_asc,
        );
        if self.cached_filter_key.as_ref() != Some(&filter_key) {
            self.filtered_chapters = filter_and_sort_chapters(
                &self.chapters,
                progress,
                &self.history_map,
                self.chapter_filter,
                self.scanlator_filter.as_deref(),
                &self.chapter_search,
                self.sort_asc,
            );
            self.cached_filter_key = Some(filter_key);
        }
        let has_binding = self.row.entry.binding.is_some();
        let total_filtered = self.filtered_chapters.len();

        if !has_binding {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_color(theme.muted_foreground)
                .child(div().text_sm().child("No reading source bound yet."))
                .child(
                    Button::new("det-go-match")
                        .primary()
                        .small()
                        .icon(IconName::Search)
                        .label("Find & Bind a Source")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.tab = DetailTab::Matcher;
                            this.run_source_search(None, window, cx);
                            cx.notify();
                        })),
                )
                .into_any_element();
        }

        let source_name = self
            .row
            .entry
            .binding
            .as_ref()
            .map(|b| b.source_name.clone())
            .unwrap_or_default();
        let show_healer = self.settings.dead_source_auto_healer;

        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(theme.background)
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("{source_name} · {} ch", self.chapters.len())),
                    )
                    .children(
                        [
                            ChapterFilter::All,
                            ChapterFilter::Unread,
                            ChapterFilter::Downloaded,
                        ]
                        .into_iter()
                        .map(|f| {
                            Button::new(SharedString::from(format!("ch-f-{}", f.label())))
                                .xsmall()
                                .when_else(self.chapter_filter == f, |b| b.primary(), |b| b.ghost())
                                .label(f.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.chapter_filter = f;
                                    cx.notify();
                                }))
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div().w(px(170.0)).child(
                            Input::new(&self.chapter_search_input)
                                .xsmall()
                                .cleanable(true),
                        ),
                    )
                    .child(
                        Button::new("ch-sort")
                            .outline()
                            .xsmall()
                            .icon(if self.sort_asc {
                                IconName::SortAscending
                            } else {
                                IconName::SortDescending
                            })
                            .label(if self.sort_asc { "Oldest" } else { "Newest" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sort_asc = !this.sort_asc;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("ch-refresh")
                            .outline()
                            .xsmall()
                            .disabled(self.chapters_loading)
                            .icon(IconName::RefreshCw)
                            .label(if self.chapters_loading {
                                "Loading…"
                            } else {
                                "Refresh"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.load_chapters(true, window, cx);
                            })),
                    ),
            );

        let scanlator_bar = (!self.cached_scanlators.is_empty()).then(|| {
            let current_pref = self.row.entry.scanlator_preference.clone();
            let scanlators = self.cached_scanlators.clone();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Scanlator:"),
                )
                .child(
                    Button::new("sc-all")
                        .xsmall()
                        .when_else(
                            self.scanlator_filter.is_none(),
                            |b| b.primary(),
                            |b| b.ghost(),
                        )
                        .label("All")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.scanlator_filter = None;
                            this.set_scanlator_preference(None, window, cx);
                        })),
                )
                .children(scanlators.into_iter().take(8).map(|sc| {
                    let active = self.scanlator_filter.as_deref() == Some(sc.as_str())
                        || (self.scanlator_filter.is_none()
                            && current_pref.as_deref() == Some(sc.as_str()));
                    let chosen = sc.clone();
                    Button::new(SharedString::from(format!("sc-{sc}")))
                        .xsmall()
                        .when_else(active, |b| b.primary(), |b| b.outline())
                        .label(sc)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.scanlator_filter = Some(chosen.clone());
                            this.set_scanlator_preference(Some(chosen.clone()), window, cx);
                        }))
                }))
        });

        let fallback_panel = self.fallback_for_chapter.map(|target_ch| {
            let hits = self.fallback_hits.clone();
            let loading = self.fallback_loading;
            div()
                .p_2p5()
                .rounded_xl()
                .bg(theme.background)
                .border_1()
                .border_color(theme.warning.opacity(0.6))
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
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.warning)
                                .child(format!(
                                    "Dead-Source Auto-Healer · Mirrors for Ch. {target_ch}"
                                )),
                        )
                        .child(
                            Button::new("fb-close")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.fallback_for_chapter = None;
                                    this.fallback_hits.clear();
                                    cx.notify();
                                })),
                        ),
                )
                .when(loading, |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("Searching installed sources for fallback chapter…"),
                    )
                })
                .when(!loading && hits.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("No alternate source has this chapter yet."),
                    )
                })
                .children(hits.into_iter().take(6).enumerate().map(|(idx, hit)| {
                    let source_name = hit.source_name.clone();
                    let manga_title = hit.manga_title.clone();
                    let binding = SourceBindingInfo {
                        provider_type: "suwayomi".into(),
                        source_id: hit.source_id.clone(),
                        source_name: hit.source_name.clone(),
                        manga_id: hit.manga_id.clone(),
                        manga_url: hit.chapter.url.clone(),
                        manga_title: hit.manga_title.clone(),
                        bound_at: chrono::Utc::now().to_rfc3339(),
                    };
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .child(div().truncate().child(format!(
                            "{source_name} · {manga_title} ({})",
                            hit.chapter.raw_name
                        )))
                        .child(
                            Button::new(SharedString::from(format!("fb-bind-{idx}")))
                                .primary()
                                .xsmall()
                                .label("Switch Source")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.bind_source(binding.clone(), window, cx);
                                })),
                        )
                }))
        });

        let list_body: AnyElement = if self.chapters_loading && self.chapters.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Loading chapters from source…")
                .into_any_element()
        } else if total_filtered == 0 {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("No chapters match this filter.")
                .into_any_element()
        } else {
            let is_local = self
                .row
                .entry
                .binding
                .as_ref()
                .is_some_and(|b| b.provider_type == "local");
            uniform_list(
                "detail-chapters-list",
                total_filtered,
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                    let t = cx.theme();
                    let bg = t.background;
                    let surface = t.muted;
                    let border = t.border;
                    let fg = t.foreground;
                    let muted = t.muted_foreground;
                    let accent = t.primary;
                    let success = t.success;
                    let warning = t.warning;
                    let prog = this.row.entry.progress;

                    let mut out = Vec::with_capacity(range.len());
                    for pos in range {
                        let ch_idx = this.filtered_chapters[pos];
                        let ch = &this.chapters[ch_idx];
                        let ch_id = ch.id.clone();
                        let ch_num = ch.chapter_number;
                        let is_read = has_read_chapter(ch, prog, &this.history_map);
                        let hist = this.history_map.get(&ch.id);
                        let resume_badge = hist.and_then(|h| {
                            (!h.completed && h.page_index > 0).then(|| {
                                if h.total_pages > 0 {
                                    format!("p.{}/{}", h.page_index + 1, h.total_pages)
                                } else {
                                    format!("p.{}", h.page_index + 1)
                                }
                            })
                        });
                        let label = format_chapter_number(ch);
                        let raw_name = ch.raw_name.clone();
                        let meta_parts = [
                            ch.scanlator.clone().unwrap_or_default(),
                            format_relative_date(ch.upload_date),
                        ]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                        let downloaded = ch.is_downloaded;
                        let outlier = ch.is_outlier;

                        out.push(
                            div()
                                .id(SharedString::from(format!("ch-row-{ch_idx}")))
                                .w_full()
                                .h(px(52.0))
                                .px_3()
                                .border_b_1()
                                .border_color(border)
                                .bg(if is_read { bg } else { surface })
                                .hover(|s| s.bg(accent.opacity(0.08)))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_chapter_in_reader(ch_idx, window, cx);
                                }))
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
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(if is_read { muted } else { fg })
                                                        .child(label),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_xs()
                                                        .text_color(if is_read { muted } else { fg })
                                                        .child(raw_name),
                                                )
                                                .when(outlier, |el| {
                                                    el.child(
                                                        div()
                                                            .px_1()
                                                            .rounded_sm()
                                                            .bg(warning.opacity(0.2))
                                                            .text_xs()
                                                            .text_color(warning)
                                                            .child("Outlier"),
                                                    )
                                                })
                                                .when_some(resume_badge, |el, badge| {
                                                    el.child(
                                                        div()
                                                            .px_1p5()
                                                            .rounded_sm()
                                                            .bg(accent.opacity(0.18))
                                                            .text_xs()
                                                            .text_color(accent)
                                                            .child(badge),
                                                    )
                                                })
                                                .when(downloaded, |el| {
                                                    el.child(
                                                        div()
                                                            .px_1()
                                                            .rounded_sm()
                                                            .bg(success.opacity(0.18))
                                                            .text_xs()
                                                            .text_color(success)
                                                            .child("CBZ"),
                                                    )
                                                }),
                                        )
                                        .when(!meta_parts.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted)
                                                    .truncate()
                                                    .child(meta_parts),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .when_some(ch_num.filter(|&n| n > 0.0), |el, num| {
                                            el.child(
                                                Button::new(SharedString::from(format!(
                                                    "ch-mark-{ch_idx}"
                                                )))
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Check)
                                                .tooltip(format!(
                                                    "Mark Ch. {} & all previous read",
                                                    num.floor() as i32
                                                ))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    this.set_progress(
                                                        num.floor() as i32,
                                                        window,
                                                        cx,
                                                    );
                                                })),
                                            )
                                            .when(show_healer, |el| {
                                                el.child(
                                                    Button::new(SharedString::from(format!(
                                                        "ch-heal-{ch_idx}"
                                                    )))
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::RefreshCw)
                                                    .tooltip(
                                                        "Dead-Source Auto-Healer: find mirror for this chapter",
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.find_fallback(num, window, cx);
                                                        },
                                                    )),
                                                )
                                            })
                                        })
                                        .when(!is_local && !downloaded, |el| {
                                            let dl_id = ch_id.clone();
                                            el.child(
                                                Button::new(SharedString::from(format!(
                                                    "ch-dl-{ch_idx}"
                                                )))
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::ArrowDown)
                                                .tooltip("Download chapter (.cbz)")
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    this.download_chapter(
                                                        dl_id.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                })),
                                            )
                                        }),
                                ),
                        );
                    }
                    out
                }),
            )
            .track_scroll(&self.chapters_scroll)
            .size_full()
            .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(toolbar)
            .when_some(scanlator_bar, |el, bar| el.child(bar))
            .when_some(fallback_panel, |el, fb| el.child(fb))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .rounded_xl()
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .child(list_body),
            )
            .into_any_element()
    }

    fn render_matcher_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let binding = self.row.entry.binding.clone();
        let searching = self.matcher_searching;

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2p5()
            .when_some(binding, |el, b| {
                let open_url = b.manga_url.clone();
                el.child(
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
                                .text_xs()
                                .child(format!(
                                    "Bound: {} · {} ({})",
                                    b.source_name, b.manga_title, b.provider_type
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .when(
                                    open_url.starts_with("http://")
                                        || open_url.starts_with("https://"),
                                    |el| {
                                        el.child(
                                            Button::new("m-open-src")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::ExternalLink)
                                                .label("Open")
                                                .on_click(move |_, _, _| {
                                                    let _ = open::that(&open_url);
                                                }),
                                        )
                                    },
                                )
                                .child(
                                    Button::new("m-unbind")
                                        .outline()
                                        .xsmall()
                                        .label("Unbind")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.unbind_source(window, cx);
                                        })),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.matcher_input).small()))
                    .child(
                        Button::new("m-search-btn")
                            .primary()
                            .small()
                            .disabled(searching)
                            .icon(IconName::Search)
                            .label(if searching { "Searching…" } else { "Search / URL" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                let q = this.matcher_input.read(cx).value().trim().to_owned();
                                let arg = (!q.is_empty()).then_some(q);
                                this.run_source_search(arg, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("matcher-results")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .when(searching, |el| {
                        el.child(
                            div()
                                .py_6()
                                .text_center()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Searching installed sources & validating chapter counts…"),
                        )
                    })
                    .when(!searching && self.candidates.is_empty(), |el| {
                        el.child(
                            div()
                                .py_6()
                                .text_center()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Click Search to scan installed extensions, or paste a manga URL (https://...) to resolve directly."),
                        )
                    })
                    .children(self.candidates.iter().enumerate().map(|(i, cand)| {
                        let sim_pct = (cand.similarity_score * 100.0).round() as u32;
                        let latest = cand
                            .latest_chapter
                            .map(|c| format!("Ch. {c}"))
                            .unwrap_or_else(|| format!("{} ch", cand.chapter_count));
                        let binding = SourceBindingInfo {
                            provider_type: cand.provider_type.clone(),
                            source_id: cand.source_id.clone(),
                            source_name: cand.source_name.clone(),
                            manga_id: cand.manga_id.clone(),
                            manga_url: cand.manga_url.clone(),
                            manga_title: cand.manga_title.clone(),
                            bound_at: chrono::Utc::now().to_rfc3339(),
                        };
                        div()
                            .p_2p5()
                            .rounded_xl()
                            .bg(theme.background)
                            .border_1()
                            .border_color(if cand.has_next_unread {
                                theme.primary.opacity(0.5)
                            } else {
                                theme.border
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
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
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .truncate()
                                                    .child(cand.manga_title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .rounded_sm()
                                                    .bg(theme.muted)
                                                    .text_xs()
                                                    .text_color(theme.primary)
                                                    .child(format!("{sim_pct}%")),
                                            )
                                            .when(cand.has_next_unread, |el| {
                                                el.child(
                                                    div()
                                                        .px_1p5()
                                                        .rounded_sm()
                                                        .bg(theme.success.opacity(0.18))
                                                        .text_xs()
                                                        .text_color(theme.success)
                                                        .child("Has Next Unread"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(format!(
                                                "{} ({}) · Latest: {latest} · Matched via \"{}\"",
                                                cand.source_name,
                                                cand.source_lang.to_uppercase(),
                                                cand.matched_query
                                            )),
                                    ),
                            )
                            .child(
                                Button::new(SharedString::from(format!("cand-bind-{i}")))
                                    .primary()
                                    .small()
                                    .label("Bind")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.bind_source(binding.clone(), window, cx);
                                    })),
                            )
                    })),
            )
            .into_any_element()
    }

    fn render_trackers_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let entry = &self.row.entry;
        let current_lists = &entry.custom_lists;

        div()
            .id("trackers-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            // AniList Custom Lists
            .child(
                div()
                    .p_3()
                    .rounded_xl()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("AniList Custom Lists"),
                    )
                    .child(div().flex().flex_wrap().gap_2().children(
                        self.available_custom_lists.iter().map(|list_name| {
                            let checked = current_lists.iter().any(|l| l == list_name);
                            let name = list_name.clone();
                            Checkbox::new(SharedString::from(format!("det-cl-{list_name}")))
                                .checked(checked)
                                .label(list_name.clone())
                                .on_click(cx.listener(move |this, &next, window, cx| {
                                    this.toggle_custom_list(name.clone(), next, window, cx);
                                }))
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.custom_list_input).small()),
                            )
                            .child(
                                Button::new("det-add-cl")
                                    .outline()
                                    .small()
                                    .label("Add List")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let name = this
                                            .custom_list_input
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .to_owned();
                                        if !name.is_empty() {
                                            this.custom_list_input.update(cx, |s, cx| {
                                                s.set_value("", window, cx);
                                            });
                                            this.toggle_custom_list(name, true, window, cx);
                                        }
                                    })),
                            ),
                    ),
            )
            // Secondary Trackers (MAL & MangaUpdates)
            .child(
                div()
                    .p_3()
                    .rounded_xl()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Secondary Trackers (MyAnimeList & MangaUpdates)"),
                            )
                            .when(!self.sec_links.is_empty(), |el| {
                                el.child(
                                    Button::new("sec-sync-now")
                                        .outline()
                                        .xsmall()
                                        .disabled(self.sec_busy)
                                        .icon(IconName::RefreshCw)
                                        .label("Sync Linked")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sync_secondary(window, cx);
                                        })),
                                )
                            }),
                    )
                    .children(["mal", "mangaupdates"].into_iter().map(|prov| {
                        let label = if prov == "mal" {
                            "MyAnimeList"
                        } else {
                            "MangaUpdates"
                        };
                        let linked = self.sec_links.iter().find(|l| l.provider == prov);
                        let account = self.sec_accounts.iter().find(|a| a.provider == prov);
                        div()
                            .p_2()
                            .rounded_lg()
                            .bg(theme.muted)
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
                                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child(
                                        match account {
                                            Some(a) => format!("{label} ({})", a.username),
                                            None => format!("{label} (not connected)"),
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .truncate()
                                            .child(match linked {
                                                Some(l) => format!(
                                                    "Linked: {} (#{}){}",
                                                    l.remote_title,
                                                    l.remote_id,
                                                    l.last_synced_chapter
                                                        .map(|c| format!(" · Ch. {c}"))
                                                        .unwrap_or_default()
                                                ),
                                                None => "Not linked yet".into(),
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_1()
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "sec-search-{prov}"
                                        )))
                                        .outline()
                                        .xsmall()
                                        .disabled(self.sec_busy)
                                        .icon(IconName::Search)
                                        .label("Search")
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.search_secondary(prov, window, cx);
                                            }),
                                        ),
                                    )
                                    .when(linked.is_some(), |el| {
                                        el.child(
                                            Button::new(SharedString::from(format!(
                                                "sec-unlink-{prov}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("Unlink")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.unlink_secondary(prov, window, cx);
                                            })),
                                        )
                                    }),
                            )
                    }))
                    .when(!self.sec_hits.is_empty(), |el| {
                        el.child(div().flex().flex_col().gap_1().children(
                            self.sec_hits.iter().enumerate().map(|(i, hit)| {
                                let hit_c = hit.clone();
                                div()
                                    .p_2()
                                    .rounded_lg()
                                    .bg(theme.popover)
                                    .border_1()
                                    .border_color(theme.border)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(div().text_xs().truncate().child(format!(
                                        "{} ({}) {}",
                                        hit.title,
                                        hit.provider.to_uppercase(),
                                        hit.year.as_deref().unwrap_or("")
                                    )))
                                    .child(
                                        Button::new(SharedString::from(format!("sec-link-{i}")))
                                            .primary()
                                            .xsmall()
                                            .label("Link")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.link_secondary(hit_c.clone(), window, cx);
                                            })),
                                    )
                            }),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn render_cover_tab(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let loading = self.covers_loading;
        let has_custom = self.row.entry.has_custom_cover;

        div()
            .id("cover-tab-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .p_3()
                    .rounded_xl()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("cov-pick-file")
                                    .primary()
                                    .small()
                                    .icon(IconName::FolderOpen)
                                    .label("Choose Local Image…")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_local_cover(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("cov-fetch")
                                    .outline()
                                    .small()
                                    .disabled(loading)
                                    .icon(IconName::RefreshCw)
                                    .label(if loading {
                                        "Fetching Covers…"
                                    } else {
                                        "Fetch Cover Candidates"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load_cover_candidates(window, cx);
                                    })),
                            )
                            .when(has_custom, |el| {
                                el.child(
                                    Button::new("cov-reset")
                                        .ghost()
                                        .small()
                                        .label("Reset Default")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.set_custom_cover(None, window, cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.cover_url_input).small()),
                            )
                            .child(
                                Button::new("cov-apply-url")
                                    .outline()
                                    .small()
                                    .label("Apply URL")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let url =
                                            this.cover_url_input.read(cx).value().trim().to_owned();
                                        if !url.is_empty() {
                                            this.set_custom_cover(Some(url), window, cx);
                                        }
                                    })),
                            ),
                    ),
            )
            .child(div().flex().flex_wrap().gap_2p5().children(
                self.cover_candidates.iter().enumerate().map(|(i, cand)| {
                    let url = cand.cover_url.clone();
                    let preview = self.candidate_cover_paths.get(&cand.cover_url).cloned();
                    div()
                        .id(SharedString::from(format!("cov-cand-{i}")))
                        .w(px(140.0))
                        .p_2()
                        .rounded_xl()
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                        .hover(|s| s.border_color(theme.primary))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_custom_cover(Some(url.clone()), window, cx);
                        }))
                        .child(
                            div()
                                .w_full()
                                .h(px(176.0))
                                .rounded_lg()
                                .overflow_hidden()
                                .bg(theme.muted)
                                .when_some(preview, |el, path| {
                                    el.child(img(path).size_full().object_fit(ObjectFit::Cover))
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(cand.source_name.clone()),
                        )
                }),
            ))
            .into_any_element()
    }

    fn render_related_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(details) = &self.media_details else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if self.row.entry.anilist_id.is_some() {
                    "Loading AniList metadata & recommendations…"
                } else {
                    "Link this entry to AniList to view synopsis, relations, and recommendations."
                })
                .into_any_element();
        };

        let synopsis = details
            .description
            .as_deref()
            .map(strip_html_synopsis)
            .filter(|s| !s.is_empty());

        div()
            .id("related-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .when_some(synopsis, |el, text| {
                el.child(
                    div()
                        .p_3()
                        .rounded_xl()
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.muted_foreground)
                                .child("SYNOPSIS"),
                        )
                        .child(div().text_xs().text_color(theme.foreground).child(text)),
                )
            })
            .when(!details.relations.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.muted_foreground)
                                .child("RELATIONS"),
                        )
                        .children(details.relations.iter().take(8).map(|rel| {
                            let title = rel
                                .title_english
                                .as_deref()
                                .unwrap_or(&rel.title_romaji)
                                .to_owned();
                            let rel_c = rel.clone();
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
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .text_xs()
                                        .truncate()
                                        .child(format!("{} · {title}", rel.relation_type)),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "add-rel-{}",
                                        rel.anilist_id
                                    )))
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::Plus)
                                    .label("Add")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.add_anilist_related(
                                            rel_c.anilist_id,
                                            rel_c.title_romaji.clone(),
                                            rel_c.title_english.clone(),
                                            rel_c.cover_url.clone(),
                                            rel_c.chapters,
                                            rel_c.is_adult,
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                        })),
                )
            })
            .when(!details.recommendations.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.muted_foreground)
                                .child("RECOMMENDATIONS"),
                        )
                        .children(details.recommendations.iter().take(8).map(|rec| {
                            let title = rec
                                .title_english
                                .as_deref()
                                .unwrap_or(&rec.title_romaji)
                                .to_owned();
                            let score = rec
                                .average_score
                                .map(|s| format!(" · ★ {s}%"))
                                .unwrap_or_default();
                            let rec_c = rec.clone();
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
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .text_xs()
                                        .truncate()
                                        .child(format!("{title}{score}")),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "add-rec-{}",
                                        rec.anilist_id
                                    )))
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::Plus)
                                    .label("Add")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.add_anilist_related(
                                            rec_c.anilist_id,
                                            rec_c.title_romaji.clone(),
                                            rec_c.title_english.clone(),
                                            rec_c.cover_url.clone(),
                                            rec_c.chapters,
                                            rec_c.is_adult,
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                        })),
                )
            })
            .into_any_element()
    }
}
