//! The Sunshine panel of General → Integrations: whether Sunshine is on this
//! computer (or which other computer it is on, and its certificate), the
//! login of its web UI, syncing now, taking Irori's games out, and how the
//! last sync went.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div,
};
use irori_services::{StreamHost, SunshineLogin, SunshineReport, SunshineStatus};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::{backend, models};

use crate::widgets::{
    CAPSULE_RADIUS, ConfirmDialogSpec, capsule_input_shell, label_with_tooltip, muted,
    open_confirm_dialog,
};

/// Where Sunshine is published.
const SUNSHINE_URL: &str = "https://app.lizardbyte.dev/Sunshine/";

pub(crate) struct SunshinePanel {
    username: Entity<InputState>,
    password: Entity<InputState>,
    /// `None` until read off the UI thread.
    status: Option<SunshineStatus>,
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl SunshinePanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let username =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("settings.sunshine.username")));
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.sunshine.password"))
                .masked(true)
        });
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            // Syncs and the setting both reach the settings model.
            cx.observe(&settings, |this, _, cx| this.refresh(cx)),
            cx.subscribe_in(
                &password,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.save_login(window, cx);
                    }
                },
            ),
        ];
        let mut this = Self {
            username,
            password,
            status: None,
            busy: false,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.sunshine_status().await });
        cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |this, cx| {
                this.status = status;
                cx.notify();
            });
        })
        .detach();
    }

    fn save_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let login = SunshineLogin {
            username: self.username.read(cx).value().trim().to_string(),
            password: self.password.read(cx).value().to_string(),
        };
        if login.username.is_empty() || login.password.is_empty() {
            return;
        }
        self.set_login(Some(login), window, cx);
    }

    fn set_login(
        &mut self,
        login: Option<SunshineLogin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saving = login.is_some();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.set_sunshine_login(login).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) if saving => {
                        this.username
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.password
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        window.push_notification(
                            Notification::success(t("settings.sunshine.login_saved")),
                            cx,
                        );
                    }
                    Ok(()) => {}
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.sunshine.login_failed")),
                        cx,
                    ),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Trust the other computer's new certificate, then sync.
    fn accept_certificate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.accept_sunshine_certificate().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(report) => window.push_notification(
                        Notification::success(summary(&report))
                            .title(t("settings.sunshine.cert_accepted")),
                        cx,
                    ),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.sunshine.sync_failed")),
                        cx,
                    ),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Sync now, or with `remove` take Irori's games out of Sunshine.
    fn run(&mut self, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            if remove {
                b.remove_from_sunshine().await
            } else {
                b.sync_sunshine().await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(report) => window.push_notification(
                        Notification::success(summary(&report)).title(if remove {
                            t("settings.sunshine.removed")
                        } else {
                            t("settings.sunshine.synced")
                        }),
                        cx,
                    ),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.sunshine.sync_failed")),
                        cx,
                    ),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn confirm_remove(&mut self, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        let title = t_args("settings.sunshine.remove", &[("count", &count.to_string())]);
        let description = t("settings.sunshine.remove_confirm");
        let weak = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "sunshine-remove",
                icon: IconName::Trash,
                title: title.clone(),
                description,
                confirm_label: title,
                danger: true,
            },
            move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.run(true, window, cx));
            },
            window,
            cx,
        );
    }

    /// Sunshine on another computer: where, which certificate Irori trusts,
    /// and a changed one to accept.
    fn render_remote(
        &self,
        address: &str,
        status: &SunshineStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let url = format!("https://{address}");
        let busy = self.busy || status.syncing;
        let warning_fg = legible(
            cx.theme().warning,
            &[cx.theme().secondary],
            TEXT_CONTRAST,
            cx,
        );
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        Icon::new(IconName::Globe)
                            .small()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(div().flex_1().min_w_0().child(label_with_tooltip(
                        t_args("settings.sunshine.remote", &[("address", address)]),
                        Some((
                            SharedString::new_static("sunshine-remote-hint"),
                            t("settings.sunshine.remote_hint"),
                        )),
                        cx.theme().muted_foreground,
                    )))
                    .child(
                        Button::new("sunshine-open")
                            .ghost()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::ExternalLink)
                            .label(t("settings.sunshine.open_web_ui"))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    ),
            )
            .when_some(status.pinned.clone(), |body, pin| {
                body.child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(t_args(
                            "settings.sunshine.cert_pinned",
                            &[("fingerprint", &pin)],
                        )),
                )
            })
            .when_some(status.changed_certificate.clone(), |body, fingerprint| {
                body.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_start()
                        .px_3()
                        .py_2()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().warning.opacity(0.10))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .text_color(warning_fg)
                                .mt_0p5(),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(warning_fg)
                                        .child(t("settings.sunshine.cert_changed_title")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(t_args(
                                            "settings.sunshine.cert_changed",
                                            &[("fingerprint", &fingerprint)],
                                        )),
                                ),
                        ),
                )
                .child(
                    h_flex().child(
                        Button::new("sunshine-accept-cert")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Check)
                            .label(t("settings.sunshine.cert_accept"))
                            .loading(busy)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.accept_certificate(window, cx)
                            })),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_found(&self, status: &SunshineStatus, cx: &mut Context<Self>) -> AnyElement {
        if let Some(address) = &status.remote {
            return self.render_remote(address, status, cx);
        }
        let theme = cx.theme();
        let success_icon = legible(theme.success, &[theme.secondary], ICON_CONTRAST, cx);
        let (icon, color, text) = match &status.install {
            Some(install) => (
                IconName::CircleCheck,
                success_icon,
                if status.host() == StreamHost::Apollo {
                    t_args(
                        "settings.sunshine.found_apollo",
                        &[("port", &status.port.to_string())],
                    )
                } else if install.flatpak {
                    t_args(
                        "settings.sunshine.found_flatpak",
                        &[("port", &status.port.to_string())],
                    )
                } else {
                    t_args(
                        "settings.sunshine.found",
                        &[("port", &status.port.to_string())],
                    )
                },
            ),
            None if status.program_installed => (
                IconName::Info,
                theme.muted_foreground,
                t("settings.sunshine.never_ran"),
            ),
            None => (
                IconName::Info,
                theme.muted_foreground,
                t("settings.sunshine.missing"),
            ),
        };
        let port = status.port;
        h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(Icon::new(icon).small().text_color(color))
            .child(div().flex_1().min_w_0().text_sm().child(text))
            .when(status.install.is_some(), |row| {
                row.child(
                    Button::new("sunshine-open")
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::ExternalLink)
                        .label(t("settings.sunshine.open_web_ui"))
                        .on_click(move |_, _, cx| {
                            cx.open_url(&format!("https://localhost:{port}"))
                        }),
                )
            })
            .when(status.install.is_none(), |row| {
                row.child(
                    Button::new("sunshine-get")
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::ExternalLink)
                        .label(t("settings.sunshine.get"))
                        .on_click(|_, _, cx| cx.open_url(SUNSHINE_URL)),
                )
            })
            .into_any_element()
    }

    fn render_login(&self, status: &SunshineStatus, cx: &mut Context<Self>) -> AnyElement {
        match &status.username {
            Some(user) => h_flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().min_w_0().truncate().text_sm().child(t_args(
                    "settings.sunshine.login_saved_as",
                    &[("user", user)],
                )))
                .child(
                    Button::new("sunshine-forget-login")
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.sunshine.forget_login"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.set_login(None, window, cx)),
                        ),
                )
                .into_any_element(),
            None => h_flex()
                .gap_2()
                .flex_wrap()
                .items_center()
                .child(
                    capsule_input_shell(cx).flex_1().min_w_32().child(
                        Input::new(&self.username)
                            .appearance(false)
                            .aria_label(t("settings.sunshine.username"))
                            .w_full(),
                    ),
                )
                .child(
                    capsule_input_shell(cx).flex_1().min_w_32().child(
                        Input::new(&self.password)
                            .appearance(false)
                            .aria_label(t("settings.sunshine.password"))
                            .w_full(),
                    ),
                )
                .child(
                    Button::new("sunshine-save-login")
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::LogIn)
                        .label(t("settings.sunshine.save_login"))
                        .tooltip(t("settings.sunshine.login_hint"))
                        .on_click(cx.listener(|this, _, window, cx| this.save_login(window, cx))),
                )
                .into_any_element(),
        }
    }

    fn render_last(&self, report: &SunshineReport, cx: &mut Context<Self>) -> AnyElement {
        let when = report.local_time();
        let danger = legible(
            cx.theme().danger,
            &[cx.theme().secondary],
            TEXT_CONTRAST,
            cx,
        );
        if let Some(error) = &report.error {
            return h_flex()
                .w_full()
                .gap_2()
                .items_start()
                .child(
                    Icon::new(IconName::CircleAlert)
                        .small()
                        .text_color(danger)
                        .mt_0p5(),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(danger)
                                .child(t_args("settings.sunshine.last_failed", &[("time", &when)])),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(error.clone()),
                        ),
                )
                .into_any_element();
        }
        v_flex()
            .gap_1()
            .child(muted(
                t_args(
                    "settings.sunshine.last_synced",
                    &[("time", &when), ("changes", &summary(report))],
                ),
                cx,
            ))
            .children(
                report
                    .failed
                    .iter()
                    .map(|line| div().text_xs().text_color(danger).child(line.clone())),
            )
            .into_any_element()
    }
}

/// "2 added, 1 updated, none removed".
fn summary(report: &SunshineReport) -> SharedString {
    t_args(
        "settings.sunshine.changes",
        &[
            ("added", &report.added.to_string()),
            ("updated", &report.updated.to_string()),
            ("removed", &report.removed.to_string()),
        ],
    )
}

impl Render for SunshinePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(status) = self.status.clone() else {
            return v_flex()
                .w_full()
                .child(muted(t("settings.sunshine.looking"), cx));
        };
        let enabled = backend(cx).settings.app().sunshine.enabled;
        let busy = self.busy || status.syncing;
        let can_sync = status.username.is_some() && !busy;
        let has_host =
            status.install.is_some() || status.remote.is_some() || status.username.is_some();
        let danger = legible(
            cx.theme().danger,
            &[cx.theme().secondary],
            TEXT_CONTRAST,
            cx,
        );
        let app_count = status.applications;
        v_flex()
            .w_full()
            .gap_2p5()
            .when_some(status.address_error.clone(), |body, error| {
                body.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_start()
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .small()
                                .text_color(danger)
                                .mt_0p5(),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(danger)
                                        .child(t("settings.sunshine.address_invalid")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(error),
                                ),
                        ),
                )
            })
            .child(self.render_found(&status, cx))
            .when(has_host, |body| {
                body.child(self.render_login(&status, cx)).child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("sunshine-sync")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::RefreshCw)
                                .label(t("settings.sunshine.sync_now"))
                                .loading(busy)
                                .disabled(!can_sync || !enabled)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.run(false, window, cx)),
                                ),
                        )
                        .when(app_count > 0, |row| {
                            row.child(
                                Button::new("sunshine-remove")
                                    .ghost()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Trash)
                                    .label(t_args(
                                        "settings.sunshine.remove",
                                        &[("count", &app_count.to_string())],
                                    ))
                                    .disabled(!can_sync)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.confirm_remove(app_count, window, cx)
                                    })),
                            )
                        }),
                )
            })
            .when_some(status.last.clone(), |body, report| {
                body.child(self.render_last(&report, cx))
            })
    }
}
