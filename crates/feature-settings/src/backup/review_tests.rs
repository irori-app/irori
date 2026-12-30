use super::{Backup, BackupPanel, BackupParts, BackupTab, NO_PARTS};
use crate::ui_tests::open;
use gpui_kit::{TestAppContext, VisualTestContext, px, size};
use irori_ui::backend;

fn redraw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn backups_review_manual_select_all_clear_cancel(cx: &mut TestAppContext) {
    let (handle, panel) = open(cx, BackupPanel::new);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |p, cx| {
            p.set_tab_for_test(BackupTab::Library, cx);
            p.set_manual_save_for_test(true, w, cx);
        })
    });
    for (id, expected) in [
        ("backup-parts-clear", NO_PARTS),
        ("backup-parts-all", BackupParts::ALL),
    ] {
        redraw(&mut vcx);
        let button = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        vcx.simulate_click(button.center(), Default::default());
        redraw(&mut vcx);
        vcx.read(|cx| {
            let p = panel.read(cx);
            assert_eq!(p.parts, expected);
            assert!(!p.saving);
            assert!(p.manual_save_dialog_open);
        });
    }
    let cancel = vcx.debug_bounds("backup-save-cancel").unwrap();
    vcx.simulate_click(cancel.center(), Default::default());
    redraw(&mut vcx);
    vcx.read(|cx| assert!(!panel.read(cx).manual_save_dialog_open));
}

#[gpui_kit::test]
fn backups_review_library_only_requires_confirmation(cx: &mut TestAppContext) {
    let (handle, panel) = open(cx, BackupPanel::new);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let root = tempfile::tempdir().unwrap();
    vcx.update(|w, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |p, cx| {
            let file = root.path().join("library-only.json");
            let backup = Backup {
                library: Some(Default::default()),
                ..Default::default()
            };
            p.restore_parts = backup.parts();
            p.chosen = Some((file, backup));
            p.paths.checks = Some(Vec::new());
            p.open_restore_dialog(w, cx);
            p.request_restore(w, cx);
            assert!(!p.restoring, "library merge started before review");
        });
    });
    redraw(&mut vcx);
    let cancel = vcx
        .debug_bounds("backup-restore-overwrite-cancel")
        .expect("review");
    vcx.simulate_click(cancel.center(), Default::default());
    redraw(&mut vcx);
    vcx.read(|cx| {
        let p = panel.read(cx);
        assert!(p.restore_dialog_open && !p.restoring);
        assert!(p.restore_parts.library && !p.restore_parts.settings);
    });
}

#[gpui_kit::test]
fn backups_review_saves_folder_reset_and_responsive_layout(cx: &mut TestAppContext) {
    let (handle, _panel) = open(cx, |w, cx| {
        backend(cx).settings.update_app(|a| {
            a.ludusavi_backup_path = "~/Saved Games".into();
            a.ludusavi_differential_limit = "3".into();
        });
        BackupPanel::new(w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for width in [1440., 960., 1440.] {
        vcx.simulate_resize(size(px(width), px(1000.)));
        redraw(&mut vcx);
        let left = vcx
            .debug_bounds("row-iroriLudusaviAutoBackup")
            .expect("defaults");
        let right = vcx
            .debug_bounds("row-iroriLudusaviBackupPath")
            .expect("storage");
        assert!(right.right() <= px(width));
        if width > 1000. {
            assert!(
                left.right() < right.left(),
                "wide saves page must have two columns"
            );
        } else {
            assert!(left.bottom() < right.top());
        }
    }
    let reset = vcx.debug_bounds("reset-iroriLudusaviBackupPath").unwrap();
    vcx.simulate_click(reset.center(), Default::default());
    redraw(&mut vcx);
    vcx.read(|cx| {
        let a = backend(cx).settings.app();
        assert!(a.ludusavi_backup_path.is_empty());
        assert_eq!(a.ludusavi_differential_limit, "3");
    });
}

#[gpui_kit::test]
fn backups_review_sync_without_destination_never_starts(cx: &mut TestAppContext) {
    use irori_settings_schema::SyncMode;
    let (handle, panel) = open(cx, BackupPanel::new);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| panel.update(cx, |p, cx| p.set_tab_for_test(BackupTab::Sync, cx)));
    for mode in [SyncMode::Folder, SyncMode::Webdav, SyncMode::Rclone] {
        vcx.update(|window, cx| {
            let sync = panel.read(cx).sync_panel_for_test();
            sync.update(cx, |s, cx| {
                s.set_mode_for_test(mode, window, cx);
                assert!(!s.can_sync(cx));
                assert!(!s.busy, "{mode:?} started before setup");
            });
        });
        redraw(&mut vcx);
        assert!(vcx.debug_bounds("sync-incomplete").is_some());
    }
}

#[test]
fn backups_review_recommends_only_available_items() {
    use super::io::recommended;
    let merged = BackupParts {
        library: true,
        playtime: true,
        ..NO_PARTS
    };
    assert_eq!(recommended(BackupParts::ALL), merged);
    assert_eq!(recommended(NO_PARTS), NO_PARTS);
    let installed = BackupParts {
        installs: true,
        ..NO_PARTS
    };
    assert_eq!(recommended(installed), installed);
    assert_eq!(
        recommended(BackupParts {
            game_settings: true,
            ..installed
        }),
        BackupParts {
            game_settings: true,
            ..NO_PARTS
        }
    );
}
