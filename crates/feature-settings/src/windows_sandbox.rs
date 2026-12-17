//! Compact Windows sandbox status and 1-click setup/removal controls shown
//! under `Settings > Game defaults > Launch > Sandbox` (and per-game Launch >
//! Sandbox) on Windows. Status checks are read-only and never trigger UAC.
//!
//! Global machine-wide controls (`Firewall mode` and `Remove Windows sandbox`)
//! render only in `Settings -> Game defaults`, never inside one game's settings.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, px,
};
use irori_core::FirewallMode;
use irori_services::WindowsSandboxStatus;
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, muted, neutral_pill_tag, segmented_choice, semantic_pill_tag,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Busy {
    Idle,
    SettingUp,
    Removing,
}

pub(crate) struct WindowsSandboxPanel {
    is_game: bool,
    status: Option<WindowsSandboxStatus>,
    busy: Busy,
    updating_firewall: bool,
    _subscriptions: Vec<Subscription>,
}

fn firewall_mode_help_key(mode: FirewallMode) -> &'static str {
    match mode {
        FirewallMode::Persistent => "settings.windows_sandbox.firewall_mode.persistent_help",
        FirewallMode::Temporary => "settings.windows_sandbox.firewall_mode.temporary_help",
    }
}

impl WindowsSandboxPanel {
    pub(crate) fn new(is_game: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let sub = cx.observe_in(&settings, window, |this: &mut Self, _, window, cx| {
            this.refresh(window, cx);
        });
        let mut this = Self {
            is_game,
            status: None,
            busy: Busy::Idle,
            updating_firewall: false,
            _subscriptions: vec![sub],
        };
        this.refresh(window, cx);
        this
    }

    fn set_firewall_mode(
        &mut self,
        mode: FirewallMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        if self.updating_firewall || b.settings.app().firewall_mode == mode {
            return;
        }
        self.updating_firewall = true;
        cx.notify();
        let settings = b.settings.clone();
        let task = irori_ui::run(cx, async move {
            b.spawn_blocking(move || settings.update_app(move |app| app.firewall_mode = mode))
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.updating_firewall = false;
                if let Err(err) = result {
                    window.push_notification(
                        Notification::error(format!("{err:#}"))
                            .title(t("settings.windows_sandbox.firewall_mode.label")),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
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

    fn run_sandbox_op(&mut self, op: Busy, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy != Busy::Idle || op == Busy::Idle {
            return;
        }
        self.busy = op;
        cx.notify();
        let b = backend(cx);
        let setup = op == Busy::SettingUp;
        let task = irori_ui::run(cx, async move {
            if setup {
                b.setup_windows_sandbox().await
            } else {
                b.remove_windows_sandbox().await
            }
        });
        let (done_key, fail_key, ok_status) = if setup {
            (
                "settings.windows_sandbox.setup_done",
                "settings.windows_sandbox.setup_failed",
                WindowsSandboxStatus::Ready,
            )
        } else {
            (
                "settings.windows_sandbox.remove_done",
                "settings.windows_sandbox.remove_failed",
                WindowsSandboxStatus::NotProvisioned,
            )
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = Busy::Idle;
                match result {
                    Ok(()) => {
                        this.status = Some(ok_status);
                        window.push_notification(Notification::success(t(done_key)), cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t(fail_key)),
                        cx,
                    ),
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
                    let _ = this.update(cx, |this, cx| {
                        this.run_sandbox_op(Busy::Removing, window, cx)
                    });
                    true
                })
        });
    }
}

impl Render for WindowsSandboxPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy != Busy::Idle;
        let c = UiColors::of(cx);
        let setup_btn = |cx: &mut Context<Self>| {
            Button::new("windows-sandbox-setup")
                .primary()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::ShieldCheck)
                .label(t("settings.windows_sandbox.setup_action"))
                .loading(self.busy == Busy::SettingUp)
                .disabled(busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.run_sandbox_op(Busy::SettingUp, window, cx);
                }))
        };

        let status_row = match self.status {
            None => h_flex()
                .items_center()
                .gap_2()
                .child(muted(t("settings.windows_sandbox.checking"), cx)),
            Some(WindowsSandboxStatus::Ready) => h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(semantic_pill_tag(
                    t("settings.windows_sandbox.ready"),
                    c.success,
                    cx,
                ))
                .child(if self.is_game {
                    Button::new("windows-sandbox-open-defaults")
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::ArrowRight)
                        .label(t("settings.page.game_defaults"))
                        .on_click(|_, _, cx| {
                            navigate(Route::Settings("defaults/launch".into()), cx)
                        })
                } else {
                    Button::new("windows-sandbox-remove")
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Trash)
                        .label(t("settings.windows_sandbox.remove_action"))
                        .loading(self.busy == Busy::Removing)
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.confirm_remove(window, cx)),
                        )
                }),
            Some(WindowsSandboxStatus::CredentialsMissing) => h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(semantic_pill_tag(
                    t("settings.windows_sandbox.credentials_missing"),
                    c.warning,
                    cx,
                ))
                .child(setup_btn(cx)),
            Some(WindowsSandboxStatus::NotProvisioned | WindowsSandboxStatus::Unsupported) => {
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(neutral_pill_tag(
                        t("settings.windows_sandbox.not_set_up"),
                        cx,
                    ))
                    .child(setup_btn(cx))
            }
        };

        if self.is_game {
            return v_flex().w_full().child(status_row);
        }

        let mode = backend(cx).settings.app().firewall_mode;
        let firewall_options = [
            (
                "windows-sandbox-firewall-persistent",
                FirewallMode::Persistent,
                t("settings.windows_sandbox.firewall_mode.persistent"),
            ),
            (
                "windows-sandbox-firewall-temporary",
                FirewallMode::Temporary,
                t("settings.windows_sandbox.firewall_mode.temporary"),
            ),
        ]
        .into_iter()
        .map(|(id, target_mode, label)| SegmentedOption {
            id: id.into(),
            debug_id: id.to_string(),
            label,
            tooltip: None,
            selected: mode == target_mode,
            on_click: Box::new(cx.listener(move |this, _, window, cx| {
                this.set_firewall_mode(target_mode, window, cx);
            })),
        });

        let firewall_row = v_flex()
            .w_full()
            .pt_3()
            .gap_1p5()
            .border_t(px(1.0))
            .border_color(c.hairline)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        gpui_kit::div()
                            .text_sm()
                            .font_medium()
                            .text_color(c.fg)
                            .child(t("settings.windows_sandbox.firewall_mode.label")),
                    )
                    .child(segmented_choice(
                        firewall_options,
                        self.updating_firewall || busy,
                        cx,
                    )),
            )
            .child(muted(t(firewall_mode_help_key(mode)), cx));

        v_flex()
            .w_full()
            .gap_3()
            .child(status_row)
            .child(firewall_row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firewall_mode_help_keys_match_modes() {
        assert_eq!(
            firewall_mode_help_key(FirewallMode::Persistent),
            "settings.windows_sandbox.firewall_mode.persistent_help"
        );
        assert_eq!(
            firewall_mode_help_key(FirewallMode::Temporary),
            "settings.windows_sandbox.firewall_mode.temporary_help"
        );
    }
}
