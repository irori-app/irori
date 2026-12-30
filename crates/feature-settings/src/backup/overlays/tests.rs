use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext,
    WindowBounds, WindowOptions, px, size,
};
use irori_core::Paths;
use irori_services::Backend;
use irori_services_backups::{Backup, BackupParts, PathCheck, PathKind};
use irori_settings_schema::BackupSchedule;
use serde_json::json;

use crate::backup::{BackupPanel, BackupTab};

fn test_backend() -> Backend {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
}

fn open_panel(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (AnyWindowHandle, Entity<BackupPanel>) {
    cx.executor().allow_parking();
    let backend = test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(backend, cx);
        crate::init(cx);
    });
    let opened = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| BackupPanel::new(window, cx))
        })
        .expect("open window")
    });
    cx.run_until_parked();
    opened
}

#[gpui_kit::test]
fn save_copy_dialog_cancel_allows_reopen_and_ignores_enter(cx: &mut TestAppContext) {
    let (handle, panel) = open_panel(cx, 1280., 800.);
    let mut vcx = VisualTestContext::from_window(handle, cx);

    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_tab(BackupTab::Library, cx);
            p.open_save_copy_dialog(window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-manual-save-panel").is_some());

    // Pressing Enter must not silently dismiss the modal.
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-manual-save-panel").is_some());
    assert!(vcx.read(|cx| panel.read(cx).manual_save_dialog_open));

    // Clicking Cancel closes the modal AND clears `manual_save_dialog_open`
    // so it can be opened again.
    let cancel = vcx
        .debug_bounds("backup-save-cancel")
        .expect("save cancel button");
    vcx.simulate_click(cancel.center(), Modifiers::default());
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-manual-save-panel").is_none());
    assert!(!vcx.read(|cx| panel.read(cx).manual_save_dialog_open));

    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.open_save_copy_dialog(window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-manual-save-panel").is_some());
}

#[gpui_kit::test]
fn restore_dialog_handles_stacked_confirm_restoring_lock_cancel_reopen_and_wine_link(
    cx: &mut TestAppContext,
) {
    let (handle, panel) = open_panel(cx, 1280., 800.);
    let mut vcx = VisualTestContext::from_window(handle, cx);

    let sample_backup = || Backup {
        format: "irori-backup".into(),
        version: 1,
        created: "2026-12-01T12:00:00Z".into(),
        irori_version: "1.6.0".into(),
        settings: Some(json!({})),
        game_settings: BTreeMap::from([("sideload:hades".into(), json!({}))]),
        merged_lists: true,
        library: None,
        playtime: None,
        origin: None,
        installs: Vec::new(),
        wine_prefixes: Vec::new(),
        prefixes: None,
    };
    let make_checks = || {
        let mut checks: Vec<PathCheck> = (0..10)
            .map(|i| PathCheck {
                kind: PathKind::Install,
                game: None,
                title: format!("Game {i}"),
                original: format!("/old/games/Game{i}"),
                path: format!("/old/games/Game{i}"),
                found: false,
            })
            .collect();
        checks.push(PathCheck {
            kind: PathKind::WineBuild,
            game: None,
            title: "GE-Proton9-20".into(),
            original: "GE-Proton9-20".into(),
            path: "GE-Proton9-20".into(),
            found: false,
        });
        checks
    };

    let open_restore = |vcx: &mut VisualTestContext,
                        panel: &Entity<BackupPanel>,
                        backup: Backup,
                        checks: Vec<PathCheck>| {
        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.restore_parts = BackupParts {
                    settings: true,
                    game_settings: true,
                    library: false,
                    playtime: false,
                    installs: false,
                };
                p.chosen = Some((PathBuf::from("/tmp/irori-backup-2026-12-01.json"), backup));
                p.paths.checks = Some(checks);
                p.open_restore_dialog(window, cx);
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };

    open_restore(&mut vcx, &panel, sample_backup(), make_checks());
    assert!(vcx.debug_bounds("backup-restore-preview").is_some());
    assert!(vcx.debug_bounds("dialog-0").is_some());
    assert!(vcx.debug_bounds("dialog-1").is_none());
    // All 11 missing paths (no blind 6-item cap) are mounted in the scroll list.
    assert!(vcx.debug_bounds("restore-locate-9").is_some());
    assert!(vcx.debug_bounds("restore-wine-10").is_some());

    // Clicking Restore with Settings checked opens the stacked overwrite confirmation dialog.
    let restore_btn = vcx.debug_bounds("backup-restore").expect("restore button");
    let dialog_bounds = vcx.debug_bounds("dialog-0").expect("dialog-0");
    assert!(
        dialog_bounds.bottom() <= px(800.),
        "Restore dialog must fit within 1280x800 Steam Deck viewport: {dialog_bounds:?}"
    );
    assert!(
        restore_btn.bottom() <= dialog_bounds.bottom(),
        "Restore button must stay visible inside dialog bounds: btn={restore_btn:?}, dialog={dialog_bounds:?}"
    );
    vcx.simulate_click(restore_btn.center(), Modifiers::default());
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("dialog-0").is_some());
    assert!(vcx.debug_bounds("dialog-1").is_some());

    // Dismissing the stacked confirm dialog pops only layer 1, leaving RestoreDialog open.
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("dialog-1").is_none());
    assert!(vcx.debug_bounds("backup-restore-preview").is_some());

    // While restoring, Escape and Enter must not close RestoreDialog or clear state.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.restoring = true;
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.simulate_keystrokes("escape");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-restore-preview").is_some());
    assert!(vcx.read(|cx| panel.read(cx).chosen.is_some()));

    // Clear restoring, click Cancel -> closes modal and clears state so reopen works.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.restoring = false;
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    let cancel_btn = vcx.debug_bounds("backup-cancel").expect("cancel button");
    vcx.simulate_click(cancel_btn.center(), Modifiers::default());
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-restore-preview").is_none());
    assert!(!vcx.read(|cx| panel.read(cx).restore_dialog_open));
    assert!(vcx.read(|cx| panel.read(cx).chosen.is_none()));

    // Re-open with a single WineBuild missing row and click "Open Wine manager":
    // the modal must close cleanly so it does not stay stuck over Wine Manager.
    open_restore(
        &mut vcx,
        &panel,
        sample_backup(),
        vec![PathCheck {
            kind: PathKind::WineBuild,
            game: None,
            title: "GE-Proton9-20".into(),
            original: "GE-Proton9-20".into(),
            path: "GE-Proton9-20".into(),
            found: false,
        }],
    );
    let wine_btn = vcx
        .debug_bounds("restore-wine-0")
        .expect("open wine manager button");
    vcx.simulate_click(wine_btn.center(), Modifiers::default());
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-restore-preview").is_none());
    assert!(!vcx.read(|cx| panel.read(cx).restore_dialog_open));
}

#[gpui_kit::test]
fn library_keep_row_hides_when_automatic_and_before_updates_are_off(cx: &mut TestAppContext) {
    let (handle, panel) = open_panel(cx, 1280., 800.);
    let mut vcx = VisualTestContext::from_window(handle, cx);

    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_tab(BackupTab::Library, cx);
            p.update_prefs(cx, |b| {
                b.schedule = BackupSchedule::Off;
                b.before_updates = false;
            });
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-keep-row").is_none());

    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.update_prefs(cx, |b| b.before_updates = true));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-keep-row").is_some());

    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.update_prefs(cx, |b| {
                b.schedule = BackupSchedule::Daily;
                b.before_updates = false;
            });
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-keep-row").is_some());

    // Refreshing Ludusavi synchronizes the fresh detector handle into SyncPanel.
    let before = vcx.read(|cx| panel.read(cx).sync.read(cx).ludusavi_for_test());
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.refresh_ludusavi(window, cx));
    })
    .unwrap();
    let (after_backup, after_sync) = vcx.read(|cx| {
        let p = panel.read(cx);
        (p.ludusavi.clone(), p.sync.read(cx).ludusavi_for_test())
    });
    assert_ne!(before, after_backup);
    assert_eq!(after_backup, after_sync);
}

#[gpui_kit::test]
fn library_tab_last_backup_status_keeps_untruncated_width_at_1440x900(cx: &mut TestAppContext) {
    use irori_services_backups::BackupsServiceExt as _;

    let _guard = crate::lock_test_settings();
    struct RestoreLang;
    impl Drop for RestoreLang {
        fn drop(&mut self) {
            irori_ui::i18n::set_language("en");
        }
    }
    let _lang = RestoreLang;

    // 1020 px matches the Settings content column inside a 1440x900 window
    // (2-column Library tab puts Automatic Protection in a ~490 px left card).
    let (handle, panel) = open_panel(cx, 1020., 900.);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        irori_ui::i18n::set_language("pt_BR");
        let b = irori_ui::backend(cx);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async {
            let _ = b.back_up_now().await;
        });
    });

    for _ in 0..2 {
        vcx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| p.set_tab(BackupTab::Library, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        vcx.run_until_parked();
    }

    let status = vcx
        .debug_bounds("backup-last-ok-status")
        .expect("last backup status rendered");
    let actions = vcx
        .debug_bounds("backup-status-actions")
        .expect("backup action buttons rendered");
    assert!(
        status.size.width >= px(240.),
        "last backup status crushed beside action buttons: status={status:?} actions={actions:?}"
    );
}
