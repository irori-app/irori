use super::*;
use crate::ui_tests::open_at_with_win_game;
use gpui_kit::{TestAppContext, VisualTestContext, px, size};
use irori_services_media_tuning::hex_patch::{HexApplyRequest, HexPatchMode};
use std::fs;

fn redraw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn target(root: &Path, name: &str) -> HexApplyRequest {
    let target = root.join(name);
    fs::write(&target, [0x11, 0x22, 0x33, 0x44]).unwrap();
    HexApplyRequest {
        target,
        label: "Example".into(),
        mode: HexPatchMode::FindReplace {
            find: "11 22".into(),
            replace: "55 66".into(),
        },
        selected_offsets: vec![0],
    }
}

#[gpui_kit::test]
fn hex_review_aspect_fill_without_scan_and_resize(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel, _, root) =
        open_at_with_win_game(1440., 900., "hex-layout", cx, HexPatchesPanel::new);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let root = root.path().join("hex-layout");
    let request = target(&root, "Sample.exe");
    let status = HexGameStatus {
        game_root: root,
        candidates: vec![HexCandidateBinary {
            path: request.target,
            rel_path: "Sample.exe".into(),
            size_bytes: 4,
            recommended: true,
        }],
        entries: vec![],
        anticheat: vec![],
    };
    vcx.update(|w, cx| panel.update(cx, |p, cx| p.set_status_for_test(status, w, cx)));
    for width in [1440., 960., 1440.] {
        vcx.simulate_resize(size(px(width), px(1100.)));
        redraw(&mut vcx);
        let aspect = vcx
            .debug_bounds("hex-aspect-card")
            .expect("visible aspect controls");
        let editor = vcx.debug_bounds("hex-editor-card").expect("editor");
        if width > 1000. {
            assert!(editor.right() < aspect.left());
        } else {
            assert!(editor.bottom() < aspect.top());
        }
    }
    let fill = vcx.debug_bounds("hex-aspect-fill").unwrap();
    vcx.simulate_click(fill.center(), Default::default());
    redraw(&mut vcx);
    vcx.read(|cx| {
        let p = panel.read(cx);
        assert_eq!(
            p.find_input.read(cx).value().as_ref(),
            p.aspect_base.find_hex()
        );
        assert!(!p.replace_input.read(cx).value().is_empty());
        assert!(matches!(p.custom_scan, ScanState::Idle));
    });
}

#[gpui_kit::test]
fn hex_review_no_apply_without_preview(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel, _, root) =
        open_at_with_win_game(1440., 900., "hex-preview", cx, HexPatchesPanel::new);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let root = root.path().join("hex-preview");
    let request = target(&root, "Sample.exe");
    let status = HexGameStatus {
        game_root: root,
        candidates: vec![HexCandidateBinary {
            path: request.target.clone(),
            rel_path: "Sample.exe".into(),
            size_bytes: 4,
            recommended: true,
        }],
        entries: vec![],
        anticheat: vec![],
    };
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.set_status_for_test(status, w, cx);
            p.find_input.update(cx, |i, cx| i.set_value("11 22", w, cx));
            p.replace_input
                .update(cx, |i, cx| i.set_value("55 66", w, cx));
            p.request_apply_custom(w, cx);
            assert!(p.busy.is_none(), "apply triggered before analysis");
        })
    });
    assert_eq!(fs::read(request.target).unwrap(), [0x11, 0x22, 0x33, 0x44]);
}

#[gpui_kit::test]
fn hex_review_bulk_restore_skips_external_updates(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, _, id, root) =
        open_at_with_win_game(1440., 900., "hex-restore", cx, HexPatchesPanel::new);
    let vcx = VisualTestContext::from_window(handle, cx);
    let root = root.path().join("hex-restore");
    let b = vcx.read(backend);
    b.runtime().block_on(async {
        for name in ["old.exe", "updated.exe"] {
            b.hex_patch_apply(&id, target(&root, name)).await.unwrap();
        }
        fs::write(root.join("updated.exe"), b"store update").unwrap();
        let count = b.hex_patch_restore_all(&id).await.unwrap();
        assert_eq!(fs::read(root.join("updated.exe")).unwrap(), b"store update");
        assert_eq!(count, 1);
        assert_eq!(
            fs::read(root.join("old.exe")).unwrap(),
            [0x11, 0x22, 0x33, 0x44]
        );
    });
}

fn cancel(vcx: &mut VisualTestContext, id: &'static str) {
    redraw(vcx);
    let button = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    vcx.simulate_click(button.center(), Default::default());
    redraw(vcx);
    assert!(vcx.debug_bounds(id).is_none());
}

#[gpui_kit::test]
fn hex_review_preview_modes_and_cancelled_actions_preserve_bytes(cx: &mut TestAppContext) {
    use super::actions::BackupAction;
    let _guard = crate::lock_test_settings();
    let (handle, panel, id, root) =
        open_at_with_win_game(1280., 900., "hex-cancel", cx, HexPatchesPanel::new);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let root = root.path().join("hex-cancel");
    let req = target(&root, "Sample.exe");
    let path = fs::canonicalize(&req.target).unwrap();
    let b = vcx.read(backend);
    let status = HexGameStatus {
        game_root: root.clone(),
        candidates: vec![HexCandidateBinary {
            path: path.clone(),
            rel_path: "Sample.exe".into(),
            size_bytes: 4,
            recommended: true,
        }],
        entries: vec![],
        anticheat: vec![],
    };
    let scan = b
        .runtime()
        .block_on(b.hex_patch_scan(&id, path.clone(), "11 22".into()))
        .unwrap();
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.set_status_for_test(status.clone(), w, cx);
            p.find_input.update(cx, |i, cx| i.set_value("11 22", w, cx));
            p.replace_input
                .update(cx, |i, cx| i.set_value("55 66", w, cx));
            p.last_scanned_find = "11 22".into();
            p.preview_replace = "55 66".into();
            p.custom_scan = ScanState::Ready(scan);
            p.select_all_offsets(cx);
            assert!(p.preview_current(cx));
            p.clear_selected_offsets(cx);
            assert!(!p.preview_current(cx));
            p.select_all_offsets(cx);
            p.request_apply_custom(w, cx);
        })
    });
    cancel(&mut vcx, "hex-apply-cancel");
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.replace_input
                .update(cx, |i, cx| i.set_value("55 77", w, cx));
            assert!(!p.preview_current(cx));
            p.custom_mode = CustomMode::AtOffset;
            p.offset_input
                .update(cx, |i, cx| i.set_value("0x00", w, cx));
        })
    });
    redraw(&mut vcx);
    let bytes = b
        .runtime()
        .block_on(b.hex_patch_preview_offset(&id, path.clone(), "0x00".into(), "55 77".into()))
        .unwrap();
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.preview_replace = "55 77".into();
            p.offset_preview = OffsetPreviewState::Ready(bytes);
            assert!(p.preview_current(cx));
            p.request_apply_custom(w, cx);
        })
    });
    cancel(&mut vcx, "hex-apply-cancel");
    assert_eq!(fs::read(&path).unwrap(), [0x11, 0x22, 0x33, 0x44]);

    let entry = b.runtime().block_on(b.hex_patch_apply(&id, req)).unwrap();
    let mut patched = status;
    patched.entries.push(entry);
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.set_status_for_test(patched.clone(), w, cx);
            p.request_backup_action(BackupAction::Restore(path.clone()), w, cx);
        })
    });
    cancel(&mut vcx, "hex-restore-cancel");
    assert_eq!(fs::read(&path).unwrap(), [0x55, 0x66, 0x33, 0x44]);
    fs::write(&path, b"new game version").unwrap();
    patched.entries[0].state = HexBackupState::ModifiedExternally;
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.set_status_for_test(patched, w, cx);
            assert!(!p.preview_current(cx));
            p.request_backup_action(BackupAction::Dismiss(path.clone()), w, cx);
        })
    });
    cancel(&mut vcx, "hex-dismiss-cancel");
    assert!(
        b.runtime()
            .block_on(b.hex_patch_restore(&id, path.clone()))
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"new game version");
}

#[gpui_kit::test]
fn hex_review_shared_original_preserved_until_last_restoration(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, _, id, tmp) =
        open_at_with_win_game(1280., 900., "hex-shared", cx, HexPatchesPanel::new);
    let vcx = VisualTestContext::from_window(handle, cx);
    let root = tmp.path().join("hex-shared");
    let b = vcx.read(backend);
    b.runtime().block_on(async {
        for name in ["one", "two"] {
            let sub = root.join(name);
            fs::create_dir(&sub).unwrap();
            b.hex_patch_apply(&id, target(&sub, "Game.exe"))
                .await
                .unwrap();
        }
        assert_eq!(b.hex_patch_restore_all(&id).await.unwrap(), 2);
        for name in ["one", "two"] {
            assert_eq!(
                fs::read(root.join(name).join("Game.exe")).unwrap(),
                [0x11, 0x22, 0x33, 0x44]
            );
        }
    });
}
