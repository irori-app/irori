//! Progressive-disclosure per-store sandbox defaults panel shown under
//! `Settings > Game defaults > Launch > Sandbox`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription,
    Window, px,
};
use irori_core::{HostPlatform, Runner};
use irori_settings_schema::{AppSettings, GameSettings};
use irori_ui::components::runner_icon;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::widgets::{CAPSULE_RADIUS, neutral_pill_tag, semantic_pill_tag};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoreSandboxFlag {
    NoNetwork,
    NoHome,
}

/// Supported storefronts shown in the per-store sandbox defaults panel for `host`.
pub(crate) fn supported_sandbox_runners_for(host: HostPlatform) -> Vec<Runner> {
    Runner::ALL
        .into_iter()
        .filter(|runner| irori_runtime::sandbox::applies_to_on(host, runner))
        .collect()
}

/// Supported storefronts shown in the per-store sandbox defaults panel.
pub(crate) fn supported_sandbox_runners() -> Vec<Runner> {
    supported_sandbox_runners_for(HostPlatform::current())
}

pub(crate) fn toggle_store_sandbox(
    app: &mut AppSettings,
    runner: Runner,
    flag: StoreSandboxFlag,
    checked: bool,
) {
    let mut entry = app.store_sandbox_for(&runner);
    match flag {
        StoreSandboxFlag::NoNetwork => entry.no_network = checked,
        StoreSandboxFlag::NoHome => entry.no_home = checked,
    }
    app.store_sandbox.insert(runner.id().to_string(), entry);
}

pub(crate) fn reset_store_sandbox(app: &mut AppSettings, runner: Runner) {
    app.store_sandbox.remove(runner.id());
}

/// Returns effective `GameSettings` defaults for `runner` with per-store
/// `iroriStoreSandbox` overlaid onto `sandbox` (used by `FormTarget::Game`).
pub(crate) fn game_defaults_for(app: &AppSettings, runner: Runner) -> GameSettings {
    let mut defaults = app.game.clone();
    defaults.sandbox = app.store_sandbox_for(&runner);
    defaults
}

pub(crate) struct StoreSandboxPanel {
    expanded: bool,
    _subscriptions: Vec<Subscription>,
}

impl StoreSandboxPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let sub = cx.observe(&settings, |_, _, cx| cx.notify());
        Self {
            expanded: false,
            _subscriptions: vec![sub],
        }
    }

    fn toggle_flag(
        &mut self,
        runner: Runner,
        flag: StoreSandboxFlag,
        checked: bool,
        cx: &mut Context<Self>,
    ) {
        self.update_store(
            runner.clone(),
            move |app| toggle_store_sandbox(app, runner, flag, checked),
            cx,
        );
    }

    fn reset_store(&mut self, runner: Runner, cx: &mut Context<Self>) {
        self.update_store(
            runner.clone(),
            move |app| reset_store_sandbox(app, runner),
            cx,
        );
    }

    fn update_store(
        &mut self,
        runner: Runner,
        update: impl FnOnce(&mut AppSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let settings = b.settings.clone();
        let task = irori_ui::run(cx, async move {
            b.spawn_blocking(move || settings.update_app(update))
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn(async move |this, cx| {
            if let Err(err) = task.await {
                tracing::warn!(
                    "failed to update store sandbox default for {}: {err:#}",
                    runner.id()
                );
            }
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
}

impl Render for StoreSandboxPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = backend(cx).settings.app();
        let runners = supported_sandbox_runners();
        let customized_count = runners
            .iter()
            .filter(|runner| app.store_sandbox.contains_key(runner.id()))
            .count();

        let c = UiColors::of(cx);
        let summary_tag = match customized_count {
            0 => neutral_pill_tag(t("settings.store_sandbox.using_global"), cx),
            1 => semantic_pill_tag(t("settings.store_sandbox.customized_one"), c.info, cx),
            count => semantic_pill_tag(
                t_args(
                    "settings.store_sandbox.customized_other",
                    &[("count", &count.to_string())],
                ),
                c.info,
                cx,
            ),
        };

        let (icon, label) = if self.expanded {
            (IconName::ChevronUp, t("settings.store_sandbox.hide"))
        } else {
            (IconName::ChevronDown, t("settings.store_sandbox.customize"))
        };
        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(summary_tag)
            .child(
                Button::new("store-sandbox-toggle")
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(icon)
                    .label(label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expanded = !this.expanded;
                        cx.notify();
                    })),
            );

        if !self.expanded {
            return v_flex().w_full().child(header).into_any_element();
        }

        let rows = runners.into_iter().enumerate().map(|(index, runner)| {
            let customized = app.store_sandbox.contains_key(runner.id());
            let effective = app.store_sandbox_for(&runner);
            let runner_id = SharedString::from(runner.id().to_string());
            let reset_runner = runner.clone();
            let store_header = h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            runner_icon(&runner, IconName::Folder)
                                .small()
                                .text_color(c.muted),
                        )
                        .child(
                            gpui_kit::div()
                                .text_sm()
                                .font_medium()
                                .text_color(c.fg)
                                .child(irori_ui::i18n::runner_name(&runner)),
                        )
                        .when(customized, |r| {
                            r.child(semantic_pill_tag(
                                t("settings.store_sandbox.custom"),
                                c.info,
                                cx,
                            ))
                        }),
                )
                .when(customized, |row| {
                    row.child(
                        Button::new(SharedString::from(format!("{runner_id}-reset")))
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::RotateCcw)
                            .label(t("settings.store_sandbox.reset"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.reset_store(reset_runner.clone(), cx);
                            })),
                    )
                });

            let switches = h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_4()
                .children(
                    [
                        (
                            2u32,
                            effective.no_network,
                            "settings.store_sandbox.no_network",
                            StoreSandboxFlag::NoNetwork,
                        ),
                        (
                            3u32,
                            effective.no_home,
                            "settings.store_sandbox.no_home",
                            StoreSandboxFlag::NoHome,
                        ),
                    ]
                    .into_iter()
                    .map(|(sub_id, checked, key, flag)| {
                        let toggle_runner = runner.clone();
                        Switch::new(SharedString::from(format!("{runner_id}-{sub_id}")))
                            .small()
                            .checked(checked)
                            .label(t(key))
                            .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                this.toggle_flag(toggle_runner.clone(), flag, *checked, cx);
                            }))
                    }),
                );

            v_flex()
                .w_full()
                .px_3()
                .py_2p5()
                .gap_2()
                .when(index > 0, |row| {
                    row.border_t(px(1.0)).border_color(c.hairline)
                })
                .child(store_header)
                .child(switches)
        });

        v_flex()
            .w_full()
            .gap_3()
            .child(header)
            .child(surface_inset(cx).flex().flex_col().w_full().children(rows))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
