use super::{
    library::state::{pick_entry_title, total_chapter_cap, LayoutMode, READER_PRESETS},
    Section,
};
use gpui::{
    div, img, prelude::*, px, AnyElement, Context, Entity, EventEmitter, FocusHandle, FontWeight,
    KeyDownEvent, MouseButton, ObjectFit, SharedString, Window,
};
use gpui_component::{
    input::{Input, InputEvent, InputState},
    ActiveTheme, Icon, IconName, Sizable,
};
use koosuto_core::{db::AppSettings, reading::LibraryRow};
use std::{collections::HashMap, path::PathBuf};

#[derive(Debug, Clone)]
pub enum PaletteCommand {
    Close,
    SelectEntry(i64),
    Navigate(Section),
    SetLayout(LayoutMode),
    ApplyReaderPreset(&'static str),
    SyncLibrary,
    CheckUpdates,
    OpenAutoMatch,
    OpenBulkMigrate,
    ToggleIncognito,
    ToggleFullscreen,
    OpenActivity,
    OpenSettings,
    OpenSetup,
}

pub struct PaletteItem {
    id: String,
    group: &'static str,
    title: String,
    subtitle: Option<String>,
    cover: Option<PathBuf>,
    pinned: bool,
    icon: IconName,
    keywords: String,
    command: PaletteCommand,
}

pub struct CommandPalette {
    input: Entity<InputState>,
    focus: FocusHandle,
    query: String,
    active_idx: usize,
    all_items: Vec<PaletteItem>,
    matched: Vec<usize>,
}

impl EventEmitter<PaletteCommand> for CommandPalette {}

impl CommandPalette {
    pub fn from_items(
        all_items: Vec<PaletteItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Jump to manga, layout, reader preset, or action...")
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        cx.subscribe_in(
            &input,
            window,
            |this, state, event, _window, cx| match event {
                InputEvent::Change => {
                    let next = state.read(cx).value().to_string();
                    if this.query != next {
                        this.query = next;
                        this.recompute();
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    this.activate_selected(cx);
                }
                _ => {}
            },
        )
        .detach();

        let mut palette = Self {
            input,
            focus: cx.focus_handle(),
            query: String::new(),
            active_idx: 0,
            all_items,
            matched: Vec::new(),
        };
        palette.recompute();
        palette
    }

    fn recompute(&mut self) {
        let tokens: Vec<String> = self
            .query
            .split_whitespace()
            .map(|t| t.to_ascii_lowercase())
            .collect();
        let mut scored: Vec<(u8, usize)> = self
            .all_items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                if tokens.is_empty() {
                    let rank = match item.group {
                        "Actions" => 0,
                        "Navigate" => 1,
                        "Layouts" => 2,
                        "Reader Presets" => 3,
                        _ => 4,
                    };
                    return Some((rank, i));
                }
                if !tokens.iter().all(|tok| item.keywords.contains(tok)) {
                    return None;
                }
                let title_lower = item.title.to_ascii_lowercase();
                let score = if title_lower.starts_with(&tokens[0]) {
                    0
                } else if title_lower.contains(&tokens[0]) {
                    1
                } else {
                    2
                };
                Some((score, i))
            })
            .collect();

        scored.sort_by_key(|&(rank, idx)| (rank, idx));
        self.matched = scored.into_iter().take(40).map(|(_, i)| i).collect();
        if self.active_idx >= self.matched.len() {
            self.active_idx = 0;
        }
    }

    fn activate_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(&idx) = self.matched.get(self.active_idx) {
            let cmd = self.all_items[idx].command.clone();
            cx.emit(cmd);
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                cx.emit(PaletteCommand::Close);
            }
            "down" => {
                cx.stop_propagation();
                if !self.matched.is_empty() {
                    self.active_idx = (self.active_idx + 1) % self.matched.len();
                    cx.notify();
                }
            }
            "up" => {
                cx.stop_propagation();
                if !self.matched.is_empty() {
                    self.active_idx = if self.active_idx == 0 {
                        self.matched.len() - 1
                    } else {
                        self.active_idx - 1
                    };
                    cx.notify();
                }
            }
            _ => {}
        }
    }
}

pub fn build_items(
    rows: &[LibraryRow],
    covers: &HashMap<i64, PathBuf>,
    settings: &AppSettings,
) -> Vec<PaletteItem> {
    let mut items = Vec::with_capacity(rows.len() + 20);
    let lang = settings.title_language.as_str();

    for row in rows {
        let e = &row.entry;
        let title = pick_entry_title(e, lang).to_owned();
        let cap = total_chapter_cap(row);
        let source = e
            .binding
            .as_ref()
            .map(|b| b.source_name.as_str())
            .unwrap_or("Unbound");
        let ch = match cap.filter(|&c| c > 0) {
            Some(c) => format!("Ch. {} / {} · {}", e.progress, c, source),
            None => format!("Ch. {} · {}", e.progress, source),
        };
        let mut kw = format!(
            "{} {} {} {} {}",
            title,
            e.title_romaji,
            e.title_english.as_deref().unwrap_or(""),
            e.title_native.as_deref().unwrap_or(""),
            source
        );
        for s in &e.synonyms {
            kw.push(' ');
            kw.push_str(s);
        }
        items.push(PaletteItem {
            id: format!("entry:{}", e.id),
            group: "Library",
            title,
            subtitle: Some(ch),
            cover: covers.get(&e.id).cloned(),
            pinned: e.pinned,
            icon: IconName::BookOpen,
            keywords: kw.to_ascii_lowercase(),
            command: PaletteCommand::SelectEntry(e.id),
        });
    }

    items.push(PaletteItem {
        id: "act:sync".into(),
        group: "Actions",
        title: "Sync Library (AniList / Suwayomi)".into(),
        subtitle: Some("Pull updates & flush offline sync queue".into()),
        cover: None,
        pinned: false,
        icon: IconName::RefreshCw,
        keywords: "sync library anilist suwayomi pull flush refresh".into(),
        command: PaletteCommand::SyncLibrary,
    });
    items.push(PaletteItem {
        id: "act:updates".into(),
        group: "Actions",
        title: "Check New Chapters".into(),
        subtitle: Some("Scan bound titles for newly released chapters".into()),
        cover: None,
        pinned: false,
        icon: IconName::RefreshCw,
        keywords: "check updates new chapters unread refresh".into(),
        command: PaletteCommand::CheckUpdates,
    });
    items.push(PaletteItem {
        id: "act:automatch".into(),
        group: "Actions",
        title: "Auto-Match Unbound Titles".into(),
        subtitle: Some("Batch-search installed extensions for unbound library manga".into()),
        cover: None,
        pinned: false,
        icon: IconName::Search,
        keywords: "auto match bind unbound sources matcher batch".into(),
        command: PaletteCommand::OpenAutoMatch,
    });
    items.push(PaletteItem {
        id: "act:migrate".into(),
        group: "Actions",
        title: "Bulk Migrate Sources".into(),
        subtitle: Some("Move titles off broken or slow extensions in batch".into()),
        cover: None,
        pinned: false,
        icon: IconName::Network,
        keywords: "bulk migrate source broken extension switch replace".into(),
        command: PaletteCommand::OpenBulkMigrate,
    });
    items.push(PaletteItem {
        id: "act:incognito".into(),
        group: "Actions",
        title: if settings.incognito_mode {
            "Disable Incognito Mode".into()
        } else {
            "Enable Incognito Mode".into()
        },
        subtitle: Some("Pause local reading history & tracker sync".into()),
        cover: None,
        pinned: false,
        icon: if settings.incognito_mode {
            IconName::Eye
        } else {
            IconName::EyeOff
        },
        keywords: "incognito private pause sync history".into(),
        command: PaletteCommand::ToggleIncognito,
    });
    items.push(PaletteItem {
        id: "act:fullscreen".into(),
        group: "Actions",
        title: "Toggle Fullscreen (F11)".into(),
        subtitle: None,
        cover: None,
        pinned: false,
        icon: IconName::Maximize,
        keywords: "fullscreen f11 maximize window".into(),
        command: PaletteCommand::ToggleFullscreen,
    });
    items.push(PaletteItem {
        id: "act:activity".into(),
        group: "Actions",
        title: "Open Activity & Stats".into(),
        subtitle: Some("Reading history, updates feed & AniList statistics".into()),
        cover: None,
        pinned: false,
        icon: IconName::ChartPie,
        keywords: "activity stats history heatmap streak anilist updates".into(),
        command: PaletteCommand::OpenActivity,
    });
    items.push(PaletteItem {
        id: "act:settings".into(),
        group: "Actions",
        title: "Open Settings".into(),
        subtitle: Some("Appearance, Reader, Sync, Engine & Backups".into()),
        cover: None,
        pinned: false,
        icon: IconName::Settings,
        keywords: "settings preferences theme opacity keybinds backups updates".into(),
        command: PaletteCommand::OpenSettings,
    });
    items.push(PaletteItem {
        id: "act:setup".into(),
        group: "Actions",
        title: "Open Setup Wizard".into(),
        subtitle: Some("Configure Suwayomi engine, AniList & defaults".into()),
        cover: None,
        pinned: false,
        icon: IconName::Settings,
        keywords: "setup wizard onboarding anilist engine bootstrap".into(),
        command: PaletteCommand::OpenSetup,
    });

    for section in Section::ALL {
        items.push(PaletteItem {
            id: format!("nav:{}", section.label()),
            group: "Navigate",
            title: format!("Go to {}", section.label()),
            subtitle: None,
            cover: None,
            pinned: false,
            icon: section.icon(),
            keywords: format!("go to navigate {}", section.label().to_ascii_lowercase()),
            command: PaletteCommand::Navigate(section),
        });
    }

    for layout in LayoutMode::ALL {
        items.push(PaletteItem {
            id: format!("layout:{}", layout.as_str()),
            group: "Layouts",
            title: format!("Layout: {}", layout.label()),
            subtitle: Some(format!("Switch library grid to {}", layout.as_str())),
            cover: None,
            pinned: false,
            icon: IconName::LayoutDashboard,
            keywords: format!(
                "layout {} {}",
                layout.label().to_ascii_lowercase(),
                layout.as_str()
            ),
            command: PaletteCommand::SetLayout(layout),
        });
    }

    for preset in &READER_PRESETS {
        items.push(PaletteItem {
            id: format!("reader:{}", preset.id),
            group: "Reader Presets",
            title: preset.name.to_owned(),
            subtitle: Some(preset.description.to_owned()),
            cover: None,
            pinned: false,
            icon: IconName::BookOpen,
            keywords: format!(
                "reader preset {} {}",
                preset.name.to_ascii_lowercase(),
                preset.description.to_ascii_lowercase()
            ),
            command: PaletteCommand::ApplyReaderPreset(preset.id),
        });
    }

    items
}

impl Render for CommandPalette {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let mut last_group: Option<&'static str> = None;
        let mut rows: Vec<AnyElement> = Vec::with_capacity(self.matched.len() + 6);

        for (pos, &item_idx) in self.matched.iter().enumerate() {
            let item = &self.all_items[item_idx];
            if last_group != Some(item.group) {
                last_group = Some(item.group);
                rows.push(
                    div()
                        .px_3()
                        .pt_2()
                        .pb_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(item.group)
                        .into_any_element(),
                );
            }
            let active = pos == self.active_idx;
            let cmd = item.command.clone();
            let thumb: AnyElement =
                if let Some(path) = &item.cover {
                    div()
                        .w(px(26.0))
                        .h(px(36.0))
                        .rounded_sm()
                        .overflow_hidden()
                        .bg(theme.background)
                        .flex_shrink_0()
                        .child(img(path.clone()).size_full().object_fit(ObjectFit::Cover))
                        .into_any_element()
                } else {
                    div()
                        .size(px(28.0))
                        .rounded_md()
                        .bg(if active {
                            theme.primary.opacity(0.22)
                        } else {
                            theme.background
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(Icon::new(item.icon.clone()).with_size(px(14.0)).text_color(
                            if active {
                                theme.primary
                            } else {
                                theme.muted_foreground
                            },
                        ))
                        .into_any_element()
                };

            rows.push(
                div()
                    .id(SharedString::from(format!("pal-{}", item.id)))
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if active {
                        theme.primary.opacity(0.16)
                    } else {
                        theme.popover
                    })
                    .hover(|s| s.bg(theme.secondary_hover))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(cmd.clone());
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(thumb)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .when(item.pinned, |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme.primary)
                                                        .child("★"),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.foreground)
                                                    .truncate()
                                                    .child(item.title.clone()),
                                            ),
                                    )
                                    .when_some(item.subtitle.clone(), |el, sub| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .truncate()
                                                .child(sub),
                                        )
                                    }),
                            ),
                    )
                    .when(active, |el| {
                        el.child(
                            Icon::new(IconName::ArrowRight)
                                .with_size(px(14.0))
                                .text_color(theme.primary),
                        )
                    })
                    .into_any_element(),
            );
        }

        div()
            .id("palette-backdrop")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x00000090))
            .flex()
            .justify_center()
            .items_start()
            .pt(px(88.0))
            .px_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PaletteCommand::Close)),
            )
            .child(
                div()
                    .id("palette-panel")
                    .w(px(620.0))
                    .max_w_full()
                    .rounded_2xl()
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div().p_3().border_b_1().border_color(theme.border).child(
                            Input::new(&self.input)
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).with_size(px(15.0))),
                        ),
                    )
                    .child(
                        div()
                            .id("palette-list")
                            .max_h(px(440.0))
                            .overflow_y_scroll()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .when_else(
                                rows.is_empty(),
                                |el| {
                                    el.child(
                                        div()
                                            .py_8()
                                            .text_center()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child("No matching library titles or commands."),
                                    )
                                },
                                |el| el.children(rows),
                            ),
                    )
                    .child(
                        div()
                            .px_4()
                            .py_2()
                            .border_t_1()
                            .border_color(theme.border)
                            .bg(theme.background.opacity(0.6))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("↑↓ Navigate · Enter Run · Esc Close")
                            .child("Ctrl+K"),
                    ),
            )
    }
}
