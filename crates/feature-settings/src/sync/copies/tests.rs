use irori_services_backups::sync::copies::{CopyKind, CopySize};

use super::size_text;

#[gpui_kit::test]
fn gdrive_saves_require_ludusavi_before_showing_automatic(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    use irori_settings_schema::{CopyMode, SyncMode};
    use irori_ui::save_backups::ludusavi_panel;

    let _guard = crate::lock_test_settings();
    let (handle, panel) = crate::ui_tests::open(cx, |window, cx| {
        super::SyncPanel::new(ludusavi_panel(true, window, cx), window, cx)
    });
    let backend = cx.update(|cx| irori_ui::backend(cx));
    let before = backend.settings.app();
    let tmp = tempfile::tempdir().unwrap();
    let wait_for_setup = |cx: &mut gpui_kit::TestAppContext| {
        for _ in 0..100 {
            cx.run_until_parked();
            if cx.read(|cx| panel.read(cx).gdrive.preparing_saves.is_none()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("save setup did not complete");
    };
    backend.settings.update_app(|s| {
        s.sync.mode = SyncMode::GoogleDrive;
        s.sync.copies.saves = CopyMode::Off;
        s.game.ludusavi_auto_backup = false;
        s.ludusavi_path = tmp.path().join("missing").display().to_string();
        s.ludusavi_backup_path = tmp.path().display().to_string();
    });
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_copy_mode(CopyKind::Saves, CopyMode::Automatic, window, cx);
        });
    })
    .unwrap();
    wait_for_setup(cx);
    let missing = backend.settings.app();
    assert_eq!(missing.sync.copies.saves, CopyMode::Off);
    assert!(!missing.game.ludusavi_auto_backup);

    // Retry via the post-login picker with a local program. Keep the account
    // disconnected so this test never sends copies or starts an OAuth flow.
    let program = tempfile::NamedTempFile::new().unwrap();
    backend
        .settings
        .update_app(|s| s.ludusavi_path = program.path().display().to_string());
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |panel, cx| {
            panel.gdrive.post_login_picker =
                Some(irori_ui::components::gdrive_sync::PostLoginCopyPicker {
                    saves: true,
                    ..Default::default()
                });
            panel.apply_post_login_copies(window, cx);
        });
    })
    .unwrap();
    wait_for_setup(cx);
    let after = backend.settings.app();
    backend.settings.update_app(|s| *s = (*before).clone());
    assert_eq!(after.sync.copies.saves, CopyMode::Automatic);
    assert!(after.game.ludusavi_auto_backup);
    assert_eq!(after.sync.copies.backups, CopyMode::Automatic);
    assert_eq!(after.sync.copies.screenshots, CopyMode::Off);
}

#[test]
fn size_text_omits_duplicate_held_bytes_and_handles_empty_and_pending() {
    crate::i18n::register();
    let empty = CopySize {
        kind: CopyKind::Backups,
        files: 0,
        bytes: 0,
        waiting_files: 0,
        waiting_bytes: 0,
    };
    assert!(!size_text(&empty).contains("0 B"));

    let all_sent = CopySize {
        kind: CopyKind::Saves,
        files: 1,
        bytes: 42 * 1024 * 1024,
        waiting_files: 0,
        waiting_bytes: 0,
    };
    let s = size_text(&all_sent);
    assert!(
        !s.contains("42"),
        "held bytes should live in legend only: {s}"
    );

    let pending = CopySize {
        kind: CopyKind::Screenshots,
        files: 5,
        bytes: 120 * 1024 * 1024,
        waiting_files: 2,
        waiting_bytes: 3 * 1024 * 1024,
    };
    let p = size_text(&pending);
    assert!(p.contains('5'), "file count missing: {p}");
    assert!(
        !p.contains("120"),
        "held bytes should live in legend only: {p}"
    );
}
