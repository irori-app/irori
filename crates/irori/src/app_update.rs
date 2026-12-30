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
    let mut toast = Toast::success(t_args("shell.app_update.updated", &[("version", &version)]))
        .details(t("manage.downloads.details"), summary)
        .id::<UpdatedNote>()
        .autohide(false);
    if show_star {
        toast = toast.dismiss_action(
            "app-update-star",
            |b| {
                b.ghost()
                    .tooltip(t("shell.app_update.updated_star_prompt"))
                    .icon(IconName::Star)
                    .label(t("shell.app_update.star_github"))
            },
            |_, cx| {
                cx.open_url(GITHUB_REPOSITORY_URL);
                let b = irori_ui::backend(cx);
                irori_ui::state::run_infallible(cx, async move {
                    b.mark_github_star_clicked();
                })
                .detach();
            },
        );
    }
    toast
        .dismiss_action(
            "app-update-notes",
            |b| {
                b.primary()
                    .icon(IconName::ExternalLink)
                    .label(t("shell.app_update.release_notes"))
            },
            move |_, cx| cx.open_url(&url),
        )
        .push(window, cx);
}

pub(crate) fn show(window: &mut Window, cx: &mut App) {
    let status = models(cx).app_update.read(cx).status.clone();
    let remove_failed = matches!(
        status.install,
        SelfInstall::Downloading { .. }
            | SelfInstall::Ready { .. }
            | SelfInstall::RolledBack { .. }
    );
    let events = cx.default_global::<Announced>().next_events(&status);
    if remove_failed || matches!(status.install, SelfInstall::Failed { .. }) {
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
                let (url, version) = (release.url, release.version);
                let notes_url = url.clone();
                let toast = Toast::info(message)
                    .icon(IconName::CircleArrowUp)
                    .title(title)
                    .details(t("manage.downloads.details"), release.summary)
                    .id::<AvailableNote>()
                    .autohide(false)
                    .on_click(|_, _, cx| irori_ui::navigate(irori_ui::Route::Downloads, cx));
                let toast = toast.dismiss_action(
                    "skip-version",
                    |b| b.ghost().label(t("shell.app_update.skip_version")),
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
                let (icon, label) = match command {
                    Some(_) if can_run_in_terminal => {
                        (IconName::Terminal, t("shell.app_update.update_in_terminal"))
                    }
                    Some(_) => (IconName::Copy, t("shell.app_update.copy_command")),
                    None if installable => (IconName::Download, t("shell.app_update.install")),
                    None => (IconName::Download, t("shell.app_update.download")),
                };
                toast
                    .dismiss_action(
                        "app-update-get",
                        move |b| b.primary().icon(icon).label(label.clone()),
                        move |window, cx| match command {
                            Some(_) if can_run_in_terminal => run_update_in_terminal(window, cx),
                            Some(cmd) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(cmd.into()));
                            }
                            None if installable => {
                                install_update(cx);
                                irori_ui::navigate(irori_ui::Route::Downloads, cx);
                            }
                            None => cx.open_url(&url),
                        },
                    )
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
                            .icon(IconName::RefreshCw)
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
                    .details(t("manage.downloads.details"), Some(error))
                    .id::<FailedNote>()
                    .autohide(false)
                    .on_click(|_, _, cx| irori_ui::navigate(irori_ui::Route::Downloads, cx));
                toast
                    .dismiss_action(
                        "app-update-retry-note",
                        |b| {
                            b.primary()
                                .icon(IconName::RotateCw)
                                .label(t("shell.app_update.try_again"))
                        },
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
                .icon(IconName::RotateCcw)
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
mod tests {
    use irori_services::{
        AppUpdateStatus, InstallKind, Release, SelfInstall, SelfUpdateChannel, SystemPackageManager,
    };

    use super::{Announced, Announcement};

    fn base_status(install: SelfInstall) -> AppUpdateStatus {
        AppUpdateStatus {
            current_summary: None,
            current: "1.2.0".into(),
            kind: InstallKind::Manual,
            self_update_channel: Some(SelfUpdateChannel::AppImage),
            available: Some(Release {
                summary: None,
                version: "1.3.0".into(),
                url: "https://github.com/irori-app/irori/releases/tag/v1.3.0".into(),
            }),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1),
            install,
            can_run_in_terminal: false,
        }
    }

    #[test]
    fn full_download_retry_and_ready_lifecycle() {
        let mut announced = Announced::default();

        // 1. Update becomes available.
        let events = announced.next_events(&base_status(SelfInstall::Idle));
        assert!(matches!(
            events.as_slice(),
            [Announcement::Available {
                installable: true,
                ..
            }]
        ));
        // Repeated idle notifications for the same version do not duplicate.
        assert!(
            announced
                .next_events(&base_status(SelfInstall::Idle))
                .is_empty()
        );

        // 2. Download starts and reports progress -> no extra toast.
        assert!(
            announced
                .next_events(&base_status(SelfInstall::Downloading { percent: Some(25) }))
                .is_empty()
        );

        // 3. Download fails -> error notification fires once.
        let events = announced.next_events(&base_status(SelfInstall::Failed {
            error: "network reset".into(),
        }));
        assert_eq!(
            events,
            vec![Announcement::Failed {
                version: Some("1.3.0".into()),
                error: "network reset".into(),
            }]
        );
        assert!(
            announced
                .next_events(&base_status(SelfInstall::Failed {
                    error: "network reset".into(),
                }))
                .is_empty()
        );

        // 4. User retries -> Downloading clears failed latch -> fails again -> notifies again.
        assert!(
            announced
                .next_events(&base_status(SelfInstall::Downloading { percent: None }))
                .is_empty()
        );
        let events = announced.next_events(&base_status(SelfInstall::Failed {
            error: "checksum mismatch".into(),
        }));
        assert_eq!(
            events,
            vec![Announcement::Failed {
                version: Some("1.3.0".into()),
                error: "checksum mismatch".into(),
            }]
        );

        // 5. User retries again -> succeeds -> Ready notification fires once.
        assert!(
            announced
                .next_events(&base_status(SelfInstall::Downloading { percent: Some(80) }))
                .is_empty()
        );
        let events = announced.next_events(&base_status(SelfInstall::Ready {
            version: "1.3.0".into(),
        }));
        assert_eq!(
            events,
            vec![Announcement::Ready {
                version: "1.3.0".into(),
            }]
        );
        assert!(
            announced
                .next_events(&base_status(SelfInstall::Ready {
                    version: "1.3.0".into(),
                }))
                .is_empty()
        );
    }

    #[test]
    fn startup_with_staged_ready_or_rollback_suppresses_conflicting_available() {
        let mut ready_session = Announced::default();
        let events = ready_session.next_events(&base_status(SelfInstall::Ready {
            version: "1.3.0".into(),
        }));
        assert_eq!(
            events,
            vec![Announcement::Ready {
                version: "1.3.0".into(),
            }]
        );

        let mut rollback_session = Announced::default();
        let events = rollback_session.next_events(&base_status(SelfInstall::RolledBack {
            version: "1.3.0".into(),
        }));
        assert_eq!(
            events,
            vec![Announcement::RolledBack {
                version: "1.3.0".into(),
                current: "1.2.0".into(),
            }]
        );
    }

    #[test]
    fn system_packages_and_flatpak_announce_only_when_enabled() {
        for kind in [
            InstallKind::Flatpak,
            InstallKind::FlatpakBundle,
            InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
        ] {
            let mut disabled = Announced::default();
            let mut s = base_status(SelfInstall::Unavailable);
            s.kind = kind.clone();
            s.announce = false;
            assert!(disabled.next_events(&s).is_empty());

            let mut enabled = Announced::default();
            s.announce = true;
            s.can_run_in_terminal = kind.update_command().is_some();
            let events = enabled.next_events(&s);
            assert!(matches!(
                events.as_slice(),
                [Announcement::Available {
                    installable: false,
                    ..
                }]
            ));
        }
    }

    #[gpui_kit::test]
    fn live_notification_lifecycle_and_restart_guard(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext as _, WindowOptions};

        let _tour_guard = crate::shell::title_bar_tests::lock_tour_test();
        let (_backend, _) = crate::shell::title_bar_tests::start(cx);
        let (handle, _shell) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| crate::shell::AppShell::new(window, cx))
            })
            .expect("window opens")
        });

        let set_status = |cx: &mut gpui_kit::TestAppContext, status: AppUpdateStatus| {
            cx.update_window(handle, |_, window, cx| {
                let model = irori_ui::models::models(cx).app_update.clone();
                model.update(cx, |m, cx| {
                    m.status = status;
                    cx.notify();
                });
                window.refresh();
                let _ = window.draw(cx);
            })
            .unwrap();
        };

        // 1. Available notice appears; starting a download removes it without
        // persisting a dismissal for the version.
        set_status(cx, base_status(SelfInstall::Idle));
        set_status(
            cx,
            base_status(SelfInstall::Downloading { percent: Some(50) }),
        );
        cx.run_until_parked();
        let state_file = irori_core::Paths::get().state_dir().join("app-update.json");
        let persisted = std::fs::read_to_string(&state_file).unwrap_or_default();
        assert!(
            !persisted.contains("\"dismissed\":\"1.3.0\"")
                && !persisted.contains("\"dismissed\": \"1.3.0\""),
            "starting an install must not persist a dismissal in app-update.json: {persisted}"
        );

        // 2. Download fails -> Failed notice draws cleanly.
        set_status(
            cx,
            base_status(SelfInstall::Failed {
                error: "network reset".into(),
            }),
        );

        // 3. Retry -> Downloading removes Failed notice -> Ready shows Restart notice.
        set_status(cx, base_status(SelfInstall::Downloading { percent: None }));
        set_status(
            cx,
            base_status(SelfInstall::Ready {
                version: "1.3.0".into(),
            }),
        );

        // 4. Shared restart guard prevents concurrent restart_into_update calls
        // and resets restarting to false when starting the helper fails.
        cx.update_window(handle, |_, window, cx| {
            let first = irori_ui::app_update::restart_into_update(window, cx);
            assert!(irori_ui::models::models(cx).app_update.read(cx).restarting);
            let duplicate = irori_ui::app_update::restart_into_update(window, cx);
            first.detach();
            duplicate.detach();
        })
        .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while cx.read(|cx| irori_ui::models::models(cx).app_update.read(cx).restarting)
            && std::time::Instant::now() < deadline
        {
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !cx.read(|cx| irori_ui::models::models(cx).app_update.read(cx).restarting),
            "restarting must reset to false after failure"
        );
    }

    #[gpui_kit::test]
    fn reopening_window_from_tray_does_not_repeat_update_notices(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::{AppContext as _, WindowOptions};

        let _tour_guard = crate::shell::title_bar_tests::lock_tour_test();
        let (_backend, _) = crate::shell::title_bar_tests::start(cx);

        // Simulate launching into a newly installed version where `AppUpdater`
        // keeps `status.updated == true` for the lifetime of the process.
        cx.update(|cx| {
            let model = irori_ui::models::models(cx).app_update.clone();
            model.update(cx, |m, cx| {
                m.status = AppUpdateStatus {
                    current_summary: None,
                    current: "1.5.0".into(),
                    kind: InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
                    self_update_channel: None,
                    available: None,
                    dismissed: false,
                    announce: false,
                    updated: true,
                    checking: false,
                    checked_at: None,
                    install: SelfInstall::Unavailable,
                    can_run_in_terminal: false,
                };
                cx.notify();
            });
        });

        let open_shell = |cx: &mut gpui_kit::TestAppContext| {
            let (handle, _shell) = cx.update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| crate::shell::AppShell::new(window, cx))
                })
                .expect("window opens")
            });
            cx.run_until_parked();
            let count = cx
                .update_window(handle, |_, window, cx| {
                    window.refresh();
                    let _ = window.draw(cx);
                    window.notifications(cx).len()
                })
                .expect("window updates");
            (handle, count)
        };

        // First window shows the "Irori updated to 1.5.0" notice once.
        let (first_window, first_count) = open_shell(cx);
        assert_eq!(
            first_count, 1,
            "first window after an update should show the updated notice once"
        );

        // Closing to the system tray drops the main window and its `AppShell`
        // while keeping the app process (and `status.updated == true`) alive.
        cx.update_window(first_window, |_, window, _| window.remove_window())
            .expect("first window closes");
        cx.run_until_parked();

        // Reopening from the tray creates a fresh `AppShell`, which must not
        // show the updated notice again in the same session.
        let (second_window, second_count) = open_shell(cx);
        assert_eq!(
            second_count, 0,
            "reopening from the system tray must not repeat the updated notice"
        );

        // A genuinely new update event in the reopened window still announces
        // once, and also stays deduplicated across another close-to-tray cycle.
        cx.update(|cx| {
            let model = irori_ui::models::models(cx).app_update.clone();
            model.update(cx, |m, cx| {
                m.status.install = SelfInstall::Ready {
                    version: "1.6.0".into(),
                };
                cx.notify();
            });
        });
        cx.run_until_parked();
        cx.update_window(second_window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
            assert_eq!(
                window.notifications(cx).len(),
                1,
                "a new update event in the reopened window should still notify"
            );
            window.remove_window();
        })
        .expect("second window updates and closes");
        cx.run_until_parked();

        let (_third_window, third_count) = open_shell(cx);
        assert_eq!(
            third_count, 0,
            "reopening again must not repeat previously announced update notices"
        );
    }
}
