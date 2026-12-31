use std::path::PathBuf;
use std::sync::OnceLock;

use gpui_kit::{
    AppContext as _, TestAppContext, VisualTestContext, WindowOptions, component::WindowExt as _,
};
use irori_core::Paths;
use irori_settings_schema::SyncMode;
use irori_services::Backend;
use irori_services_backups::SyncDevice;
use irori_ui::save_backups::ludusavi_panel;

use super::SyncPanel;

fn test_backend() -> Backend {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
}

#[gpui_kit::test]
fn sync_panel_confirms_webdav_forget_login_and_retranslates_placeholders(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
    });
    let (handle, panel) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let ludusavi = ludusavi_panel(true, window, cx);
            cx.new(|cx| SyncPanel::new(ludusavi, window, cx))
        })
        .expect("open window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Forget login opens a confirmation dialog instead of deleting immediately.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.saved_user = Some("alice".into());
            p.devices = Some(vec![SyncDevice {
                id: "deck-1".into(),
                name: "Steam Deck".into(),
                os: "linux".into(),
                updated: "2026-12-01T12:00:00Z".into(),
                irori_version: "1.6.0".into(),
            }]);
            p.set_mode(SyncMode::Webdav, window, cx);
            p.confirm_forget_login(window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("dialog-0").is_some());
    assert_eq!(
        vcx.read(|cx| panel.read(cx).saved_user.clone()).as_deref(),
        Some("alice"),
        "confirm dialog must not delete saved_user before confirmation"
    );
    vcx.update_window(handle, |_, window, cx| {
        window.close_dialog(cx);
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("dialog-0").is_none());

    // Language retranslation refreshes all 4 localized InputState placeholders
    // and redraws cleanly across WebDAV and rclone modes, including while bringing.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.bringing = Some((
                "deck-1".into(),
                irori_services_backups::sync::copies::CopyKind::Saves,
            ));
            p.retranslate_inputs(window, cx);
            p.set_mode(SyncMode::Rclone, window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    // Artwork mode selector hides when playtime_only is on and renders remote
    // sideloads (pending, added -> Open, and dismissed restore) cleanly.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_mode(SyncMode::Folder, window, cx);
            p.status.remote_sideloads = vec![
                irori_services_backups::RemoteSideload {
                    app_name: "sid1".into(),
                    title: "Hollow Knight".into(),
                    platform: irori_core::InstallPlatform::Windows,
                    hint: Some("~/Games/HK/hollow_knight.exe".into()),
                    device_id: "deck-1".into(),
                    device_name: "Steam Deck".into(),
                    device_os: "linux".into(),
                    updated: "2026-12-20T12:00:00Z".into(),
                    entry: Default::default(),
                },
                irori_services_backups::RemoteSideload {
                    app_name: "sid2".into(),
                    title: "Celeste".into(),
                    platform: irori_core::InstallPlatform::Linux,
                    hint: Some("flatpak run org.example.Celeste".into()),
                    device_id: "deck-1".into(),
                    device_name: "Steam Deck".into(),
                    device_os: "linux".into(),
                    updated: "2026-12-20T12:00:00Z".into(),
                    entry: Default::default(),
                },
            ];
            p.status.dismissed_sideload_count = 1;
            p.added_sideloads = vec![(
                irori_services_backups::RemoteSideload {
                    app_name: "sid3".into(),
                    title: "Balatro".into(),
                    platform: irori_core::InstallPlatform::Windows,
                    hint: Some("~/Games/Balatro/Balatro.exe".into()),
                    device_id: "deck-1".into(),
                    device_name: "Steam Deck".into(),
                    device_os: "linux".into(),
                    updated: "2026-12-20T12:00:00Z".into(),
                    entry: Default::default(),
                },
                irori_core::GameId::new(irori_core::Runner::Sideload, "sid3"),
            )];
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("sync-artwork-0").is_some());
    assert!(vcx.debug_bounds("sync-artwork-2").is_some());
    assert!(vcx.debug_bounds("sync-game-settings").is_some());

    // Enabling playtime_only hides both Artwork and Per-game settings rows.
    vcx.update_window(handle, |_, window, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.sync.playtime_only = true);
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("sync-artwork-0").is_none());
    assert!(vcx.debug_bounds("sync-game-settings").is_none());

    // GameSetting conflict formats in plain language without raw JSON keys.
    let conflict_line = vcx.read(|cx| {
        panel
            .read(cx)
            .conflict_text(&irori_services_backups::SyncConflict {
                field: irori_services_backups::sync::ConflictField::GameSetting,
                subject: "gog:hades".into(),
                category: None,
                device: "Steam Deck".into(),
                at: "2026-12-20T12:00:00Z".into(),
            })
    });
    assert!(conflict_line.contains("Steam Deck"));
    assert!(!conflict_line.contains("enviromentOptions"));

    vcx.update_window(handle, |_, _, cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.sync.playtime_only = false;
            s.sync.mode = SyncMode::Off;
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn recover_copies_requires_confirmation_and_respects_cancel(cx: &mut TestAppContext) {
    use irori_services_backups::sync::copies::CopyKind;
    use std::{fs, thread, time::Duration};

    cx.executor().allow_parking();
    let backend = test_backend();
    let temp = tempfile::tempdir().unwrap();
    let cloud = temp.path().join("shared");
    let remote = cloud.join("Irori sync/devices/deck-1/backups");
    let local = temp.path().join("local");
    fs::create_dir_all(&remote).unwrap();
    fs::create_dir_all(&local).unwrap();
    fs::write(remote.join("new.json"), b"new").unwrap();
    fs::write(remote.join("existing.json"), b"theirs").unwrap();
    fs::write(local.join("existing.json"), b"mine").unwrap();
    backend.settings.update_app(|s| {
        s.sync.mode = SyncMode::Folder;
        s.sync.folder = cloud.display().to_string();
        s.backups.folder = local.display().to_string();
        s.ludusavi_backup_path = temp.path().join("saves").display().to_string();
    });
    let device = SyncDevice {
        id: "deck-1".into(),
        name: "Test device".into(),
        os: "linux".into(),
        updated: "2026-12-01T12:00:00Z".into(),
        irori_version: "1.6.0".into(),
    };
    let (handle, panel) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let ludusavi = ludusavi_panel(true, window, cx);
            cx.new(|cx| SyncPanel::new(ludusavi, window, cx))
        })
        .unwrap()
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    let review = |vcx: &mut VisualTestContext, kind| {
        vcx.update(|window, cx| {
            panel.update(cx, |p, cx| p.bring_back(device.clone(), kind, window, cx));
            assert!(window.has_active_dialog(cx), "review must precede any copy");
            assert!(panel.read(cx).bringing.is_none());
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("sync-recover-confirm").is_some());
        assert!(vcx.debug_bounds("sync-recover-cancel").is_some());
    };
    let click = |vcx: &mut VisualTestContext, id: &'static str| {
        thread::sleep(*gpui_kit::component::dialog::ANIMATION_DURATION);
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let center = vcx.debug_bounds(id).unwrap().center();
        vcx.simulate_click(center, gpui_kit::Modifiers::none());
        vcx.run_until_parked();
    };
    for kind in CopyKind::ALL {
        review(&mut vcx, kind);
        if kind == CopyKind::Backups {
            click(&mut vcx, "sync-recover-cancel");
        } else {
            vcx.simulate_keystrokes("escape");
            vcx.run_until_parked();
        }
        assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(vcx.read(|cx| panel.read(cx).bringing.is_none()));
        assert!(!local.join("new.json").exists());
        assert_eq!(fs::read(local.join("existing.json")).unwrap(), b"mine");
    }
    review(&mut vcx, CopyKind::Backups);
    click(&mut vcx, "sync-recover-confirm");
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    for _ in 0..100 {
        if vcx.read(|cx| panel.read(cx).bringing.is_none()) {
            break;
        }
        thread::sleep(Duration::from_millis(20));
        vcx.run_until_parked();
    }
    assert!(vcx.read(|cx| panel.read(cx).bringing.is_none()));
    assert_eq!(fs::read(local.join("new.json")).unwrap(), b"new");
    assert_eq!(fs::read(local.join("existing.json")).unwrap(), b"mine");
}
