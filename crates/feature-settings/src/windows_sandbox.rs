//! Compact Windows sandbox status and 1-click setup/removal controls shown
//! under `Settings > Game defaults > Launch > Sandbox` (and per-game Launch >
//! Sandbox) on Windows. Status checks are read-only and never trigger UAC.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window,
};
use irori_services::WindowsSandboxStatus;
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use crate::widgets::muted;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Busy {
    Idle,
    SettingUp,
    Removing,
}

pub(crate) struct WindowsSandboxPanel {
    status: Option<WindowsSandboxStatus>,
    busy: Busy,
    _subscriptions: Vec<Subscription>,
}

impl WindowsSandboxPanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let sub = cx.observe_in(&settings, window, |this: &mut Self, _, window, cx| {
            this.refresh(window, cx);
        });
        let mut this = Self {
            status: None,
            busy: Busy::Idle,
            _subscriptions: vec![sub],
        };
        this.refresh(window, cx);
        this
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.windows_sandbox_status().await) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(status) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.status = Some(status);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy != Busy::Idle {
            return;
        }
        self.busy = Busy::SettingUp;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.setup_windows_sandbox().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = Busy::Idle;
                match result {
                    Ok(()) => {
                        this.status = Some(WindowsSandboxStatus::Ready);
                        window.push_notification(
                            Notification::success(t("settings.windows_sandbox.setup_done")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.windows_sandbox.setup_failed")),
                            cx,
                        );
                    }
                }
                this.refresh(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy != Busy::Idle {
            return;
        }
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t("settings.windows_sandbox.remove_title"))
                .description(t("settings.windows_sandbox.remove_body"))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.windows_sandbox.remove_action"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.remove(window, cx));
                    true
                })
        });
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy != Busy::Idle {
            return;
        }
        self.busy = Busy::Removing;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.remove_windows_sandbox().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = Busy::Idle;
                match result {
                    Ok(()) => {
                        this.status = Some(WindowsSandboxStatus::NotProvisioned);
                        window.push_notification(
                            Notification::success(t("settings.windows_sandbox.remove_done")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.windows_sandbox.remove_failed")),
                            cx,
                        );
                    }
                }
                this.refresh(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for WindowsSandboxPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy != Busy::Idle;
        match self.status {
            None => h_flex()
                .items_center()
                .gap_2()
                .child(muted(t("settings.windows_sandbox.checking"), cx)),
            Some(WindowsSandboxStatus::Ready) => h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    Tag::success()
                        .xsmall()
                        .child(t("settings.windows_sandbox.ready")),
                )
                .child(
                    Button::new("windows-sandbox-remove")
                        .outline()
                        .small()
                        .icon(IconName::Trash)
                        .label(t("settings.windows_sandbox.remove_action"))
                        .loading(self.busy == Busy::Removing)
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.confirm_remove(window, cx)),
                        ),
                ),
            Some(WindowsSandboxStatus::CredentialsMissing) => h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    Tag::warning()
                        .xsmall()
                        .child(t("settings.windows_sandbox.credentials_missing")),
                )
                .child(
                    Button::new("windows-sandbox-setup")
                        .primary()
                        .small()
                        .icon(IconName::ShieldCheck)
                        .label(t("settings.windows_sandbox.setup_action"))
                        .loading(self.busy == Busy::SettingUp)
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.setup(window, cx))),
                ),
            Some(WindowsSandboxStatus::NotProvisioned | WindowsSandboxStatus::Unsupported) => {
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Tag::secondary()
                            .xsmall()
                            .child(t("settings.windows_sandbox.not_set_up")),
                    )
                    .child(
                        Button::new("windows-sandbox-setup")
                            .primary()
                            .small()
                            .icon(IconName::ShieldCheck)
                            .label(t("settings.windows_sandbox.setup_action"))
                            .loading(self.busy == Busy::SettingUp)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.setup(window, cx))),
                    )
            }
        }
    }
}
