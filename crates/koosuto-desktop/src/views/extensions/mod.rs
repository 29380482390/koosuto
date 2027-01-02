use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, Context, Entity, EventEmitter, FontWeight,
    SharedString, UniformListScrollHandle, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
    ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt,
};
use koosuto_core::{
    db::AppSettings, engine::EngineStatus, providers::suwayomi::ExtensionInfo,
    updates::ExtensionHealthItem, KoosutoCore,
};
use std::{collections::BTreeSet, sync::Arc};
use tokio::runtime::Handle;

const KEIYOUSHI_REPO: &str = "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.pb";

#[derive(Debug, Clone)]
pub enum ExtensionsAction {
    UpdateCount(usize),
    OpenBulkMigrate(Option<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtTab {
    Installed,
    Available,
    Updates,
    Health,
}

pub struct ExtensionsManager {
    core: Arc<KoosutoCore>,
    rt: Handle,
    offline: bool,
    settings: AppSettings,
    engine: EngineStatus,
    repos: Vec<String>,
    extensions: Vec<ExtensionInfo>,
    filtered_indices: Vec<usize>,
    health: Vec<ExtensionHealthItem>,
    tab: ExtTab,
    lang_filter: Option<String>,
    search_query: String,
    loading: bool,
    mutating_pkg: Option<String>,
    status_msg: Option<String>,
    error_msg: Option<String>,

    repo_input: Entity<InputState>,
    search_input: Entity<InputState>,
    auth_url_input: Entity<InputState>,
    auth_user_input: Entity<InputState>,
    auth_pass_input: Entity<InputState>,
    auth_remember: bool,
    show_auth_form: bool,
    scroll_handle: UniformListScrollHandle,
}

impl EventEmitter<ExtensionsAction> for ExtensionsManager {}

impl ExtensionsManager {
    pub fn new(
        core: Arc<KoosutoCore>,
        rt: Handle,
        settings: AppSettings,
        engine: EngineStatus,
        offline: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let repo_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Add extension repo URL (index.pb / index.min.json)...")
        });
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter extensions..."));
        let initial_url = settings.remote_suwayomi_url.clone();
        let initial_user = settings.remote_suwayomi_username.clone();
        let auth_url_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("http://192.168.1.10:4567");
            if !initial_url.is_empty() {
                s.set_value(initial_url, window, cx);
            }
            s
        });
        let auth_user_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("Username");
            if !initial_user.is_empty() {
                s.set_value(initial_user, window, cx);
            }
            s
        });
        let auth_pass_input = cx.new(|cx| InputState::new(window, cx).placeholder("Password"));

        cx.subscribe_in(&search_input, window, |this, state, ev, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.search_query = state.read(cx).value().to_string();
                this.recompute_filtered();
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&repo_input, window, |this, _, ev, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.add_repo_from_input(window, cx);
            }
        })
        .detach();

        let mut view = Self {
            core,
            rt,
            offline,
            settings,
            engine,
            repos: Vec::new(),
            extensions: Vec::new(),
            filtered_indices: Vec::new(),
            health: Vec::new(),
            tab: ExtTab::Installed,
            lang_filter: None,
            search_query: String::new(),
            loading: false,
            mutating_pkg: None,
            status_msg: None,
            error_msg: None,
            repo_input,
            search_input,
            auth_url_input,
            auth_user_input,
            auth_pass_input,
            auth_remember: true,
            show_auth_form: false,
            scroll_handle: UniformListScrollHandle::new(),
        };
        view.refresh_data(false, cx);
        view
    }

    pub fn update_engine(&mut self, status: EngineStatus, cx: &mut Context<Self>) {
        let became_ready = !self.engine_ready()
            && matches!(status.state.as_str(), "running" | "remote")
            && status.server_version.is_some();
        self.engine = status;
        if became_ready {
            self.refresh_data(false, cx);
        } else {
            cx.notify();
        }
    }

    pub fn update_settings(&mut self, settings: AppSettings, cx: &mut Context<Self>) {
        self.settings = settings;
        cx.notify();
    }

    fn engine_ready(&self) -> bool {
        matches!(self.engine.state.as_str(), "running" | "remote")
            && self.engine.server_version.is_some()
    }

    fn recompute_filtered(&mut self) {
        let q = self.search_query.trim().to_ascii_lowercase();
        self.filtered_indices = self
            .extensions
            .iter()
            .enumerate()
            .filter(|(_, ext)| {
                match self.tab {
                    ExtTab::Installed if !ext.is_installed => return false,
                    ExtTab::Available if ext.is_installed => return false,
                    ExtTab::Updates if !(ext.is_installed && ext.has_update) => return false,
                    ExtTab::Health => return false,
                    _ => {}
                }
                if let Some(lang) = &self.lang_filter {
                    if !ext.lang.eq_ignore_ascii_case(lang) {
                        return false;
                    }
                }
                q.is_empty()
                    || ext.name.to_ascii_lowercase().contains(&q)
                    || ext.pkg_name.to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();
    }

    pub fn refresh_data(&mut self, fetch_remote: bool, cx: &mut Context<Self>) {
        self.loading = true;
        self.error_msg = None;
        let ready = self.engine_ready() && !self.offline;
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            let health = core.list_extension_health().unwrap_or_default();
            let repos = core.get_extension_repos().await.unwrap_or_default();
            let exts = if ready {
                if fetch_remote {
                    core.fetch_extensions().await
                } else {
                    core.list_extensions().await
                }
            } else {
                Ok(Vec::new())
            };
            (repos, health, exts)
        });
        cx.spawn(async move |this, cx| {
            if let Ok((repos, health, exts_res)) = task.await {
                let _ = this.update(cx, |view, cx| {
                    view.loading = false;
                    view.repos = repos;
                    view.health = health;
                    match exts_res {
                        Ok(list) => {
                            let updates = list
                                .iter()
                                .filter(|e| e.is_installed && e.has_update)
                                .count();
                            view.extensions = list;
                            view.recompute_filtered();
                            cx.emit(ExtensionsAction::UpdateCount(updates));
                            if fetch_remote {
                                view.status_msg = Some(format!(
                                    "Catalog refreshed · {} extension(s), {updates} update(s).",
                                    view.extensions.len()
                                ));
                            }
                        }
                        Err(e) => view.error_msg = Some(e.to_string()),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn quick_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offline {
            window.push_notification("Offline mode is active (--offline).", cx);
            return;
        }
        self.loading = true;
        self.error_msg = None;
        self.status_msg = Some("Running 1-click engine & Keiyoushi setup…".into());
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.quick_setup_extensions().await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.loading = false;
                match res {
                    Ok(list) => {
                        let count = list.len();
                        view.extensions = list;
                        view.recompute_filtered();
                        view.status_msg = Some(format!("Ready! Loaded {count} extensions."));
                        window.push_notification(format!("Loaded {count} extensions."), cx);
                        view.refresh_data(false, cx);
                    }
                    Err(e) => view.error_msg = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_repos(&mut self, next: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        self.error_msg = None;
        cx.notify();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            let saved = core.set_extension_repos(next).await?;
            let list = core.fetch_extensions().await?;
            Ok::<_, anyhow::Error>((saved, list))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.loading = false;
                match res {
                    Ok((saved, list)) => {
                        view.repos = saved;
                        view.extensions = list;
                        view.recompute_filtered();
                        window.push_notification("Saved extension repos & refreshed catalog.", cx);
                    }
                    Err(e) => view.error_msg = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn add_repo_from_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.repo_input.read(cx).value().trim().to_owned();
        if url.is_empty() || self.repos.contains(&url) {
            return;
        }
        self.repo_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let mut next = self.repos.clone();
        next.push(url);
        self.save_repos(next, window, cx);
    }

    fn mutate_extension(
        &mut self,
        pkg: String,
        op: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mutating_pkg = Some(pkg.clone());
        self.error_msg = None;
        cx.notify();
        let core = self.core.clone();
        let pkg_c = pkg.clone();
        let task = self.rt.spawn(async move {
            match op {
                "install" => core.install_extension(pkg_c).await?,
                "update" => core.update_extension(pkg_c).await?,
                _ => core.uninstall_extension(pkg_c).await?,
            }
            core.list_extensions().await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.mutating_pkg = None;
                match res {
                    Ok(list) => {
                        let updates = list
                            .iter()
                            .filter(|e| e.is_installed && e.has_update)
                            .count();
                        view.extensions = list;
                        view.recompute_filtered();
                        cx.emit(ExtensionsAction::UpdateCount(updates));
                        window.push_notification(format!("{op} completed for {pkg}."), cx);
                    }
                    Err(e) => view.error_msg = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn update_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pkgs: Vec<String> = self
            .extensions
            .iter()
            .filter(|e| e.is_installed && e.has_update)
            .map(|e| e.pkg_name.clone())
            .collect();
        if pkgs.is_empty() {
            return;
        }
        self.loading = true;
        self.status_msg = Some(format!("Updating {} extension(s)…", pkgs.len()));
        cx.notify();
        let core = self.core.clone();
        let task = self.rt.spawn(async move {
            for pkg in &pkgs {
                let _ = core.update_extension(pkg.clone()).await;
            }
            core.list_extensions().await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.loading = false;
                if let Ok(list) = res {
                    let updates = list
                        .iter()
                        .filter(|e| e.is_installed && e.has_update)
                        .count();
                    view.extensions = list;
                    view.recompute_filtered();
                    cx.emit(ExtensionsAction::UpdateCount(updates));
                    window.push_notification("Finished updating extensions.", cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn login_suwayomi(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.auth_url_input.read(cx).value().trim().to_owned();
        let user = self.auth_user_input.read(cx).value().trim().to_owned();
        let pass = self.auth_pass_input.read(cx).value().to_string();
        let remember = self.auth_remember;
        if url.is_empty() || user.is_empty() || pass.is_empty() {
            self.error_msg = Some("Enter server URL, username, and password.".into());
            cx.notify();
            return;
        }
        self.loading = true;
        self.error_msg = None;
        cx.notify();
        let core = self.core.clone();
        let task = self
            .rt
            .spawn(async move { core.suwayomi_login(url, user, pass, remember).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.loading = false;
                match res {
                    Ok(cfg) => {
                        view.settings = cfg;
                        view.show_auth_form = false;
                        view.auth_pass_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        window.push_notification("Signed in to Suwayomi server.", cx);
                        view.refresh_data(false, cx);
                    }
                    Err(e) => view.error_msg = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn logout_suwayomi(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let task = self.rt.spawn(async move { core.suwayomi_logout().await });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(status)) = task.await {
                let _ = this.update_in(cx, |view, window, cx| {
                    view.engine = status;
                    window.push_notification("Signed out of Suwayomi server.", cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for ExtensionsManager {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let installed_count = self.extensions.iter().filter(|e| e.is_installed).count();
        let available_count = self.extensions.iter().filter(|e| !e.is_installed).count();
        let updates_count = self
            .extensions
            .iter()
            .filter(|e| e.is_installed && e.has_update)
            .count();
        let broken_count = self.health.iter().filter(|h| h.error_count >= 3).count();
        let langs: Vec<String> = self
            .extensions
            .iter()
            .map(|e| e.lang.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        let body: AnyElement = if self.tab == ExtTab::Health {
            div()
                .id("ext-health-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2()
                .when(self.health.is_empty(), |el| {
                    el.child(
                        div()
                            .py_8()
                            .text_center()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("No extension health telemetry recorded yet."),
                    )
                })
                .children(self.health.iter().map(|h| {
                    let broken = h.error_count >= 3;
                    let sid = h.source_id.clone();
                    div()
                        .p_3()
                        .rounded_xl()
                        .bg(theme.muted)
                        .border_1()
                        .border_color(if broken {
                            theme.warning.opacity(0.6)
                        } else {
                            theme.border
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(h.source_name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if broken {
                                            theme.warning
                                        } else {
                                            theme.muted_foreground
                                        })
                                        .truncate()
                                        .child(if h.error_count > 0 {
                                            format!(
                                                "{} error(s) · {}",
                                                h.error_count,
                                                h.last_error.as_deref().unwrap_or("Unknown error")
                                            )
                                        } else {
                                            format!(
                                                "Healthy · Last OK {}",
                                                h.last_ok_at.as_deref().unwrap_or("recently")
                                            )
                                        }),
                                ),
                        )
                        .child(
                            Button::new(SharedString::from(format!("hlth-mig-{}", h.source_id)))
                                .outline()
                                .xsmall()
                                .label("Migrate Titles")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(ExtensionsAction::OpenBulkMigrate(Some(sid.clone())));
                                })),
                        )
                }))
                .into_any_element()
        } else if self.filtered_indices.is_empty() {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(if !self.engine_ready() {
                    "Suwayomi engine is not connected yet. Use Quick Setup or sign in above."
                } else if self.loading {
                    "Loading extensions…"
                } else {
                    "No extensions match these filters."
                })
                .into_any_element()
        } else {
            let count = self.filtered_indices.len();
            uniform_list(
                "ext-catalog-list",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                    let t = cx.theme();
                    let surface = t.muted;
                    let border = t.border;
                    let fg = t.foreground;
                    let muted = t.muted_foreground;
                    let danger = t.danger;
                    let mutating = this.mutating_pkg.clone();
                    let mut rows = Vec::with_capacity(range.len());
                    for pos in range {
                        let ext = &this.extensions[this.filtered_indices[pos]];
                        let pkg = ext.pkg_name.clone();
                        let busy = mutating.as_deref() == Some(pkg.as_str());
                        rows.push(
                            div().w_full().pb_1p5().child(
                                div()
                                    .h(px(58.0))
                                    .px_3p5()
                                    .rounded_xl()
                                    .bg(surface)
                                    .border_1()
                                    .border_color(border)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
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
                                                            .text_color(fg)
                                                            .truncate()
                                                            .child(ext.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .px_1p5()
                                                            .rounded_sm()
                                                            .bg(t.background)
                                                            .text_xs()
                                                            .text_color(muted)
                                                            .child(ext.lang.to_uppercase()),
                                                    )
                                                    .when(ext.is_nsfw, |el| {
                                                        el.child(
                                                            div()
                                                                .px_1p5()
                                                                .rounded_sm()
                                                                .bg(danger.opacity(0.2))
                                                                .text_xs()
                                                                .text_color(danger)
                                                                .child("18+"),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div().text_xs().text_color(muted).truncate().child(
                                                    format!(
                                                        "v{} · {}",
                                                        ext.version_name, ext.pkg_name
                                                    ),
                                                ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .when(ext.is_installed && ext.has_update, |el| {
                                                let p = pkg.clone();
                                                el.child(
                                                    Button::new(SharedString::from(format!(
                                                        "ext-upd-{pos}"
                                                    )))
                                                    .primary()
                                                    .xsmall()
                                                    .disabled(busy)
                                                    .label("Update")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.mutate_extension(
                                                                p.clone(),
                                                                "update",
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                            })
                                            .when(ext.is_installed, |el| {
                                                let p = pkg.clone();
                                                el.child(
                                                    Button::new(SharedString::from(format!(
                                                        "ext-un-{pos}"
                                                    )))
                                                    .outline()
                                                    .xsmall()
                                                    .disabled(busy)
                                                    .label("Uninstall")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.mutate_extension(
                                                                p.clone(),
                                                                "uninstall",
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                            })
                                            .when(!ext.is_installed, |el| {
                                                let p = pkg.clone();
                                                el.child(
                                                    Button::new(SharedString::from(format!(
                                                        "ext-in-{pos}"
                                                    )))
                                                    .primary()
                                                    .xsmall()
                                                    .disabled(busy)
                                                    .label(if busy {
                                                        "Installing…"
                                                    } else {
                                                        "Install"
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.mutate_extension(
                                                                p.clone(),
                                                                "install",
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                            }),
                                    ),
                            ),
                        );
                    }
                    rows
                }),
            )
            .track_scroll(&self.scroll_handle)
            .size_full()
            .into_any_element()
        };

        div()
            .size_full()
            .px_6()
            .py_4()
            .bg(theme.background)
            .flex()
            .flex_col()
            .gap_3()
            // Header & Engine / Suwayomi Auth actions
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Extensions"),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(theme.muted)
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format!(
                                        "{} · {}",
                                        self.engine.mode,
                                        self.engine
                                            .server_version
                                            .as_deref()
                                            .unwrap_or(&self.engine.state)
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("ext-quick-setup")
                                    .primary()
                                    .small()
                                    .disabled(self.loading)
                                    .icon(IconName::Network)
                                    .label("Quick Setup")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.quick_setup(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("ext-refresh")
                                    .outline()
                                    .small()
                                    .disabled(self.loading)
                                    .icon(IconName::RefreshCw)
                                    .label("Fetch Catalog")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_data(true, cx);
                                    })),
                            )
                            .child(
                                Button::new("ext-auth-toggle")
                                    .outline()
                                    .small()
                                    .icon(IconName::User)
                                    .label("Suwayomi Auth")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_auth_form = !this.show_auth_form;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("ext-bulk-mig")
                                    .outline()
                                    .small()
                                    .label("Bulk Migrate")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(ExtensionsAction::OpenBulkMigrate(None));
                                    })),
                            ),
                    ),
            )
            // Optional Suwayomi Server Login Form
            .when(self.show_auth_form, |el| {
                el.child(
                    div()
                        .p_3()
                        .rounded_xl()
                        .bg(theme.muted)
                        .border_1()
                        .border_color(theme.border)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(px(230.0))
                                .child(Input::new(&self.auth_url_input).small()),
                        )
                        .child(
                            div()
                                .w(px(140.0))
                                .child(Input::new(&self.auth_user_input).small()),
                        )
                        .child(
                            div()
                                .w(px(140.0))
                                .child(Input::new(&self.auth_pass_input).small()),
                        )
                        .child(
                            Checkbox::new("ext-auth-rem")
                                .checked(self.auth_remember)
                                .label("Remember")
                                .on_click(cx.listener(|this, &v, _, cx| {
                                    this.auth_remember = v;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("ext-auth-login")
                                .primary()
                                .small()
                                .disabled(self.loading)
                                .label("Sign In")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.login_suwayomi(window, cx);
                                })),
                        )
                        .child(
                            Button::new("ext-auth-logout")
                                .ghost()
                                .small()
                                .label("Sign Out")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.logout_suwayomi(window, cx);
                                })),
                        ),
                )
            })
            // Repositories bar
            .child(
                div()
                    .p_3()
                    .rounded_xl()
                    .bg(theme.muted)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&self.repo_input).small()))
                            .child(
                                Button::new("ext-add-repo")
                                    .outline()
                                    .small()
                                    .icon(IconName::Plus)
                                    .label("Add Repo")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_repo_from_input(window, cx);
                                    })),
                            )
                            .when(!self.repos.iter().any(|r| r == KEIYOUSHI_REPO), |el| {
                                el.child(
                                    Button::new("ext-add-keiyoushi")
                                        .ghost()
                                        .small()
                                        .label("+ Keiyoushi")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            let mut next = this.repos.clone();
                                            next.push(KEIYOUSHI_REPO.to_owned());
                                            this.save_repos(next, window, cx);
                                        })),
                                )
                            }),
                    )
                    .when(!self.repos.is_empty(), |el| {
                        el.child(div().flex().flex_wrap().gap_1p5().children(
                            self.repos.iter().enumerate().map(|(i, repo)| {
                                let r_clone = repo.clone();
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(theme.background)
                                    .border_1()
                                    .border_color(theme.border)
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .child(div().max_w(px(360.0)).truncate().child(repo.clone()))
                                    .child(
                                        Button::new(SharedString::from(format!("rm-repo-{i}")))
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::Close)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                let next = this
                                                    .repos
                                                    .iter()
                                                    .filter(|r| *r != &r_clone)
                                                    .cloned()
                                                    .collect();
                                                this.save_repos(next, window, cx);
                                            })),
                                    )
                            }),
                        ))
                    }),
            )
            // Status / error banners
            .when_some(self.error_msg.clone(), |el, msg| {
                el.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(theme.danger.opacity(0.14))
                        .border_1()
                        .border_color(theme.danger.opacity(0.5))
                        .text_xs()
                        .text_color(theme.danger)
                        .child(msg),
                )
            })
            .when_some(self.status_msg.clone(), |el, msg| {
                el.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .rounded_lg()
                        .bg(theme.muted)
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(msg),
                )
            })
            // Filter tabs & search
            .child(
                div()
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
                            .gap_1()
                            .children(
                                [
                                    (ExtTab::Installed, format!("Installed ({installed_count})")),
                                    (ExtTab::Available, format!("Available ({available_count})")),
                                    (ExtTab::Updates, format!("Updates ({updates_count})")),
                                    (
                                        ExtTab::Health,
                                        if broken_count > 0 {
                                            format!("Health · {broken_count} down")
                                        } else {
                                            format!("Health ({})", self.health.len())
                                        },
                                    ),
                                ]
                                .into_iter()
                                .map(|(t, label)| {
                                    Button::new(SharedString::from(format!("ext-tab-{t:?}")))
                                        .small()
                                        .when_else(self.tab == t, |b| b.primary(), |b| b.ghost())
                                        .label(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.tab = t;
                                            this.recompute_filtered();
                                            cx.notify();
                                        }))
                                }),
                            )
                            .when(updates_count > 0, |el| {
                                el.child(
                                    Button::new("ext-upd-all")
                                        .primary()
                                        .small()
                                        .disabled(self.loading)
                                        .label(format!("Update All ({updates_count})"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.update_all(window, cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .when(langs.len() > 1 && self.tab != ExtTab::Health, |el| {
                                el.child(
                                    Button::new("ext-lang-all")
                                        .xsmall()
                                        .when_else(
                                            self.lang_filter.is_none(),
                                            |b| b.primary(),
                                            |b| b.ghost(),
                                        )
                                        .label("All")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.lang_filter = None;
                                            this.recompute_filtered();
                                            cx.notify();
                                        })),
                                )
                                .children(
                                    langs.into_iter().take(6).map(|l| {
                                        let active =
                                            self.lang_filter.as_deref() == Some(l.as_str());
                                        let chosen = l.clone();
                                        Button::new(SharedString::from(format!("ext-l-{l}")))
                                            .xsmall()
                                            .when_else(active, |b| b.primary(), |b| b.ghost())
                                            .label(l.to_uppercase())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.lang_filter = Some(chosen.clone());
                                                this.recompute_filtered();
                                                cx.notify();
                                            }))
                                    }),
                                )
                            })
                            .child(
                                div().w(px(210.0)).child(
                                    Input::new(&self.search_input)
                                        .small()
                                        .cleanable(true)
                                        .prefix(Icon::new(IconName::Search).with_size(px(14.0))),
                                ),
                            ),
                    ),
            )
            .child(div().flex_1().min_h_0().child(body))
    }
}
