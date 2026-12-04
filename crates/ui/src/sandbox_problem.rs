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
use gpui_kit::{App, Global, ParentElement as _, Styled as _, Window, div};
use irori_core::{GameId, SandboxProblem, SandboxUnavailable};
use irori_services::LaunchParams;

use crate::i18n::{t, t_args};
use crate::nav::{Route, navigate};
use crate::state::{backend, run};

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
        SandboxProblem::NotProvisioned
            | SandboxProblem::CredentialsMissing
            | SandboxProblem::ProvisionFailed { .. }
    );
    if can_setup_windows && cx.default_global::<SettingUp>().0 {
        notify_setting_up(window, cx);
        return true;
    }
    let title = backend(cx)
        .game(id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let width = window.rem_size() * 32.;
    let (id, params) = (id.clone(), params.clone());
    window.open_dialog(cx, move |dialog, _, cx| {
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
        let mut footer = DialogFooter::new().child(
            Button::new("sandbox-problem-close")
                .ghost()
                .label(t("ui.sandbox.close"))
                .on_click(|_, window, cx| window.close_dialog(cx)),
        );
        if can_setup_windows {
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
        dialog
            .title(heading)
            .w(width)
            .child(
                v_flex()
                    .gap_3()
                    .child(div().text_sm().child(body))
                    .children(commands)
                    .children(detail.map(|d| div().text_xs().text_color(muted).child(d)))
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
    let task = run(cx, async move { b.setup_windows_sandbox().await });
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
