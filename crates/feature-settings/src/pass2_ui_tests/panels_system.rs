//! High-churn system & library settings panel tests: Prefix Profiles/Editor,
//! Backup (Library/Saves), Storage (Cleanup + confirm modal with
//! `window.defer`), Launch Presets, Winetricks, Web Debrid, Sunshine,
//! Crash Report, and Launch Programs.

use std::collections::BTreeMap;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    Context, IntoElement, Modifiers, Render, Styled as _, TestAppContext, VisualTestContext,
    Window, div, px,
};
use irori_core::{GameId, Runner};
use irori_services_prefixes::storage::{
    Cleanup, CleanupItem, CleanupKind, DiskUsage, Drive, Holding, ItemNote, StorageReport,
};
use irori_settings_schema::{DebridProvider, LaunchProgram};

use super::{assert_bounds_in_viewport, draw_twice, open_at};
use crate::backup::{BackupPanel, BackupTab};
use crate::crash_report::{
    crash_upload_name, format_crash_timestamp, open_crash_report_sheet, upload_description_key,
};
use crate::form::FormTarget;
use crate::launch_presets::{LaunchPresetsPanel, is_per_game_oriented};
use crate::launch_programs::{LaunchProgramsPanel, validate as validate_launch_program};
use crate::prefix_profiles::PrefixProfilePicker;
use crate::storage::{StoragePanel, StorageTab};
use crate::sunshine::SunshinePanel;
use crate::web_debrid::WebDebridPanel;
use crate::winetricks::{VerbCategory, WinetricksPanel, filter_verbs, parse_list_all};

#[gpui_kit::test]
fn prefix_profiles_picker_and_custom_editor_toggle_and_persist(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, _picker) = open_at(960., 600., cx, |window, cx| {
        PrefixProfilePicker::new(irori_prefix_ui::ProfileTarget::Defaults, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);

    for sel in [
        "prefix-profile-none",
        "prefix-profile-gaming",
        "prefix-profile-custom",
    ] {
        let b = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} missing"));
        assert_bounds_in_viewport(sel, b, 960., 600.);
    }
    assert!(vcx.debug_bounds("prefix-profile-custom-editor").is_none());

    // Clicking Gaming persists the gaming profile in app defaults.
    let gaming = vcx.debug_bounds("prefix-profile-gaming").unwrap();
    vcx.simulate_click(gaming.center(), Modifiers::default());
    draw_twice(&mut vcx);
    assert_eq!(
        vcx.read(|cx| {
            irori_ui::backend(cx)
                .settings
                .app()
                .game
                .prefix_profile
                .clone()
        }),
        "gaming"
    );

    // Clicking Custom opens the custom editor panel.
    let custom = vcx.debug_bounds("prefix-profile-custom").unwrap();
    vcx.simulate_click(custom.center(), Modifiers::default());
    draw_twice(&mut vcx);
    let editor = vcx
        .debug_bounds("prefix-profile-custom-editor")
        .expect("custom editor should open");
    assert!(editor.size.width > px(0.) && editor.size.height > px(0.));

    // Clicking None closes the custom editor and resets to none.
    let none = vcx.debug_bounds("prefix-profile-none").unwrap();
    vcx.simulate_click(none.center(), Modifiers::default());
    draw_twice(&mut vcx);
    assert!(vcx.debug_bounds("prefix-profile-custom-editor").is_none());
    assert_eq!(
        vcx.read(|cx| {
            irori_ui::backend(cx)
                .settings
                .app()
                .game
                .prefix_profile
                .clone()
        }),
        "none"
    );
}

#[gpui_kit::test]
fn backup_panel_library_and_saves_tabs_render_selectors_and_switch(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_at(1280., 800., cx, BackupPanel::new);
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // Library tab
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.set_tab_for_test(BackupTab::Library, cx);
            p.set_included_open_for_test(true, cx);
        });
    });
    draw_twice(&mut vcx);
    assert_eq!(
        vcx.read(|cx| panel.read(cx).tab_for_test()),
        BackupTab::Library
    );
    let keep_row = vcx
        .debug_bounds("backup-keep-row")
        .expect("backup-keep-row missing on Library tab");
    assert_bounds_in_viewport("backup-keep-row", keep_row, 1280., 800.);

    // Saves tab
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| p.set_tab_for_test(BackupTab::Saves, cx));
    });
    draw_twice(&mut vcx);
    assert_eq!(
        vcx.read(|cx| panel.read(cx).tab_for_test()),
        BackupTab::Saves
    );
    assert!(vcx.debug_bounds("row-panel.ludusavi").is_some());
    assert!(vcx.debug_bounds("pair-iroriLudusaviFullLimit").is_some());
    // When Ludusavi is absent on the test host, the path row expands directly
    // instead of sitting behind the collapsed disclosure button.
    assert!(
        vcx.debug_bounds("backup-ludusavi-path-disclosure")
            .is_some()
            || vcx.debug_bounds("row-iroriLudusaviPath").is_some(),
        "expected either Ludusavi path disclosure or expanded path row"
    );

    // Step tab cycles cleanly.
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| p.step_tab(1, cx));
    });
    draw_twice(&mut vcx);
    assert_ne!(
        vcx.read(|cx| panel.read(cx).tab_for_test()),
        BackupTab::Saves
    );
}

#[gpui_kit::test]
fn storage_panel_cleanup_renders_rows_and_opens_confirm_modal_with_defer(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let tmp = tempfile::tempdir().expect("temp dir");
    let thumb_dir = tmp.path().join("thumbs");
    std::fs::create_dir_all(&thumb_dir).expect("create thumbs dir");
    std::fs::write(thumb_dir.join("a.png"), vec![0u8; 4096]).expect("write thumb");

    let (handle, panel) = open_at(1280., 800., cx, StoragePanel::new);
    let mut vcx = VisualTestContext::from_window(handle, cx);

    const GIB: u64 = 1024 * 1024 * 1024;
    let report = StorageReport {
        disks: vec![DiskUsage {
            drive: Drive {
                name: String::new(),
                mount: "/".into(),
                total: 500 * GIB,
                free: 200 * GIB,
            },
            games: Vec::new(),
            support: BTreeMap::from([(Holding::IroriData, 1024 * 1024)]),
        }],
        cleanups: vec![Cleanup {
            kind: CleanupKind::ArtCache,
            items: vec![CleanupItem {
                path: thumb_dir,
                bytes: 4096,
                note: ItemNote::ArtThumbnails,
            }],
        }],
    };
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.set_report_for_test(report, cx);
            p.set_tab_for_test(StorageTab::Cleanup, cx);
        });
    });
    draw_twice(&mut vcx);

    assert_eq!(
        vcx.read(|cx| panel.read(cx).active_tab()),
        StorageTab::Cleanup
    );
    assert!(vcx.debug_bounds("storage-tab-cleanup").is_some());
    assert!(vcx.debug_bounds("storage-row-art_cache").is_some());
    assert!(vcx.read(|cx| panel.read(cx).selected_cleanup_bytes()) > 0);

    // Open confirm modal via header helper -> cancel button closes cleanly.
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| p.confirm_selected_from_header(window, cx));
    });
    draw_twice(&mut vcx);
    assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));
    let cancel = vcx
        .debug_bounds("storage-cleanup-dialog-cancel")
        .expect("storage-cleanup-dialog-cancel missing");
    assert_bounds_in_viewport("storage-cleanup-dialog-cancel", cancel, 1280., 800.);

    vcx.simulate_click(cancel.center(), Modifiers::default());
    draw_twice(&mut vcx);
    assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn launch_presets_panel_renders_defaults_and_per_game_views(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (h1, _defaults_panel) = open_at(960., 600., cx, |window, cx| {
        LaunchPresetsPanel::new(FormTarget::Defaults, window, cx)
    });
    let mut vcx1 = VisualTestContext::from_window(h1, cx);
    draw_twice(&mut vcx1);
    let presets = vcx1.read(|cx| irori_ui::backend(cx).settings.launch_presets());
    if cfg!(target_os = "windows") {
        assert!(
            presets.is_empty(),
            "Windows ships no built-in launch presets by default"
        );
    } else {
        assert!(
            !presets.is_empty(),
            "built-in launch presets should exist on Linux and macOS"
        );
        assert!(
            presets.iter().any(is_per_game_oriented),
            "older-32-bit-game built-in preset should be flagged as per-game-oriented"
        );
    }
    drop(vcx1);

    let id = GameId::new(Runner::Sideload, "pass2-presets-game");
    let (h2, _game_panel) = open_at(1280., 800., cx, move |window, cx| {
        LaunchPresetsPanel::new(FormTarget::Game(id), window, cx)
    });
    let mut vcx2 = VisualTestContext::from_window(h2, cx);
    draw_twice(&mut vcx2);
}

#[gpui_kit::test]
fn winetricks_panel_renders_selectors_and_parses_verbs(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let parsed = parse_list_all(
        "===== dlls =====\nvcrun2022 Visual C++ 2022 runtime\nd3dx9 DirectX 9\n===== fonts =====\ncorefonts MS Core Fonts\n",
    );
    assert_eq!(parsed.len(), 3);
    let dlls = filter_verbs(&parsed, "vcrun", Some(VerbCategory::Dlls));
    assert_eq!(dlls.len(), 1);
    assert_eq!(parsed[dlls[0]].name, "vcrun2022");

    let id = GameId::new(Runner::Sideload, "pass2-winetricks");
    let (handle, _panel) = open_at(1280., 800., cx, move |window, cx| {
        WinetricksPanel::new(id, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);

    let quick = vcx
        .debug_bounds("winetricks-quick-runtimes")
        .expect("winetricks-quick-runtimes missing");
    let apply_profile = vcx
        .debug_bounds("winetricks-apply-profile")
        .expect("winetricks-apply-profile missing");
    assert_bounds_in_viewport("winetricks-quick-runtimes", quick, 1280., 800.);
    assert_bounds_in_viewport("winetricks-apply-profile", apply_profile, 1280., 800.);
}

#[gpui_kit::test]
fn web_debrid_panel_switches_providers_and_toggles_key_editor(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, _panel) = open_at(960., 600., cx, WebDebridPanel::new);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);

    assert!(vcx.debug_bounds("panel-web-debrid").is_some());
    assert!(vcx.debug_bounds("debrid-key-editor").is_none());

    // Switch provider to Real-Debrid via segmented capsule click.
    let rd = vcx
        .debug_bounds("debrid-provider-real_debrid")
        .expect("debrid-provider-real_debrid missing");
    vcx.simulate_click(rd.center(), Modifiers::default());
    draw_twice(&mut vcx);

    assert_eq!(
        vcx.read(|cx| irori_ui::backend(cx)
            .settings
            .app()
            .web_downloads
            .debrid_provider),
        DebridProvider::RealDebrid
    );
    for sel in [
        "debrid-key-editor",
        "field-debridApiKey",
        "debrid-verify-save",
    ] {
        let b = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} missing"));
        assert_bounds_in_viewport(sel, b, 960., 600.);
    }

    // Clicking disabled Verify & Save while input is empty does not trigger an error.
    let verify_btn = vcx.debug_bounds("debrid-verify-save").unwrap();
    vcx.simulate_click(verify_btn.center(), Modifiers::default());
    draw_twice(&mut vcx);
    assert!(vcx.debug_bounds("debrid-verify-err").is_none());

    // Switch back to Off -> editor hides cleanly.
    let off = vcx.debug_bounds("debrid-provider-off").unwrap();
    vcx.simulate_click(off.center(), Modifiers::default());
    draw_twice(&mut vcx);
    assert_eq!(
        vcx.read(|cx| irori_ui::backend(cx)
            .settings
            .app()
            .web_downloads
            .debrid_provider),
        DebridProvider::Off
    );
    assert!(vcx.debug_bounds("debrid-key-editor").is_none());
}

#[gpui_kit::test]
fn sunshine_panel_renders_cleanly_at_desktop_and_narrow_viewports(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let flatpak_status = irori_services_media_tuning::SunshineStatus {
        install: Some(irori_services_media_tuning::SunshineInstall {
            host: irori_services_media_tuning::StreamHost::Sunshine,
            config_dir: std::path::PathBuf::from(
                "/home/ana/.var/app/dev.lizardbyte.app.Sunshine/config/sunshine",
            ),
            flatpak: true,
            web_port: 47990,
        }),
        program_installed: true,
        port: 47990,
        host_flatpak: true,
        ..Default::default()
    };
    for (w, h) in [(1280., 800.), (960., 600.)] {
        let (handle, panel) = open_at(w, h, cx, SunshinePanel::new);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|_, cx| {
            panel.update(cx, |p, cx| {
                p.set_status_for_test(flatpak_status.clone(), cx);
            });
        });
        draw_twice(&mut vcx);
        for sel in ["sunshine-open", "sunshine-save-login", "sunshine-sync"] {
            let b = vcx
                .debug_bounds(sel)
                .unwrap_or_else(|| panic!("{sel} missing at {w}x{h}"));
            assert_bounds_in_viewport(sel, b, w, h);
        }
    }
}

#[gpui_kit::test]
fn crash_report_sheet_loads_synthetic_file_and_formats_metadata(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    assert!(format_crash_timestamp(0).is_none());
    assert!(format_crash_timestamp(1_733_000_000).is_some());
    assert_eq!(
        upload_description_key(true),
        "settings.crash.upload_description_redacted"
    );
    assert_eq!(
        upload_description_key(false),
        "settings.crash.upload_description_raw"
    );

    let tmp = tempfile::tempdir().expect("temp dir");
    let crash_path = tmp.path().join("crash-1733000000.txt");
    std::fs::write(
        &crash_path,
        "Irori crash report\nVersion: 1.6.7\nPanic: simulated test panic at src/main.rs:1\n",
    )
    .expect("write crash file");
    assert!(crash_upload_name(&crash_path).contains("crash-1733000000"));

    struct BlankHost;
    impl Render for BlankHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }
    let (handle, _) = open_at(960., 600., cx, |_, _| BlankHost);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        open_crash_report_sheet(crash_path.clone(), window, cx);
    });
    for _ in 0..10 {
        draw_twice(&mut vcx);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    for id in ["crash-upload", "crash-show-file", "crash-logs"] {
        assert!(vcx.debug_bounds(id).is_some(), "missing {id} in the sheet");
    }
}

#[gpui_kit::test]
fn launch_programs_panel_validates_and_renders_entries(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    assert_eq!(
        validate_launch_program("", ""),
        Err("settings.programs.error.path")
    );
    assert_eq!(
        validate_launch_program("/usr/bin/app", "999999"),
        Err("settings.programs.error.delay")
    );
    assert_eq!(validate_launch_program("/usr/bin/app", ""), Ok(0));
    assert_eq!(validate_launch_program("/usr/bin/app", "5"), Ok(5));

    let (handle, _panel) = open_at(960., 600., cx, |window, cx| {
        irori_ui::backend(cx).settings.update_app(|a| {
            a.game.launch_programs = vec![
                LaunchProgram {
                    name: "Overlay Tool".into(),
                    path: "/opt/tools/overlay".into(),
                    args: "--quiet".into(),
                    delay_seconds: 2,
                    enabled: true,
                    in_prefix: false,
                    stop_with_game: true,
                    start_before_game: false,
                },
                LaunchProgram {
                    name: "Trainer".into(),
                    path: "/opt/tools/trainer".into(),
                    args: String::new(),
                    delay_seconds: 0,
                    enabled: false,
                    in_prefix: true,
                    stop_with_game: false,
                    start_before_game: true,
                },
            ];
        });
        LaunchProgramsPanel::new(FormTarget::Defaults, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);
}
