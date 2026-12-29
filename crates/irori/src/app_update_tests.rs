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
fn reopening_window_from_tray_does_not_repeat_update_notices(cx: &mut gpui_kit::TestAppContext) {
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
