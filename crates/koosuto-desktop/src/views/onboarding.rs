use gpui::{
    div, prelude::*, px, relative, Context, Entity, EventEmitter, FontWeight, MouseButton, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputState},
    ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
};
use koosuto_core::{
    db::AppSettings,
    engine::{bootstrap::BootstrapProgress, EngineStatus},
    trackers::TrackerAccount,
    KoosutoCore,
};
use std::sync::Arc;
use tokio::runtime::Handle;

#[derive(Debug, Clone)]
pub enum OnboardingEvent {
    Completed,
    Dismissed,
}

pub struct SetupWizard {
    core: Arc<KoosutoCore>,
    rt: Handle,
    step: u8,
    settings: AppSettings,
    engine: EngineStatus,
    progress: Option<BootstrapProgress>,
    account: Option<TrackerAccount>,
    remote_url_input: Entity<InputState>,
    token_input: Entity<InputState>,
    busy_label: Option<String>,
    status_note: Option<String>,
}

impl EventEmitter<OnboardingEvent> for SetupWizard {}

impl SetupWizard {
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        settings: AppSettings,
        engine: EngineStatus,
        account: Option<TrackerAccount>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_url = settings.remote_suwayomi_url.clone();
        let remote_url_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("http://192.168.1.10:4567");
            if !initial_url.is_empty() {
                s.set_value(initial_url, window, cx);
            }
            s
        });
        let token_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Paste AniList access token or callback URL...")
        });
        Self {
            core,
            rt,
            step: 1,
            settings,
            engine,
            progress: None,
            account,
            remote_url_input,
            token_input,
            busy_label: None,
            status_note: None,
        }
    }

    pub fn update_engine(&mut self, status: EngineStatus, cx: &mut Context<Self>) {
        self.engine = status;
        cx.notify();
    }

    pub fn update_bootstrap(&mut self, progress: BootstrapProgress, cx: &mut Context<Self>) {
        self.progress = Some(progress);
        cx.notify();
    }

    pub fn update_account(&mut self, account: TrackerAccount, cx: &mut Context<Self>) {
        self.account = Some(account);
        self.busy_label = None;
        cx.notify();
    }

    pub fn update_settings_snapshot(&mut self, settings: AppSettings, cx: &mut Context<Self>) {
        self.settings = settings;
        cx.notify();
    }

    fn save_patch(
        &mut self,
        mutate: impl FnOnce(&mut AppSettings) + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.settings.clone();
        mutate(&mut next);
        self.settings = next.clone();
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.update_settings(next).await });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Err(e)) = task.await {
                let _ = cx.update(|window, cx| {
                    window.push_notification(format!("Could not save setup setting: {e}"), cx);
                });
            }
        })
        .detach();
    }

    fn bootstrap_and_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy_label.is_some() {
            return;
        }
        self.busy_label = Some("Bootstrapping engine…".into());
        self.status_note = None;
        cx.notify();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            let st = core.bootstrap_engine().await?;
            if st.state != "running" {
                core.start_engine().await
            } else {
                Ok(st)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |wiz, window, cx| {
                wiz.busy_label = None;
                match res {
                    Ok(status) => {
                        wiz.engine = status;
                        wiz.status_note = Some("Suwayomi sidecar is ready and running.".into());
                    }
                    Err(e) => {
                        wiz.status_note = Some(format!("Engine setup failed: {e}"));
                        window.push_notification(format!("Engine setup failed: {e}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_remote_and_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy_label.is_some() {
            return;
        }
        let url = self.remote_url_input.read(cx).value().trim().to_owned();
        if url.is_empty() {
            self.status_note = Some("Enter a remote Suwayomi URL first.".into());
            cx.notify();
            return;
        }
        self.busy_label = Some("Testing remote server…".into());
        self.status_note = None;
        cx.notify();
        let mut next = self.settings.clone();
        next.engine_mode = "remote".into();
        next.remote_suwayomi_url = url;
        self.settings = next.clone();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            core.update_settings(next).await?;
            core.check_engine_health().await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |wiz, _window, cx| {
                wiz.busy_label = None;
                match res {
                    Ok(status) => {
                        let ok = status.server_version.is_some();
                        wiz.engine = status;
                        wiz.status_note = Some(if ok {
                            "Connected to remote Suwayomi server.".into()
                        } else {
                            "Saved URL, but server did not respond yet.".into()
                        });
                    }
                    Err(e) => wiz.status_note = Some(format!("Connection test failed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_anilist_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy_label.is_some() {
            return;
        }
        self.busy_label = Some("Waiting for AniList login in browser…".into());
        self.status_note = None;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.anilist_start_oauth(None, |url| open::that(url)).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |wiz, window, cx| {
                wiz.busy_label = None;
                match res {
                    Ok(account) => {
                        let name = account.username.clone();
                        wiz.account = Some(account);
                        wiz.status_note = Some(format!("Signed in to AniList as {name}."));
                        window.push_notification(format!("Connected AniList ({name})."), cx);
                    }
                    Err(e) => wiz.status_note = Some(format!("AniList sign-in failed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn login_with_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy_label.is_some() {
            return;
        }
        let token = self.token_input.read(cx).value().trim().to_owned();
        if token.is_empty() {
            return;
        }
        self.busy_label = Some("Connecting AniList token…".into());
        self.status_note = None;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.anilist_login_with_token(token).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |wiz, window, cx| {
                wiz.busy_label = None;
                match res {
                    Ok(account) => {
                        wiz.token_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        let name = account.username.clone();
                        wiz.account = Some(account);
                        wiz.status_note = Some(format!("Connected AniList as {name}."));
                    }
                    Err(e) => wiz.status_note = Some(format!("Token login failed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn quick_setup_repos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy_label.is_some() {
            return;
        }
        self.busy_label = Some("Setting up Keiyoushi repo & fetching extensions…".into());
        self.status_note = None;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.quick_setup_extensions().await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |wiz, _window, cx| {
                wiz.busy_label = None;
                match res {
                    Ok(exts) => {
                        wiz.status_note = Some(format!(
                            "Extensions catalog ready ({} available).",
                            exts.len()
                        ));
                    }
                    Err(e) => wiz.status_note = Some(format!("Quick setup failed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn complete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_patch(|s| s.onboarding_completed = true, window, cx);
        cx.emit(OnboardingEvent::Completed);
    }
}

impl Render for SetupWizard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let busy = self.busy_label.is_some();
        let is_remote = self.settings.engine_mode == "remote";

        let stepper = div().flex().gap_2().children(
            [
                (1, "1. Engine"),
                (2, "2. AniList & Repos"),
                (3, "3. Sync & Cache"),
            ]
            .map(|(num, label)| {
                let active = self.step == num;
                Button::new(format!("wiz-step-{num}"))
                    .flex_1()
                    .small()
                    .when_else(active, |b| b.primary(), |b| b.outline())
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.step = num;
                        cx.notify();
                    }))
            }),
        );

        let body = match self.step {
            1 => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child("Choose your Manga Engine"),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("wiz-mode-sidecar")
                                .flex_1()
                                .when_else(!is_remote, |b| b.primary(), |b| b.outline())
                                .label("Managed Sidecar (Local)")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_patch(|s| s.engine_mode = "sidecar".into(), window, cx);
                                })),
                        )
                        .child(
                            Button::new("wiz-mode-remote")
                                .flex_1()
                                .when_else(is_remote, |b| b.primary(), |b| b.outline())
                                .label("Remote Suwayomi Server")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_patch(|s| s.engine_mode = "remote".into(), window, cx);
                                })),
                        ),
                )
                .when(!is_remote, |el| {
                    let assets = &self.engine.assets;
                    el.child(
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
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!(
                                        "Engine: {} · JRE: {} · Suwayomi: {} · FlareSolverr: {}",
                                        self.engine.state,
                                        if assets.jre_installed { "ready" } else { "missing" },
                                        if assets.suwayomi_installed { "ready" } else { "missing" },
                                        if assets.flaresolverr_installed { "ready" } else { "optional" },
                                    )),
                            )
                            .when_some(self.progress.as_ref(), |el, p| {
                                let pct = p.percent.unwrap_or(0.0).clamp(0.0, 100.0);
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.foreground)
                                                .child(if p.percent.is_some() {
                                                    format!("{} ({pct:.0}%)", p.message)
                                                } else {
                                                    p.message.clone()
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
                                                        .w(relative(pct / 100.0))
                                                        .bg(theme.primary),
                                                ),
                                        ),
                                )
                            })
                            .child(
                                Button::new("wiz-bootstrap")
                                    .primary()
                                    .small()
                                    .disabled(busy)
                                    .label(if assets.jre_installed && assets.suwayomi_installed {
                                        "Start Sidecar Engine"
                                    } else {
                                        "One-Click Bootstrap & Start Engine"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.bootstrap_and_start(window, cx);
                                    })),
                            ),
                    )
                })
                .when(is_remote, |el| {
                    el.child(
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
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("Remote Suwayomi Base URL"),
                            )
                            .child(Input::new(&self.remote_url_input).small())
                            .child(
                                Button::new("wiz-test-remote")
                                    .primary()
                                    .small()
                                    .disabled(busy)
                                    .label("Save & Test Connection")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_remote_and_test(window, cx);
                                    })),
                            ),
                    )
                }),
            2 => div()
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
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child("AniList Account (Optional)"),
                        )
                        .when_some(self.account.as_ref(), |el, acct| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.success)
                                    .child(format!("Connected as {} ({})", acct.username, acct.source)),
                            )
                        })
                        .when(self.account.is_none(), |el| {
                            el.child(
                                Button::new("wiz-anilist-oauth")
                                    .primary()
                                    .small()
                                    .disabled(busy)
                                    .icon(IconName::ExternalLink)
                                    .label("Sign in with AniList in Browser")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_anilist_oauth(window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(div().flex_1().child(Input::new(&self.token_input).small()))
                                    .child(
                                        Button::new("wiz-anilist-token")
                                            .outline()
                                            .small()
                                            .disabled(busy)
                                            .label("Use Token")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.login_with_token(window, cx);
                                            })),
                                    ),
                            )
                        }),
                )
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
                                .text_color(theme.foreground)
                                .child("Extension Repository Quick Setup"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Adds the Keiyoushi index.pb repository and fetches available manga sources."),
                        )
                        .child(
                            Button::new("wiz-quick-repos")
                                .outline()
                                .small()
                                .disabled(busy)
                                .icon(IconName::Network)
                                .label("Quick Setup Keiyoushi Repo")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.quick_setup_repos(window, cx);
                                })),
                        ),
                ),
            _ => div()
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
                        .gap_2p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("Sync Trigger Threshold"))
                                .child(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .children([60u8, 80, 90, 100].map(|pct| {
                                            Button::new(format!("wiz-sync-{pct}"))
                                                .xsmall()
                                                .when_else(
                                                    self.settings.sync_trigger_percent == pct,
                                                    |b| b.primary(),
                                                    |b| b.outline(),
                                                )
                                                .label(format!("{pct}%"))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.save_patch(
                                                        move |s| s.sync_trigger_percent = pct,
                                                        window,
                                                        cx,
                                                    );
                                                }))
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("Max Cache Size"))
                                .child(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .children([2.0f64, 4.0, 8.0, 16.0].map(|gb| {
                                            let active = (self.settings.cache_max_gb - gb).abs() < 0.1;
                                            Button::new(format!("wiz-gb-{gb:.0}"))
                                                .xsmall()
                                                .when_else(active, |b| b.primary(), |b| b.outline())
                                                .label(format!("{gb:.0} GB"))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.save_patch(
                                                        move |s| s.cache_max_gb = gb,
                                                        window,
                                                        cx,
                                                    );
                                                }))
                                        })),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            Checkbox::new("wiz-auto-reading")
                                .checked(self.settings.auto_move_planning_to_reading)
                                .label("Auto-move PLANNING → READING on Chapter 1")
                                .on_click(cx.listener(|this, &v, window, cx| {
                                    this.save_patch(
                                        move |s| s.auto_move_planning_to_reading = v,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Checkbox::new("wiz-auto-complete")
                                .checked(self.settings.auto_mark_completed)
                                .label("Auto-mark COMPLETED at final known chapter")
                                .on_click(cx.listener(|this, &v, window, cx| {
                                    this.save_patch(
                                        move |s| s.auto_mark_completed = v,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Checkbox::new("wiz-auto-nsfw")
                                .checked(self.settings.auto_private_nsfw)
                                .label("Auto-enable Private mode for Adult (18+) entries")
                                .on_click(cx.listener(|this, &v, window, cx| {
                                    this.save_patch(
                                        move |s| s.auto_private_nsfw = v,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                ),
        };

        div()
            .id("setup-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x00000099))
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::Dismissed)),
            )
            .child(
                div()
                    .id("setup-modal")
                    .w(px(620.0))
                    .max_w_full()
                    .p_5()
                    .rounded_2xl()
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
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
                                        Icon::new(IconName::BookOpen)
                                            .with_size(px(20.0))
                                            .text_color(theme.primary),
                                    )
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.foreground)
                                            .child("Welcome to Koosuto"),
                                    ),
                            )
                            .child(
                                Button::new("wiz-skip")
                                    .ghost()
                                    .small()
                                    .label("Skip for now")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.complete(window, cx);
                                    })),
                            ),
                    )
                    .child(stepper)
                    .child(body)
                    .when_some(
                        self.busy_label.clone().or(self.status_note.clone()),
                        |el, msg| {
                            el.child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded_lg()
                                    .bg(theme.background)
                                    .border_1()
                                    .border_color(theme.border)
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(msg),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pt_1()
                            .child(
                                Button::new("wiz-back")
                                    .outline()
                                    .small()
                                    .disabled(self.step <= 1)
                                    .icon(IconName::ArrowLeft)
                                    .label("Back")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.step = this.step.saturating_sub(1).max(1);
                                        cx.notify();
                                    })),
                            )
                            .child(if self.step < 3 {
                                Button::new("wiz-next")
                                    .primary()
                                    .small()
                                    .icon(IconName::ArrowRight)
                                    .label("Next")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.step = (this.step + 1).min(3);
                                        cx.notify();
                                    }))
                            } else {
                                Button::new("wiz-finish")
                                    .primary()
                                    .small()
                                    .label("Finish Setup & Open Library")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.complete(window, cx);
                                    }))
                            }),
                    ),
            )
    }
}
