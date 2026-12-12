//! Missing-MangoHud warning banner with a clickable copyable install command
//! and platform-appropriate 1-click install actions (silent Flatpak extension
//! install inside Flatpak; interactive system-terminal install on mutable
//! native Linux distros).

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_core::HudBackend;
use irori_services::mangohud::install::{
    MangoHudInstallMethod, install_flatpak_extension, launch_native_terminal,
};
use irori_ui::surface::hairline_color;

use crate::widgets::CAPSULE_RADIUS;

use super::HudPanel;

/// Lifecycle state for the missing-MangoHud install action.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum MangoHudInstallState {
    #[default]
    Idle,
    /// Silent Flatpak VulkanLayer extension installation in progress.
    InstallingFlatpak,
    /// Flatpak extension installed; restarting Irori mounts it in the sandbox.
    FlatpakInstalledRestartRequired,
    /// Interactive terminal opened for native package-manager installation.
    TerminalLaunched,
    /// Re-probing MangoHud on disk after native installation.
    Rechecking,
    /// Last install or terminal launch attempt failed.
    Failed(SharedString),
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
            Notification::success(self.labels.missing_command_copied.clone()),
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

    pub(super) fn start_flatpak_mangohud_install(
        &mut self,
        branch: String,
        prefer_user: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.mangohud_install_state,
            MangoHudInstallState::InstallingFlatpak
        ) {
            return;
        }
        self.mangohud_install_state = MangoHudInstallState::InstallingFlatpak;
        cx.notify();

        let installed_msg = self.labels.missing_installed_restart_title.clone();
        let task = irori_ui::run(cx, async move {
            install_flatpak_extension(&branch, prefer_user).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        this.mangohud_install_state =
                            MangoHudInstallState::FlatpakInstalledRestartRequired;
                        window.push_notification(Notification::success(installed_msg), cx);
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

    pub(super) fn launch_mangohud_terminal_install(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let launched_msg = self.labels.missing_terminal_launched.clone();
        let task = irori_ui::run(cx, async move {
            irori_core::task::spawn_blocking(move || launch_native_terminal(&command))
                .await
                .map_err(|err| anyhow::anyhow!("MangoHud terminal task failed: {err}"))?
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        this.mangohud_install_state = MangoHudInstallState::TerminalLaunched;
                        window.push_notification(Notification::info(launched_msg), cx);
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

    pub(super) fn recheck_mangohud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.mangohud_install_state,
            MangoHudInstallState::Rechecking
        ) {
            return;
        }
        self.mangohud_install_state = MangoHudInstallState::Rechecking;
        cx.notify();

        let found_msg = self.labels.missing_recheck_found.clone();
        let not_found_msg = self.labels.missing_recheck_not_found.clone();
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
                    let detected =
                        this.env.has_vulkan_layer || this.env.mangohud_bin_path.is_some();
                    if detected {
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

    pub(super) fn render_missing_mangohud(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.backend != HudBackend::MangoHud || !self.env_loaded {
            return None;
        }
        let missing = !self.env.has_vulkan_layer && self.env.mangohud_bin_path.is_none();
        if !missing {
            return None;
        }

        if matches!(
            self.mangohud_install_state,
            MangoHudInstallState::FlatpakInstalledRestartRequired
        ) {
            return Some(
                div()
                    .pb_2()
                    .child(
                        Alert::success(
                            "hud-mangohud-installed",
                            self.labels.missing_installed_restart_description.clone(),
                        )
                        .title(self.labels.missing_installed_restart_title.clone()),
                    )
                    .into_any_element(),
            );
        }

        let Some(plan) = self.mangohud_install_plan.as_ref() else {
            return Some(
                div()
                    .pb_2()
                    .child(
                        Alert::warning(
                            "hud-missing-mangohud",
                            self.labels.missing_description.clone(),
                        )
                        .title(self.labels.missing_title.clone()),
                    )
                    .into_any_element(),
            );
        };

        let (radius, bg, fg, warning, danger, mono_font) = {
            let th = cx.theme();
            (
                th.radius,
                th.background,
                th.foreground,
                th.warning,
                th.danger,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let warning_fg =
            irori_ui::style::legible(warning, &[bg], irori_ui::style::TEXT_CONTRAST, cx);

        let command_text = SharedString::from(plan.command.clone());
        let command_for_text = plan.command.clone();
        let command_for_btn = plan.command.clone();
        let (copy_icon, copy_label) = if self.mangohud_copied {
            (IconName::Check, self.labels.missing_copied.clone())
        } else {
            (IconName::Copy, self.labels.missing_copy_command.clone())
        };
        let copy_tip = copy_label.clone();
        let text_tip = copy_label.clone();

        let has_primary_action = match &plan.method {
            MangoHudInstallMethod::FlatpakExtension { .. } => true,
            MangoHudInstallMethod::NativeTerminal { has_terminal, .. } => *has_terminal,
        };

        let copy_btn = Button::new("hud-mangohud-copy-btn")
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(copy_icon);
        let copy_btn = if has_primary_action {
            copy_btn.ghost().compact().tooltip(copy_tip)
        } else {
            copy_btn.primary().label(copy_label)
        }
        .on_click(cx.listener(move |this, _, window, cx| {
            this.copy_mangohud_command(command_for_btn.clone(), window, cx);
        }));

        let mut command_bar = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .pl_3()
            .pr_1p5()
            .py_1p5()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(border)
            .child(
                div()
                    .id("hud-mangohud-command-text")
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .truncate()
                    .font_family(mono_font)
                    .text_xs()
                    .text_color(fg)
                    .tooltip(move |window, cx| Tooltip::new(text_tip.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.copy_mangohud_command(command_for_text.clone(), window, cx);
                    }))
                    .child(command_text),
            )
            .child(copy_btn);

        match &plan.method {
            MangoHudInstallMethod::FlatpakExtension {
                branch,
                prefer_user,
            } => {
                let installing = matches!(
                    self.mangohud_install_state,
                    MangoHudInstallState::InstallingFlatpak
                );
                let branch = branch.clone();
                let prefer_user = *prefer_user;
                let btn_label = if installing {
                    self.labels.missing_installing.clone()
                } else {
                    self.labels.missing_install_flatpak.clone()
                };
                command_bar = command_bar.child(
                    Button::new("hud-mangohud-install-flatpak")
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .primary()
                        .icon(IconName::Download)
                        .loading(installing)
                        .disabled(installing)
                        .label(btn_label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_flatpak_mangohud_install(
                                branch.clone(),
                                prefer_user,
                                window,
                                cx,
                            );
                        })),
                );
            }
            MangoHudInstallMethod::NativeTerminal {
                has_terminal: true, ..
            } => {
                let show_recheck = matches!(
                    self.mangohud_install_state,
                    MangoHudInstallState::TerminalLaunched | MangoHudInstallState::Rechecking
                );
                let rechecking = matches!(
                    self.mangohud_install_state,
                    MangoHudInstallState::Rechecking
                );
                let cmd = plan.command.clone();
                command_bar = command_bar
                    .child(
                        Button::new("hud-mangohud-install-terminal")
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .primary()
                            .icon(IconName::Terminal)
                            .label(self.labels.missing_install_terminal.clone())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.launch_mangohud_terminal_install(cmd.clone(), window, cx);
                            })),
                    )
                    .when(show_recheck, |bar| {
                        bar.child(
                            Button::new("hud-mangohud-recheck")
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .outline()
                                .icon(IconName::RefreshCw)
                                .loading(rechecking)
                                .disabled(rechecking)
                                .label(self.labels.missing_recheck.clone())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.recheck_mangohud(window, cx);
                                })),
                        )
                    });
            }
            MangoHudInstallMethod::NativeTerminal {
                has_terminal: false,
                ..
            } => {}
        }

        let error_line = match &self.mangohud_install_state {
            MangoHudInstallState::Failed(err) => Some(err.clone()),
            _ => None,
        };

        Some(
            div()
                .pb_2()
                .child(
                    v_flex()
                        .id("hud-missing-mangohud")
                        .w_full()
                        .gap_2p5()
                        .px_4()
                        .py_3()
                        .rounded(radius)
                        .bg(warning.opacity(0.08))
                        .border_1()
                        .border_color(warning.opacity(0.4))
                        .child(
                            h_flex()
                                .w_full()
                                .items_start()
                                .gap_2p5()
                                .child(
                                    div().pt_0p5().flex_shrink_0().child(
                                        Icon::new(IconName::TriangleAlert)
                                            .small()
                                            .text_color(warning_fg),
                                    ),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_semibold()
                                                .text_color(warning_fg)
                                                .child(self.labels.missing_title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(warning_fg)
                                                .child(self.labels.missing_description.clone()),
                                        ),
                                ),
                        )
                        .child(command_bar)
                        .when_some(error_line, |card, err| {
                            card.child(div().text_xs().text_color(danger).child(err))
                        }),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
    use irori_core::{HudBackend, Paths};
    use irori_services::Backend;
    use irori_services::app_update::SystemPackageManager;
    use irori_services::mangohud::install::{MangoHudInstallMethod, MangoHudInstallPlan};

    use super::MangoHudInstallState;
    use crate::hud::panel::{HudPanel, HudPanelScope};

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
