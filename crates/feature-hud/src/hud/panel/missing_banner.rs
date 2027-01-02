//! Missing-MangoHud warning banner with a clickable copyable install command
//! and platform-appropriate 1-click install actions (silent Flatpak extension
//! install inside Flatpak; interactive system-terminal install on mutable
//! native Linux distros).

use std::future::Future;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_services::mangohud::install::{
    MangoHudInstallMethod, install_flatpak_extension, launch_native_terminal,
};
use irori_settings_schema::HudBackend;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use super::HudPanel;

/// Lifecycle state for the missing-MangoHud install action.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum MangoHudInstallState {
    #[default]
    Idle,
    InstallingFlatpak,
    FlatpakInstalledRestartRequired,
    TerminalLaunched,
    Rechecking,
    Failed(SharedString),
}

fn install_action_btn(
    id: &'static str,
    variant: CapsuleBtnVariant,
    icon: IconName,
    label: SharedString,
    busy: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        size: Size::XSmall,
        icon: Some(icon),
        label: Some(label),
        loading: busy,
        disabled: busy,
        on_click: Some(Box::new(on_click)),
        ..CapsuleBtn::new(id.into(), variant)
    }
}

impl HudPanel {
    pub(super) fn copy_mangohud_command(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(command));
        self.mangohud_copied = true;
        window.push_notification(
            Notification::success(t("settings.hud.missing.command_copied")),
            cx,
        );
        cx.notify();
        self.mangohud_copy_reset = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                this.mangohud_copied = false;
                this.mangohud_copy_reset = None;
                cx.notify();
            });
        }));
    }

    fn spawn_install_action(
        &mut self,
        fut: impl Future<Output = anyhow::Result<()>> + Send + 'static,
        on_ok_state: MangoHudInstallState,
        ok_notice: Notification,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = irori_ui::run(cx, fut);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        this.mangohud_install_state = on_ok_state;
                        window.push_notification(ok_notice, cx);
                    }
                    Err(err) => {
                        this.mangohud_install_state =
                            MangoHudInstallState::Failed(SharedString::from(format!("{err:#}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_flatpak_mangohud_install(
        &mut self,
        branch: String,
        prefer_user: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mangohud_install_state == MangoHudInstallState::InstallingFlatpak {
            return;
        }
        self.mangohud_install_state = MangoHudInstallState::InstallingFlatpak;
        cx.notify();
        self.spawn_install_action(
            async move { install_flatpak_extension(&branch, prefer_user).await },
            MangoHudInstallState::FlatpakInstalledRestartRequired,
            Notification::success(t("settings.hud.missing.installed_restart_title")),
            window,
            cx,
        );
    }

    pub(super) fn launch_mangohud_terminal_install(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_install_action(
            async move {
                irori_core::task::spawn_blocking(move || launch_native_terminal(&command))
                    .await
                    .map_err(|err| anyhow::anyhow!("MangoHud terminal task failed: {err}"))?
            },
            MangoHudInstallState::TerminalLaunched,
            Notification::info(t("settings.hud.missing.terminal_launched")),
            window,
            cx,
        );
    }

    pub(super) fn recheck_mangohud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mangohud_install_state == MangoHudInstallState::Rechecking {
            return;
        }
        self.mangohud_install_state = MangoHudInstallState::Rechecking;
        cx.notify();

        let found_msg = t("settings.hud.missing.recheck_found");
        let not_found_msg = t("settings.hud.missing.recheck_not_found");
        let task = irori_ui::state::run_infallible(cx, async {
            irori_core::task::spawn_blocking(
                irori_runtime::hud::hardware_linux::refresh_mangohud_availability,
            )
            .await
            .unwrap_or_else(|_| irori_runtime::hud::hardware_linux::refresh_mangohud_availability())
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some((has_vulkan_layer, mangohud_bin_path)) = task.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.env.has_vulkan_layer = has_vulkan_layer;
                    this.env.mangohud_bin_path = mangohud_bin_path;
                    if this.env.has_vulkan_layer || this.env.mangohud_bin_path.is_some() {
                        this.mangohud_install_state = MangoHudInstallState::Idle;
                        this.sync_preview_and_display(cx);
                        window.push_notification(Notification::success(found_msg), cx);
                    } else {
                        this.mangohud_install_state = MangoHudInstallState::TerminalLaunched;
                        window.push_notification(Notification::info(not_found_msg), cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn render_missing_command_bar(
        &self,
        plan: &irori_services::mangohud::install::MangoHudInstallPlan,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let c = UiColors::of(cx);
        let (radius, mono_font) = {
            let th = cx.theme();
            (th.radius, th.mono_font_family.clone())
        };
        let (copy_icon, copy_label) = if self.mangohud_copied {
            (IconName::Check, t("settings.common.copied"))
        } else {
            (IconName::Copy, t("settings.hud.missing.copy_command"))
        };
        let has_primary = match &plan.method {
            MangoHudInstallMethod::FlatpakExtension { .. } => true,
            MangoHudInstallMethod::NativeTerminal { has_terminal, .. } => *has_terminal,
        };
        let cmd_btn = plan.command.clone();
        let copy_btn = CapsuleBtn {
            size: Size::XSmall,
            icon: Some(copy_icon),
            compact: has_primary,
            label: (!has_primary).then(|| copy_label.clone()),
            tooltip: has_primary.then(|| copy_label.clone()),
            on_click: Some(Box::new(cx.listener(move |this, _, w, cx| {
                this.copy_mangohud_command(cmd_btn.clone(), w, cx);
            }))),
            ..CapsuleBtn::new(
                "hud-mangohud-copy-btn".into(),
                if has_primary {
                    CapsuleBtnVariant::Ghost
                } else {
                    CapsuleBtnVariant::Primary
                },
            )
        };
        let cmd_text = plan.command.clone();
        let cmd_label = div()
            .id("hud-mangohud-command-text")
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .truncate()
            .font_family(mono_font)
            .text_xs()
            .text_color(c.fg)
            .tooltip(move |w, cx| Tooltip::new(copy_label.clone()).build(w, cx))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.copy_mangohud_command(cmd_text.clone(), w, cx);
            }))
            .child(SharedString::from(plan.command.clone()));
        let bar = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .pl_3()
            .pr_1p5()
            .py_1p5()
            .rounded(radius)
            .bg(c.bg)
            .border_1()
            .border_color(c.hairline)
            .child(cmd_label)
            .child(copy_btn);

        match &plan.method {
            MangoHudInstallMethod::FlatpakExtension {
                branch,
                prefer_user,
            } => {
                let busy = self.mangohud_install_state == MangoHudInstallState::InstallingFlatpak;
                let (branch, prefer_user) = (branch.clone(), *prefer_user);
                let label = t(if busy {
                    "settings.hud.missing.installing"
                } else {
                    "settings.hud.missing.install_flatpak"
                });
                bar.child(install_action_btn(
                    "hud-mangohud-install-flatpak",
                    CapsuleBtnVariant::Primary,
                    IconName::Download,
                    label,
                    busy,
                    cx.listener(move |this, _, w, cx| {
                        this.start_flatpak_mangohud_install(branch.clone(), prefer_user, w, cx);
                    }),
                ))
            }
            MangoHudInstallMethod::NativeTerminal {
                has_terminal: true, ..
            } => {
                let show_recheck = matches!(
                    self.mangohud_install_state,
                    MangoHudInstallState::TerminalLaunched | MangoHudInstallState::Rechecking
                );
                let busy = self.mangohud_install_state == MangoHudInstallState::Rechecking;
                let cmd = plan.command.clone();
                bar.child(install_action_btn(
                    "hud-mangohud-install-terminal",
                    CapsuleBtnVariant::Primary,
                    IconName::Terminal,
                    t("settings.hud.missing.install_terminal"),
                    false,
                    cx.listener(move |this, _, w, cx| {
                        this.launch_mangohud_terminal_install(cmd.clone(), w, cx);
                    }),
                ))
                .when(show_recheck, |b| {
                    b.child(install_action_btn(
                        "hud-mangohud-recheck",
                        CapsuleBtnVariant::Outline,
                        IconName::RefreshCw,
                        t("settings.hud.missing.recheck"),
                        busy,
                        cx.listener(|this, _, w, cx| this.recheck_mangohud(w, cx)),
                    ))
                })
            }
            MangoHudInstallMethod::NativeTerminal {
                has_terminal: false,
                ..
            } => bar,
        }
    }

    pub(super) fn render_missing_mangohud(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.backend != HudBackend::MangoHud
            || !self.env_loaded
            || self.env.has_vulkan_layer
            || self.env.mangohud_bin_path.is_some()
        {
            return None;
        }
        let alert_wrap = |a: Alert| Some(div().pb_2().child(a).into_any_element());
        if self.mangohud_install_state == MangoHudInstallState::FlatpakInstalledRestartRequired {
            return alert_wrap(
                Alert::success(
                    "hud-mangohud-installed",
                    t("settings.hud.missing.installed_restart_description"),
                )
                .title(t("settings.hud.missing.installed_restart_title")),
            );
        }
        let Some(plan) = self.mangohud_install_plan.as_ref() else {
            return alert_wrap(
                Alert::warning(
                    "hud-missing-mangohud",
                    t("settings.hud.missing.description"),
                )
                .title(t("settings.hud.missing.title")),
            );
        };

        let c = UiColors::of(cx);
        let error_line = match &self.mangohud_install_state {
            MangoHudInstallState::Failed(err) => Some(err.clone()),
            _ => None,
        };
        let copy_col = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(c.warn_fg)
                    .child(t("settings.hud.missing.title")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(c.warn_fg)
                    .child(t("settings.hud.missing.description")),
            );
        let header = h_flex()
            .w_full()
            .items_start()
            .gap_2p5()
            .child(
                div().pt_0p5().flex_shrink_0().child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .text_color(c.warn_fg),
                ),
            )
            .child(copy_col);
        let card = v_flex()
            .id("hud-missing-mangohud")
            .w_full()
            .gap_2p5()
            .px_4()
            .py_3()
            .rounded(cx.theme().radius)
            .bg(c.warning.opacity(0.08))
            .border_1()
            .border_color(c.warning.opacity(0.4))
            .child(header)
            .child(self.render_missing_command_bar(plan, cx))
            .when_some(error_line, |card, err| {
                card.child(div().text_xs().text_color(c.danger).child(err))
            });
        Some(div().pb_2().child(card).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
    use irori_core::Paths;
    use irori_services::Backend;
    use irori_services::app_update::SystemPackageManager;
    use irori_services::mangohud::install::{MangoHudInstallMethod, MangoHudInstallPlan};
    use irori_settings_schema::HudBackend;

    use super::MangoHudInstallState;
    use irori_ui::hooks::HudPanelScope;

    use crate::hud::panel::HudPanel;

    fn test_backend() -> Backend {
        static ROOT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
        ROOT.get_or_init(|| {
            let root = tempfile::tempdir().expect("temp dir").keep();
            Paths::init(Paths::under(&root));
            root
        });
        Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
    }

    #[gpui_kit::test]
    fn missing_mangohud_banner_renders_flatpak_native_and_copy_states(cx: &mut TestAppContext) {
        let _guard = crate::lock_test_settings();
        cx.executor().allow_parking();
        let backend = test_backend();
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend, cx);
            crate::init(cx);
        });
        let (handle, panel) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    HudPanel::new(
                        HudPanelScope::Global,
                        Some(HudBackend::MangoHud),
                        window,
                        cx,
                    )
                })
            })
            .expect("open hud window")
        });
        cx.run_until_parked();

        cx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.env_loaded = true;
                p.env.has_vulkan_layer = false;
                p.env.mangohud_bin_path = None;

                // Plain warning fallback when no install plan is detected.
                p.mangohud_install_plan = None;
                p.mangohud_install_state = MangoHudInstallState::Idle;
                assert!(p.render_missing_mangohud(cx).is_some());

                // Flatpak plan: idle, installing, failed, and installed-restart states.
                let flatpak_cmd =
                    "flatpak install flathub org.freedesktop.Platform.VulkanLayer.MangoHud//25.08";
                p.mangohud_install_plan = Some(MangoHudInstallPlan {
                    command: flatpak_cmd.into(),
                    method: MangoHudInstallMethod::FlatpakExtension {
                        branch: "25.08".into(),
                        prefer_user: true,
                    },
                });
                p.copy_mangohud_command(flatpak_cmd.into(), window, cx);
                assert!(p.mangohud_copied);
                assert_eq!(
                    cx.read_from_clipboard().and_then(|c| c.text()),
                    Some(flatpak_cmd.to_string())
                );
            });
            window.refresh();
            let _ = window.draw(cx);

            panel.update(cx, |p, _| {
                p.mangohud_install_state = MangoHudInstallState::InstallingFlatpak;
            });
            window.refresh();
            let _ = window.draw(cx);

            panel.update(cx, |p, _| {
                p.mangohud_install_state =
                    MangoHudInstallState::Failed("Remote \"flathub\" not found".into());
            });
            window.refresh();
            let _ = window.draw(cx);

            panel.update(cx, |p, _| {
                p.mangohud_install_state = MangoHudInstallState::FlatpakInstalledRestartRequired;
            });
            window.refresh();
            let _ = window.draw(cx);

            // Native terminal plan with and without terminal, plus TerminalLaunched.
            panel.update(cx, |p, _| {
                p.mangohud_install_plan = Some(MangoHudInstallPlan {
                    command: "sudo pacman -S --needed mangohud lib32-mangohud".into(),
                    method: MangoHudInstallMethod::NativeTerminal {
                        package_manager: SystemPackageManager::Pacman,
                        has_terminal: true,
                    },
                });
                p.mangohud_install_state = MangoHudInstallState::TerminalLaunched;
            });
            window.refresh();
            let _ = window.draw(cx);

            panel.update(cx, |p, _| {
                p.mangohud_install_plan = Some(MangoHudInstallPlan {
                    command: "sudo apt install mangohud".into(),
                    method: MangoHudInstallMethod::NativeTerminal {
                        package_manager: SystemPackageManager::Apt,
                        has_terminal: false,
                    },
                });
                p.mangohud_install_state = MangoHudInstallState::Idle;
            });
            window.refresh();
            let _ = window.draw(cx);

            // Banner disappears once MangoHud is detected.
            panel.update(cx, |p, cx| {
                p.env.has_vulkan_layer = true;
                assert!(p.render_missing_mangohud(cx).is_none());
            });
        })
        .unwrap();
    }
}
