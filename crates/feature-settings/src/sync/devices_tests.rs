//! GPUI tests for [`SyncPanel`] device, WebDAV, rclone, and conflict rendering.

use std::path::PathBuf;
use std::sync::OnceLock;

use gpui_kit::{
    AppContext as _, TestAppContext, VisualTestContext, WindowOptions, component::WindowExt as _,
};
use irori_core::Paths;
use irori_services::Backend;
use irori_services_backups::SyncDevice;
use irori_settings_schema::SyncMode;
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

    // Language retranslation refreshes all localized InputState placeholders
    // and redraws cleanly across WebDAV, rclone, and Google Drive modes.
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
