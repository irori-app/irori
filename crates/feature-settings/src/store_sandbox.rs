//! Progressive-disclosure per-store sandbox defaults panel shown under
//! `Settings > Game defaults > Launch > Sandbox`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, px,
};
use irori_core::{AppSettings, HostPlatform, Runner};
use irori_ui::components::runner_icon;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoreSandboxFlag {
    NoNetwork,
    NoHome,
}

/// Supported storefronts shown in the per-store sandbox defaults panel for `host`.
pub(crate) fn supported_sandbox_runners_for(host: HostPlatform) -> Vec<Runner> {
    Runner::ALL
        .iter()
        .copied()
        .filter(|&runner| irori_runtime::sandbox::applies_to_on(host, runner))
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
    let mut entry = app.store_sandbox_for(runner);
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
pub(crate) fn game_defaults_for(app: &AppSettings, runner: Runner) -> irori_core::GameSettings {
    let mut defaults = app.game.clone();
    defaults.sandbox = app.store_sandbox_for(runner);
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
            runner,
            move |app| toggle_store_sandbox(app, runner, flag, checked),
            cx,
        );
    }

    fn reset_store(&mut self, runner: Runner, cx: &mut Context<Self>) {
        self.update_store(runner, move |app| reset_store_sandbox(app, runner), cx);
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

        let summary_tag = match customized_count {
            0 => Tag::secondary()
                .xsmall()
                .child(t("settings.store_sandbox.using_global")),
            1 => Tag::info()
                .xsmall()
                .child(t("settings.store_sandbox.customized_one")),
            count => Tag::info().xsmall().child(t_args(
                "settings.store_sandbox.customized_other",
                &[("count", &count.to_string())],
            )),
        };

        let toggle_button = if self.expanded {
            Button::new("store-sandbox-toggle")
                .outline()
                .small()
                .icon(IconName::ChevronUp)
                .label(t("settings.store_sandbox.hide"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.expanded = false;
                    cx.notify();
                }))
        } else {
            Button::new("store-sandbox-toggle")
                .outline()
                .small()
                .icon(IconName::ChevronDown)
                .label(t("settings.store_sandbox.customize"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.expanded = true;
                    cx.notify();
                }))
        };

        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(summary_tag)
            .child(toggle_button);

        if !self.expanded {
            return v_flex().w_full().child(header).into_any_element();
        }

        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.background;
        let fg = theme.foreground;
        let muted_fg = theme.muted_foreground;
        let radius = theme.radius;
        let hairline = hairline_color(cx);

        let rows = runners.into_iter().enumerate().map(|(index, runner)| {
            let customized = app.store_sandbox.contains_key(runner.id());
            let effective = app.store_sandbox_for(runner);
            let runner_id = runner.id();

            let status_tag = if customized {
                Tag::info()
                    .xsmall()
                    .child(t("settings.store_sandbox.custom"))
            } else {
                Tag::secondary()
                    .xsmall()
                    .child(t("settings.store_sandbox.using_global"))
            };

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
                            runner_icon(runner, IconName::Folder)
                                .small()
                                .text_color(muted_fg),
                        )
                        .child(
                            gpui_kit::div()
                                .text_sm()
                                .font_medium()
                                .text_color(fg)
                                .child(runner.store_name()),
                        )
                        .child(status_tag),
                )
                .when(customized, |row| {
                    row.child(
                        Button::new((runner_id, 1u32))
                            .ghost()
                            .xsmall()
                            .icon(IconName::RotateCcw)
                            .label(t("settings.store_sandbox.reset"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.reset_store(runner, cx);
                            })),
                    )
                });

            let switches = h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_4()
                .child(
                    Switch::new((runner_id, 2u32))
                        .small()
                        .checked(effective.no_network)
                        .label(t("settings.store_sandbox.no_network"))
                        .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                            this.toggle_flag(runner, StoreSandboxFlag::NoNetwork, *checked, cx);
                        })),
                )
                .child(
                    Switch::new((runner_id, 3u32))
                        .small()
                        .checked(effective.no_home)
                        .label(t("settings.store_sandbox.no_home"))
                        .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                            this.toggle_flag(runner, StoreSandboxFlag::NoHome, *checked, cx);
                        })),
                );

            v_flex()
                .w_full()
                .px_3()
                .py_2p5()
                .gap_2()
                .when(index > 0, |row| {
                    row.border_t(px(1.0)).border_color(hairline)
                })
                .child(store_header)
                .child(switches)
        });

        v_flex()
            .w_full()
            .gap_3()
            .child(header)
            .child(
                v_flex()
                    .w_full()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .children(rows),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::SandboxSettings;

    #[test]
    fn supported_runners_include_expected_storefronts_only() {
        for host in [HostPlatform::Linux, HostPlatform::Windows] {
            let runners = supported_sandbox_runners_for(host);
            assert!(runners.contains(&Runner::Gog));
            assert!(runners.contains(&Runner::Legendary));
            assert!(runners.contains(&Runner::Nile));
            assert!(runners.contains(&Runner::Zoom));
            assert!(runners.contains(&Runner::Itch));
            assert!(runners.contains(&Runner::Sideload));
            assert!(runners.contains(&Runner::Xbox));
            assert!(!runners.contains(&Runner::Steam));
            assert!(!runners.contains(&Runner::Emulation));
        }
        assert!(supported_sandbox_runners_for(HostPlatform::Mac).is_empty());

        let current = supported_sandbox_runners();
        assert_eq!(!current.is_empty(), cfg!(any(target_os = "linux", windows)));
    }

    #[test]
    fn toggle_and_reset_inherit_global_sandbox_defaults() {
        let mut app = AppSettings {
            game: irori_core::GameSettings {
                sandbox: SandboxSettings {
                    no_network: true,
                    no_home: false,
                },
                ..Default::default()
            },
            ..Default::default()
        };

        assert_eq!(
            app.store_sandbox_for(Runner::Gog),
            SandboxSettings {
                no_network: true,
                no_home: false,
            }
        );

        toggle_store_sandbox(&mut app, Runner::Gog, StoreSandboxFlag::NoHome, true);
        assert_eq!(
            app.store_sandbox.get(Runner::Gog.id()).copied(),
            Some(SandboxSettings {
                no_network: true,
                no_home: true,
            })
        );

        toggle_store_sandbox(&mut app, Runner::Gog, StoreSandboxFlag::NoNetwork, false);
        assert_eq!(
            app.store_sandbox.get(Runner::Gog.id()).copied(),
            Some(SandboxSettings {
                no_network: false,
                no_home: true,
            })
        );

        reset_store_sandbox(&mut app, Runner::Gog);
        assert!(!app.store_sandbox.contains_key(Runner::Gog.id()));
        assert_eq!(
            app.store_sandbox_for(Runner::Gog),
            SandboxSettings {
                no_network: true,
                no_home: false,
            }
        );
    }

    #[test]
    fn game_defaults_overlay_store_sandbox_and_preserve_false_override() {
        use crate::value::{effective_overrides, get_path, plan_game_write};
        use irori_core::GameId;
        use irori_core::settings::GameSettingsOverrides;

        let mut app = AppSettings::default();
        let store_sb = SandboxSettings {
            no_network: true,
            no_home: false,
        };
        app.store_sandbox.insert(Runner::Gog.id().into(), store_sb);

        let id = GameId::new(Runner::Gog, "witcher");
        let defaults = game_defaults_for(&app, id.runner);
        assert_eq!(defaults.sandbox, store_sb);

        let mut overrides = GameSettingsOverrides::default();
        let effective = overrides.apply(&defaults);
        assert!(effective.sandbox.no_network);
        assert!(effective_overrides(&defaults, &overrides).is_empty());

        // Toggling `noNetwork` off persists explicit `false` override against store default.
        let plan = plan_game_write(
            &defaults,
            &effective,
            "iroriSandbox.noNetwork",
            false.into(),
        )
        .expect("valid write")
        .expect("explicit false override");
        overrides.set("iroriSandbox", plan);
        let overridden = overrides.apply(&defaults);
        assert!(!overridden.sandbox.no_network);
        assert_eq!(
            effective_overrides(&defaults, &overrides),
            vec!["iroriSandbox"]
        );

        // Resetting `iroriSandbox.noNetwork` to store default (`defaults_json`) clears override.
        let defaults_json = serde_json::to_value(&defaults).expect("defaults json");
        let default_flag = get_path(&defaults_json, "iroriSandbox.noNetwork")
            .cloned()
            .expect("default flag");
        let reset_plan = plan_game_write(
            &defaults,
            &overridden,
            "iroriSandbox.noNetwork",
            default_flag,
        )
        .expect("valid reset");
        assert_eq!(reset_plan, None);
        overrides.reset("iroriSandbox");
        assert!(effective_overrides(&defaults, &overrides).is_empty());
        assert_eq!(overrides.apply(&defaults).sandbox, store_sb);
    }
}
