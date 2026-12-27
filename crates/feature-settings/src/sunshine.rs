//! The Sunshine panel of General → Integrations: whether Sunshine is on this
//! computer (or which other computer it is on, and its certificate), the
//! login of its web UI, syncing now, taking Irori's games out, and how the
//! last sync went.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Task, Window, div,
};
use irori_services_media_tuning::{
    MediaTuningServiceExt as _, StreamHost, SunshineLogin, SunshineReport, SunshineStatus,
};
use irori_ui::components::{CapsuleBtn, PillTone, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::launch_programs::CapsuleBtnExt as _;
use crate::widgets::{
    ConfirmDialogSpec, capsule_input_shell, label_with_tooltip, muted, open_confirm_dialog,
};

const SUNSHINE_URL: &str = "https://app.lizardbyte.dev/Sunshine/";

#[derive(Clone, Copy)]
enum SunshineOp {
    Sync,
    Remove,
    AcceptCert,
}

pub(crate) struct SunshinePanel {
    username: Entity<InputState>,
    password: Entity<InputState>,
    status: Option<SunshineStatus>,
    busy: bool,
    refresh_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

fn open_url_btn(id: &'static str, label: SharedString, url: String) -> CapsuleBtn {
    CapsuleBtn::ghost(id, label)
        .debug(id)
        .btn_icon(IconName::ExternalLink)
        .on_press(move |_, _, cx| cx.open_url(&url))
}

impl SunshinePanel {
    #[cfg(test)]
    pub(crate) fn set_status_for_test(&mut self, status: SunshineStatus, cx: &mut Context<Self>) {
        // Cancel any in-flight `refresh()` so the async tokio probe cannot
        // overwrite the synthetic test status on a later frame.
        self.refresh_task = None;
        self.status = Some(status);
        cx.notify();
    }

    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let username =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("settings.sunshine.username")));
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.sunshine.password"))
                .masked(true)
        });
        let settings = models(cx).settings.clone();
        let mut this = Self {
            _subscriptions: vec![
                cx.observe(&settings, |this, _, cx| this.refresh(cx)),
                cx.subscribe_in(&username, window, |_, _, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Change) {
                        cx.notify();
                    }
                }),
                cx.subscribe_in(
                    &password,
                    window,
                    |this, _, ev: &InputEvent, w, cx| match ev {
                        InputEvent::PressEnter { .. } => this.save_login(w, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    },
                ),
            ],
            username,
            password,
            status: None,
            busy: false,
            refresh_task: None,
        };
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.sunshine_status().await });
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |this, cx| {
                this.status = status;
                this.refresh_task = None;
                cx.notify();
            });
        }));
    }

    fn save_login(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let login = SunshineLogin {
            username: self.username.read(cx).value().trim().to_string(),
            password: self.password.read(cx).value().to_string(),
        };
        if !login.username.is_empty() && !login.password.is_empty() {
            self.set_login(Some(login), w, cx);
        }
    }

    fn set_login(&mut self, login: Option<SunshineLogin>, w: &mut Window, cx: &mut Context<Self>) {
        let (saving, b) = (login.is_some(), backend(cx));
        let task = irori_ui::run(cx, async move { b.set_sunshine_login(login).await });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                match result {
                    Ok(()) if saving => {
                        this.username.update(cx, |s, cx| s.set_value("", w, cx));
                        this.password.update(cx, |s, cx| s.set_value("", w, cx));
                        w.push_notification(
                            Notification::success(t("settings.sunshine.login_saved")),
                            cx,
                        );
                    }
                    Ok(()) => {}
                    Err(e) => w.push_notification(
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

    fn run_op(&mut self, op: SunshineOp, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let b = backend(cx);
        let ok_title = match op {
            SunshineOp::Sync => t("settings.sunshine.synced"),
            SunshineOp::Remove => t("settings.sunshine.removed"),
            SunshineOp::AcceptCert => t("settings.sunshine.cert_accepted"),
        };
        let task = irori_ui::run(cx, async move {
            match op {
                SunshineOp::Sync => b.sync_sunshine().await,
                SunshineOp::Remove => b.remove_from_sunshine().await,
                SunshineOp::AcceptCert => b.accept_sunshine_certificate().await,
            }
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy = false;
                let notice = match result {
                    Ok(report) => Notification::success(summary(&report)).title(ok_title),
                    Err(e) => Notification::error(format!("{e:#}"))
                        .title(t("settings.sunshine.sync_failed")),
                };
                w.push_notification(notice, cx);
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn confirm_remove(&mut self, count: usize, w: &mut Window, cx: &mut Context<Self>) {
        let title = t_args("settings.sunshine.remove", &[("count", &count.to_string())]);
        let weak = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "sunshine-remove",
                icon: IconName::Trash,
                title: title.clone(),
                description: t("settings.sunshine.remove_confirm"),
                confirm_label: title,
                danger: true,
            },
            move |w, cx| {
                let _ = weak.update(cx, |this, cx| this.run_op(SunshineOp::Remove, w, cx));
            },
            w,
            cx,
        );
    }

    fn render_remote(&self, addr: &str, st: &SunshineStatus, cx: &mut Context<Self>) -> AnyElement {
        let (c, busy) = (UiColors::of(cx), self.busy || st.syncing);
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
                            .flex_shrink_0()
                            .text_color(c.muted),
                    )
                    .child(div().flex_1().min_w_0().child(label_with_tooltip(
                        t_args("settings.sunshine.remote", &[("address", addr)]),
                        Some((
                            SharedString::new_static("sunshine-remote-hint"),
                            t("settings.sunshine.remote_hint"),
                        )),
                        c.muted,
                    )))
                    .child(open_url_btn(
                        "sunshine-open",
                        t("settings.sunshine.open_web_ui"),
                        format!("https://{addr}"),
                    )),
            )
            .when_some(st.pinned.clone(), |body, pin| {
                body.child(div().min_w_0().text_xs().text_color(c.muted).child(t_args(
                    "settings.sunshine.cert_pinned",
                    &[("fingerprint", &pin)],
                )))
            })
            .when_some(st.changed_certificate.clone(), |body, fp| {
                let msg = format!(
                    "{}: {}",
                    t("settings.sunshine.cert_changed_title"),
                    t_args("settings.sunshine.cert_changed", &[("fingerprint", &fp)])
                );
                let accept =
                    CapsuleBtn::outline("sunshine-accept-cert", t("settings.sunshine.cert_accept"))
                        .btn_icon(IconName::Check)
                        .busy(busy)
                        .on_press(
                            cx.listener(|this, _, w, cx| {
                                this.run_op(SunshineOp::AcceptCert, w, cx)
                            }),
                        );
                body.child(status_banner(
                    "sunshine-cert-changed".into(),
                    IconName::TriangleAlert,
                    PillTone::Warning,
                    msg.into(),
                    Some(accept.into_any_element()),
                    cx,
                ))
            })
            .into_any_element()
    }

    fn render_found(&self, st: &SunshineStatus, cx: &mut Context<Self>) -> AnyElement {
        if let Some(addr) = &st.remote {
            return self.render_remote(addr, st, cx);
        }
        let (c, port_s) = (UiColors::of(cx), st.port.to_string());
        let (icon, color, text, flatpak_tip) = match &st.install {
            Some(_) => {
                let is_apollo = st.host() == StreamHost::Apollo;
                let is_flatpak = !is_apollo && st.host_flatpak;
                let text = if is_apollo {
                    t_args("settings.sunshine.found_apollo", &[("port", &port_s)])
                } else if is_flatpak {
                    t_args("settings.sunshine.found_flatpak", &[("port", &port_s)])
                } else {
                    t_args("settings.sunshine.found", &[("port", &port_s)])
                };
                (IconName::CircleCheck, c.success_fg, text, is_flatpak)
            }
            None if st.program_installed => (
                IconName::Info,
                c.muted,
                t("settings.sunshine.never_ran"),
                false,
            ),
            None => (
                IconName::Info,
                c.muted,
                t("settings.sunshine.missing"),
                false,
            ),
        };
        let action = if st.install.is_some() {
            open_url_btn(
                "sunshine-open",
                t("settings.sunshine.open_web_ui"),
                format!("https://localhost:{}", st.port),
            )
        } else {
            open_url_btn(
                "sunshine-get",
                t("settings.sunshine.get"),
                SUNSHINE_URL.into(),
            )
        };
        let label_el = if flatpak_tip {
            label_with_tooltip(
                text,
                Some((
                    SharedString::new_static("sunshine-flatpak-hint"),
                    t("settings.sunshine.flatpak_hint"),
                )),
                c.muted,
            )
            .into_any_element()
        } else {
            div().text_sm().child(text).into_any_element()
        };
        h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(Icon::new(icon).small().flex_shrink_0().text_color(color))
            .child(div().flex_1().min_w_0().child(label_el))
            .child(action)
            .into_any_element()
    }

    fn render_login(&self, st: &SunshineStatus, cx: &mut Context<Self>) -> AnyElement {
        match &st.username {
            Some(user) => h_flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().min_w_0().truncate().text_sm().child(t_args(
                    "settings.sunshine.login_saved_as",
                    &[("user", user)],
                )))
                .child(
                    CapsuleBtn::ghost("sunshine-forget-login", t("settings.sunshine.forget_login"))
                        .on_press(cx.listener(|_, _, w, cx| {
                            let view = cx.entity().downgrade();
                            crate::general_widgets::confirm_forget(
                                "sunshine-forget",
                                "Sunshine",
                                t("settings.sunshine.forget_login"),
                                move |w, cx| {
                                    if let Some(view) = view.upgrade() {
                                        view.update(cx, |this, cx| this.set_login(None, w, cx));
                                    }
                                },
                                w,
                                cx,
                            );
                        })),
                )
                .into_any_element(),
            None => {
                let can_save = !self.username.read(cx).value().trim().is_empty()
                    && !self.password.read(cx).value().is_empty();
                let field = |state: &Entity<InputState>, label: SharedString, cx: &App| {
                    capsule_input_shell(cx).flex_1().min_w_32().child(
                        Input::new(state)
                            .appearance(false)
                            .aria_label(label)
                            .w_full(),
                    )
                };
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(field(&self.username, t("settings.sunshine.username"), cx))
                    .child(field(&self.password, t("settings.sunshine.password"), cx))
                    .child(
                        CapsuleBtn::outline(
                            "sunshine-save-login",
                            t("settings.sunshine.save_login"),
                        )
                        .debug("sunshine-save-login")
                        .btn_icon(IconName::LogIn)
                        .off(!can_save)
                        .tip(t("settings.sunshine.login_hint"))
                        .on_press(cx.listener(|this, _, w, cx| this.save_login(w, cx))),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_last(&self, report: &SunshineReport, cx: &mut Context<Self>) -> AnyElement {
        let (when, c) = (report.local_time(), UiColors::of(cx));
        if let Some(error) = &report.error {
            let msg = format!(
                "{}: {error}",
                t_args("settings.sunshine.last_failed", &[("time", &when)])
            );
            return status_banner(
                "sunshine-last-err".into(),
                IconName::CircleAlert,
                PillTone::Danger,
                msg.into(),
                None,
                cx,
            );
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
                    .map(|l| div().text_xs().text_color(c.danger_fg).child(l.clone())),
            )
            .into_any_element()
    }
}

fn summary(report: &SunshineReport) -> SharedString {
    if report.added == 0 && report.updated == 0 && report.removed == 0 {
        return t("settings.sunshine.no_changes");
    }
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
        let Some(st) = self.status.clone() else {
            return v_flex()
                .w_full()
                .child(muted(t("settings.sunshine.looking"), cx));
        };
        let enabled = backend(cx).settings.app().sunshine.enabled;
        let busy = self.busy || st.syncing;
        let can_sync = st.username.is_some() && !busy;
        let has_host = st.install.is_some() || st.remote.is_some() || st.username.is_some();
        let app_count = st.applications;
        v_flex()
            .w_full()
            .gap_2p5()
            .when_some(st.address_error.clone(), |body, error| {
                let msg = format!("{}: {error}", t("settings.sunshine.address_invalid"));
                body.child(status_banner(
                    "sunshine-addr-err".into(),
                    IconName::CircleAlert,
                    PillTone::Danger,
                    msg.into(),
                    None,
                    cx,
                ))
            })
            .child(self.render_found(&st, cx))
            .when(has_host, |body| {
                body.child(self.render_login(&st, cx)).child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            CapsuleBtn::outline("sunshine-sync", t("settings.sunshine.sync_now"))
                                .debug("sunshine-sync")
                                .btn_icon(IconName::RefreshCw)
                                .busy(busy)
                                .off(!can_sync || !enabled)
                                .on_press(cx.listener(|this, _, w, cx| {
                                    this.run_op(SunshineOp::Sync, w, cx)
                                })),
                        )
                        .when(app_count > 0, |row| {
                            row.child(
                                CapsuleBtn::ghost(
                                    "sunshine-remove",
                                    t_args(
                                        "settings.sunshine.remove",
                                        &[("count", &app_count.to_string())],
                                    ),
                                )
                                .btn_icon(IconName::Trash)
                                .off(!can_sync)
                                .on_press(cx.listener(
                                    move |this, _, w, cx| this.confirm_remove(app_count, w, cx),
                                )),
                            )
                        }),
                )
            })
            .when_some(st.last.clone(), |body, report| {
                body.child(self.render_last(&report, cx))
            })
    }
}

#[cfg(test)]
mod tests;
