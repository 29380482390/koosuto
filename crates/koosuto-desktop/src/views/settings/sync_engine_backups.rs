use super::{SettingsAction, SettingsView};
use crate::views::downloads::format_bytes;
use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString, Window};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::Input,
    ActiveTheme, Disableable, IconName, Sizable, WindowExt,
};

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
                    Button::new(SharedString::from(format!("s2-{id}-dec")))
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
                    Button::new(SharedString::from(format!("s2-{id}-inc")))
                        .xsmall()
                        .ghost()
                        .icon(IconName::Plus)
                        .on_click(cx.listener(move |v, _, w, cx| inc(v, w, cx))),
                ),
        )
        .into_any_element()
}

pub fn render_sync_section(view: &SettingsView, cx: &mut Context<SettingsView>) -> AnyElement {
    let (fg, muted_fg, bg, border, primary) = {
        let t = cx.theme();
        (
            t.foreground,
            t.muted_foreground,
            t.background,
            t.border,
            t.primary,
        )
    };

    let mut anilist_card = card_box(
        "AniList Account & Sync",
        "1-click browser OAuth or direct token sign-in. Offline edits queue automatically.",
        cx,
    );
    if let Some(acct) = &view.anilist_account {
        anilist_card = anilist_card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(primary)
                                .child(format!("Signed in as @{}", acct.username)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(format!("{} pending offline sync(s)", view.pending_syncs)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Button::new("al-pull")
                                .small()
                                .primary()
                                .label("Pull Library")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pull_anilist_library(window, cx);
                                })),
                        )
                        .child(
                            Button::new("al-flush")
                                .small()
                                .ghost()
                                .label("Flush Queue")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.flush_sync_queue(window, cx);
                                })),
                        )
                        .child(
                            Button::new("al-logout")
                                .small()
                                .ghost()
                                .label("Disconnect")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.logout_anilist(window, cx);
                                })),
                        ),
                ),
        );
    } else {
        anilist_card = anilist_card
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("al-oauth-btn")
                            .small()
                            .primary()
                            .icon(IconName::ExternalLink)
                            .label(if view.oauth_busy {
                                "Cancel Browser Sign-In"
                            } else {
                                "Sign In with Browser"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_anilist_oauth(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&view.anilist_client_input).small()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&view.anilist_token_input).small()),
                    )
                    .child(
                        Button::new("al-token-btn")
                            .small()
                            .ghost()
                            .label("Connect Token")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.login_anilist_token(window, cx);
                            })),
                    ),
            );
    }

    let rules_card = card_box(
        "Tracking Automation & Privacy",
        "Control when chapter completion triggers tracker sync and NSFW privacy.",
        cx,
    )
    .child(stepper_row(
        "sync-pct",
        "Auto-Sync Trigger Page %",
        format!("{}%", view.settings.sync_trigger_percent),
        Box::new(|v, w, cx| {
            v.settings.sync_trigger_percent =
                v.settings.sync_trigger_percent.saturating_sub(5).max(50);
            v.persist_settings(None, w, cx);
        }),
        Box::new(|v, w, cx| {
            v.settings.sync_trigger_percent = (v.settings.sync_trigger_percent + 5).min(100);
            v.persist_settings(None, w, cx);
        }),
        cx,
    ))
    .child(
        div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .child(
                Button::new("rule-plan-read")
                    .xsmall()
                    .when_else(
                        view.settings.auto_move_planning_to_reading,
                        |b| b.primary(),
                        |b| b.ghost(),
                    )
                    .label("Auto-Move Planning → Reading")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.auto_move_planning_to_reading =
                            !this.settings.auto_move_planning_to_reading;
                        this.persist_settings(None, window, cx);
                    })),
            )
            .child(
                Button::new("rule-mark-done")
                    .xsmall()
                    .when_else(
                        view.settings.auto_mark_completed,
                        |b| b.primary(),
                        |b| b.ghost(),
                    )
                    .label("Auto-Mark Completed")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.auto_mark_completed = !this.settings.auto_mark_completed;
                        this.persist_settings(None, window, cx);
                    })),
            )
            .child(
                Button::new("rule-priv-nsfw")
                    .xsmall()
                    .when_else(
                        view.settings.auto_private_nsfw,
                        |b| b.primary(),
                        |b| b.ghost(),
                    )
                    .label("Auto-Private 18+ Titles")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.auto_private_nsfw = !this.settings.auto_private_nsfw;
                        this.persist_settings(None, window, cx);
                    })),
            ),
    );

    let mal_acct = view
        .secondary_accounts
        .iter()
        .find(|a| a.provider == "mal")
        .cloned();
    let mu_acct = view
        .secondary_accounts
        .iter()
        .find(|a| a.provider == "mangaupdates")
        .cloned();

    let mut secondary_card = card_box(
        "Secondary Trackers (MyAnimeList & MangaUpdates)",
        "Mirror progress automatically when entries are linked in Manga Detail → Trackers.",
        cx,
    );
    secondary_card = secondary_card.child(if let Some(mal) = mal_acct {
        let next_en = !mal.enabled;
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(fg)
                    .child(format!("MyAnimeList: @{}", mal.username)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("mal-tog")
                            .xsmall()
                            .when_else(mal.enabled, |b| b.primary(), |b| b.ghost())
                            .label(if mal.enabled { "Enabled" } else { "Paused" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_secondary_tracker("mal".into(), next_en, cx);
                            })),
                    )
                    .child(
                        Button::new("mal-disc")
                            .xsmall()
                            .ghost()
                            .label("Disconnect")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.disconnect_secondary_tracker("mal".into(), window, cx);
                            })),
                    ),
            )
    } else {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&view.mal_token_input).small()),
            )
            .child(
                Button::new("mal-conn")
                    .small()
                    .primary()
                    .label("Connect MAL")
                    .on_click(cx.listener(|this, _, window, cx| this.connect_mal(window, cx))),
            )
    });

    secondary_card = secondary_card.child(if let Some(mu) = mu_acct {
        let next_en = !mu.enabled;
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(fg)
                    .child(format!("MangaUpdates: @{}", mu.username)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("mu-tog")
                            .xsmall()
                            .when_else(mu.enabled, |b| b.primary(), |b| b.ghost())
                            .label(if mu.enabled { "Enabled" } else { "Paused" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_secondary_tracker("mangaupdates".into(), next_en, cx);
                            })),
                    )
                    .child(
                        Button::new("mu-disc")
                            .xsmall()
                            .ghost()
                            .label("Disconnect")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.disconnect_secondary_tracker(
                                    "mangaupdates".into(),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
    } else {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&view.mu_user_input).small()),
            )
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&view.mu_pass_input).small()),
            )
            .child(
                Button::new("mu-conn")
                    .small()
                    .primary()
                    .label("Connect MU")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.connect_mangaupdates(window, cx);
                    })),
            )
    });

    let discord_card = card_box(
        "Discord Rich Presence",
        "Shows currently read manga & chapter while reading (automatically hidden in Incognito or Private entries).",
        cx,
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("discord-tog")
                    .small()
                    .when_else(view.settings.discord_rpc_enabled, |b| b.primary(), |b| b.ghost())
                    .label(if view.settings.discord_rpc_enabled { "Enabled" } else { "Disabled" })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.discord_rpc_enabled = !this.settings.discord_rpc_enabled;
                        this.save_and_test_discord(window, cx);
                    })),
            )
            .child(div().flex_1().child(Input::new(&view.discord_id_input).small()))
            .child(
                Button::new("discord-save")
                    .small()
                    .primary()
                    .label("Save & Test")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_and_test_discord(window, cx);
                    })),
            ),
    );

    let mut syncthing_card = card_box(
        "Syncthing & Conflict DB Merger",
        "Keep portable ./data/ safe across PCs with .stignore and non-destructive conflict merging.",
        cx,
    );
    let st_exists = view.sync_helper.as_ref().is_some_and(|s| s.stignore_exists);
    syncthing_card = syncthing_card.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(muted_fg).child(if st_exists {
                ".stignore is active in ./data/ (excludes cache, WAL & engine binaries)."
            } else {
                "No .stignore detected yet in ./data/."
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("gen-stignore")
                            .xsmall()
                            .primary()
                            .label(if st_exists {
                                "Regenerate .stignore"
                            } else {
                                "Generate .stignore"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.generate_stignore(window, cx);
                            })),
                    )
                    .child(
                        Button::new("pick-conflict-db")
                            .xsmall()
                            .ghost()
                            .label("Pick Conflict .db")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_and_merge_conflict_db(window, cx);
                            })),
                    ),
            ),
    );

    if let Some(ref st) = view.sync_helper {
        for (i, cf) in st.conflict_files.iter().enumerate() {
            let p = cf.path.clone();
            syncthing_card = syncthing_card.child(
                div()
                    .p_2()
                    .rounded_lg()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(fg).child(format!(
                        "{} ({})",
                        cf.file_name,
                        format_bytes(cf.size_bytes)
                    )))
                    .child(
                        Button::new(SharedString::from(format!("merge-cf-{i}")))
                            .xsmall()
                            .primary()
                            .label("Merge & Archive")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.merge_conflict_db(p.clone(), window, cx);
                            })),
                    ),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(anilist_card)
        .child(rules_card)
        .child(secondary_card)
        .child(discord_card)
        .child(syncthing_card)
        .into_any_element()
}

pub fn render_engine_section(view: &SettingsView, cx: &mut Context<SettingsView>) -> AnyElement {
    let (fg, muted_fg, bg, border, primary) = {
        let t = cx.theme();
        (
            t.foreground,
            t.muted_foreground,
            t.background,
            t.border,
            t.primary,
        )
    };

    let mut engine_card = card_box(
        "Suwayomi Engine & Sidecar",
        "Run the bundled portable JRE + Suwayomi sidecar or connect to a remote Suwayomi server.",
        cx,
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("eng-mode-sidecar")
                            .xsmall()
                            .when_else(
                                view.settings.engine_mode == "sidecar",
                                |b| b.primary(),
                                |b| b.ghost(),
                            )
                            .label("Managed Sidecar")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.settings.engine_mode = "sidecar".into();
                                this.persist_settings(None, window, cx);
                            })),
                    )
                    .child(
                        Button::new("eng-mode-remote")
                            .xsmall()
                            .when_else(
                                view.settings.engine_mode == "remote",
                                |b| b.primary(),
                                |b| b.ghost(),
                            )
                            .label("Remote Server")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.settings.engine_mode = "remote".into();
                                this.persist_settings(None, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(primary)
                    .child(format!(
                        "State: {}{}",
                        view.engine.state,
                        view.engine
                            .server_version
                            .as_deref()
                            .map(|v| format!(" · {v}"))
                            .unwrap_or_default()
                    )),
            ),
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .when_else(
                view.settings.engine_mode == "remote",
                |el| {
                    el.child(div().text_xs().text_color(muted_fg).child("Remote URL:"))
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&view.remote_url_input).small()),
                        )
                },
                |el| {
                    el.child(div().text_xs().text_color(muted_fg).child("Local Port:"))
                        .child(
                            div()
                                .w(px(120.0))
                                .child(Input::new(&view.engine_port_input).small()),
                        )
                },
            )
            .child(
                Button::new("eng-save-conn")
                    .small()
                    .primary()
                    .label("Save")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_engine_connection(window, cx);
                    })),
            ),
    )
    .child(
        div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .when(view.settings.engine_mode == "sidecar", |el| {
                el.child(
                    Button::new("eng-boot")
                        .xsmall()
                        .ghost()
                        .label("Bootstrap Assets")
                        .disabled(view.engine_busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.run_engine_action("bootstrap", window, cx);
                        })),
                )
                .child(
                    Button::new("eng-start")
                        .xsmall()
                        .primary()
                        .label("Start")
                        .disabled(view.engine_busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.run_engine_action("start", window, cx);
                        })),
                )
                .child(
                    Button::new("eng-stop")
                        .xsmall()
                        .ghost()
                        .label("Stop")
                        .disabled(view.engine_busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.run_engine_action("stop", window, cx);
                        })),
                )
            })
            .child(
                Button::new("eng-health")
                    .xsmall()
                    .ghost()
                    .label("Check Health")
                    .disabled(view.engine_busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run_engine_action("health", window, cx);
                    })),
            )
            .child(
                Button::new("eng-logs-tog")
                    .xsmall()
                    .ghost()
                    .label(if view.show_logs {
                        "Hide Logs"
                    } else {
                        "View Live Logs"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_logs = !this.show_logs;
                        if this.show_logs {
                            this.refresh_logs(cx);
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("eng-open-ext")
                    .xsmall()
                    .ghost()
                    .label("Manage Extensions")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsAction::OpenExtensions))),
            )
            .child(
                Button::new("eng-open-wiz")
                    .xsmall()
                    .ghost()
                    .label("Run Setup Wizard")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsAction::OpenSetupWizard))),
            ),
    );

    if let Some(ref prog) = view.bootstrap {
        engine_card = engine_card.child(
            div()
                .text_xs()
                .text_color(primary)
                .child(prog.message.clone()),
        );
    }
    if view.show_logs {
        let log_text = if view.engine_logs.is_empty() {
            "(no sidecar output yet)".to_owned()
        } else {
            let start = view.engine_logs.len().saturating_sub(40);
            view.engine_logs[start..].join("\n")
        };
        engine_card = engine_card.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div().flex().justify_end().child(
                        Button::new("eng-logs-ref")
                            .xsmall()
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .label("Refresh Logs")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_logs(cx))),
                    ),
                )
                .child(
                    div()
                        .id("eng-log-box")
                        .max_h(px(180.0))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded_md()
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(muted_fg)
                        .child(log_text),
                ),
        );
    }

    let flare_state = view
        .flare_status
        .as_ref()
        .map(|s| format!("{} ({})", s.state, s.url))
        .unwrap_or_else(|| "unknown".into());
    let flare_card = card_box(
        "FlareSolverr Cloudflare Clearance",
        "Bundled FlareSolverr applies only to local sidecar mode and never mutates remote servers.",
        cx,
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                Button::new("flare-tog")
                    .xsmall()
                    .when_else(
                        view.settings.flaresolverr_enabled,
                        |b| b.primary(),
                        |b| b.ghost(),
                    )
                    .label(if view.settings.flaresolverr_enabled {
                        "Enabled"
                    } else {
                        "Disabled"
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.flaresolverr_enabled = !this.settings.flaresolverr_enabled;
                        this.persist_settings(None, window, cx);
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(format!("Status: {flare_state}")),
            ),
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&view.flare_url_input).small()),
            )
            .child(
                Button::new("flare-test")
                    .small()
                    .primary()
                    .label("Test")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.test_flaresolverr(window, cx)),
                    ),
            ),
    );

    let updates_notif_card = card_box(
        "Background Updates, Notifications & Launcher",
        "Automatic Reading update checks, Dead-Source Auto-Healer, OS notifications, and app shortcuts.",
        cx,
    )
    .child(
        div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .child(
                Button::new("upd-launch-tog")
                    .xsmall()
                    .when_else(view.settings.auto_check_updates_on_launch, |b| b.primary(), |b| b.ghost())
                    .label("Check Updates on Launch")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.auto_check_updates_on_launch =
                            !this.settings.auto_check_updates_on_launch;
                        this.persist_settings(None, window, cx);
                    })),
            )
            .child(
                Button::new("healer-tog")
                    .xsmall()
                    .when_else(view.settings.dead_source_auto_healer, |b| b.primary(), |b| b.ghost())
                    .label("Dead-Source Auto-Healer")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.dead_source_auto_healer = !this.settings.dead_source_auto_healer;
                        this.persist_settings(None, window, cx);
                    })),
            )
            .child(
                Button::new("notif-tog")
                    .xsmall()
                    .when_else(view.settings.desktop_notifications_enabled, |b| b.primary(), |b| b.ghost())
                    .label("OS Notifications")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.desktop_notifications_enabled =
                            !this.settings.desktop_notifications_enabled;
                        this.persist_settings(None, window, cx);
                    })),
            )
            .child(
                Button::new("notif-test")
                    .xsmall()
                    .ghost()
                    .label("Test Notification")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.send_test_notification(window, cx);
                    })),
            ),
    )
    .child(stepper_row(
        "upd-interval",
        "Background Check Interval",
        if view.settings.auto_check_interval_minutes == 0 {
            "Off".into()
        } else {
            format!("{} min", view.settings.auto_check_interval_minutes)
        },
        Box::new(|v, w, cx| {
            v.settings.auto_check_interval_minutes =
                v.settings.auto_check_interval_minutes.saturating_sub(30);
            v.persist_settings(None, w, cx);
        }),
        Box::new(|v, w, cx| {
            v.settings.auto_check_interval_minutes =
                (v.settings.auto_check_interval_minutes + 30).min(720);
            v.persist_settings(None, w, cx);
        }),
        cx,
    ))
    .child({
        let installed = view.launcher_status.as_ref().is_some_and(|s| s.installed);
        let hint = view
            .launcher_status
            .as_ref()
            .map(|s| s.shortcut_path.clone())
            .unwrap_or_else(|| "OS desktop entry / Start Menu shortcut".into());
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().text_xs().text_color(fg).child("OS App Launcher Shortcut"))
                    .child(div().text_xs().text_color(muted_fg).truncate().child(hint)),
            )
            .child(if installed {
                Button::new("launcher-rem")
                    .xsmall()
                    .ghost()
                    .label("Uninstall Shortcut")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_launcher_shortcut(false, window, cx);
                    }))
            } else {
                Button::new("launcher-add")
                    .xsmall()
                    .primary()
                    .label("Install Shortcut")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_launcher_shortcut(true, window, cx);
                    }))
            })
    });

    let cache_summary = view
        .cache_stats
        .as_ref()
        .map(|s| {
            format!(
                "Cache: {} ({} files · {} pinned) · Downloads: {} ({} .cbz)",
                format_bytes(s.total_bytes),
                s.entry_count,
                format_bytes(s.pinned_bytes),
                format_bytes(s.downloaded_cbz_bytes),
                s.downloaded_cbz_count
            )
        })
        .unwrap_or_else(|| "Calculating cache usage...".into());

    let cache_card = card_box(
        "Disk Cache & Retention",
        "Portable image/page cache stored under ./data/cache/.",
        cx,
    )
    .child(div().text_xs().text_color(fg).child(cache_summary))
    .child(stepper_row(
        "cache-ttl",
        "Unread Cache TTL",
        format!("{} days", view.settings.cache_ttl_days),
        Box::new(|v, w, cx| {
            v.settings.cache_ttl_days = v.settings.cache_ttl_days.saturating_sub(1).max(1);
            v.persist_settings(None, w, cx);
        }),
        Box::new(|v, w, cx| {
            v.settings.cache_ttl_days = (v.settings.cache_ttl_days + 1).min(90);
            v.persist_settings(None, w, cx);
        }),
        cx,
    ))
    .child(stepper_row(
        "cache-max-gb",
        "Max Cache Size",
        format!("{:.1} GB", view.settings.cache_max_gb),
        Box::new(|v, w, cx| {
            v.settings.cache_max_gb = (v.settings.cache_max_gb - 0.5).max(0.5);
            v.persist_settings(None, w, cx);
        }),
        Box::new(|v, w, cx| {
            v.settings.cache_max_gb = (v.settings.cache_max_gb + 0.5).min(32.0);
            v.persist_settings(None, w, cx);
        }),
        cx,
    ))
    .child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("cache-prune")
                    .xsmall()
                    .primary()
                    .label("Prune Expired Now")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.prune_cache(false, window, cx)),
                    ),
            )
            .child(
                Button::new("cache-clear-unpinned")
                    .xsmall()
                    .ghost()
                    .label("Clear All Unpinned")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.prune_cache(true, window, cx)),
                    ),
            ),
    );

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(engine_card)
        .child(flare_card)
        .child(updates_notif_card)
        .child(cache_card)
        .into_any_element()
}

pub fn render_backups_section(view: &SettingsView, cx: &mut Context<SettingsView>) -> AnyElement {
    let (fg, muted_fg, bg, border, primary) = {
        let t = cx.theme();
        (
            t.foreground,
            t.muted_foreground,
            t.background,
            t.border,
            t.primary,
        )
    };

    let import_export_card = card_box(
        "Portable Backups & Tachiyomi / Mihon Import",
        "Import .tachibk / .proto.gz backups or export/import Koosuto Portable JSON.",
        cx,
    )
    .child(
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("bk-import-tachi")
                    .small()
                    .primary()
                    .label("Import .tachibk Backup")
                    .disabled(view.backup_busy)
                    .on_click(cx.listener(|this, _, window, cx| this.import_tachibk(window, cx))),
            )
            .child(
                Button::new("bk-export-json")
                    .small()
                    .ghost()
                    .label("Export Portable JSON")
                    .disabled(view.backup_busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.export_portable_json(window, cx);
                    })),
            )
            .child(
                Button::new("bk-import-json")
                    .small()
                    .ghost()
                    .label("Import Portable JSON")
                    .disabled(view.backup_busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.import_portable_json(window, cx);
                    })),
            ),
    );

    let mut snap_card = card_box(
        "Rolling SQLite Snapshots (./data/backups/)",
        "Atomic VACUUM INTO snapshots (5 most recent retained automatically).",
        cx,
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("bk-snap-now")
                    .small()
                    .primary()
                    .label("Create Snapshot Now")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.create_snapshot_now(window, cx);
                    })),
            )
            .child(
                Button::new("bk-open-dir")
                    .small()
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .label("Open Backups Folder")
                    .on_click(cx.listener(|this, _, window, cx| {
                        let dir = this.core.paths.root.join("backups");
                        let _ = std::fs::create_dir_all(&dir);
                        if let Err(e) = open::that(&dir) {
                            window.push_notification(format!("Could not open folder: {e}"), cx);
                        }
                    })),
            ),
    );

    if view.snapshots.is_empty() {
        snap_card = snap_card.child(
            div()
                .text_xs()
                .text_color(muted_fg)
                .child("No snapshots created yet."),
        );
    } else {
        for snap in &view.snapshots {
            snap_card = snap_card.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(fg).child(snap.file_name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(format_bytes(snap.size_bytes)),
                    ),
            );
        }
    }

    let mut update_card = card_box(
        "Koosuto Portable App Updates",
        "Checks latest.json and verifies SHA-256 before atomically replacing the binary (./data/ is untouched).",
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
                    .child(format!("Installed version: v{}", env!("CARGO_PKG_VERSION"))),
            )
            .child(
                Button::new("upd-auto-tog")
                    .xsmall()
                    .when_else(view.settings.auto_check_app_updates, |b| b.primary(), |b| b.ghost())
                    .label("Auto-Check Updates")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings.auto_check_app_updates = !this.settings.auto_check_app_updates;
                        this.persist_settings(None, window, cx);
                    })),
            ),
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().child(Input::new(&view.manifest_url_input).small()))
            .child(
                Button::new("upd-check-now")
                    .small()
                    .primary()
                    .label(if view.update_busy { "Checking..." } else { "Check for Updates" })
                    .disabled(view.update_busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.check_app_updates(window, cx);
                    })),
            ),
    );

    if let Some(ref info) = view.update_result {
        update_card = update_card.child(
            div()
                .p_3()
                .rounded_lg()
                .bg(bg)
                .border_1()
                .border_color(if info.update_available {
                    primary
                } else {
                    border
                })
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if info.update_available { primary } else { fg })
                        .child(if info.update_available {
                            format!(
                                "Update v{} available ({})",
                                info.latest_version, info.platform_key
                            )
                        } else {
                            format!("Up to date (latest: v{})", info.latest_version)
                        }),
                )
                .when(!info.notes.trim().is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(info.notes.clone()),
                    )
                })
                .when(info.update_available, |el| {
                    el.child(
                        Button::new("upd-install-now")
                            .small()
                            .primary()
                            .label("Download, Verify SHA-256 & Restart")
                            .disabled(view.update_busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.install_app_update(window, cx);
                            })),
                    )
                }),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(import_export_card)
        .child(snap_card)
        .child(update_card)
        .into_any_element()
}
