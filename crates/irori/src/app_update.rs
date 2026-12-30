//! Notices about Irori's own versions: a newer release is out, a background
//! download finished or failed, a restart rolled back, or Irori was just
//! updated. Closing only hides the notice for this session. Only the explicit
//! skip action persists the chosen version.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _};
use gpui_kit::{App, ClipboardItem, Global, Window};
use irori_services::app_update::release_page;
use irori_services::{AppUpdateStatus, Release, SelfInstall};
use irori_ui::app_update::{
    can_install, can_run_in_terminal, install_update, restart_into_update, run_update_in_terminal,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models::models;
use irori_ui::toast::Toast;

use crate::shell::with_dismiss_action;

/// Which notices this session already showed. Stored as an app-wide GPUI
/// global rather than on `AppShell` so closing the window to the system tray
/// and reopening it never resets deduplication and repeats startup notices.
#[derive(Default)]
struct Announced {
    available: Option<String>,
    ready: Option<String>,
    failed: bool,
    rolled_back: Option<String>,
    updated: bool,
}

impl Global for Announced {}

#[derive(Debug, PartialEq, Eq)]
enum Announcement {
    Updated {
        version: String,
    },
    Available {
        release: Release,
        current: String,
        command: Option<&'static str>,
        can_run_in_terminal: bool,
        installable: bool,
    },
    Ready {
        version: String,
    },
    Failed {
        version: Option<String>,
        error: String,
    },
    RolledBack {
        version: String,
        current: String,
    },
}

const GITHUB_REPOSITORY_URL: &str = "https://github.com/irori-app/irori";

struct AvailableNote;
struct ReadyNote;
struct FailedNote;
struct RolledBackNote;
struct UpdatedNote;

impl Announced {
    /// Decide which lifecycle notices to show for `status`, updating session
    /// deduplication state. Pure so state transitions can be tested directly.
    fn next_events(&mut self, status: &AppUpdateStatus) -> Vec<Announcement> {
        let mut out = Vec::new();
        if status.updated && !self.updated {
            self.updated = true;
            out.push(Announcement::Updated {
                version: status.current.clone(),
            });
        }

        match &status.install {
            SelfInstall::Ready { version } => {
                self.failed = false;
                if self.ready.as_deref() != Some(version.as_str()) {
                    self.ready = Some(version.clone());
                    // Don't also announce "available" for a version already staged.
                    self.available = Some(version.clone());
                    out.push(Announcement::Ready {
                        version: version.clone(),
                    });
                }
            }
            SelfInstall::Failed { error } => {
                self.ready = None;
                if !self.failed {
                    self.failed = true;
                    out.push(Announcement::Failed {
                        version: status.available.as_ref().map(|r| r.version.clone()),
                        error: error.clone(),
                    });
                }
            }
            SelfInstall::RolledBack { version } => {
                self.ready = None;
                self.failed = false;
                if self.rolled_back.as_deref() != Some(version.as_str()) {
                    self.rolled_back = Some(version.clone());
                    // Don't pop a conflicting "available" notice for the version
                    // that just rolled back.
                    self.available = Some(version.clone());
                    out.push(Announcement::RolledBack {
                        version: version.clone(),
                        current: status.current.clone(),
                    });
                }
            }
            SelfInstall::Downloading { .. } => {
                // Leaving Failed/Ready resets them so a retried download
                // notifies again when it finishes or fails.
                self.failed = false;
                self.ready = None;
            }
            SelfInstall::Idle | SelfInstall::Unavailable => {
                self.failed = false;
                self.ready = None;
                if let Some(release) = status.available.as_ref().filter(|_| status.announce)
                    && self.available.as_deref() != Some(release.version.as_str())
                {
                    self.available = Some(release.version.clone());
                    out.push(Announcement::Available {
                        release: release.clone(),
                        current: status.current.clone(),
                        command: status.kind.update_command(),
                        can_run_in_terminal: can_run_in_terminal(status),
                        installable: can_install(status),
                    });
                }
            }
        }
        out
    }
}

fn show_updated(version: String, summary: Option<String>, window: &mut Window, cx: &mut App) {
    let url = release_page(&version);
    let show_star = !irori_ui::backend(cx).github_star_clicked();
    let mut toast = if show_star {
        Toast::success(t("shell.app_update.updated_star_prompt"))
            .title(t_args("shell.app_update.updated", &[("version", &version)]))
    } else {
        Toast::success(t_args("shell.app_update.updated", &[("version", &version)]))
    }
    .details(t("manage.downloads.details"), summary)
    .id::<UpdatedNote>()
    .autohide(false);
    if show_star {
        toast = toast.action(|_, _, cx| {
            Button::new("app-update-star")
                .small()
                .primary()
                .icon(IconName::Star)
                .label(t("shell.app_update.star_github"))
                .on_click(cx.listener(|note, _, window, cx| {
                    cx.stop_propagation();
                    cx.open_url(GITHUB_REPOSITORY_URL);
                    let b = irori_ui::backend(cx);
                    irori_ui::state::run_infallible(cx, async move {
                        b.mark_github_star_clicked();
                    })
                    .detach();
                    note.dismiss(window, cx);
                }))
        });
    }
    with_dismiss_action(
        toast,
        "app-update-notes",
        t("shell.app_update.release_notes"),
        false,
        move |_, cx| cx.open_url(&url),
    )
    .push(window, cx);
}

pub(crate) fn show(window: &mut Window, cx: &mut App) {
    let status = models(cx).app_update.read(cx).status.clone();
    let remove_available = matches!(
        status.install,
        SelfInstall::Downloading { .. }
            | SelfInstall::Ready { .. }
            | SelfInstall::Failed { .. }
            | SelfInstall::RolledBack { .. }
    );
    let remove_failed = matches!(
        status.install,
        SelfInstall::Downloading { .. }
            | SelfInstall::Ready { .. }
            | SelfInstall::RolledBack { .. }
    );
    let events = cx.default_global::<Announced>().next_events(&status);
    if remove_available {
        window.remove_notification::<AvailableNote>(cx);
    }
    if remove_failed {
        window.remove_notification::<FailedNote>(cx);
    }
    for event in events {
        match event {
            Announcement::Updated { version } => {
                show_updated(version, status.current_summary.clone(), window, cx);
            }
            Announcement::Available {
                release,
                current,
                command,
                can_run_in_terminal,
                installable,
            } => {
                let title = t_args(
                    "shell.app_update.available",
                    &[("version", &release.version)],
                );
                let message = match command {
                    Some(command) => t_args(
                        "shell.app_update.available_command",
                        &[("current", &current), ("command", command)],
                    ),
                    None => t_args(
                        "shell.app_update.available_message",
                        &[("current", &current)],
                    ),
                };
                let (url, version) = (release.url.clone(), release.version.clone());
                let notes_url = url.clone();
                let toast = Toast::info(message)
                    .title(title)
                    .details(t("manage.downloads.details"), release.summary.clone())
                    .id::<AvailableNote>()
                    .autohide(false)
                    .on_click(|_, _, cx| irori_ui::navigate(irori_ui::Route::Downloads, cx));
                let toast = with_dismiss_action(
                    toast,
                    "skip-version",
                    t("shell.app_update.skip_version"),
                    false,
                    move |_, cx| {
                        let (b, version) = (irori_ui::backend(cx), version.clone());
                        irori_ui::state::run_infallible(cx, async move {
                            b.dismiss_app_update(&version)
                        })
                        .detach();
                    },
                );
                let toast = if installable || command.is_some() {
                    toast.action(move |_, _, cx| {
                        let notes_url = notes_url.clone();
                        Button::new("available-notes")
                            .small()
                            .outline()
                            .label(t("shell.app_update.release_notes"))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.open_url(&notes_url);
                            }))
                    })
                } else {
                    toast
                };
                let label = match command {
                    Some(_) if can_run_in_terminal => t("shell.app_update.update_in_terminal"),
                    Some(_) => t("shell.app_update.copy_command"),
                    None if installable => t("shell.app_update.install"),
                    None => t("shell.app_update.download"),
                };
                with_dismiss_action(toast, "app-update-get", label, true, move |window, cx| {
                    match command {
                        Some(_) if can_run_in_terminal => {
                            run_update_in_terminal(window, cx);
                        }
                        Some(cmd) => {
                            cx.write_to_clipboard(ClipboardItem::new_string(cmd.into()));
                        }
                        None if installable => {
                            install_update(cx);
                            irori_ui::navigate(irori_ui::Route::Downloads, cx);
                        }
                        None => cx.open_url(&url),
                    }
                })
                .push(window, cx);
            }
            Announcement::Ready { version } => {
                Toast::success(t("shell.app_update.ready_message"))
                    .title(t_args(
                        "shell.app_update.ready_title",
                        &[("version", &version)],
                    ))
                    .id::<ReadyNote>()
                    .autohide(false)
                    .on_click(|_, _, cx| irori_ui::navigate(irori_ui::Route::Downloads, cx))
                    .action(|_, _, cx| {
                        let restarting = models(cx).app_update.read(cx).restarting;
                        Button::new("app-update-restart-note")
                            .small()
                            .primary()
                            .label(t("shell.app_update.restart"))
                            .loading(restarting)
                            .disabled(restarting)
                            .on_click(cx.listener(|_, _, window, cx| {
                                cx.stop_propagation();
                                restart_into_update(window, cx).detach();
                            }))
                    })
                    .push(window, cx);
            }
            Announcement::Failed { version, error } => {
                let title = match version {
                    Some(version) => t_args(
                        "shell.app_update.failed_title_version",
                        &[("version", &version)],
                    ),
                    None => t("shell.app_update.failed_title"),
                };
                let toast = Toast::error(title)
                    .details(t("manage.downloads.details"), Some(error.to_string()))
                    .id::<FailedNote>()
                    .autohide(false)
                    .on_click(|_, _, cx| irori_ui::navigate(irori_ui::Route::Downloads, cx));
                with_dismiss_action(
                    toast,
                    "app-update-retry-note",
                    t("shell.app_update.try_again"),
                    true,
                    |_, cx| install_update(cx),
                )
                .push(window, cx);
            }
            Announcement::RolledBack { version, current } => {
                let url = release_page(&version);
                let toast = Toast::warning(t_args(
                    "shell.app_update.rolled_back_message",
                    &[("version", &version), ("current", &current)],
                ))
                .title(t("shell.app_update.rolled_back_title"))
                .id::<RolledBackNote>()
                .autohide(false)
                .on_click(|_, _, cx| irori_ui::navigate(irori_ui::Route::Downloads, cx));
                with_dismiss_action(
                    toast,
                    "app-update-rollback-notes",
                    t("shell.app_update.release_notes"),
                    false,
                    move |_, cx| cx.open_url(&url),
                )
                .push(window, cx);
            }
        }
    }
}

#[cfg(test)]
#[path = "app_update_tests.rs"]
mod tests;
