//! Shared UI actions for Irori's own updates, used by Settings > About, the
//! Updates page, shell notices, and the command palette.

use gpui_kit::{App, Task, Window};
use irori_services::{AppUpdateStatus, SelfInstall};

use crate::i18n::t;
use crate::toast::Toast;

/// Whether Irori can install `status.available` itself.
pub fn can_install(status: &AppUpdateStatus) -> bool {
    status.available.is_some()
        && status.kind.update_command().is_none()
        && !matches!(status.install, SelfInstall::Unavailable)
}

/// Whether Irori can launch the detected package manager's update command in a
/// system terminal window.
pub fn can_run_in_terminal(status: &AppUpdateStatus) -> bool {
    status.kind.update_command().is_some() && status.can_run_in_terminal
}

/// Download, check and stage the newer Irori; progress and outcome appear
/// through the app update model.
pub fn install_update(cx: &mut App) {
    let b = crate::backend(cx);
    crate::run(cx, async move { b.install_app_update().await }).detach();
}

/// Open a system terminal window running the package manager update command.
pub fn run_update_in_terminal(window: &mut Window, cx: &mut App) {
    let b = crate::backend(cx);
    let run = b.clone();
    let job = b.spawn_blocking(move || run.run_app_update_in_terminal());
    let task = crate::run(cx, async move { job.await? });
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    Toast::error(format!("{e:#}"))
                        .title(t("ui.app_update.terminal_failed"))
                        .push(window, cx);
                });
            }
        })
        .detach();
}

/// Start the helper that swaps in the staged update, then quit. Tracks the
/// in-flight restart on `models(cx).app_update.restarting` so every screen and
/// notification shares loading state and ignores concurrent clicks. Resolves
/// to `true` when the restart started and `false` if already restarting or if
/// starting failed (after resetting `restarting` and showing an error notice).
pub fn restart_into_update(window: &mut Window, cx: &mut App) -> Task<bool> {
    let model = crate::models(cx).app_update.clone();
    if model.read(cx).restarting {
        return Task::ready(false);
    }
    model.update(cx, |m, cx| {
        m.restarting = true;
        cx.notify();
    });
    let b = crate::backend(cx);
    let restart = b.clone();
    let job = b.spawn_blocking(move || restart.restart_into_app_update());
    let task = crate::run(cx, async move { job.await? });
    window.spawn(cx, async move |cx| match task.await {
        Ok(()) => {
            let _ = cx.update(|_, cx| cx.quit());
            true
        }
        Err(e) => {
            let _ = cx.update(|window, cx| {
                model.update(cx, |m, cx| {
                    m.restarting = false;
                    cx.notify();
                });
                Toast::error(format!("{e:#}"))
                    .title(t("ui.app_update.restart_failed"))
                    .push(window, cx);
            });
            false
        }
    })
}

#[cfg(test)]
#[path = "app_update_tests.rs"]
mod tests;
