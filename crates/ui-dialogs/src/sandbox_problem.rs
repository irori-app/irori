//! A game set to run in a sandbox whose sandbox can't start: on Linux
//! bubblewrap is missing, Irori runs as a Flatpak, or the system refuses
//! namespaces; on Windows the `irori-sandbox` restricted account is not
//! provisioned yet or its stored credentials are missing.
//! Irori never plays a game without the sandbox instead; the dialog explains
//! why and, on Windows, offers a 1-click "Set up Windows sandbox" action that
//! provisions the account once and launches the game automatically on success.
//! Every place that starts a game reaches this through
//! [`crate::save_conflict::resolve_launch_error`].

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};
use gpui_kit::{
    App, Global, InteractiveElement as _, ParentElement as _, Styled as _, Window, div,
};
use irori_core::{GameId, SandboxProblem, SandboxUnavailable};
use irori_services::LaunchParams;
use irori_settings_schema::SandboxSettings;

use irori_ui::i18n::{t, t_args};
use irori_ui::nav::{Route, navigate};
use irori_ui::state::{backend, run};

/// The commands that install bubblewrap on the common distributions, shown
/// as written.
const INSTALL_COMMANDS: [&str; 4] = [
    "sudo apt install bubblewrap",
    "sudo dnf install bubblewrap",
    "sudo pacman -S bubblewrap",
    "sudo zypper install bubblewrap",
];

/// Guards against starting a second Windows sandbox UAC setup while one is in flight.
#[derive(Default)]
struct SettingUp(bool);

impl Global for SettingUp {}

/// Handle a sandbox that couldn't start in `error`. Returns whether it did.
pub(crate) fn resolve(
    id: &GameId,
    params: &LaunchParams,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(problem) = SandboxUnavailable::of(error).map(|e| e.problem.clone()) else {
        return false;
    };
    let can_setup_windows = matches!(
        problem,
        SandboxProblem::NotProvisioned | SandboxProblem::CredentialsMissing
    );
    let is_external_launcher = matches!(problem, SandboxProblem::ExternalLauncher { .. });
    if can_setup_windows && cx.default_global::<SettingUp>().0 {
        notify_setting_up(window, cx);
        return true;
    }
    let title = irori_ui::state::try_backend(cx)
        .and_then(|b| b.game(id))
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());

    let (id, params) = (id.clone(), params.clone());
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        let muted = cx.theme().muted_foreground;
        let (heading, body, detail) = match &problem {
            SandboxProblem::Missing => (
                t("ui.sandbox.title"),
                t_args("ui.sandbox.missing", &[("title", &title)]),
                None,
            ),
            SandboxProblem::Flatpak => (
                t("ui.sandbox.title"),
                t_args("ui.sandbox.flatpak", &[("title", &title)]),
                None,
            ),
            SandboxProblem::Refused { detail } => (
                t("ui.sandbox.title"),
                t_args("ui.sandbox.refused", &[("title", &title)]),
                Some(t_args("ui.sandbox.detail", &[("detail", detail)])),
            ),
            SandboxProblem::NotProvisioned => (
                t("ui.sandbox.windows_setup_title"),
                t_args("ui.sandbox.windows_not_provisioned", &[("title", &title)]),
                Some(t("ui.sandbox.windows_uac_note")),
            ),
            SandboxProblem::CredentialsMissing => (
                t("ui.sandbox.windows_setup_title"),
                t_args(
                    "ui.sandbox.windows_credentials_missing",
                    &[("title", &title)],
                ),
                Some(t("ui.sandbox.windows_uac_note")),
            ),
            SandboxProblem::ProvisionFailed { detail } => (
                t("ui.sandbox.title"),
                t_args("ui.sandbox.windows_provision_failed", &[("title", &title)]),
                Some(t_args("ui.sandbox.windows_detail", &[("detail", detail)])),
            ),
            SandboxProblem::ExternalLauncher { detail } => (
                t("ui.sandbox.external_launcher_title"),
                t_args("ui.sandbox.external_launcher", &[("title", &title)]),
                Some(t_args("ui.sandbox.windows_detail", &[("detail", detail)])),
            ),
            SandboxProblem::Unsupported => {
                (t("ui.sandbox.title"), t("ui.sandbox.unsupported"), None)
            }
        };
        let commands = matches!(problem, SandboxProblem::Missing).then(|| {
            v_flex()
                .gap_1()
                .p_3()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .font_family(cx.theme().mono_font_family.clone())
                .text_xs()
                .children(INSTALL_COMMANDS.map(|c| div().child(c)))
        });
        let settings_id = id.clone();
        let setup_id = id.clone();
        let setup_params = params.clone();
        let unsandboxed_id = id.clone();
        let unsandboxed_params = LaunchParams {
            sandbox: Some(SandboxSettings::default()),
            ..params.clone()
        };
        let unsandboxed_title = title.clone();
        let mut footer = DialogFooter::new().child(
            Button::new("sandbox-problem-close")
                .ghost()
                .label(t("ui.sandbox.close"))
                .on_click(|_, window, cx| window.close_dialog(cx)),
        );
        if is_external_launcher {
            footer = footer
                .child(
                    Button::new("sandbox-problem-settings")
                        .debug_selector(|| "sandbox-problem-settings".into())
                        .outline()
                        .label(t("ui.sandbox.settings"))
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            navigate(
                                Route::GameSettings(settings_id.clone(), "launch".into()),
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new("sandbox-problem-run-unsandboxed")
                        .debug_selector(|| "sandbox-problem-run-unsandboxed".into())
                        .primary()
                        .label(t("ui.sandbox.run_without_sandbox"))
                        .on_click(move |_, window, cx| {
                            let id = unsandboxed_id.clone();
                            let params = unsandboxed_params.clone();
                            let title = unsandboxed_title.clone();
                            let handle = window.window_handle();
                            window.close_dialog(cx);
                            cx.defer(move |cx| {
                                let _ = handle.update(cx, |_, window, cx| {
                                    crate::save_conflict::play_again(
                                        id, params, &title, window, cx,
                                    );
                                });
                            });
                        }),
                );
        } else if can_setup_windows {
            footer = footer
                .child(
                    Button::new("sandbox-problem-settings")
                        .outline()
                        .label(t("ui.sandbox.settings"))
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            navigate(
                                Route::GameSettings(settings_id.clone(), "launch".into()),
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new("sandbox-problem-setup")
                        .debug_selector(|| "sandbox-problem-setup".into())
                        .primary()
                        .label(t("ui.sandbox.setup_action"))
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            setup_windows_then_play(
                                setup_id.clone(),
                                setup_params.clone(),
                                window,
                                cx,
                            );
                        }),
                );
        } else {
            footer = footer.child(
                Button::new("sandbox-problem-settings")
                    .debug_selector(|| "sandbox-problem-settings".into())
                    .primary()
                    .label(t("ui.sandbox.settings"))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        navigate(
                            Route::GameSettings(settings_id.clone(), "launch".into()),
                            cx,
                        );
                    }),
            );
        }
        let detail_view = detail.map(|d| {
            if is_external_launcher {
                div()
                    .p_3()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().muted)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_xs()
                    .child(d)
            } else {
                div().text_xs().text_color(muted).child(d)
            }
        });
        dialog
            .title(heading)
            .w(irori_ui::components::clamped_modal_width(32., window))
            .child(
                v_flex()
                    .gap_3()
                    .child(div().text_sm().child(body))
                    .children(commands)
                    .children(detail_view)
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("ui.sandbox.not_run")),
                    ),
            )
            .footer(footer)
    });
    true
}

fn notify_setting_up(window: &mut Window, cx: &mut App) {
    window.push_notification(
        Notification::info(t("ui.sandbox.setting_up_detail")).title(t("ui.sandbox.setting_up")),
        cx,
    );
}

/// Provision the Windows sandbox once via UAC, then immediately start the game.
fn setup_windows_then_play(id: GameId, params: LaunchParams, window: &mut Window, cx: &mut App) {
    cx.default_global::<SettingUp>().0 = true;
    notify_setting_up(window, cx);
    let b = backend(cx);
    let title = b
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let task = run(cx, async move { b.hw.setup_windows_sandbox().await });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| {
                cx.default_global::<SettingUp>().0 = false;
                match result {
                    Ok(()) => crate::save_conflict::play_again(id, params, &title, window, cx),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("ui.sandbox.setup_failed")),
                        cx,
                    ),
                }
            });
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, VisualTestContext, WindowOptions};
    use irori_core::Runner;

    #[gpui_kit::test]
    fn external_launcher_dialog_offers_settings_and_unsandboxed_launch(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
            irori_ui::theme::install(cx);
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| gpui_kit::Empty)
            })
            .expect("open test window")
        });
        let id = GameId::new(Runner::Sideload, "starfield-shortcut");
        let err = anyhow::Error::from(SandboxUnavailable {
            problem: SandboxProblem::ExternalLauncher {
                detail: "C:\\Games\\Starfield.lnk".into(),
            },
        });
        let handled = cx
            .update_window(handle, |_, window, cx| {
                resolve(&id, &LaunchParams::default(), &err, window, cx)
            })
            .expect("window open");
        assert!(handled);
        cx.run_until_parked();

        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(vcx.debug_bounds("sandbox-problem-settings").is_some());
        assert!(
            vcx.debug_bounds("sandbox-problem-run-unsandboxed")
                .is_some()
        );
        assert!(vcx.debug_bounds("sandbox-problem-setup").is_none());
    }

    #[gpui_kit::test]
    fn provision_failed_dialog_omits_setup_button(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
            irori_ui::theme::install(cx);
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| gpui_kit::Empty)
            })
            .expect("open test window")
        });
        let id = GameId::new(Runner::Gog, "tomb-raider");
        let err = anyhow::Error::from(SandboxUnavailable {
            problem: SandboxProblem::ProvisionFailed {
                detail: "Windows Firewall refused to update the sandbox rule".into(),
            },
        });
        let handled = cx
            .update_window(handle, |_, window, cx| {
                resolve(&id, &LaunchParams::default(), &err, window, cx)
            })
            .expect("window open");
        assert!(handled);
        cx.run_until_parked();

        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(vcx.debug_bounds("sandbox-problem-settings").is_some());
        assert!(vcx.debug_bounds("sandbox-problem-setup").is_none());
    }
}
