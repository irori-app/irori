//! UI integration tests: real views in headless windows against a backend
//! whose files live in a temporary directory.

use std::sync::OnceLock;

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, Focusable as _, TestAppContext, WindowOptions,
};
use irori_core::{GameId, Paths, Runner};
use irori_services::Backend;
use serde_json::Value;

use crate::form::{FormTarget, SettingsForm};
use crate::view::{SettingsSection, SettingsView};

/// A fresh backend per test (its event bus wakes only that test's tasks);
/// all of them share one temporary settings directory.
pub(crate) fn test_backend() -> Backend {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
}

pub(crate) fn open<V: gpui_kit::Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::Context<V>) -> V + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    // This integration test receives events from the real Tokio backend.
    cx.executor().allow_parking();
    let backend = test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
    });
    let opened = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| build(window, cx))
        })
        .expect("open window")
    });
    cx.run_until_parked();
    opened
}

#[gpui_kit::test]
fn typing_in_search_filters_fields_across_sections(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.section(), SettingsSection::General);
        assert!(v.app_form().read(cx).visible_count() >= 5);
    });

    // Focus the search field and type through the window's input path.
    cx.update_window(handle, |_, window, cx| {
        let search = view.read(cx).search_input();
        search.read(cx).focus_handle(cx).focus(window, cx);
    })
    .unwrap();
    cx.simulate_input(handle, "fsync");
    cx.run_until_parked();

    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query(), "fsync");
        assert_eq!(v.app_form().read(cx).visible_count(), 0);
        // Fsync lives in the game defaults form, not the current section.
        assert_eq!(
            v.defaults_form()
                .expect("defaults form initialized on search")
                .read(cx)
                .visible_count(),
            usize::from(cfg!(target_os = "linux"))
        );
    });

    // Opening a section clears the query and restores the section filter.
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("appearance", window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.query(), "");
        assert_eq!(v.section(), SettingsSection::Appearance);
        let form = v.app_form().read(cx);
        assert!(form.visible_count() >= 5);
    });
}

#[gpui_kit::test]
fn per_game_override_marks_and_resets(cx: &mut TestAppContext) {
    let id = GameId::new(Runner::Sideload, "ui-test-game");
    let target = FormTarget::Game(id.clone());
    let (handle, form) = open(cx, move |window, cx| SettingsForm::new(target, window, cx));
    let backend = cx.update(|cx| irori_ui::backend(cx));
    cx.update(|cx| assert_eq!(form.read(cx).overridden_count(), 0));

    cx.update_window(handle, |_, window, cx| {
        form.update(cx, |f, cx| {
            f.write_for_test("showFps", Value::Bool(true), window, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(backend.settings.overrides(&id).is_overridden("showFps"));
    assert!(!backend.settings.app().game.show_fps);
    cx.update(|cx| assert_eq!(form.read(cx).overridden_count(), 1));

    // Nested gamescope field overrides the parent key only while it differs.
    cx.update_window(handle, |_, window, cx| {
        form.update(cx, |f, cx| {
            f.write_for_test("gamescope.fpsLimiter", Value::from("60"), window, cx)
        });
    })
    .unwrap();
    assert!(backend.settings.overrides(&id).is_overridden("gamescope"));
    assert_eq!(backend.settings.game(&id).gamescope.fps_limiter, "60");

    cx.update_window(handle, |_, window, cx| {
        form.update(cx, |f, cx| {
            f.reset_for_test("gamescope.fpsLimiter", window, cx);
            f.reset_for_test("showFps", window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(backend.settings.overrides(&id).0.is_empty());
    cx.update(|cx| assert_eq!(form.read(cx).overridden_count(), 0));
}

#[gpui_kit::test]
fn store_and_platform_specific_rows_follow_their_context(cx: &mut TestAppContext) {
    use crate::registry::FieldSection;

    // A sideloaded game that isn't installed natively: no Steam runtime choice
    // and no store cloud save sync, while Ludusavi save backups apply.
    let id = GameId::new(Runner::Sideload, "ui-test-visibility");
    let target = FormTarget::Game(id);
    let (_, form) = open(cx, move |window, cx| SettingsForm::new(target, window, cx));
    cx.update(|cx| {
        form.update(cx, |f, cx| f.set_query("steam linux runtime", cx));
        assert_eq!(form.read(cx).visible_count(), 0);
        form.update(cx, |f, cx| f.set_query("sync saves now", cx));
        assert_eq!(form.read(cx).visible_count(), 0);
        form.update(cx, |f, cx| f.set_query("save backups", cx));
        assert!(form.read(cx).visible_count() >= 1);
    });

    // Without the Epic store handle the Epic group stays hidden, while the
    // controller rows are always offered.
    let (_, app_form) = open(cx, |window, cx| {
        SettingsForm::new(FormTarget::App, window, cx)
    });
    cx.update(|cx| {
        app_form.update(cx, |f, cx| f.set_query("eos overlay", cx));
        assert_eq!(app_form.read(cx).visible_count(), 0);
        app_form.update(cx, |f, cx| f.set_sections(vec![FieldSection::General], cx));
        let general = app_form.read(cx).visible_count();
        app_form.update(cx, |f, cx| f.set_query("controller", cx));
        // Overview, In-game remaps, Test, connected controllers, Big Picture on
        // controller connect, Big Screen trigger, the unified Shortcuts panel,
        // and the Steam Home button / overlay panel surface under "controller".
        assert_eq!(app_form.read(cx).visible_count(), 8);
        assert!(general > 20);
    });
}

#[gpui_kit::test]
fn the_controller_page_draws_the_button_map_and_saves_choices(cx: &mut TestAppContext) {
    use irori_settings_schema::controller_prefs::{ConfirmButton, GlyphStyle};

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("gamepad".into(), window, cx)
    });
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    let backend = cx.update(|cx| {
        assert_eq!(view.read(cx).section(), SettingsSection::Controller);
        irori_ui::backend(cx)
    });

    // Controller navigation is Big Picture + overlay only (no desktop disableController toggle).
    assert!(crate::registry::find("disableController").is_none());

    // Confirm preference, glyph style, and custom rebind all render cleanly.
    backend.settings.update_app(|s| {
        s.controller.confirm_button = ConfirmButton::East;
        s.controller.glyphs = GlyphStyle::PlayStation;
        s.controller.buttons.insert("west".into(), "menu".into());
        s.controller.buttons.insert("north".into(), "alt".into());
    });
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert_eq!(
        backend.settings.app().controller.confirm_button,
        ConfirmButton::East
    );

    backend.settings.update_app(|s| {
        s.controller = Default::default();
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn about_says_who_updates_irori(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("about".into(), window, cx)
    });
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert_eq!(view.read(cx).section(), SettingsSection::About);
        let status = irori_ui::models(cx).app_update.read(cx).status.clone();
        // Tests run from Cargo's target folder: a build from source never
        // looks for new versions, so nothing here reaches GitHub.
        assert_eq!(status.kind, irori_services::InstallKind::Source);
        assert!(!status.announce && status.available.is_none());
    });
}

#[gpui_kit::test]
fn graphics_and_artwork_tabs_draw_and_store_nested_values(cx: &mut TestAppContext) {
    use crate::registry::FieldSection;

    let id = GameId::new(Runner::Sideload, "ui-test-graphics");
    let target = FormTarget::Game(id.clone());
    let (handle, form) = open(cx, move |window, cx| SettingsForm::new(target, window, cx));
    let backend = cx.update(|cx| irori_ui::backend(cx));
    cx.update(|cx| {
        form.update(cx, |f, cx| f.set_sections(vec![FieldSection::Gpu], cx));
        // GPU/Display options show on Linux only (frame generation moved to its
        // dedicated panel; Windows per-game GPU fields live under Launch; macOS
        // has no per-game GPU selector fields).
        if cfg!(target_os = "linux") {
            assert!(form.read(cx).visible_count() >= 2);
        } else {
            assert_eq!(form.read(cx).visible_count(), 0);
        }
        form.update(cx, |f, cx| f.set_query("cover background logo", cx));
        assert_eq!(form.read(cx).visible_count(), 1);
        form.update(cx, |f, cx| {
            f.set_sections(vec![FieldSection::Gpu, FieldSection::Artwork], cx)
        });
    });
    cx.update_window(handle, |_, window, cx| {
        form.update(cx, |f, cx| {
            f.write_for_test("iroriLsfg.multiplier", Value::from(3), window, cx)
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(backend.settings.overrides(&id).is_overridden("iroriLsfg"));
    let lsfg = backend.settings.game(&id).lsfg;
    assert_eq!(
        (lsfg.multiplier, lsfg.flow_scale, lsfg.enabled),
        (3, 100, false)
    );
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

/// Runs the app until `done` holds, letting real time pass for the backend's
/// events and file watches, and the app's clock for its debounces.
fn wait_for(cx: &mut TestAppContext, mut done: impl FnMut(&mut gpui_kit::App) -> bool) -> bool {
    for _ in 0..100 {
        cx.run_until_parked();
        if cx.update(&mut done) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
    }
    false
}

#[gpui_kit::test]
fn the_wallpapers_colours_follow_the_switch_and_the_file(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    use irori_ui::theme::{Desktop, followed_desktop};

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let file = dir.join("colors.json");
    let pywal = |background: &str| {
        format!(
            r##"{{"special": {{"background": "{background}", "foreground": "#c3c5c6"}},
                "colors": {{"color4": "#5e7f8c", "color8": "#5f6a72"}}}}"##
        )
    };
    std::fs::write(&file, pywal("#0f1418")).unwrap();

    let (handle, form) = open(cx, |window, cx| {
        SettingsForm::new(FormTarget::App, window, cx)
    });
    let write = |cx: &mut TestAppContext, path: &'static str, value: Value| {
        cx.update_window(handle, |_, window, cx| {
            form.update(cx, |f, cx| f.write_for_test(path, value, window, cx))
        })
        .unwrap();
    };
    write(
        cx,
        "iroriUi.wallpaperColorsFile",
        Value::from(file.to_string_lossy().into_owned()),
    );
    // The file alone changes nothing while the switch is off.
    cx.run_until_parked();
    cx.update(|cx| assert_ne!(followed_desktop(cx), Some(Desktop::Wallpaper)));

    write(cx, "iroriUi.wallpaperColors", Value::Bool(true));
    // GPUI keeps colours as HSL, which can move a channel by one.
    let shows = |cx: &mut gpui_kit::App, hex: u32| {
        let (shown, wanted) = (cx.theme().background.to_rgb(), gpui_kit::rgb(hex));
        [shown.r - wanted.r, shown.g - wanted.g, shown.b - wanted.b]
            .iter()
            .all(|d| d.abs() < 1.5 / 255.0)
    };
    assert!(
        wait_for(cx, |cx| followed_desktop(cx) == Some(Desktop::Wallpaper)),
        "the wallpaper's colours never showed"
    );
    cx.update(|cx| {
        assert_eq!(cx.theme().theme_name().as_ref(), "Wallpaper Dark");
        assert!(shows(cx, 0x0f1418));
    });

    // pywal writes a new file and renames it over the old one.
    let partial = dir.join("colors.json.tmp");
    std::fs::write(&partial, pywal("#201010")).unwrap();
    std::fs::rename(&partial, &file).unwrap();
    assert!(
        wait_for(cx, |cx| shows(cx, 0x201010)),
        "the new wallpaper's colours never showed"
    );

    write(cx, "iroriUi.wallpaperColors", Value::Bool(false));
    write(cx, "iroriUi.wallpaperColorsFile", Value::from(""));
    assert!(
        wait_for(cx, |cx| followed_desktop(cx) != Some(Desktop::Wallpaper)),
        "turning the switch off kept the wallpaper's colours"
    );
}

#[gpui_kit::test]
fn steam_launch_panel_shows_the_games_line(cx: &mut TestAppContext) {
    let steam = tempfile::tempdir().expect("temp dir").keep();
    let user = steam.join("userdata/1234/config");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::write(
        user.join("localconfig.vdf"),
        "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"apps\" { \"620\" { \"LaunchOptions\" \"-novid %command%\" } } } } } }",
    )
    .unwrap();
    let id = GameId::new(Runner::Steam, "620");
    let data = steam.join("irori");
    let (handle, panel) = open(cx, move |window, cx| {
        let backend = irori_ui::backend(cx);
        let settings = backend.settings.clone();
        let store = crate::stores::test_steam_port(irori_steam::SteamStore::with_layout(
            backend.bus.clone(),
            std::sync::Arc::new(move || settings.app()),
            steam,
            &data,
            irori_steam_api::Endpoints::default(),
        ));
        crate::steam_launch::SteamLaunchPanel::new(id, store, window, cx)
    });
    for _ in 0..200 {
        cx.run_until_parked();
        if cx.update(|cx| panel.read(cx).state_for_test().is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    cx.update(|cx| {
        let state = panel.read(cx).state_for_test().expect("line read");
        assert_eq!(state.line.as_deref(), Some("-novid %command%"));
    });
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn steam_game_settings_show_only_what_applies(cx: &mut TestAppContext) {
    use crate::game_view::{GameSection, GameSettingsView};
    let id = GameId::new(Runner::Steam, "620");
    let (handle, view) = open(cx, move |window, cx| {
        GameSettingsView::new(id, "".into(), window, cx)
    });
    // Steam games open on Launch (Steam Play was removed).
    let first = GameSection::Launch;
    cx.update(|cx| assert_eq!(view.read(cx).section(), first));
    for hidden in ["tools", "log", "wine"] {
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_section(hidden, window, cx));
        })
        .unwrap();
        cx.update(|cx| assert_eq!(view.read(cx).section(), first, "{hidden}"));
    }
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("frame-rate", window, cx));
    })
    .unwrap();
    let expected_perf = if cfg!(target_os = "linux") {
        GameSection::DisplayPerformance
    } else {
        GameSection::PerformanceHud
    };
    cx.update(|cx| assert_eq!(view.read(cx).section(), expected_perf, "frame-rate"));
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("art", window, cx));
    })
    .unwrap();
    cx.update(|cx| assert_eq!(view.read(cx).section(), GameSection::Artwork));
}

#[gpui_kit::test]
fn windows_graphics_preference_is_stored_per_game(cx: &mut TestAppContext) {
    use crate::registry::FieldSection;

    let id = GameId::new(Runner::Sideload, "ui-test-windows-gpu");
    let target = FormTarget::Game(id.clone());
    let (handle, form) = open(cx, move |window, cx| SettingsForm::new(target, window, cx));
    let backend = cx.update(|cx| irori_ui::backend(cx));
    cx.update_window(handle, |_, window, cx| {
        form.update(cx, |f, cx| {
            f.set_sections(vec![FieldSection::Gpu], cx);
            f.write_for_test(
                "iroriWindowsGpu",
                Value::from("highPerformance"),
                window,
                cx,
            )
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(backend.settings.game(&id).windows_gpu, "highPerformance");
    assert!(
        backend
            .settings
            .overrides(&id)
            .is_overridden("iroriWindowsGpu")
    );
    // Windows shows `iroriWindowsGpu`/`iroriHideGpu`; Linux shows `iroriGpu`;
    // macOS hides Linux-only GPU selectors as hardware-blocked.
    cx.update(|cx| {
        form.update(cx, |f, cx| f.set_query("graphics card", cx));
        let visible = form.read(cx).visible_count();
        if cfg!(target_os = "macos") {
            assert_eq!(visible, 0, "{visible}");
        } else {
            assert!(visible >= 1, "{visible}");
        }
    });
}

fn sample_displays() -> irori_services::displays::DisplayReport {
    use irori_services::displays::{Display, DisplayMode, DisplayReport};
    let main = Display {
        connector: "DP-1".into(),
        name: Some("Test Monitor".into()),
        primary: true,
        enabled: true,
        current: Some(DisplayMode {
            width: 2560,
            height: 1440,
            refresh_mhz: Some(165_000),
        }),
        modes: vec![
            DisplayMode {
                width: 2560,
                height: 1440,
                refresh_mhz: Some(165_000),
            },
            DisplayMode {
                width: 1920,
                height: 1080,
                refresh_mhz: Some(60_000),
            },
        ],
        hdr_on: Some(false),
        hdr_capable: Some(true),
        ..Default::default()
    };
    let off = Display {
        connector: "HDMI-A-1".into(),
        enabled: false,
        ..Default::default()
    };
    DisplayReport {
        displays: vec![main, off],
        source: "test".into(),
        lists_modes: true,
    }
}

#[gpui_kit::test]
fn hdr_and_gamescope_fields_mention_the_displays(cx: &mut TestAppContext) {
    use crate::registry::FieldSection;

    let (handle, form) = open(cx, |window, cx| {
        SettingsForm::new(FormTarget::Defaults, window, cx)
    });
    cx.update_window(handle, |_, window, cx| {
        form.update(cx, |f, cx| {
            f.set_displays_for_test(sample_displays(), cx);
            f.set_sections(
                vec![
                    FieldSection::Wine,
                    FieldSection::Gpu,
                    FieldSection::Performance,
                ],
                cx,
            );
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.update(|cx| {
        let form = form.read(cx);
        let hdr = form.help_for_test("enableHDR");
        assert!(hdr.contains("Test Monitor") && hdr.contains("HDR"), "{hdr}");
        let width = form.help_for_test("gamescope.upscaleWidth");
        assert!(
            width.contains("Test Monitor") && width.contains("2560") && width.contains("165"),
            "{width}"
        );
        assert!(!form.help_for_test("wineVersion").contains("Test Monitor"));
    });
}

#[gpui_kit::test]
fn system_info_lists_the_displays(cx: &mut TestAppContext) {
    use std::sync::Arc;

    use irori_runtime::sysinfo::{GpuInfo, SystemInfo, UmuInfo, UmuManager};

    let (handle, view) = open(cx, |w, cx| SettingsView::new("general".into(), w, cx));
    let mut info = SystemInfo::default();
    (info.cpu.model, info.cpu.cores) = ("Intel(R) Core(TM) i5-14600K".into(), 20);
    (info.memory.total, info.memory.used) = (32 << 30, 8 << 30);
    (info.os.name, info.os.kernel) = ("CachyOS Linux".into(), "7.3.6".into());
    (info.desktop, info.session_type) = (Some("KDE".into()), Some("wayland".into()));
    (info.vulkan.loader, info.vulkan.instance_version) = (true, Some("1.4.363".into()));
    (info.software.wine, info.software.umu) = (
        Some("wine-11.22".into()),
        Some(UmuInfo {
            version: Some("1.4.3".into()),
            manager: UmuManager::Heroic,
        }),
    );
    info.gpus = vec![
        GpuInfo {
            slot: "0000:03:00.0".into(),
            vendor_id: "1002".into(),
            device_id: "7550".into(),
            vendor_name: Some("Advanced Micro Devices, Inc. [AMD/ATI]".into()),
            device_name: Some("Navi 48 [Radeon RX 9070]".into()),
            driver: Some("amdgpu".into()),
            boot_vga: true,
            ..Default::default()
        },
        GpuInfo {
            vendor_name: Some("Intel".into()),
            device_name: Some("UHD 770".into()),
            ..Default::default()
        },
    ];
    let sample_info = Arc::new(info);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.show_sysinfo_for_test(sample_info, Arc::new(sample_displays()), window, cx)
        });
        window.refresh();
        let _ = window.draw(cx);
        // Exercise expanded PCI details, display modes, and third-party credits.
        let about_panel = view.read(cx).about_system_panel().clone();
        about_panel.update(cx, |panel, cx| panel.expand_disclosures_for_test(cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.update(|cx| assert_eq!(view.read(cx).section(), SettingsSection::About));
    let report = sample_displays();
    let (hdr_label, hdr_tone) = crate::displays::hdr_badge(&report.displays[0]).unwrap();
    assert!(hdr_label.contains("HDR"), "{hdr_label}");
    assert_eq!(hdr_tone, crate::displays::CapabilityTone::Muted);
    assert!(crate::displays::hdr_badge(&report.displays[1]).is_none());
    let current = report.displays[0].current.as_ref().unwrap();
    let compact = crate::displays::mode_compact(current);
    assert!(
        compact.contains("2560") && compact.contains("165"),
        "{compact}"
    );
    let entries = crate::displays::mode_size_entries(&report.displays[0]);
    assert_eq!(entries.len(), 2);
    assert!(entries[0].2, "active resolution should be flagged current");
    assert!(entries[1].0.contains("1920"), "{entries:?}");
}

#[gpui_kit::test]
fn about_system_renders_icd_vulkan_version_and_copies_synchronously(cx: &mut TestAppContext) {
    use std::sync::Arc;

    use irori_runtime::sysinfo::SystemInfo;

    let (handle, view) = open(cx, |w, cx| SettingsView::new("general".into(), w, cx));
    let mut info = SystemInfo::default();
    (info.cpu.model, info.cpu.cores) = ("AMD Ryzen 7 9800X3D".into(), 16);
    (info.os.name, info.os.kernel) = ("Fedora Linux".into(), "6.14.0".into());
    info.vulkan.loader = true;
    info.vulkan.icds = vec!["nvidia_icd.json".into()];
    info.vulkan.icd_api_version = Some("1.4.303".into());
    let sample_info = Arc::new(info);
    let formatted =
        crate::about_system::format_sysinfo_report(&sample_info, Some(&sample_displays()));
    assert!(
        formatted.contains("Vulkan: available (ICD 1.4.303)\n"),
        "{formatted}"
    );

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.show_sysinfo_for_test(sample_info, Arc::new(sample_displays()), window, cx)
        });
        window.refresh();
        let _ = window.draw(cx);
        let about_panel = view.read(cx).about_system_panel().clone();
        about_panel.update(cx, |panel, cx| {
            // Copying with Vulkan unavailable verifies synchronous clipboard
            // population without spawning vulkaninfo.
            let mut no_vk = SystemInfo::default();
            no_vk.cpu.model = "Test CPU".into();
            no_vk.cpu.cores = 8;
            no_vk.vulkan.icd_api_version = Some("1.4.303".into());
            panel.show_sysinfo_for_test(Arc::new(no_vk), Arc::new(sample_displays()), cx);
            panel.copy_sysinfo(window, cx);
            assert!(panel.copied_sysinfo);
        });
    })
    .unwrap();

    let copied = cx
        .update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap_or_default();
    assert!(copied.contains("CPU: 8x Test CPU"), "{copied}");
    assert!(copied.contains("Vulkan: not available\n"), "{copied}");
    assert!(!irori_runtime::sysinfo::has_probed_vulkan_details());
}

#[gpui_kit::test]
fn renodx_links_map_to_the_dedicated_reshade_section(cx: &mut TestAppContext) {
    use crate::game_view::{GameSection, GameSettingsView};
    assert_eq!(
        GameSection::from_id("reshade"),
        Some(GameSection::ShadersHdr)
    );
    assert_eq!(
        GameSection::from_id("renodx"),
        Some(GameSection::ShadersHdr)
    );
    assert_eq!(GameSection::from_id("hdr"), Some(GameSection::ShadersHdr));
    // A game the backend doesn't know cannot host ReShade, so opening "renodx"
    // falls back cleanly without touching the network.
    let id = GameId::new(Runner::Sideload, "renodx-ui-test");
    let (handle, view) = open(cx, move |window, cx| {
        GameSettingsView::new(id, "renodx".into(), window, cx)
    });
    let expected = if cfg!(windows) {
        GameSection::Launch
    } else {
        GameSection::Wine
    };
    cx.update(|cx| assert_eq!(view.read(cx).section(), expected));
    cx.update_window(handle, |_, window, cx| {
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn settings_subtabs_switch_and_draw(cx: &mut TestAppContext) {
    use crate::backup::BackupTab;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    for tab in ["app", "library", "downloads", "integrations"] {
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_subtab_for_test(tab, window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.update(|cx| {
            assert!(!view.read(cx).app_form().read(cx).visible_paths().is_empty());
        });
    }

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("game-defaults", window, cx));
    })
    .unwrap();
    let defaults_tabs = crate::layout::supported_defaults_tabs();
    assert!(!defaults_tabs.is_empty());
    for tab in defaults_tabs {
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_subtab_for_test(tab.id, window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        cx.update(|cx| {
            assert!(
                !view
                    .read(cx)
                    .defaults_form()
                    .expect("defaults form initialized")
                    .read(cx)
                    .visible_paths()
                    .is_empty(),
                "{}",
                tab.id
            );
        });
    }

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("appearance", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.update(|cx| {
        let paths = view.read(cx).app_form().read(cx).visible_paths();
        assert!(paths.contains(&"iroriUi.themeName"));
        assert!(paths.contains(&"iroriUi.accentColor"));
        assert!(paths.contains(&"panel.library-look-shortcut"));
    });

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("backup", window, cx));
    })
    .unwrap();
    for tab in [BackupTab::Saves, BackupTab::Library, BackupTab::Sync] {
        cx.update_window(handle, |_, window, cx| {
            let panel = view.read(cx).backup_panel().clone();
            panel.update(cx, |p, cx| p.set_tab_for_test(tab, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn the_quick_launcher_row_shows_each_way_to_open_it(cx: &mut TestAppContext) {
    use irori_services_media_tuning::QuickLaunchShortcut;
    use irori_services_media_tuning::replay::bindings::{Binding, Compositor, Program};

    use crate::quick_launch::QuickLaunchPanel;

    let (handle, panel) = open(cx, |_, cx| QuickLaunchPanel::new(cx));
    let sway = Binding::quick_launch(Some(Compositor::Sway), &Program(vec!["irori".into()]));
    for state in [
        QuickLaunchShortcut::Off,
        QuickLaunchShortcut::Keys(Some("Ctrl+Alt+K".into())),
        QuickLaunchShortcut::Keys(Some(String::new())),
        QuickLaunchShortcut::Keys(None),
        QuickLaunchShortcut::Commands(sway.clone()),
        QuickLaunchShortcut::Unavailable,
    ] {
        cx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| p.set_state(state, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    }
    // Copy puts Sway's exact line on the clipboard.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.copy(sway.lines.clone(), window, cx))
    })
    .unwrap();
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some("bindsym Ctrl+Mod1+k exec irori --quick-launch".to_string())
    );
}

#[gpui_kit::test]
fn dependent_fields_hide_when_parent_is_off_and_show_in_search(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("downloads".into(), window, cx)
    });
    cx.update(|cx| {
        let paths = view.read(cx).app_form().read(cx).visible_paths();
        assert!(paths.contains(&"autoUpdateGames"));
        assert!(!paths.contains(&"iroriAutoUpdateFrom"));
        assert!(!paths.contains(&"iroriAutoUpdateUntil"));
    });

    // Global search still surfaces dependent fields even when the parent toggle is off.
    cx.update_window(handle, |_, window, cx| {
        let search = view.read(cx).search_input();
        search.read(cx).focus_handle(cx).focus(window, cx);
    })
    .unwrap();
    cx.simulate_input(handle, "automatic updates from");
    cx.run_until_parked();
    cx.update(|cx| {
        let paths = view.read(cx).app_form().read(cx).visible_paths();
        assert!(paths.contains(&"iroriAutoUpdateFrom"));
    });

    // Clear search and enable the parent toggle; dependent rows appear.
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("downloads", window, cx));
        let form = view.read(cx).app_form().clone();
        form.update(cx, |f, cx| {
            f.write_for_test("autoUpdateGames", Value::Bool(true), window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let paths = view.read(cx).app_form().read(cx).visible_paths();
        assert!(paths.contains(&"iroriAutoUpdateFrom"));
        assert!(paths.contains(&"iroriAutoUpdateUntil"));
    });

    // Restore original value to keep shared test backend clean.
    cx.update_window(handle, |_, window, cx| {
        let form = view.read(cx).app_form().clone();
        form.update(cx, |f, cx| {
            f.write_for_test("autoUpdateGames", Value::Bool(false), window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();

    // Appearance background picture field hides unless Background is "picture".
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_section("appearance", window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let paths = view.read(cx).app_form().read(cx).visible_paths();
        assert!(!paths.contains(&"iroriUi.libraryBackgroundPicture"));
    });
    cx.update_window(handle, |_, window, cx| {
        let form = view.read(cx).app_form().clone();
        form.update(cx, |f, cx| {
            f.write_for_test(
                "iroriUi.libraryBackground",
                Value::from("picture"),
                window,
                cx,
            );
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let paths = view.read(cx).app_form().read(cx).visible_paths();
        assert!(paths.contains(&"iroriUi.libraryBackgroundPicture"));
    });
    cx.update_window(handle, |_, window, cx| {
        let form = view.read(cx).app_form().clone();
        form.update(cx, |f, cx| {
            f.write_for_test("iroriUi.libraryBackground", Value::from("none"), window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn settings_options_are_directly_visible_without_more_options_disclosure(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("downloads".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    // Previously collapsed options under General -> Downloads render immediately.
    assert!(vcx.debug_bounds("row-checkForUpdatesOnStartup").is_some());
    assert!(vcx.debug_bounds("updates-open-about").is_some());
    assert!(vcx.debug_bounds("row-checkUpdatesInterval").is_none());
    assert!(vcx.debug_bounds("row-iroriNetworkTimeout").is_none());
    assert!(vcx.debug_bounds("row-maxWorkers").is_none());
    assert!(
        vcx.debug_bounds("row-iroriWebDownloads.maxConcurrent")
            .is_none()
    );

    // Theme is visible first. Interface options are one tab away.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("appearance", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("row-iroriUi.wallpaperColors").is_some());
    let tab = vcx.debug_bounds("look-tab-1").unwrap();
    vcx.simulate_click(tab.center(), Default::default());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("row-iroriUi.libraryBackground").is_some());
    let tab = vcx.debug_bounds("look-tab-2").unwrap();
    vcx.simulate_click(tab.center(), Default::default());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("row-iroriUi.coverHover").is_some());

    // Game defaults -> Launch options render directly without a disclosure toggle.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("defaults/launch", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("row-launcherArgs").is_some());
    assert!(vcx.debug_bounds("row-verboseLogs").is_some());

    // Saves & backup -> Game saves renders main options directly while keeping
    // the custom Ludusavi program path tucked inside its disclosure row when empty.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("saves", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(
        vcx.debug_bounds("backup-ludusavi-path-disclosure")
            .is_some()
    );
    assert!(vcx.debug_bounds("row-iroriLudusaviPath").is_none());
    assert!(vcx.debug_bounds("row-iroriLudusaviBackupPath").is_some());
    assert!(vcx.debug_bounds("pair-iroriLudusaviFullLimit").is_some());

    // Global search still draws the field immediately.
    vcx.update_window(handle, |_, window, cx| {
        let search = view.read(cx).search_input();
        search.read(cx).focus_handle(cx).focus(window, cx);
    })
    .unwrap();
    vcx.simulate_input("check for game updates");
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("row-checkForUpdatesOnStartup").is_some());
}

#[gpui_kit::test]
fn game_settings_view_keeps_full_layout_unchanged(cx: &mut TestAppContext) {
    use crate::game_view::GameSettingsView;

    let id = GameId::new(Runner::Sideload, "ui-test-game-full-layout");
    let (handle, view) = open(cx, move |window, cx| {
        GameSettingsView::new(id, "wine".into(), window, cx)
    });
    cx.update(|cx| {
        assert!(!view.read(cx).form().read(cx).is_compact());
    });
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn tooltips_draw_on_settings_rows_pairs_and_per_game_view(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;

    use crate::game_view::GameSettingsView;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_subtab_for_test("library", window, cx));
        let app_form = view.read(cx).app_form().clone();
        app_form.update(cx, |f, cx| {
            f.write_for_test("autoUpdateGames", Value::Bool(true), window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("row-panel.libraryFolders").is_some());
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_subtab_for_test("downloads", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("pair-iroriAutoUpdateFrom").is_some());

    for section in ["defaults", "appearance", "advanced", "saves"] {
        vcx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_section(section, window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        vcx.run_until_parked();
    }

    let id = GameId::new(Runner::Sideload, "ui-test-game-tooltips");
    let (game_handle, game_view) = open(cx, move |window, cx| {
        GameSettingsView::new(id, "wine".into(), window, cx)
    });
    for tab in ["wine", "performance", "gpu", "launch", "saves", "art"] {
        cx.update_window(game_handle, |_, window, cx| {
            game_view.update(cx, |v, cx| v.set_section(tab, window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn downloads_settings_shortcut_opens_downloads_subtab(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    // Move to another General sub-tab first, then open "downloads" via the shortcut route.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_subtab_for_test("window", window, cx);
            v.set_section("downloads", window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::General
    );
    assert!(
        vcx.debug_bounds("row-maxDownloadSpeed").is_some(),
        "download speed setting should be visible on the Downloads sub-tab"
    );
    assert!(
        vcx.debug_bounds("row-autoUpdateGames").is_some(),
        "auto-update settings should be visible on the Downloads sub-tab"
    );
}

#[gpui_kit::test]
fn general_redesign_controls_and_logs_toggle_render(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    // App: quick launch panel hides while quickLaunchShortcut is off.
    assert!(vcx.debug_bounds("row-panel.quick_launch").is_none());

    // Storage: unified install folders show Change... on Default and hide Move when < 2 folders.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("storage/folders", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("library-folder-change-default").is_some());
    assert!(vcx.debug_bounds("library-folder-move-0").is_none());

    // Downloads: speed presets and segmented network mode control render cleanly.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("general/downloads", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("speed-preset-15360").is_some());
    assert!(vcx.debug_bounds("network-mode-offline").is_none());

    // General: achievement notices are ON by default so detail chips render immediately,
    // and disappear when turned off.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("general/app", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("row-iroriNotificationTime").is_none());
    assert!(vcx.debug_bounds("panel-achievement-details").is_some());
    assert!(vcx.debug_bounds("ach-chip-rarity").is_some());
    vcx.update_window(handle, |_, window, cx| {
        let form = view.read(cx).app_form().clone();
        form.update(cx, |f, cx| {
            f.write_for_test("iroriAchievementNotices", Value::Bool(false), window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("panel-achievement-details").is_none());
    vcx.update_window(handle, |_, window, cx| {
        let form = view.read(cx).app_form().clone();
        form.update(cx, |f, cx| {
            f.write_for_test("iroriAchievementNotices", Value::Bool(true), window, cx);
        });
    })
    .unwrap();

    // Logs: simplified hub renders the unified viewer; show-on-launch lives in Advanced.
    assert!(crate::registry::find("iroriShowLogOnLaunch").is_some());
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("logs", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("logs-hub-viewer").is_some());
    assert!(vcx.debug_bounds("unified-log-viewer").is_some());
}

#[gpui_kit::test]
fn app_update_panel_draws_all_states_and_clears_restarting_on_failure(cx: &mut TestAppContext) {
    use irori_services::{
        AppUpdateStatus, InstallKind, Release, SelfInstall, SelfUpdateChannel, SystemPackageManager,
    };

    let (handle, panel) = open(cx, |_, cx| crate::app_update::AppUpdatePanel::new(cx));
    let release = Release {
        summary: None,
        version: "9.9.9".into(),
        url: "https://github.com/irori-app/irori/releases/tag/v9.9.9".into(),
    };
    let cases = [
        AppUpdateStatus {
            current_summary: None,
            current: "1.2.0".into(),
            kind: InstallKind::Manual,
            self_update_channel: Some(SelfUpdateChannel::AppImage),
            available: Some(release.clone()),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::Downloading { percent: Some(45) },
            can_run_in_terminal: false,
        },
        AppUpdateStatus {
            current_summary: None,
            current: "1.2.0".into(),
            kind: InstallKind::Manual,
            self_update_channel: Some(SelfUpdateChannel::AppImage),
            available: Some(release.clone()),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::RolledBack {
                version: "9.9.9".into(),
            },
            can_run_in_terminal: false,
        },
        AppUpdateStatus {
            current_summary: None,
            current: "1.2.0".into(),
            kind: InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
            self_update_channel: None,
            available: Some(release.clone()),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::Unavailable,
            can_run_in_terminal: true,
        },
        AppUpdateStatus {
            current_summary: None,
            current: "1.2.0".into(),
            kind: InstallKind::Flatpak,
            self_update_channel: None,
            available: None,
            dismissed: false,
            announce: false,
            updated: false,
            checking: false,
            checked_at: None,
            install: SelfInstall::Unavailable,
            can_run_in_terminal: false,
        },
        AppUpdateStatus {
            current_summary: None,
            current: "1.2.0".into(),
            kind: InstallKind::Manual,
            self_update_channel: Some(SelfUpdateChannel::Tarball),
            available: Some(release),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::Ready {
                version: "9.9.9".into(),
            },
            can_run_in_terminal: false,
        },
    ];
    for status in cases {
        cx.update_window(handle, |_, window, cx| {
            let app_update = irori_ui::models(cx).app_update.clone();
            app_update.update(cx, |m, cx| {
                m.status = status;
                cx.notify();
            });
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    }

    // Triggering restart with no staged record on disk must fail and reset
    // shared `restarting` back to false rather than staying stuck in loading state.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.trigger_restart_for_test(window, cx));
        assert!(irori_ui::models(cx).app_update.read(cx).restarting);
    })
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while cx.update(|cx| irori_ui::models(cx).app_update.read(cx).restarting)
        && std::time::Instant::now() < deadline
    {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        !cx.update(|cx| irori_ui::models(cx).app_update.read(cx).restarting),
        "restarting state must clear after a failed restart"
    );
}

#[gpui_kit::test]
fn performance_optiscaler_and_replay_subtabs_render_cleanly(cx: &mut TestAppContext) {
    use crate::game_view::{GameSection, GameSettingsView};

    let id = GameId::new(Runner::Sideload, "ui-test-perf-tabs");
    let (handle, view) = open(cx, move |window, cx| {
        GameSettingsView::new(id, "hud".into(), window, cx)
    });
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        cx.update(|cx| assert_eq!(view.read(cx).section(), GameSection::PerformanceHud));
    }
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("replay", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    if cfg!(target_os = "linux") {
        cx.update(|cx| assert_eq!(view.read(cx).section(), GameSection::Replay));
    }

    let (d_handle, d_view) = open(cx, |window, cx| {
        SettingsView::new("game-defaults".into(), window, cx)
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(d_handle, cx);
    for tab in crate::layout::supported_defaults_tabs() {
        vcx.update_window(d_handle, |_, window, cx| {
            d_view.update(cx, |v, cx| v.set_subtab_for_test(tab.id, window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(vcx.debug_bounds("game-defaults-related").is_none());
    }
    vcx.read(|cx| {
        let paths = d_view
            .read(cx)
            .defaults_form()
            .expect("defaults form initialized")
            .read(cx)
            .visible_paths();
        assert!(!paths.contains(&"panel.optiscaler"));
    });
}

#[gpui_kit::test]
fn game_defaults_redesign_layout_and_saves_consolidation(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;

    let tabs: Vec<_> = crate::layout::DEFAULTS_TABS.iter().map(|t| t.id).collect();
    assert_eq!(
        tabs,
        ["wine", "launch", "performance", "gamescope", "replay"]
    );

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("game-defaults".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("game-defaults-summary").is_none());
    assert!(vcx.debug_bounds("game-defaults-related").is_none());

    // Replay tab keeps the master toggle ahead of the recorder status row.
    if cfg!(target_os = "linux") {
        vcx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_subtab_for_test("replay", window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        vcx.read(|cx| {
            let paths = view
                .read(cx)
                .defaults_form()
                .expect("defaults form initialized")
                .read(cx)
                .visible_paths();
            assert_eq!(paths.first().copied(), Some("iroriReplay.enabled"));
            assert_eq!(paths.get(1).copied(), Some("panel.replay"));
        });
    }

    // Global save defaults now live on Settings -> Saves & backup instead of a
    // duplicate Game defaults sub-tab.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("saves", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.read(|cx| assert_eq!(view.read(cx).section(), SettingsSection::Backup));
    assert!(vcx.debug_bounds("row-autoSyncSaves").is_some());
    assert!(vcx.debug_bounds("row-iroriLudusaviAutoBackup").is_some());
    assert!(vcx.debug_bounds("row-iroriLudusaviInterval").is_some());
}

#[gpui_kit::test]
fn embedded_management_sections_mount_lazily_and_render(cx: &mut TestAppContext) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gpui_kit::{
        InteractiveElement as _, IntoElement, Render, Styled as _, VisualTestContext, div,
    };

    struct StubView(&'static str);
    impl Render for StubView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let selector = self.0;
            div().size_full().debug_selector(move || selector.into())
        }
    }

    let wine_calls = Arc::new(AtomicUsize::new(0));
    let emulators_calls = Arc::new(AtomicUsize::new(0));

    let (handle, view) = open(cx, {
        let wine_calls = wine_calls.clone();
        let emulators_calls = emulators_calls.clone();
        move |window, cx| {
            irori_ui::hooks::install(
                irori_ui::hooks::Hooks {
                    wine_manager_view: Some(Arc::new(move |_, cx| {
                        wine_calls.fetch_add(1, Ordering::Relaxed);
                        cx.new(|_| StubView("stub-wine")).into()
                    })),
                    emulators_view: Some(Arc::new(move |_, cx| {
                        emulators_calls.fetch_add(1, Ordering::Relaxed);
                        cx.new(|_| StubView("stub-emulators")).into()
                    })),
                    ..Default::default()
                },
                cx,
            );
            SettingsView::new("general".into(), window, cx)
        }
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    // Opening General must not eagerly build management views.
    assert_eq!(wine_calls.load(Ordering::Relaxed), 0);
    assert_eq!(emulators_calls.load(Ordering::Relaxed), 0);

    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("emulators", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::Emulators
    );
    assert!(vcx.debug_bounds("stub-emulators").is_some());
    assert_eq!(emulators_calls.load(Ordering::Relaxed), 1);

    if SettingsSection::WineManager.supported_on_host() {
        vcx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_section("wine-manager", window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert_eq!(
            vcx.read(|cx| view.read(cx).section()),
            SettingsSection::WineManager
        );
        assert!(vcx.debug_bounds("stub-wine").is_some());
        assert_eq!(wine_calls.load(Ordering::Relaxed), 1);
    }

    // Revisiting Emulators reuses the cached view instead of rebuilding it.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("emulators", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert_eq!(emulators_calls.load(Ordering::Relaxed), 1);
    assert!(vcx.debug_bounds("stub-emulators").is_some());

    // Legacy "accounts" section route redirects cleanly to Route::Stores.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("accounts", window, cx));
    })
    .unwrap();
    assert_eq!(
        vcx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone()),
        irori_ui::Route::Stores
    );

    // Search surfaces embedded pages and the top-level Stores page via keywords.
    let mut search_cases = vec![
        ("epic", "search-page-stores"),
        ("roms", "search-page-emulators"),
    ];
    if SettingsSection::WineManager.supported_on_host() {
        search_cases.push(("proton", "search-page-wine-manager"));
    }
    for (query, page_id) in search_cases {
        vcx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_section("general", window, cx));
            let search = view.read(cx).search_input();
            search.read(cx).focus_handle(cx).focus(window, cx);
        })
        .unwrap();
        vcx.simulate_input(query);
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert_eq!(vcx.read(|cx| view.read(cx).query().to_string()), query);
        assert!(
            vcx.debug_bounds(page_id).is_some(),
            "expected search result button {page_id} for query {query}"
        );
    }
}

#[gpui_kit::test]
fn settings_search_finds_every_section_with_keywords_and_accents(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for (query, page_id) in [
        ("báckup", "search-page-backup"),
        ("game defaults", "search-page-game-defaults"),
        ("ludusavi", "search-page-backup"),
        ("appêarance", "search-page-appearance"),
        ("gamepad", "search-page-controller"),
        ("autostart", "search-page-general"),
        ("launchbox", "search-page-media"),
        ("screenscraper", "search-page-media"),
        ("steamgriddb", "search-page-media"),
    ] {
        vcx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_section("general", window, cx));
            let search = view.read(cx).search_input();
            search.read(cx).focus_handle(cx).focus(window, cx);
        })
        .unwrap();
        vcx.simulate_input(query);
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(
            vcx.debug_bounds(page_id).is_some(),
            "expected {page_id} for query {query:?}"
        );
    }
}

#[gpui_kit::test]
fn unified_saves_backup_draws_all_tabs_routes_and_danger_zone(cx: &mut TestAppContext) {
    use crate::backup::BackupTab;
    use gpui_kit::VisualTestContext;
    use irori_settings_schema::SyncMode;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("backup".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // All three status-card tabs draw on the unified page.
    for id in ["backup-tab-saves", "backup-tab-library", "backup-tab-sync"] {
        assert!(vcx.debug_bounds(id).is_some(), "missing tab card {id}");
    }

    // Legacy route aliases and sub-tab routes open the right tabs.
    for (route, expected_tab) in [
        ("saves", BackupTab::Saves),
        ("backup/sync", BackupTab::Sync),
        ("backup/export", BackupTab::Library),
        ("backup/library", BackupTab::Library),
    ] {
        vcx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_section(route, window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert_eq!(
            vcx.read(|cx| view.read(cx).section()),
            SettingsSection::Backup
        );
        assert_eq!(
            vcx.read(|cx| view.read(cx).backup_panel().read(cx).tab_for_test()),
            expected_tab,
            "route {route}"
        );
    }

    // Deep-link to a Ludusavi field opens the Saves tab and highlights it directly.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:iroriLudusaviPath", window, cx)
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| view
            .read(cx)
            .backup_panel()
            .read(cx)
            .highlighted_field_for_test()),
        Some("iroriLudusaviPath")
    );
    assert!(vcx.debug_bounds("row-iroriLudusaviPath").is_some());
    assert!(vcx.debug_bounds("pair-iroriLudusaviFullLimit").is_some());

    // Library backup opens the Save copy to file modal; Reset all settings moved to Advanced.
    vcx.update_window(handle, |_, window, cx| {
        let panel = view.read(cx).backup_panel().clone();
        panel.update(cx, |p, cx| {
            p.set_tab_for_test(BackupTab::Library, cx);
            p.set_included_open_for_test(true, cx);
            p.set_manual_save_for_test(true, window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-manual-save-panel").is_some());
    assert!(vcx.debug_bounds("row-action.reset-settings").is_none());
    vcx.update_window(handle, |_, window, cx| {
        let panel = view.read(cx).backup_panel().clone();
        panel.update(cx, |p, cx| {
            p.set_manual_save_for_test(false, window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("backup-manual-save-panel").is_none());

    // Reset all settings now lives in Advanced, and deep-link opens it directly.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:action.reset-settings", window, cx)
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::General
    );
    assert!(vcx.debug_bounds("row-action.reset-settings").is_some());

    // Search keywords for reset/factory/redefinir surface Advanced, while ludusavi surfaces Saves & backup.
    for (query, expected_btn) in [
        ("reset", "search-page-general"),
        ("factory", "search-page-general"),
        ("redefinir", "search-page-general"),
        ("ludusavi", "search-page-backup"),
    ] {
        vcx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_section("general", window, cx));
            let search = view.read(cx).search_input();
            search.read(cx).focus_handle(cx).focus(window, cx);
        })
        .unwrap();
        vcx.simulate_input(query);
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(
            vcx.debug_bounds(expected_btn).is_some(),
            "expected {expected_btn} for query {query}"
        );
    }

    // Sync renders cleanly across all five transport modes.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("backup/sync", window, cx));
    })
    .unwrap();
    for mode in [
        SyncMode::Off,
        SyncMode::Folder,
        SyncMode::Webdav,
        SyncMode::Rclone,
        SyncMode::GoogleDrive,
    ] {
        vcx.update_window(handle, |_, window, cx| {
            let sync = view.read(cx).backup_panel().read(cx).sync_panel_for_test();
            sync.update(cx, |s, cx| s.set_mode_for_test(mode, window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    }
    assert!(
        vcx.debug_bounds("sync-mode-4").is_some(),
        "Google Drive mode option must render in Sync"
    );
    assert!(
        vcx.debug_bounds("sync-gdrive-signed-out").is_some()
            || vcx.debug_bounds("sync-gdrive-signed-in").is_some(),
        "Google Drive panel content must render when SyncMode::GoogleDrive is active"
    );
    vcx.update_window(handle, |_, window, cx| {
        let sync = view.read(cx).backup_panel().read(cx).sync_panel_for_test();
        sync.update(cx, |s, cx| s.set_mode_for_test(SyncMode::Off, window, cx));
    })
    .unwrap();
}

#[gpui_kit::test]
fn field_and_subtab_deep_links_open_expand_and_highlight(cx: &mut TestAppContext) {
    use crate::backup::BackupTab;
    use gpui_kit::VisualTestContext;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("appearance".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // Deep-link jumps to General -> Downloads and highlights row-checkForUpdatesOnStartup directly.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:checkForUpdatesOnStartup", window, cx)
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::General
    );
    assert_eq!(
        vcx.read(|cx| view
            .read(cx)
            .app_form()
            .read(cx)
            .highlighted_field_for_test()),
        Some("checkForUpdatesOnStartup")
    );
    assert!(
        vcx.debug_bounds("row-checkForUpdatesOnStartup").is_some(),
        "deep-link must render row-checkForUpdatesOnStartup directly"
    );

    // Dependent field hidden behind a disabled parent falls back to search query.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:iroriAutoUpdateFrom", window, cx)
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert!(
        !vcx.read(|cx| view.read(cx).query().is_empty()),
        "hidden dependent field deep-link should fall back to search mode"
    );
    assert!(vcx.read(|cx| {
        view.read(cx)
            .app_form()
            .read(cx)
            .visible_paths()
            .contains(&"iroriAutoUpdateFrom")
    }));

    // Sub-tab deep-links for Backup › Sync and Backup › Export.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("backup/sync", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::Backup
    );
    assert_eq!(
        vcx.read(|cx| view.read(cx).backup_panel().read(cx).tab_for_test()),
        BackupTab::Sync
    );

    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("backup/export", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert_eq!(
        vcx.read(|cx| view.read(cx).backup_panel().read(cx).tab_for_test()),
        BackupTab::Library
    );
}

#[gpui_kit::test]
fn game_settings_search_surfaces_non_form_pages(cx: &mut TestAppContext) {
    use std::sync::{Arc, Mutex};

    use crate::game_view::GameSettingsView;
    use gpui_kit::VisualTestContext;

    cx.executor().allow_parking();
    let _ = test_backend();
    let tmp = tempfile::tempdir().expect("temp dir");
    let rom = tmp.path().join("chrono.sfc");
    std::fs::write(&rom, b"test-rom").expect("write rom");
    let cfg_dir = tmp.path().join("emu-cfg");
    let cache_dir = tmp.path().join("emu-cache");
    std::fs::create_dir_all(&cfg_dir).expect("cfg dir");
    std::fs::create_dir_all(&cache_dir).expect("cache dir");

    let slot: Arc<Mutex<Option<Arc<irori_emulation::EmulationStore>>>> = Arc::default();
    let slot_in = slot.clone();
    let backend = Backend::start_for_tests(move |bus, settings| {
        let store = irori_emulation::EmulationStore::with_dirs(bus, settings, cfg_dir, cache_dir);
        *slot_in.lock().expect("store slot") = Some(store.clone());
        vec![store]
    })
    .expect("backend");
    let store = slot.lock().expect("store slot").clone().expect("store");
    let id = backend
        .runtime()
        .block_on(store.add_game(&rom, Some("snes"), Some("Chrono Trigger".into())))
        .expect("add rom");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while backend.game(&id).is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        backend.game(&id).is_some(),
        "backend never indexed the test ROM"
    );

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
            cx.new(|cx| GameSettingsView::new(id, "wine".into(), window, cx))
        })
        .expect("open window")
    });
    cx.run_until_parked();
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // Emulation ROMs do not use Wine/Proton, so Wine and Tools are hidden.
    vcx.read(|cx| {
        assert_eq!(
            view.read(cx).section(),
            crate::game_view::GameSection::Launch
        );
    });
    // `Changed` is hidden from search until at least one setting differs from defaults.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("launch", window, cx));
        let search = view.read(cx).search_input();
        search.read(cx).focus_handle(cx).focus(window, cx);
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    vcx.simulate_input("changed");
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    assert!(
        vcx.debug_bounds("search-game-page-changed").is_none(),
        "Changed must stay hidden in search when no setting is overridden"
    );

    // Once a setting is overridden, both Log and Changed surface in search.
    vcx.update_window(handle, |_, window, cx| {
        let gid = view.read(cx).game_id().clone();
        irori_ui::backend(cx).settings.set_game_value(
            &gid,
            "launcherArgs",
            Some(serde_json::json!("-test")),
        );
        view.update(cx, |v, cx| v.set_section("launch", window, cx));
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    for (query, selector) in [
        ("log", "search-game-page-log"),
        ("changed", "search-game-page-changed"),
    ] {
        let focused_before = vcx
            .update_window(handle, |_, window, cx| {
                view.update(cx, |v, cx| v.set_section("launch", window, cx));
                let search = view.read(cx).search_input();
                search.read(cx).focus_handle(cx).focus(window, cx);
                window.refresh();
                window.draw(cx).clear(cx);
                search.read(cx).focus_handle(cx).is_focused(window)
            })
            .unwrap();
        vcx.simulate_input(query);
        vcx.run_until_parked();
        let (actual, known, section, focused_after) = vcx
            .update_window(handle, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                let v = view.read(cx);
                let search = v.search_input();
                (
                    search.read(cx).value().to_string(),
                    irori_ui::backend(cx).game(v.game_id()).is_some(),
                    v.section(),
                    search.read(cx).focus_handle(cx).is_focused(window),
                )
            })
            .unwrap();
        assert!(
            vcx.debug_bounds(selector).is_some(),
            "expected {selector} in GameSettingsView search for {query:?} (search={actual:?}, known={known}, section={section:?}, focused={focused_before}->{focused_after})"
        );
    }
    // Searching "winetricks" on an Emulation ROM must not surface Tools.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("launch", window, cx));
        let search = view.read(cx).search_input();
        search.read(cx).focus_handle(cx).focus(window, cx);
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    vcx.simulate_input("winetricks");
    vcx.run_until_parked();
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    assert!(
        vcx.debug_bounds("search-game-page-tools").is_none(),
        "Emulation ROMs must not surface Wine Tools in search"
    );
}

#[gpui_kit::test]
fn search_catalog_exposes_entries_and_hides_secrets_in_preview(cx: &mut TestAppContext) {
    let (_, _) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    cx.update(|cx| {
        let entries = crate::search_catalog::searchable_settings(cx);
        assert!(entries.len() > 20);
        assert!(entries.iter().any(|e| e.path == "checkForUpdatesOnStartup"));
        assert!(!entries.iter().any(|e| e.path == "checkUpdatesInterval"));
        assert!(!entries.iter().any(|e| e.path == "maxWorkers"));
        assert!(
            !entries
                .iter()
                .any(|e| e.path == "iroriWebDownloads.maxConcurrent")
        );
        assert!(!entries.iter().any(|e| e.path == "iroriNetworkTimeout"));
        assert!(!entries.iter().any(|e| e.path == "iroriNotificationTime"));
        if SettingsSection::PerformanceHud.supported_on_host() {
            assert!(
                entries
                    .iter()
                    .any(|e| e.path == crate::search_catalog::HUD_ENABLED_PATH)
            );
        }

        let subtabs = crate::search_catalog::searchable_subtabs();
        assert!(!subtabs.iter().any(|s| s.route_id == "backup/export"));
        assert!(subtabs.iter().any(|s| s.route_id == "backup/saves"));
        assert!(subtabs.iter().any(|s| s.route_id == "backup/library"));
        assert!(subtabs.iter().any(|s| s.route_id == "backup/sync"));
        assert!(subtabs.iter().any(|s| s.route_id == "general/app"));
        assert!(subtabs.iter().any(|s| s.route_id == "general/library"));
        assert!(subtabs.iter().any(|s| s.route_id == "field:panel.overlay"));
        assert!(!subtabs.iter().any(|s| s.route_id == "advanced/artwork"));
        assert!(!subtabs.iter().any(|s| s.route_id == "advanced/system"));
        assert!(subtabs.iter().any(|s| s.route_id == "storage/cleanup"));
        if SettingsSection::WineManager.supported_on_host() {
            assert!(
                subtabs
                    .iter()
                    .any(|s| s.route_id == "wine-manager/prefixes")
            );
            assert!(
                subtabs
                    .iter()
                    .any(|s| s.route_id == "wine-manager/settings")
            );
        }
        if SettingsSection::PerformanceHud.supported_on_host() {
            assert!(subtabs.iter().any(|s| s.route_id == "hud/metrics"));
            assert!(subtabs.iter().any(|s| s.route_id == "hud/layout"));
            assert!(subtabs.iter().any(|s| s.route_id == "hud/appearance"));
        }

        let bp = entries
            .iter()
            .find(|e| e.path == "iroriUi.bigPictureScale")
            .expect("bigPictureScale should be searchable");
        assert!(
            bp.breadcrumb
                .contains(irori_ui::i18n::t("settings.group.big_picture").as_ref()),
            "expected General breadcrumb to include Big Picture: {}",
            bp.breadcrumb
        );
        assert!(entries.iter().any(|e| {
            e.path == "iroriUi.animatedArtwork"
                && e.breadcrumb
                    .contains(irori_ui::i18n::t("settings.media.playback").as_ref())
        }));
        let grid = entries
            .iter()
            .find(|e| e.path == "steamGridDbApiKey")
            .expect("SteamGridDB should be searchable");
        assert_eq!(grid.section, SettingsSection::Media);
        assert!(
            grid.breadcrumb
                .contains(irori_ui::i18n::t("settings.nav.metadata").as_ref())
        );
        for id in [
            "storage/folders",
            "system/recovery",
            "media/library",
            "media/display",
        ] {
            assert!(subtabs.iter().any(|s| s.route_id == id));
        }
        // Synthetic non-form settings are indexed and inverted toggles report effective state.
        assert!(
            entries
                .iter()
                .any(|e| e.path == crate::search_catalog::APP_UPDATES_PATH)
        );
        assert!(
            entries
                .iter()
                .any(|e| e.path == crate::search_catalog::SYSTEM_ACCENT_PATH)
        );
        // `disableLogs` is inverted: default `disable_logs = false` means logging is ON.
        assert_eq!(
            crate::search_catalog::toggle_state("disableLogs", cx),
            Some(true),
            "inverted toggle must report effective ON state when raw flag is false"
        );
        let art_cache = entries
            .iter()
            .find(|e| e.path == "iroriArtCacheLimit")
            .expect("iroriArtCacheLimit should be searchable");
        assert!(
            art_cache
                .breadcrumb
                .starts_with(SettingsSection::Storage.label().as_ref()),
            "expected relocated art cache limit breadcrumb to point to Storage: {}",
            art_cache.breadcrumb
        );

        assert!(
            crate::search_catalog::current_value_preview("autoUpdateGames", cx).is_some(),
            "toggles should format On/Off preview"
        );
        assert_eq!(
            crate::search_catalog::current_value_preview("steamGridDbApiKey", cx),
            None,
            "secret fields must never expose their value"
        );
    });
}

#[gpui_kit::test]
fn storage_option_a_tabs_and_advanced_cache_shortcut_render(cx: &mut TestAppContext) {
    use std::collections::BTreeMap;

    use gpui_kit::VisualTestContext;
    use irori_services_prefixes::storage::{
        Cleanup, CleanupItem, CleanupKind, DiskUsage, Drive, GameSize, Holding, ItemNote,
        StorageReport,
    };

    use crate::storage::StorageTab;

    const GIB: u64 = 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;
    let game = |runner, id, title: &str, gib, last: Option<&str>| GameSize {
        id: GameId::new(runner, id),
        title: title.into(),
        bytes: gib * GIB,
        last_played: last.map(str::to_owned),
    };
    let item = |path: &str, mib, note| CleanupItem {
        path: path.into(),
        bytes: mib * MIB,
        note,
    };
    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("storage".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let report = StorageReport {
        disks: vec![
            DiskUsage {
                drive: Drive {
                    name: String::new(),
                    mount: "/mnt/Asgard".into(),
                    total: 938 * GIB,
                    free: 249 * GIB,
                },
                games: vec![
                    game(Runner::Steam, "100", "Crimson Desert Enhanced", 172, None),
                    game(
                        Runner::Gog,
                        "200",
                        "Resident Evil Requiem",
                        76,
                        Some("2026-11-26T12:00:00Z"),
                    ),
                ],
                support: BTreeMap::new(),
            },
            DiskUsage {
                drive: Drive {
                    name: String::new(),
                    mount: "/home".into(),
                    total: 1_900 * GIB,
                    free: 1_200 * GIB,
                },
                games: vec![],
                support: BTreeMap::from([(Holding::IroriData, 1_300 * MIB)]),
            },
        ],
        cleanups: vec![
            Cleanup {
                kind: CleanupKind::ArtCache,
                items: vec![
                    item(
                        "/tmp/irori-test/images/thumbs",
                        107,
                        ItemNote::ArtThumbnails,
                    ),
                    item("/tmp/irori-test/images/orig", 518, ItemNote::ArtOriginals),
                    item("/tmp/irori-test/stores", 142, ItemNote::StoreCatalogs),
                ],
            },
            Cleanup {
                kind: CleanupKind::Logs,
                items: vec![],
            },
        ],
    };

    vcx.update_window(handle, |_, window, cx| {
        let storage = view.read(cx).storage_panel().unwrap().clone();
        storage.update(cx, |s, cx| s.set_report_for_test(report, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::Storage
    );
    assert_eq!(
        vcx.read(|cx| view.read(cx).storage_panel().unwrap().read(cx).active_tab()),
        StorageTab::Games
    );
    assert!(vcx.debug_bounds("storage-disk-0").is_some());
    assert!(vcx.debug_bounds("storage-disk-1").is_some());
    assert!(vcx.debug_bounds("storage-tab-games").is_some());
    assert!(vcx.debug_bounds("storage-tab-cleanup").is_none());

    // Settings -> Media & metadata shortcut opens Free Up Space
    // with Artwork and store caches expanded.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("storage-caches", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();

    assert_eq!(
        vcx.read(|cx| view.read(cx).storage_panel().unwrap().read(cx).active_tab()),
        StorageTab::Cleanup
    );
    assert!(vcx.read(|cx| {
        view.read(cx)
            .storage_panel()
            .unwrap()
            .read(cx)
            .is_cleanup_expanded(CleanupKind::ArtCache)
    }));
    assert!(vcx.debug_bounds("storage-tab-cleanup").is_some());
    assert!(vcx.debug_bounds("storage-row-art_cache").is_some());
    assert!(vcx.debug_bounds("storage-tab-games").is_none());

    vcx.update_window(handle, |_, window, cx| {
        let storage = view.read(cx).storage_panel().unwrap().clone();
        storage.update(cx, |s, cx| s.set_tab_for_test(StorageTab::Games, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("storage-tab-games").is_some());
    assert!(vcx.debug_bounds("storage-tab-cleanup").is_none());
}

#[gpui_kit::test]
fn appearance_redesign_renders_controls_and_clears_legacy_disable_animations(
    cx: &mut TestAppContext,
) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use gpui_kit::{Bounds, VisualTestContext, WindowBounds, px, size};

    let opened_look = Arc::new(AtomicBool::new(false));
    let opened_look_flag = opened_look.clone();

    cx.executor().allow_parking();
    let backend = test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        irori_ui::hooks::install(
            irori_ui::hooks::Hooks {
                open_library_look: Some(Arc::new(move |_, _| {
                    opened_look_flag.store(true, Ordering::Relaxed);
                })),
                ..Default::default()
            },
            cx,
        );
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1280.), px(1800.)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| SettingsView::new("appearance".into(), window, cx)),
        )
        .expect("open window")
    });
    cx.run_until_parked();
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("theme-family-default").is_some());
    assert!(vcx.debug_bounds("theme-family-catppuccin").is_some());
    assert!(vcx.debug_bounds("accent-default-chip").is_some());
    assert!(vcx.debug_bounds("accent-custom-trigger").is_some());
    assert!(vcx.debug_bounds("seg-iroriUi.theme-s:dark").is_some());
    let interface = vcx.debug_bounds("look-tab-2").unwrap();
    vcx.simulate_click(interface.center(), Default::default());
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("row-panel.library-look-shortcut")
            .is_some()
    );

    // Clicking Open Library Look invokes the registered hook.
    let look_btn = vcx
        .debug_bounds("open-library-look")
        .expect("Open Library Look button rendered");
    vcx.simulate_click(look_btn.center(), Default::default());
    vcx.run_until_parked();
    assert!(opened_look.load(Ordering::Relaxed));

    // Legacy `disableAnimations = true` is cleared when Reduce motion is switched off.
    vcx.update_window(handle, |_, window, cx| {
        let b = irori_ui::backend(cx);
        b.settings.update_app(|s| {
            s.disable_animations = true;
            s.ui.reduce_motion = false;
        });
        let form = view.read(cx).app_form().clone();
        form.update(cx, |f, cx| {
            f.write_for_test("iroriUi.reduceMotion", Value::Bool(false), window, cx);
        });
    })
    .unwrap();
    vcx.run_until_parked();
    let (reduce_motion, disable_animations) = vcx.read(|cx| {
        let app = irori_ui::backend(cx).settings.app();
        (app.ui.reduce_motion, app.disable_animations)
    });
    assert!(!reduce_motion);
    assert!(!disable_animations);

    // Turning off "Start maximized" also clears remembered `window_maximized`.
    vcx.update_window(handle, |_, window, cx| {
        let b = irori_ui::backend(cx);
        b.settings.update_app(|s| {
            s.ui.start_maximized = true;
            s.ui.window_maximized = true;
        });
        let form = view.read(cx).app_form().clone();
        form.update(cx, |f, cx| {
            f.write_for_test("iroriUi.startMaximized", Value::Bool(false), window, cx);
        });
    })
    .unwrap();
    vcx.run_until_parked();
    let (start_maximized, window_maximized) = vcx.read(|cx| {
        let app = irori_ui::backend(cx).settings.app();
        (app.ui.start_maximized, app.ui.window_maximized)
    });
    assert!(!start_maximized);
    assert!(!window_maximized);
}

#[gpui_kit::test]
fn tray_icon_capsule_renders_in_window_subtab_and_persists_all_modes(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;
    use irori_settings_schema::TrayIconMode;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    let backend = cx.update(|cx| irori_ui::backend(cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let redraw = |vcx: &mut VisualTestContext| {
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        vcx.run_until_parked();
    };
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_subtab_for_test("app", window, cx));
    })
    .unwrap();
    redraw(&mut vcx);

    let visible = vcx.read(|cx| view.read(cx).app_form().read(cx).visible_paths());
    assert!(visible.contains(&"noTrayIcon"));
    assert!(!visible.contains(&"darkTrayIcon"));
    assert!(!visible.contains(&"iroriGenericTrayIcon"));
    assert!(vcx.debug_bounds("row-noTrayIcon").is_some());
    assert!(vcx.debug_bounds("tray-icon-off").is_some());
    assert!(vcx.debug_bounds("tray-icon-show").is_some());
    assert_eq!(
        vcx.debug_bounds("tray-icon-generic").is_some(),
        cfg!(target_os = "linux")
    );
    assert!(vcx.debug_bounds("tray-icon-silhouette").is_some());
    assert!(vcx.debug_bounds("row-exitToTray").is_some());

    // Click Generic (Linux only) and verify persistence.
    if cfg!(target_os = "linux") {
        let generic_pill = vcx.debug_bounds("tray-icon-generic").unwrap();
        vcx.simulate_click(generic_pill.center(), Default::default());
        redraw(&mut vcx);
        let app = backend.settings.app();
        assert_eq!(app.tray_icon_mode(), TrayIconMode::Generic);
        assert!(!app.no_tray_icon && !app.dark_tray_icon && app.generic_tray_icon);
    }

    // Click Silhouette and verify persistence.
    let silhouette_pill = vcx.debug_bounds("tray-icon-silhouette").unwrap();
    vcx.simulate_click(silhouette_pill.center(), Default::default());
    redraw(&mut vcx);
    {
        let app = backend.settings.app();
        assert_eq!(app.tray_icon_mode(), TrayIconMode::Silhouette);
        assert!(!app.no_tray_icon && app.dark_tray_icon && !app.generic_tray_icon);
    }

    // Click Off: persists noTrayIcon = true and hides dependent tray rows.
    let off_pill = vcx.debug_bounds("tray-icon-off").unwrap();
    vcx.simulate_click(off_pill.center(), Default::default());
    redraw(&mut vcx);
    {
        let app = backend.settings.app();
        assert_eq!(app.tray_icon_mode(), TrayIconMode::Off);
        assert!(app.no_tray_icon && !app.dark_tray_icon && !app.generic_tray_icon);
        assert!(vcx.debug_bounds("row-exitToTray").is_none());
        assert!(vcx.debug_bounds("row-minimizeOnLaunch").is_none());
    }

    // Click Show: restores default and brings dependent rows back.
    let show_pill = vcx.debug_bounds("tray-icon-show").unwrap();
    vcx.simulate_click(show_pill.center(), Default::default());
    redraw(&mut vcx);
    {
        let app = backend.settings.app();
        assert_eq!(app.tray_icon_mode(), TrayIconMode::Show);
        assert!(!app.no_tray_icon && !app.dark_tray_icon && !app.generic_tray_icon);
        assert!(vcx.debug_bounds("row-exitToTray").is_some());
    }
}

#[gpui_kit::test]
fn logs_hub_hosts_diagnostics_and_is_searchable(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;

    // Logging toggles live in Advanced; Logs hub stays searchable for log actions.
    assert!(crate::registry::find("disableLogs").is_some_and(|f| f.inverted));
    assert!(crate::registry::find("action.open-logs").is_none());

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("logs".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::Logs
    );

    for query in ["disableLogs", "logs folder", "write diagnostic logs"] {
        vcx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| v.set_section("general", window, cx));
            let search = view.read(cx).search_input();
            search.read(cx).focus_handle(cx).focus(window, cx);
        })
        .unwrap();
        vcx.simulate_input(query);
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        assert!(
            vcx.debug_bounds("search-page-logs").is_some(),
            "expected Logs page search hit for query {query:?}"
        );
    }
}

#[gpui_kit::test]
fn logs_hub_viewer_and_viewport_expand_to_nonzero_height(cx: &mut TestAppContext) {
    use gpui_kit::{VisualTestContext, px};

    let (handle, _) = open(cx, |window, cx| {
        let log_path = Paths::get().launcher_log_file();
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let sample = (0..40)
            .map(|i| format!("2026-11-28T12:00:{i:02}.000Z  INFO irori: sample log line {i}\n"))
            .collect::<String>();
        let _ = std::fs::write(&log_path, sample);
        SettingsView::new("logs".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    // Give the async file load task a chance to populate LogViewer, then draw.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        vcx.run_until_parked();
        vcx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        if vcx.debug_bounds("log-verdict").is_some() || std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let viewport_h = vcx
        .update_window(handle, |_, window, _| {
            irori_ui::style::visible_size(window).height
        })
        .unwrap();
    assert!(
        vcx.debug_bounds("log-verdict").is_some(),
        "expected sample log lines to load into LogViewer"
    );
    let wrapper = vcx
        .debug_bounds("logs-hub-viewer")
        .expect("viewer wrapper bounds");
    let viewer = vcx
        .debug_bounds("unified-log-viewer")
        .expect("LogViewer bounds");
    let log_body = vcx
        .debug_bounds("log-body")
        .expect("log-body viewport bounds");
    assert!(
        wrapper.size.height > px(200.),
        "viewer wrapper collapsed: {wrapper:?} (window height {viewport_h:?})"
    );
    assert!(
        viewer.size.height > px(200.),
        "LogViewer collapsed: {viewer:?} (window height {viewport_h:?})"
    );
    assert!(
        log_body.size.height > px(150.),
        "log-body viewport collapsed: {log_body:?} (viewer {viewer:?}, window height {viewport_h:?})"
    );
    assert!(
        viewer.bottom() <= viewport_h,
        "LogViewer overflowed viewport bottom: {viewer:?} vs {viewport_h:?}"
    );
}

#[gpui_kit::test]
fn media_page_sources_and_legacy_routes(cx: &mut TestAppContext) {
    use gpui_kit::{App, VisualTestContext, Window};

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("media".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let redraw = |vcx: &mut VisualTestContext, f: &mut dyn FnMut(&mut Window, &mut App)| {
        vcx.update_window(handle, |_, window, cx| {
            f(window, cx);
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        vcx.run_until_parked();
    };

    // IGDB credentials are accessible before enabling the source.
    redraw(&mut vcx, &mut |_, _| {});
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::Media
    );
    assert!(vcx.debug_bounds("settings-advanced-tabs").is_none());
    let paths_off = vcx.read(|cx| view.read(cx).app_form().read(cx).visible_paths());
    assert!(paths_off.contains(&"steamGridDbApiKey"));
    assert!(paths_off.contains(&"iroriIgdb"));
    assert!(!paths_off.contains(&"iroriArtCacheLimit"));
    assert!(paths_off.contains(&"panel.igdb"));
    assert!(!paths_off.contains(&"panel.launchbox"));
    assert!(!paths_off.contains(&"allowInstallationBrokenAnticheat"));

    for width in [1440., 960., 1920., 1440.] {
        let height = if width == 960. { 600. } else { 900. };
        vcx.simulate_resize(gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)));
        redraw(&mut vcx, &mut |_, _| {});
        let first = vcx.debug_bounds("media-roms").unwrap();
        let second = vcx.debug_bounds("media-grid").unwrap();
        let igdb = vcx.debug_bounds("media-igdb").unwrap();
        let local = vcx.debug_bounds("media-local").unwrap();
        assert!(second.origin.x >= first.right());
        if width < 1000. {
            assert_eq!(second.origin.y, first.origin.y);
            assert!(igdb.origin.y >= second.bottom());
            assert_eq!(local.origin.y, igdb.origin.y);
        } else {
            assert!(igdb.origin.x >= second.right());
            assert_eq!(igdb.origin.y, first.origin.y);
        }
        assert!(local.origin.x >= igdb.right());
        for (card, label) in [
            (first, "media-roms-action"),
            (second, "media-grid-action"),
            (igdb, "media-igdb-action"),
            (local, "media-local-action"),
        ] {
            let action = vcx.debug_bounds(label).expect("visible card action");
            assert!(card.right() <= gpui_kit::px(width) && card.size.width > gpui_kit::px(160.));
            assert!(card.contains(&action.origin) && action.right() <= card.right());
            assert!(action.bottom() <= card.bottom());
        }
    }
    assert!(vcx.debug_bounds("row-steamGridDbApiKey").is_none());
    for (card, row) in [
        ("media-grid", "row-steamGridDbApiKey"),
        ("media-roms", "row-panel.screenscraper"),
        ("media-igdb", "row-panel.igdb"),
    ] {
        let bounds = vcx
            .debug_bounds(card)
            .unwrap_or_else(|| panic!("{card} missing in {paths_off:?}"));
        vcx.simulate_click(bounds.center(), Default::default());
        redraw(&mut vcx, &mut |_, _| {});
        assert!(
            vcx.debug_bounds(row).is_some(),
            "{card} should reveal {row}"
        );
        if card == "media-roms" {
            vcx.simulate_click(bounds.center(), Default::default());
            redraw(&mut vcx, &mut |_, _| {});
            assert!(vcx.debug_bounds("row-panel.screenscraper").is_none());
        }
    }
    assert!(vcx.debug_bounds("row-panel.screenscraper").is_none());

    assert!(vcx.debug_bounds("row-iroriIgdb").is_none());
    let igdb = vcx.debug_bounds("media-igdb").unwrap();
    vcx.simulate_click(igdb.center(), Default::default());
    redraw(&mut vcx, &mut |_, _| {});
    let sources = vcx.debug_bounds("media-sources").unwrap();
    vcx.simulate_click(sources.center(), Default::default());
    redraw(&mut vcx, &mut |_, _| {});
    assert!(vcx.debug_bounds("row-panel.igdb").is_none());
    let setup = vcx.debug_bounds("media-configure-IGDB").unwrap();
    vcx.simulate_click(setup.center(), Default::default());
    redraw(&mut vcx, &mut |_, _| {});
    assert!(vcx.debug_bounds("row-panel.igdb").is_some());
    // Legacy enabled flags alone do not mean credentials exist.
    redraw(&mut vcx, &mut |window, cx| {
        let app_form = view.read(cx).app_form().clone();
        app_form.update(cx, |f, cx| {
            f.write_for_test("iroriIgdb", Value::Bool(true), window, cx)
        });
    });
    assert!(vcx.debug_bounds("row-iroriIgdb").is_none());
    let paths_on = vcx.read(|cx| view.read(cx).app_form().read(cx).visible_paths());
    let pos = |p| paths_on.iter().position(|&x| x == p).unwrap();
    assert_eq!(pos("panel.igdb"), pos("iroriIgdb") + 1);
    assert!(pos("panel.igdb") < pos("iroriSteamTitleMatch"));

    for alias in [
        "advanced/artwork",
        "advanced/media",
        "field:steamGridDbApiKey",
    ] {
        redraw(&mut vcx, &mut |window, cx| {
            view.update(cx, |v, cx| v.set_section(alias, window, cx))
        });
        assert_eq!(
            vcx.read(|cx| view.read(cx).section()),
            SettingsSection::Media,
            "{alias}"
        );
    }
    // Legacy compatibility links follow the global exception on Linux.
    redraw(&mut vcx, &mut |window, cx| {
        view.update(cx, |v, cx| v.set_section("advanced/compat", window, cx));
    });
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        if cfg!(target_os = "linux") {
            SettingsSection::GameDefaults
        } else {
            SettingsSection::General
        }
    );
    let compat_paths = vcx.read(|cx| view.read(cx).app_form().read(cx).visible_paths());
    assert!(!compat_paths.contains(&"defaultSteamPath"));
    assert_eq!(
        compat_paths.contains(&"allowInstallationBrokenAnticheat"),
        cfg!(target_os = "linux")
    );
    assert!(!compat_paths.contains(&"steamGridDbApiKey"));
    redraw(&mut vcx, &mut |window, cx| {
        view.update(cx, |v, cx| v.set_section("integrations", window, cx));
    });
    assert!(vcx.read(|cx| {
        view.read(cx)
            .app_form()
            .read(cx)
            .visible_paths()
            .contains(&"defaultSteamPath")
    }));
}

#[gpui_kit::test]
fn settings_folder_shortcuts_and_directory_open_buttons_render(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });

    assert!(
        vcx.debug_bounds("settings-open-config-folder").is_some(),
        "Settings sidebar should pin the Settings folder button at the bottom"
    );
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.set_section("field:panel.libraryFolders", w, cx)
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("library-folder-open-0").is_some(),
        "Default install folder row should show a one-click Open folder button"
    );

    // Directory input in General -> Downloads should render the open-folder button.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.set_section("general/downloads", w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("open-dir-iroriWebDownloads.defaultFolder")
            .is_some(),
        "Directory fields should render an open-folder suffix button"
    );

    // Deep-linking `field:iroriArtCacheLimit` routes directly to Storage -> Free up space.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.set_section("field:iroriArtCacheLimit", w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::Storage
    );

    // Searching "config" in Settings search should surface the Settings folder shortcut.
    vcx.update(|w, cx| {
        let search = view.read(cx).search_input();
        search.read(cx).focus_handle(cx).focus(w, cx);
    });
    vcx.simulate_input("config");
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("search-page-config-folder").is_some(),
        "Searching 'config' should surface the Settings folder action"
    );
}

#[gpui_kit::test]
fn field_row_help_wraps_within_card_without_overlapping_control(cx: &mut TestAppContext) {
    use crate::widgets::{RowState, field_row};
    use gpui_kit::{
        Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _,
        VisualTestContext, Window, div, rems,
    };
    struct Row(bool);
    impl Render for Row {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let ln = div().debug_selector(|| "ln".into()).child("Get free key");
            let state = RowState {
                label: "SteamGridDB API key".into(),
                help: "Optional free API key from steamgriddb.com to browse and apply community covers, banners, and logos inside Irori across all installed games.".into(),
                help_link: self.0.then(|| ln.into_any_element()),
                ..Default::default()
            };
            let c = div().w_32().h_6().debug_selector(|| "row-ctrl".into());
            let card = div().w(rems(32.)).debug_selector(|| "row-card".into());
            card.child(field_row(state, c.into_any_element(), cx))
        }
    }
    for with_link in [false, true] {
        let (h, _) = open(cx, move |_, _| Row(with_link));
        let mut vcx = VisualTestContext::from_window(h, cx);
        vcx.update(|w, cx| drop(w.draw(cx)));
        let card = vcx.debug_bounds("row-card").expect("card");
        let help = vcx.debug_bounds("field-row-help").expect("help");
        let ctrl = vcx.debug_bounds("row-ctrl").expect("ctrl");
        assert!(help.right() <= ctrl.left() && help.right() <= card.right());
        assert!(ctrl.right() <= card.right() && help.size.height > ctrl.size.height);
        if let Some(link) = with_link.then(|| vcx.debug_bounds("ln").expect("link")) {
            assert!(link.right() <= ctrl.left() && link.right() <= card.right());
        }
    }
}

#[gpui_kit::test]
fn settings_subtabs_render_as_capsule_bar_and_switch_on_click(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });

    assert!(
        vcx.debug_bounds("page-library").is_some(),
        "Library shortcut should render"
    );
    let downloads_pill = vcx
        .debug_bounds("page-downloads")
        .expect("Downloads sidebar item should render");
    vcx.simulate_click(downloads_pill.center(), Default::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("row-iroriWebDownloads.defaultFolder")
            .is_some(),
        "Clicking the Downloads sidebar item should switch to the Downloads sub-tab"
    );

    // Wait for the controller panel to settle before measuring the Shortcuts tab.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.open_section(SettingsSection::Controller, w, cx)
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("settings-controller-tabs").is_some(),
        "Controller sub-tabs capsule container should render"
    );
    assert!(vcx.debug_bounds("settings-controller-tabs-3").is_none());
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.set_section("general/big-picture", w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(vcx.debug_bounds("overlay-open-with").is_some());
    assert!(vcx.debug_bounds("big-screen-nav").is_some());
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.set_section("controller/overlay", w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("overlay-vol-indicator").is_some());

    // Advanced contains only system settings.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.open_section(SettingsSection::Advanced, w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("settings-advanced-tabs").is_none(),
        "Advanced should no longer show a tab bar"
    );

    // Sidebar icons for Controller and Game defaults are distinct.
    assert_ne!(
        SettingsSection::Controller.icon(),
        SettingsSection::GameDefaults.icon(),
        "Controller and Game defaults should not share the same sidebar icon"
    );

    // About & System hosts the automatic app-update check toggle.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.open_section(SettingsSection::About, w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("row-iroriCheckForAppUpdates").is_some(),
        "About & System should render the automatic app-update check switch"
    );
}

#[gpui_kit::test]
fn game_performance_capsule_subtabs_switch_between_performance_optiscaler_and_replay(
    cx: &mut TestAppContext,
) {
    use std::path::Path;
    use std::sync::Arc;

    use gpui_kit::VisualTestContext;
    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Store, UpdateRequest, UserInfo,
        async_trait,
    };
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

    use crate::game_view::{GameSection, GameSettingsView};

    struct PerfTestStore {
        runner: Runner,
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for PerfTestStore {
        fn runner(&self) -> Runner {
            self.runner.clone()
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            Ok(InstallInfo {
                app_name: app_name.into(),
                platform,
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("not supported")
        }
    }

    cx.executor().allow_parking();
    let _ = test_backend();
    let tmp = tempfile::tempdir().expect("temp dir");
    let win_dir = tmp.path().join("win-game");
    let native_dir = tmp.path().join("native-game");
    std::fs::create_dir_all(&win_dir).expect("win dir");
    std::fs::create_dir_all(&native_dir).expect("native dir");

    let win_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "opti-win-game".into(),
            title: "Opti Win Game".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: win_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let native_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "opti-native-game".into(),
            title: "Opti Native Game".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Linux],
            install: Some(InstalledInfo {
                install_path: native_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let win_id = win_game.id();
    let native_id = native_game.id();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(PerfTestStore {
            runner: Runner::Legendary,
            games: vec![win_game, native_game],
        }) as DynStore]
    })
    .expect("backend");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while (backend.game(&win_id).is_none() || backend.game(&native_id).is_none())
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(backend.game(&win_id).is_some());
    assert!(backend.game(&native_id).is_some());

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
            cx.new(|cx| GameSettingsView::new(win_id, "optiscaler".into(), window, cx))
        })
        .expect("open window")
    });
    cx.run_until_parked();
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });

    vcx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.section(), GameSection::OptiScaler);
        assert_eq!(v.active_subtab(), None);
        let paths = v.form().read(cx).visible_paths();
        assert_eq!(paths, vec!["panel.optiscaler"]);
    });

    if cfg!(target_os = "linux") {
        // Switch to In-game stats sidebar section: HUD panel shown, OptiScaler excluded.
        vcx.update(|w, cx| {
            view.update(cx, |v, cx| v.set_section("hud", w, cx));
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.section(), GameSection::PerformanceHud);
            let paths = v.form().read(cx).visible_paths();
            assert_eq!(paths, vec!["panel.performance-hud"]);
        });

        // Switch to Replay sidebar section: replay fields shown, OptiScaler and HUD excluded.
        vcx.update(|w, cx| {
            view.update(cx, |v, cx| v.set_section("replay", w, cx));
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.section(), GameSection::Replay);
            let paths = v.form().read(cx).visible_paths();
            assert!(paths.contains(&"iroriReplay.enabled"));
            assert!(!paths.contains(&"panel.optiscaler"));
            assert!(!paths.contains(&"panel.performance-hud"));
        });

        // Old routes and the unified page must reach the same editor.
        for (route, expected, required, excluded) in [
            (
                "gamescope",
                GameSection::DisplayPerformance,
                "gamescope.iroriEnabled",
                "iroriGpu",
            ),
            (
                "display-gpu",
                GameSection::DisplayPerformance,
                "enableWineWayland",
                "gamescope.iroriEnabled",
            ),
            (
                "upscalers",
                GameSection::DisplayPerformance,
                "enableFSR",
                "panel.optiscaler",
            ),
        ] {
            vcx.update(|w, cx| {
                view.update(cx, |v, cx| v.set_section(route, w, cx));
                w.refresh();
                let _ = w.draw(cx);
            });
            vcx.run_until_parked();
            vcx.read(|cx| {
                let v = view.read(cx);
                assert_eq!(v.section(), expected);
                let paths = v.form().read(cx).visible_paths();
                assert!(paths.contains(&required), "{route}: {paths:?}");
                assert!(!paths.contains(&excluded));
            });
        }
        vcx.update(|w, cx| {
            view.update(cx, |v, cx| v.set_section("optiscaler", w, cx));
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.section(), GameSection::OptiScaler);
            assert_eq!(v.active_subtab(), None);
            assert_eq!(v.form().read(cx).visible_paths(), vec!["panel.optiscaler"]);
        });
        assert!(
            vcx.debug_bounds("overview-fg").is_none(),
            "OptiScaler page must not render a redundant top Frame generation pill"
        );

        // A game with overrides has an extra row above the groups.
        vcx.update(|window, cx| {
            gpui_kit::component::Theme::global_mut(cx).font_size =
                gpui_kit::px(16. * irori_ui::theme::DESKTOP_INTERFACE_SCALE);
            let form = view.read(cx).form().clone();
            form.update(cx, |f, cx| {
                f.write_for_test("launcherArgs", Value::String("--test".into()), window, cx)
            });
        });
        vcx.run_until_parked();
        // Keep the active row between search and the pinned footer when the
        // view shrinks, switches to a later group or returns to the first one.
        for (section, selector, width, height) in [
            ("shaders", "game-settings-row-shaders", 1440., 900.),
            ("shaders", "game-settings-row-shaders", 960., 600.),
            ("mods", "game-settings-row-mods", 960., 600.),
            ("art", "game-settings-row-art", 960., 600.),
            ("log", "game-settings-row-log", 960., 600.),
            ("launch", "game-settings-row-launch", 960., 600.),
        ] {
            vcx.update(|window, cx| {
                if view.read(cx).section().id() != section {
                    view.update(cx, |v, cx| v.set_section(section, window, cx));
                }
            });
            // This window contains only the settings view. Reserve the shell toolbar.
            vcx.simulate_resize(gpui_kit::size(
                gpui_kit::px(width),
                gpui_kit::px(height - 46.),
            ));
            vcx.run_until_parked();
            let nav = vcx.debug_bounds("game-settings-nav-list").unwrap();
            let footer = vcx.debug_bounds("game-settings-highlight-changed").unwrap();
            let row = vcx.debug_bounds(selector).expect("selected sidebar item");
            assert_eq!(vcx.read(|cx| view.read(cx).section().id()), section);
            assert!(
                row.top() >= nav.top() && row.bottom() <= nav.bottom().min(footer.top()),
                "{section} at {width}x{height}: row {row:?} outside {nav:?} or behind {footer:?}",
            );
        }

        // Searching "winetricks" on a Windows/Wine game surfaces Tools.
        vcx.update(|w, cx| {
            let search = view.read(cx).search_input();
            search.read(cx).focus_handle(cx).focus(w, cx);
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.simulate_input("winetricks");
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        assert!(
            vcx.debug_bounds("search-game-page-tools").is_some(),
            "Windows games on Linux must surface Tools in search for \"winetricks\""
        );
    }
    drop(vcx);

    if cfg!(target_os = "linux") {
        // Installed native Linux games omit OptiScaler while exposing Frame
        // Generation (lsfg-vk / MAKO / AFMF / Smooth Motion) clamped to
        // "frame-gen".
        let (native_handle, native_view) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| GameSettingsView::new(native_id, "frame-gen".into(), window, cx))
            })
            .expect("open native window")
        });
        cx.run_until_parked();
        let mut nvcx = VisualTestContext::from_window(native_handle, cx);
        nvcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        nvcx.read(|cx| {
            let v = native_view.read(cx);
            assert_eq!(v.section(), GameSection::FrameGen);
            assert_eq!(v.active_subtab(), None);
            assert!(
                !v.form()
                    .read(cx)
                    .visible_paths()
                    .contains(&"panel.optiscaler")
            );
        });
    }
}

#[gpui_kit::test]
fn github_api_token_field_renders_and_deep_links_on_advanced_compat(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("field:githubApiToken".into(), window, cx)
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    vcx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.section(), SettingsSection::General);
        let paths = v.app_form().read(cx).visible_paths();
        assert!(paths.contains(&"githubApiToken"));
        assert!(
            crate::search_catalog::current_value_preview("githubApiToken", cx).is_none(),
            "secret token must never appear in search previews"
        );
    });
    assert!(vcx.debug_bounds("field-githubApiToken").is_some());
    assert!(vcx.debug_bounds("github-token-test").is_some());
    assert!(vcx.debug_bounds("github-token-generate").is_some());
}

#[gpui_kit::test]
fn settings_view_lazy_panels_memory_round_trip_and_active_work_guard(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("general".into(), window, cx)
    });

    // Opening General must NOT eagerly instantiate unused heavy sub-panels.
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.defaults_form().is_none());
        assert!(v.storage_panel().is_none());
        assert!(!v.has_active_work(cx));
    });

    // Switch to Advanced > compat, snapshot memory, and rebuild with memory.
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("advanced/compat", window, cx));
    })
    .unwrap();
    let mem = cx.update(|cx| view.read(cx).snapshot_memory());

    let (_handle2, restored) = open(cx, move |window, cx| {
        SettingsView::new_with_memory("advanced".into(), Some(mem), window, cx)
    });
    cx.update(|cx| {
        let v = restored.read(cx);
        assert_eq!(v.section(), SettingsSection::General);
        assert!(v.defaults_form().is_none());
    });
}

#[gpui_kit::test]
fn game_settings_tools_shows_create_prefix_for_uninstalled_windows_game(cx: &mut TestAppContext) {
    use std::path::Path;
    use std::sync::Arc;

    use crate::GameSettingsView;
    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
        async_trait,
    };
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

    struct UninstalledStore {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for UninstalledStore {
        fn runner(&self) -> Runner {
            Runner::Itch
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            Some(UserInfo::default())
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            anyhow::bail!("not supported")
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("not supported")
        }
    }

    cx.executor().allow_parking();
    let _ = test_backend();
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Itch),
            app_name: "uninstalled-tools-game".into(),
            title: "Uninstalled Tools Game".into(),
            is_installed: false,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(UninstalledStore { games: vec![game] }) as DynStore]
    })
    .expect("backend");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while backend.game(&id).is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(backend.game(&id).is_some());

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
            cx.new(|cx| GameSettingsView::new(id, "tools".into(), window, cx))
        })
        .expect("game settings window")
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    if !cfg!(windows) {
        assert!(
            vcx.debug_bounds("tool-CreatePrefix").is_some(),
            "Create prefix button must render in Game Settings -> Tools before install"
        );
    }
}

#[gpui_kit::test]
fn highlight_changed_settings_marks_sections_subtabs_skips_dormant_and_resets(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    let (handle, view) = open(cx, |window, cx| {
        irori_ui::backend(cx)
            .settings
            .replace_app(irori_settings_schema::AppSettings::default());
        irori_ui::backend(cx).settings.update_app(|s| {
            // Excluded machine setup & dormant child (parent off): must not flag.
            s.default_install_path = "/games/Custom".into();
            s.ui_language = "pt_BR".into();
            s.discord_rpc = false;
            s.discord_client_id = "123456789012345678".into();
            // Genuine active preference tweaks: must flag.
            s.exit_to_tray = true;
            s.auto_update_games = true;
        });
        SettingsView::new("general/window".into(), window, cx)
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    // Off by default: toggle button exists, no changed index, no sub-tab dots or reset icons.
    assert!(vcx.debug_bounds("settings-highlight-changed").is_some());
    assert!(vcx.debug_bounds("subtab-changed-dot-app").is_none());
    assert!(vcx.debug_bounds("reset-exitToTray").is_none());
    vcx.read(|cx| {
        assert!(view.read(cx).changed_index_for_test().is_none());
        let catalog = crate::search_catalog::searchable_settings(cx);
        assert!(
            catalog
                .iter()
                .any(|e| e.path == crate::search_catalog::HIGHLIGHT_CHANGED_PATH),
            "Highlight changed must be indexed in global command palette search"
        );
        assert_eq!(
            crate::search_catalog::toggle_state(crate::search_catalog::HIGHLIGHT_CHANGED_PATH, cx),
            Some(false)
        );
    });

    // Enable highlight mode by clicking the sidebar toggle button.
    let toggle_bounds = vcx
        .debug_bounds("settings-highlight-changed")
        .expect("highlight changed toggle button");
    vcx.simulate_click(toggle_bounds.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    vcx.read(|cx| {
        assert!(
            irori_ui::backend(cx)
                .settings
                .app()
                .ui
                .highlight_changed_settings
        );
        let idx = view
            .read(cx)
            .changed_index_for_test()
            .expect("changed index populated when toggle is on");
        assert!(idx.has_section(SettingsSection::General));
        assert!(!idx.has_subtab(SettingsSection::General, "library"));
        assert!(!idx.has_subtab(SettingsSection::General, "integrations"));
        assert!(idx.has_subtab(SettingsSection::General, "app"));
        assert!(idx.has_subtab(SettingsSection::General, "downloads"));
        assert_eq!(idx.total_count(), 2);
    });
    assert!(vcx.debug_bounds("subtab-changed-dot-library").is_none());
    assert!(
        vcx.debug_bounds("subtab-changed-dot-integrations")
            .is_none()
    );
    assert!(vcx.debug_bounds("subtab-changed-dot-app").is_some());
    assert!(vcx.debug_bounds("subtab-changed-dot-downloads").is_some());
    assert!(vcx.debug_bounds("reset-exitToTray").is_some());

    // Clicking the per-row reset button reverts `exitToTray` and clears the App dot.
    let reset_bounds = vcx
        .debug_bounds("reset-exitToTray")
        .expect("per-row reset button for exitToTray");
    vcx.simulate_click(reset_bounds.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    vcx.read(|cx| {
        assert!(!irori_ui::backend(cx).settings.app().exit_to_tray);
        let idx = view.read(cx).changed_index_for_test().unwrap();
        assert!(!idx.has_subtab(SettingsSection::General, "app"));
        assert!(idx.has_subtab(SettingsSection::General, "downloads"));
        assert_eq!(idx.total_count(), 1);
    });
    assert!(vcx.debug_bounds("subtab-changed-dot-app").is_none());
    assert!(vcx.debug_bounds("reset-exitToTray").is_none());

    // Switching to Integrations confirms dormant `discordClientId` stays hidden while
    // `discordRPC` is off.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.set_section("general/integrations", w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    vcx.read(|cx| {
        let paths = view.read(cx).app_form().read(cx).visible_paths();
        assert!(
            !paths.contains(&"discordClientId"),
            "dormant child of disabled feature must stay hidden"
        );
        // Clean up shared test settings for sibling tests.
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.game.wine_prefix.clear());
    });
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn game_defaults_prefix_mode_switches_between_per_game_and_shared(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("game-defaults".into(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.game.wine_prefix.clear());
        view.update(cx, |v, cx| v.set_subtab_for_test("wine", w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("row-defaults-prefix-mode").is_some());
    assert!(vcx.debug_bounds("defaults-prefix-mode-per-game").is_some());
    assert!(vcx.debug_bounds("defaults-prefix-mode-shared").is_some());
    assert!(
        vcx.debug_bounds("row-defaultWinePrefixDir-shortcut")
            .is_some()
    );
    assert!(vcx.debug_bounds("row-winePrefix").is_none());

    // Switching to Shared populates `<prefixes_root>/Default` and reveals `row-winePrefix`.
    let shared_btn = vcx
        .debug_bounds("defaults-prefix-mode-shared")
        .expect("Shared segment button");
    vcx.simulate_click(shared_btn.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    vcx.read(|cx| {
        let app = irori_ui::backend(cx).settings.app();
        assert_eq!(
            app.game.wine_prefix,
            irori_runtime::suggested_shared_prefix(&app)
                .to_string_lossy()
                .as_ref()
        );
    });
    assert!(vcx.debug_bounds("row-winePrefix").is_some());
    assert!(
        vcx.debug_bounds("row-defaultWinePrefixDir-shortcut")
            .is_none()
    );

    // Switching back to Per game clears `app.game.wine_prefix` and restores the root shortcut.
    let per_game_btn = vcx
        .debug_bounds("defaults-prefix-mode-per-game")
        .expect("Per game segment button");
    vcx.simulate_click(per_game_btn.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    vcx.read(|cx| {
        assert!(
            irori_ui::backend(cx)
                .settings
                .app()
                .game
                .wine_prefix
                .is_empty()
        );
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.game.wine_prefix.clear());
    });
    assert!(
        vcx.debug_bounds("row-defaultWinePrefixDir-shortcut")
            .is_some()
    );
    assert!(vcx.debug_bounds("row-winePrefix").is_none());
}

#[gpui_kit::test]
fn game_settings_highlight_changed_marks_sections_subtabs_rows_and_jumps(cx: &mut TestAppContext) {
    use crate::game_view::{GameSection, GameSettingsView};
    use gpui_kit::{Bounds, VisualTestContext, WindowBounds, WindowOptions, px, size};
    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest,
        UserInfo, async_trait,
    };
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};
    use std::path::Path;
    use std::sync::Arc;

    struct HighlightTestStore {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for HighlightTestStore {
        fn runner(&self) -> Runner {
            Runner::Legendary
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            Ok(InstallInfo {
                app_name: app_name.into(),
                platform,
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("not supported")
        }
    }

    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let _ = test_backend();
    let tmp = tempfile::tempdir().expect("temp dir");
    let win_dir = tmp.path().join("hl-game-win");
    std::fs::create_dir_all(&win_dir).expect("win dir");
    let win_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "hl-game-win".into(),
            title: "Highlight Game".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: win_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let win_id = win_game.id();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(HighlightTestStore {
            games: vec![win_game],
        }) as DynStore]
    })
    .expect("backend");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while backend.game(&win_id).is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(backend.game(&win_id).is_some());

    backend
        .settings
        .replace_app(irori_settings_schema::AppSettings::default());
    backend.settings.set_game_value(
        &win_id,
        "launcherArgs",
        Some(serde_json::json!("--skip-intro")),
    );
    backend
        .settings
        .set_game_value(&win_id, "enableDXVKFpsLimit", Some(serde_json::json!(true)));
    backend.settings.set_game_value(
        &win_id,
        "gamescope",
        Some(serde_json::json!({ "iroriEnabled": true, "enableHdr": true })),
    );
    backend.settings.set_game_value(
        &win_id,
        "iroriGameHud",
        Some(serde_json::json!({ "mode": "custom" })),
    );

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1400.), px(900.)),
        ))),
        ..Default::default()
    };
    let open_id = win_id.clone();
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| GameSettingsView::new(open_id, "display-performance".into(), window, cx))
        })
        .expect("open window")
    });
    cx.run_until_parked();
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    // Off by default: footer button exists, changed_index is None, no sub-tab dots.
    assert!(
        vcx.debug_bounds("game-settings-highlight-changed")
            .is_some()
    );
    assert!(
        vcx.debug_bounds("game-subtab-changed-dot-display-gpu")
            .is_none()
    );
    assert!(
        vcx.debug_bounds("game-subtab-changed-dot-gamescope")
            .is_none()
    );
    vcx.read(|cx| assert!(view.read(cx).changed_index_for_test().is_none()));

    // Toggle ON via the game sidebar footer button.
    let toggle_bounds = vcx
        .debug_bounds("game-settings-highlight-changed")
        .expect("game highlight toggle");
    vcx.simulate_click(toggle_bounds.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    vcx.read(|cx| {
        assert!(
            irori_ui::backend(cx)
                .settings
                .app()
                .ui
                .highlight_changed_settings
        );
        let idx = view
            .read(cx)
            .changed_index_for_test()
            .expect("game changed index populated");
        assert!(idx.has_section(GameSection::Launch));
        assert!(idx.has_section(GameSection::PerformanceHud));
        assert!(idx.has_section(GameSection::DisplayPerformance));
        assert!(idx.has_subtab(GameSection::DisplayPerformance, "gamescope"));
        assert!(!idx.has_subtab(GameSection::DisplayPerformance, "display-gpu"));
        assert_eq!(idx.total_count(), 4);
    });
    if cfg!(target_os = "linux") {
        assert!(
            vcx.debug_bounds("game-subtab-changed-dot-gamescope")
                .is_some()
        );
        assert!(vcx.debug_bounds("gamescope-master-card").is_none());
    }

    // Searching "highlight" surfaces the direct Highlight changed toggle chip.
    vcx.update_window(handle, |_, w, cx| {
        let search = view.read(cx).search_input();
        search.read(cx).focus_handle(cx).focus(w, cx);
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    vcx.simulate_input("highlight");
    vcx.run_until_parked();
    vcx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("search-game-page-highlight-changed")
            .is_some(),
        "searching 'highlight' in game settings must surface Highlight changed"
    );

    // Clear search and open Changed: Display & GPU and Gamescope are split into 1:1 cards.
    vcx.update_window(handle, |_, w, cx| {
        view.update(cx, |v, cx| v.set_section("changed", w, cx));
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("changed-open-sec-launch").is_some());
    vcx.read(|cx| {
        let form = view.read(cx).form.read(cx);
        assert!(form.changed_expanded("launch", 5));
        assert!(!form.changed_expanded("launch", 6));
    });
    for expanded in [false, true] {
        let header = vcx.debug_bounds("changed-toggle-launch").unwrap();
        vcx.simulate_click(header.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            let form = view.read(cx).form.read(cx);
            assert_eq!(form.changed_expanded("launch", 1), expanded);
            assert_eq!(form.changed_expanded("launch", 15), expanded);
        });
        assert!(vcx.debug_bounds("changed-open-sec-launch").is_some());
    }
    if cfg!(target_os = "linux") {
        let gs_open = vcx
            .debug_bounds("changed-open-sec-gamescope")
            .expect("dedicated Gamescope Open button in Changed");
        vcx.simulate_click(gs_open.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.section(), GameSection::DisplayPerformance);
            assert_eq!(v.active_subtab(), Some("gamescope"));
        });
    }

    // Reset global preference cleanly for sibling tests.
    backend
        .settings
        .update_app(|s| s.ui.highlight_changed_settings = false);
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn active_graphics_defaults_can_be_retired_independently(cx: &mut TestAppContext) {
    use crate::registry::FieldSection;
    let (handle, form) = open(cx, |w, cx| SettingsForm::new(FormTarget::Defaults, w, cx));
    cx.update_window(handle, |_, w, cx| {
        form.update(cx, |f, cx| {
            f.set_sections(vec![FieldSection::Gpu, FieldSection::Performance], cx);
            f.set_subtab(Some("performance"), cx);
            for path in ["enableFSR", "iroriLsfg.enabled", "iroriSmoothMotion"] {
                f.write_for_test(path, Value::Bool(true), w, cx);
                assert!(
                    f.visible_paths().contains(&path),
                    "{path} must remain accessible"
                );
                f.write_for_test(path, Value::Bool(false), w, cx);
                assert!(
                    !f.visible_paths().contains(&path),
                    "{path} should now be game-only"
                );
            }
            assert!(f.visible_paths().contains(&"iroriFsr4Upgrade"));
            assert!(!f.visible_paths().contains(&"maxSharpness"));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn logs_quick_controls_keep_the_launch_preference(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;
    let (handle, _) = open(cx, |w, cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.disable_logs = false;
            s.show_log_on_launch = false;
        });
        SettingsView::new("logs".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for (id, expected) in [
        ("hub-launch-switch", (true, true)),
        ("hub-record-switch", (false, true)),
        ("hub-launch-switch", (false, true)),
        ("hub-record-switch", (true, true)),
    ] {
        vcx.run_until_parked();
        vcx.update_window(handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
        let pos = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .center();
        vcx.simulate_click(pos, Default::default());
        vcx.run_until_parked();
        let actual = vcx.read(|cx| {
            let state = &irori_ui::models(cx).settings.read(cx).app;
            (!state.disable_logs, state.show_log_on_launch)
        });
        assert_eq!(actual, expected, "after {id}");
    }
}

#[gpui_kit::test]
fn search_exact_keys_reveal_their_owning_controls(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, c| SettingsView::new("general".into(), w, c));
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    let mut results = vec![];
    let cases = [
        (
            "iroriReplay.quality",
            cfg!(target_os = "linux").then_some("panel.replay"),
        ),
        ("iroriUi.startMaximized", Some("iroriUi.startMaximized")),
        ("panel.web-debrid", Some("panel.web-debrid")),
        ("iroriNotificationEmoji", Some("iroriNotificationEmoji")),
    ];
    for (query, _) in cases {
        vcx.update_window(handle, |_, w, cx| {
            view.update(cx, |v, cx| v.set_section("general", w, cx));
            view.read(cx)
                .search_input()
                .read(cx)
                .focus_handle(cx)
                .focus(w, cx);
        })
        .unwrap();
        vcx.simulate_input(query);
        vcx.run_until_parked();
        results.push(vcx.read(|cx| {
            let v = view.read(cx);
            v.app_form
                .read(cx)
                .first_visible_field()
                .or_else(|| v.defaults_form.as_ref()?.read(cx).first_visible_field())
                .map(|spec| spec.path)
        }));
    }
    assert_eq!(results, cases.map(|(_, p)| p));
}

#[gpui_kit::test]
fn settings_sidebars_keep_widened_rail_and_single_line_italian_labels(cx: &mut TestAppContext) {
    use std::path::Path;
    use std::sync::Arc;

    use gpui_kit::{Bounds, VisualTestContext, WindowBounds, px, size};
    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Store, UpdateRequest, UserInfo,
        async_trait,
    };
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

    use crate::game_view::GameSettingsView;

    struct SidebarTestStore {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for SidebarTestStore {
        fn runner(&self) -> Runner {
            Runner::Legendary
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            Ok(InstallInfo {
                app_name: app_name.into(),
                platform,
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("not supported")
        }
    }

    struct RestoreLanguage(String);
    impl Drop for RestoreLanguage {
        fn drop(&mut self) {
            irori_ui::i18n::set_language(&self.0);
        }
    }

    let _guard = crate::lock_test_settings();
    let _restore_lang = RestoreLanguage(irori_ui::i18n::language());

    cx.executor().allow_parking();
    let _ = test_backend();
    let tmp = tempfile::tempdir().expect("temp dir");
    let game_dir = tmp.path().join("italian-sidebar-game");
    std::fs::create_dir_all(&game_dir).expect("game dir");
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "italian-sidebar-game".into(),
            title: "Italian Sidebar Game".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: game_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let game_id = game.id();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(SidebarTestStore { games: vec![game] }) as DynStore]
    })
    .expect("backend");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while backend.game(&game_id).is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(backend.game(&game_id).is_some());

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        irori_ui::i18n::set_language("it");
    });

    assert_eq!(
        SettingsSection::GameDefaults.label().as_ref(),
        "Predefiniti dei giochi"
    );

    let assert_sidebar_layout =
        |vcx: &mut VisualTestContext,
         sidebar_sel: &'static str,
         rem: gpui_kit::Pixels,
         items: &[(&'static str, &'static str)]| {
            let sidebar = vcx
                .debug_bounds(sidebar_sel)
                .unwrap_or_else(|| panic!("missing {sidebar_sel}"));
            let expected_w = rem * 17.5;
            let diff = (sidebar.size.width - expected_w).abs();
            assert!(
                diff <= px(1.0),
                "{sidebar_sel} width {:?} expected ~{:?} (17.5 rem)",
                sidebar.size.width,
                expected_w
            );
            for &(btn_sel, label_sel) in items {
                let btn = vcx
                    .debug_bounds(btn_sel)
                    .unwrap_or_else(|| panic!("missing button {btn_sel}"));
                let label = vcx
                    .debug_bounds(label_sel)
                    .unwrap_or_else(|| panic!("missing label {label_sel}"));
                assert!(
                    label.size.height > px(0.) && label.size.height <= btn.size.height,
                    "{label_sel} height {:?} must stay inside button height {:?}",
                    label.size.height,
                    btn.size.height
                );
                assert!(
                    label.size.height <= rem * 1.6,
                    "{label_sel} wrapped vertically: height {:?} > 1.6 rem ({:?})",
                    label.size.height,
                    rem * 1.6
                );
                assert!(
                    label.left() >= btn.left() && label.right() <= btn.right(),
                    "{label_sel} horizontal bounds {:?}..{:?} overflow button {:?}..{:?}",
                    label.left(),
                    label.right(),
                    btn.left(),
                    btn.right()
                );
            }
            sidebar
        };

    // Standard desktop viewport (1440x900) and narrow floor (960x600) for SettingsView.
    for (w_px, h_px) in [(1440., 900.), (960., 600.)] {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                Default::default(),
                size(px(w_px), px(h_px)),
            ))),
            ..Default::default()
        };
        let (handle, _view) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| SettingsView::new("general".into(), window, cx))
            })
            .expect("open settings window")
        });
        cx.run_until_parked();
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let rem = vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
            w.rem_size()
        });
        vcx.run_until_parked();

        let sidebar = assert_sidebar_layout(
            &mut vcx,
            "settings-sidebar",
            rem,
            &[
                (
                    "settings-nav-defaults-toggle",
                    "settings-nav-defaults-toggle-label",
                ),
                ("settings-nav-appearance", "settings-nav-appearance-label"),
                (
                    "settings-highlight-changed",
                    "settings-highlight-changed-label",
                ),
            ],
        );
        assert!(
            px(w_px) - sidebar.size.width >= px(600.),
            "narrow viewport {w_px}x{h_px} must retain >= 600px for settings content"
        );

        let defaults_btn = vcx
            .debug_bounds("settings-nav-defaults-toggle")
            .expect("game defaults nav button");
        vcx.simulate_mouse_move(defaults_btn.center(), None, gpui_kit::Modifiers::default());
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
    }

    // Narrow 960x600 with enlarged 22px rem must clamp the sidebar cleanly so
    // the content pane retains usable space and single-line labels do not wrap.
    {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                Default::default(),
                size(px(960.), px(600.)),
            ))),
            ..Default::default()
        };
        let (handle, _view) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                window.set_rem_size(px(22.));
                cx.new(|cx| SettingsView::new("general".into(), window, cx))
            })
            .expect("open enlarged settings window")
        });
        cx.run_until_parked();
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let rem = vcx.update(|w, cx| {
            w.set_rem_size(px(22.));
            w.refresh();
            let _ = w.draw(cx);
            w.rem_size()
        });
        vcx.run_until_parked();
        let sidebar = vcx
            .debug_bounds("settings-sidebar")
            .expect("missing settings-sidebar at 960x600 22px");
        assert!(
            sidebar.size.width <= px(960. * 0.36 + 1.0),
            "960x600 22px sidebar width {:?} should clamp to <= 36% of window",
            sidebar.size.width
        );
        assert!(
            px(960.) - sidebar.size.width >= px(600.),
            "960x600 22px viewport must retain >= 600px for settings content (sidebar={:?})",
            sidebar.size.width
        );
        let label = vcx
            .debug_bounds("settings-nav-defaults-toggle-label")
            .expect("defaults toggle label at 22px");
        assert!(
            label.size.height <= rem * 1.6,
            "enlarged 22px label wrapped vertically: {:?}",
            label.size.height
        );
    }

    // Per-game settings sidebar on 1280x800 with Italian labels.
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1280.), px(800.)),
        ))),
        ..Default::default()
    };
    let (game_handle, _game_view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| GameSettingsView::new(game_id, "launch".into(), window, cx))
        })
        .expect("open game settings window")
    });
    cx.run_until_parked();
    let mut game_vcx = VisualTestContext::from_window(game_handle, cx);
    let game_rem = game_vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
        w.rem_size()
    });
    game_vcx.run_until_parked();

    let mut game_items = vec![
        ("game-settings-row-launch", "game-settings-nav-launch-label"),
        ("game-settings-row-saves", "game-settings-nav-saves-label"),
        (
            "game-settings-highlight-changed",
            "game-settings-highlight-changed-label",
        ),
    ];
    if cfg!(windows) {
        game_items.push(("game-settings-row-hud", "game-settings-nav-hud-label"));
    } else {
        game_items.push((
            "game-settings-row-display-performance",
            "game-settings-nav-display-performance-label",
        ));
    }
    assert_sidebar_layout(
        &mut game_vcx,
        "game-settings-sidebar",
        game_rem,
        &game_items,
    );
}

#[gpui_kit::test]
fn game_settings_upscaling_header_title_keeps_wide_budget_at_1440x900(cx: &mut TestAppContext) {
    use std::path::Path;
    use std::sync::Arc;

    use gpui_kit::{Bounds, VisualTestContext, WindowBounds, px, size};
    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Store, UpdateRequest, UserInfo,
        async_trait,
    };
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

    struct UpscalingHeaderStore {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for UpscalingHeaderStore {
        fn runner(&self) -> Runner {
            Runner::Legendary
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            Ok(InstallInfo {
                app_name: app_name.into(),
                platform,
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("not supported")
        }
    }

    struct RestoreLanguage(String);
    impl Drop for RestoreLanguage {
        fn drop(&mut self) {
            irori_ui::i18n::set_language(&self.0);
        }
    }

    let _guard = crate::lock_test_settings();
    let _restore_lang = RestoreLanguage(irori_ui::i18n::language());

    cx.executor().allow_parking();
    let _ = test_backend();
    let tmp = tempfile::tempdir().expect("temp dir");
    let game_dir = tmp.path().join("upscaling-header-game");
    std::fs::create_dir_all(&game_dir).expect("game dir");
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "upscaling-header-game".into(),
            title: "Blood West".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: game_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let game_id = game.id();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(UpscalingHeaderStore { games: vec![game] }) as DynStore]
    })
    .expect("backend");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while backend.game(&game_id).is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(backend.game(&game_id).is_some());

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        irori_ui::i18n::set_language("pt_BR");
    });

    // 1440x900 viewport minus collapsed main sidebar rail (~1364 px).
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1364.), px(900.)),
        ))),
        ..Default::default()
    };
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_rem_size(px(18.));
            cx.new(|cx| crate::GameSettingsView::new(game_id, "display-gpu".into(), window, cx))
        })
        .expect("open game settings display-gpu window")
    });
    cx.run_until_parked();

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.set_rem_size(px(18.));
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    let title = vcx
        .debug_bounds("game-settings-header-title")
        .expect("game-settings-header-title rendered");
    // The header H1 title must retain a wide, single-line budget at 1440x900
    // after tightening the inline search box from 19 rem to 13.5 rem.
    assert!(
        title.size.width >= px(220.) && title.size.height <= px(48.),
        "GameSettings H1 title starved or wrapped at 1440x900: {title:?}"
    );
}

#[gpui_kit::test]
fn game_settings_sidebar_origin_label_localizes_emulation_in_pt_br(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    struct RestoreLang;
    impl Drop for RestoreLang {
        fn drop(&mut self) {
            irori_ui::i18n::set_language("en");
        }
    }
    let _lang = RestoreLang;
    let (handle, view) = open(cx, |window, cx| {
        irori_ui::i18n::set_language("pt_BR");
        crate::GameSettingsView::new(
            GameId::new(Runner::Emulation, "teste-ps2"),
            "general".into(),
            window,
            cx,
        )
    });
    let vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    let label = vcx.read(|cx| view.read(cx).origin_label());
    assert_eq!(label, "Emulado");
    assert_ne!(label, "Emulated");
}

#[gpui_kit::test]
fn game_settings_sidebar_renders_crisp_banner_photo_when_art_arrives(cx: &mut TestAppContext) {
    use gpui_kit::{Bounds, VisualTestContext, WindowBounds, WindowOptions, px, size};
    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Store, UpdateRequest, UserInfo,
        async_trait,
    };
    use irori_services::Backend;
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    struct BannerStore {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for BannerStore {
        fn runner(&self) -> Runner {
            Runner::Steam
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            Ok(InstallInfo {
                app_name: app_name.into(),
                platform,
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("not supported")
        }
    }

    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let _ = test_backend();
    let root = tempfile::tempdir().expect("tempdir for banner test");
    let game_dir = root.path().join("crimson-game");
    std::fs::create_dir_all(&game_dir).expect("game dir");
    let png_path = root.path().join("hero.png");
    let img = image::RgbaImage::from_pixel(320, 120, image::Rgba([220, 80, 40, 255]));
    img.save(&png_path).expect("write test hero png");
    let art_url = format!("file://{}", png_path.display());

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "3321460".into(),
            title: "Crimson Desert Enhanced".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: game_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            art_background: Some(art_url),
            ..Default::default()
        }
        .finalize(),
    );
    let game_id = game.id();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(BannerStore { games: vec![game] }) as DynStore]
    })
    .expect("start backend");
    let deadline = Instant::now() + Duration::from_secs(5);
    while backend.game(&game_id).is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(backend.game(&game_id).is_some());

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
    });

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1364.), px(900.)),
        ))),
        ..Default::default()
    };
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_rem_size(px(18.));
            cx.new(|cx| crate::GameSettingsView::new(game_id, "wine".into(), window, cx))
        })
        .expect("open game settings banner window")
    });

    let mut vcx = VisualTestContext::from_window(handle, cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut rendered = false;
    while Instant::now() < deadline {
        vcx.update(|w, cx| {
            w.set_rem_size(px(18.));
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        if vcx.debug_bounds("game-settings-sidebar-banner").is_some() {
            rendered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        rendered,
        "GameSettings sidebar card must render crisp banner image once art finishes loading"
    );
}

#[gpui_kit::test]
fn dormant_optiscaler_override_is_hidden_from_customizations(cx: &mut TestAppContext) {
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct StubOptiView;
    impl gpui_kit::Render for StubOptiView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            gpui_kit::div()
        }
    }

    let installed = Arc::new(AtomicBool::new(false));
    let installed_hook = Arc::clone(&installed);

    let id = GameId::new(Runner::Sideload, "optiscaler-dormant-test");
    let target = FormTarget::Game(id.clone());
    let (_handle, form) = open(cx, move |window, cx| {
        let mut hooks = irori_ui::hooks::Hooks::default();
        let flag = Arc::clone(&installed_hook);
        hooks.optiscaler_panel = Some(Arc::new(
            move |_id, _window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                let view = cx.new(|_| StubOptiView);
                let view_any: gpui_kit::AnyView = view.clone().into();
                let flag_is_on = Arc::clone(&flag);
                irori_ui::hooks::OptiscalerHandle {
                    has_unsaved_changes: Rc::new(|_| false),
                    discard_pending_changes: Rc::new(|_, _| {}),
                    view: view_any,
                    activate: Rc::new(|_, _| {}),
                    refresh: Rc::new(|_, _| {}),
                    probe_local_manifest: Rc::new(|_, _| {}),
                    select_lane: Rc::new(|_, _| {}),
                    is_installed_and_enabled: Rc::new(move |_| flag_is_on.load(Ordering::Relaxed)),
                    active_fg_display: Rc::new(|_| None),
                    has_frame_gen_conflict: Rc::new(|_| None),
                    render_save_bar: Rc::new(|_| None),
                    set_on_changed: Rc::new(|_, _| {}),
                    set_on_open_frame_gen: Rc::new(|_, _| {}),
                    observe: Rc::new(|_, _| gpui_kit::Subscription::new(|| {})),
                }
            },
        ));
        irori_ui::hooks::install(hooks, cx);
        irori_ui::backend(cx).settings.set_game_value(
            &id,
            "iroriOptiscaler",
            Some(serde_json::json!({ "forceReflex": 1 })),
        );
        SettingsForm::new(target, window, cx)
    });

    // When OptiScaler is not installed/enabled, stale iroriOptiscaler overrides
    // stay out of Customizations and the visible override count.
    cx.update(|cx| {
        let f = form.read(cx);
        assert!(f.optiscaler_dormant(cx));
        assert_eq!(f.visible_overridden_count(cx), 0);
        assert!(
            !f.unmatched_overridden_keys(cx)
                .iter()
                .any(|k| k == "iroriOptiscaler")
        );
    });

    // Once OptiScaler is installed and enabled, the override shows up again.
    installed.store(true, Ordering::Relaxed);
    cx.update(|cx| {
        let f = form.read(cx);
        assert!(!f.optiscaler_dormant(cx));
        assert_eq!(f.visible_overridden_count(cx), 1);
        assert!(
            f.unmatched_overridden_keys(cx)
                .iter()
                .any(|k| k == "iroriOptiscaler")
        );
    });
}

#[gpui_kit::test]
fn gdrive_sync_panel_handles_modes_byok_disclosure_cancel_and_drop(cx: &mut TestAppContext) {
    use gpui_kit::{VisualTestContext, component::WindowExt as _};
    use irori_core::CancellationToken;
    use irori_services_backups::BackupsServiceExt as _;
    use irori_settings_schema::SyncMode;
    use irori_ui::save_backups::ludusavi_panel;

    use crate::sync::SyncPanel;

    cx.executor().allow_parking();
    let backend = test_backend();
    let _ = backend.set_gdrive_oauth_app(None);
    let _ = backend.sign_out_gdrive();

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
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
    fn wait_until(
        vcx: &mut VisualTestContext,
        mut done: impl FnMut(&mut gpui_kit::App) -> bool,
    ) -> bool {
        for _ in 0..80 {
            vcx.run_until_parked();
            if vcx.update(|_, cx| done(cx)) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }
    assert!(
        wait_until(&mut vcx, |cx| panel.read(cx).gdrive.loaded),
        "Google Drive state should load off the UI thread"
    );

    // Selecting Google Drive renders the signed-out state and disables Sync now.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.set_mode_for_test(SyncMode::GoogleDrive, window, cx)
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("sync-mode-4").is_some());
    assert!(vcx.debug_bounds("sync-gdrive-signed-out").is_some());
    assert!(vcx.debug_bounds("sync-gdrive-byok-disclosure").is_some());
    assert!(
        vcx.read(|cx| panel
            .read(cx)
            .sync_unavailable_for_mode(SyncMode::GoogleDrive)),
        "Sync now must be disabled while Google Drive is signed out"
    );

    // BYOK disclosure auto-expands when no OAuth app is configured and collapses
    // when built-in OAuth credentials exist.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.gdrive.has_builtin = false;
            p.gdrive.has_custom = false;
            p.gdrive.byok_expanded = None;
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.read(|cx| panel.read(cx).gdrive.is_byok_expanded()));
    assert!(vcx.debug_bounds("sync-gdrive-byok-fields").is_some());

    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.gdrive.has_builtin = true;
            p.gdrive.byok_expanded = None;
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(!vcx.read(|cx| panel.read(cx).gdrive.is_byok_expanded()));
    assert!(vcx.debug_bounds("sync-gdrive-byok-fields").is_none());

    // Saving custom BYOK OAuth persists off the UI thread and clears client_secret
    // so saved secrets are never echoed back into the input.
    let gen_before_save = vcx.read(|cx| panel.read(cx).gdrive.load_gen);
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.gdrive.has_builtin = false;
            p.gdrive.byok_expanded = Some(true);
            p.gdrive.client_id.update(cx, |s, cx| {
                s.set_value("12345.apps.googleusercontent.com", window, cx)
            });
            p.gdrive
                .client_secret
                .update(cx, |s, cx| s.set_value("top-secret-value", window, cx));
            p.save_gdrive_oauth(window, cx);
        });
    })
    .unwrap();
    assert!(
        wait_until(&mut vcx, |cx| {
            let g = &panel.read(cx).gdrive;
            !g.saving_oauth && g.has_custom
        }),
        "custom OAuth app should save off UI thread"
    );
    vcx.read(|cx| {
        let g = &panel.read(cx).gdrive;
        assert!(
            g.load_gen > gen_before_save,
            "saving custom OAuth must bump load_gen to invalidate stale loads"
        );
        assert_eq!(
            g.custom_client_id.as_deref(),
            Some("12345.apps.googleusercontent.com")
        );
        assert!(
            g.client_secret.read(cx).value().is_empty(),
            "saved client_secret must never be displayed back into the input"
        );
    });

    let gen_before_clear = vcx.read(|cx| panel.read(cx).gdrive.load_gen);
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.clear_gdrive_oauth(window, cx));
    })
    .unwrap();
    assert!(
        wait_until(&mut vcx, |cx| {
            let g = &panel.read(cx).gdrive;
            !g.saving_oauth && !g.has_custom
        }),
        "custom OAuth app should clear off UI thread"
    );
    assert!(
        vcx.read(|cx| panel.read(cx).gdrive.load_gen) > gen_before_clear,
        "clearing custom OAuth must bump load_gen to invalidate stale loads"
    );

    // Active sign-in marks has_active_work(), renders the waiting row, and Cancel
    // cancels the CancellationToken.
    let token = CancellationToken::new();
    let token_obs = token.clone();
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.gdrive.signing_in = Some(token);
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.read(|cx| panel.read(cx).has_active_work()));
    assert!(vcx.debug_bounds("sync-gdrive-waiting").is_some());
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.cancel_gdrive_sign_in(cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(token_obs.is_cancelled());
    assert!(!vcx.read(|cx| panel.read(cx).has_active_work()));

    // Signed-in state enables Sync now, renders the Drive folder input, and Sign out
    // asks for confirmation before deleting credentials.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.gdrive.account = Some("player@example.com".into());
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("sync-gdrive-signed-in").is_some());
    assert!(!vcx.read(|cx| {
        panel
            .read(cx)
            .sync_unavailable_for_mode(SyncMode::GoogleDrive)
    }));

    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.confirm_sign_out_gdrive(window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("dialog-0").is_some());
    assert_eq!(
        vcx.read(|cx| panel.read(cx).gdrive.account.clone())
            .as_deref(),
        Some("player@example.com"),
        "sign out confirmation dialog must not clear account before confirmation"
    );
    vcx.update_window(handle, |_, window, cx| {
        window.close_dialog(cx);
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.sync.mode = SyncMode::Off);
    })
    .unwrap();

    // Dropping SyncPanel cancels any in-progress browser sign-in token.
    let drop_token = CancellationToken::new();
    let drop_token_obs = drop_token.clone();
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, _| {
            p.gdrive.signing_in = Some(drop_token);
        });
        window.remove_window();
    })
    .unwrap();
    drop(panel);
    vcx.run_until_parked();
    assert!(
        drop_token_obs.is_cancelled(),
        "dropping SyncPanel must cancel an in-progress Google Drive sign-in"
    );
}

#[gpui_kit::test]
fn gdrive_zero_friction_json_import_picker_and_expired_states(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;
    use irori_core::CancellationToken;
    use irori_services_backups::{BackupsServiceExt as _, SyncReport};
    use irori_settings_schema::{CopyMode, CopyPrefs, SyncMode};
    use irori_ui::save_backups::ludusavi_panel;

    use crate::sync::SyncPanel;

    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let backend = test_backend();
    let _ = backend.set_gdrive_oauth_app(None);
    let _ = backend.sign_out_gdrive();
    backend.settings.update_app(|s| {
        s.sync.mode = SyncMode::GoogleDrive;
        s.sync.copies = CopyPrefs::default();
    });

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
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
    let wait_until = |vcx: &mut VisualTestContext,
                      mut done: Box<dyn FnMut(&mut gpui_kit::App) -> bool>|
     -> bool {
        for _ in 0..80 {
            vcx.run_until_parked();
            if vcx.update(|_, cx| done(cx)) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    };
    assert!(wait_until(
        &mut vcx,
        Box::new({
            let panel = panel.clone();
            move |cx| panel.read(cx).gdrive.loaded
        })
    ));

    // 1. Disconnected Google Drive hides `sync-now`.
    vcx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("sync-gdrive-signed-out").is_some());
    assert!(
        vcx.debug_bounds("sync-now").is_none(),
        "Sync now must stay hidden while Google Drive is disconnected"
    );

    // 2. Malformed JSON import is rejected cleanly without writing secrets.
    let tmp = tempfile::tempdir().expect("tempdir");
    let bad_path = tmp.path().join("bad.json");
    std::fs::write(&bad_path, "{not-json").expect("write bad json");
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.import_gdrive_oauth_file(bad_path.clone(), window, cx)
        });
    })
    .unwrap();
    assert!(wait_until(
        &mut vcx,
        Box::new({
            let panel = panel.clone();
            move |cx| !panel.read(cx).gdrive.saving_oauth
        })
    ));
    assert!(!backend.gdrive_has_custom_oauth());

    // 3. Valid Google Desktop `installed` JSON seals credentials without exposing client_secret in UI state.
    let installed_json = r#"{
        "installed": {
            "client_id": "980303-imported.apps.googleusercontent.com",
            "client_secret": "GOCSPX-never-exposed-in-ui"
        }
    }"#;
    let ok_path = tmp.path().join("client_secret.json");
    std::fs::write(&ok_path, installed_json).expect("write valid json");
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.import_gdrive_oauth_file(ok_path.clone(), window, cx)
        });
    })
    .unwrap();
    assert!(wait_until(
        &mut vcx,
        Box::new({
            let panel = panel.clone();
            move |cx| !panel.read(cx).gdrive.saving_oauth && panel.read(cx).gdrive.has_custom
        })
    ));
    vcx.read(|cx| {
        let g = &panel.read(cx).gdrive;
        assert_eq!(
            g.custom_client_id.as_deref(),
            Some("980303-imported.apps.googleusercontent.com")
        );
        assert!(
            g.client_secret.read(cx).value().is_empty(),
            "client_secret must never be exposed in UI state after JSON import"
        );
    });

    // 4. Waiting state hides `sync-now` and shows `Open again` + `Cancel`.
    let token = CancellationToken::new();
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.gdrive.signing_in = Some(token);
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("sync-gdrive-waiting").is_some());
    assert!(vcx.debug_bounds("sync-gdrive-reopen").is_some());
    assert!(vcx.debug_bounds("sync-now").is_none());
    vcx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |p, cx| p.cancel_gdrive_sign_in(cx));
    })
    .unwrap();

    // 5. Fresh sign-in with all CopyPrefs::Off opens 1-step post-login checklist
    //    pre-selecting only `backups`; `Not now` keeps CopyPrefs Off.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.on_gdrive_signed_in("player@example.com".into(), window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("sync-now").is_some());
    assert!(vcx.debug_bounds("sync-gdrive-post-login").is_some());
    vcx.read(|cx| {
        let picker = panel
            .read(cx)
            .gdrive
            .post_login_picker
            .expect("picker must appear when all copies are Off");
        assert!(picker.backups);
        assert!(!picker.saves);
        assert!(!picker.screenshots);
    });
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.dismiss_post_login_copies(cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("sync-gdrive-post-login").is_none());
    assert_eq!(backend.settings.app().sync.copies, CopyPrefs::default());

    // 6. Fresh sign-in again + Apply persists backups = Automatic, keeping saves/screenshots Off.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.on_gdrive_signed_in("player@example.com".into(), window, cx);
            p.apply_post_login_copies(window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    let copies = backend.settings.app().sync.copies.clone();
    assert_eq!(copies.backups, CopyMode::Automatic);
    assert_eq!(copies.saves, CopyMode::Off);
    assert_eq!(copies.screenshots, CopyMode::Off);
    assert!(vcx.debug_bounds("sync-gdrive-post-login").is_none());

    // 7. Subsequent sign-in when copies are already configured does NOT reopen the picker.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.on_gdrive_signed_in("player@example.com".into(), window, cx);
        });
    })
    .unwrap();
    assert!(vcx.read(|cx| panel.read(cx).gdrive.post_login_picker.is_none()));

    // 8. Expired session hides `sync-now` and renders the explicit reconnect row.
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| {
            p.status.last = Some(SyncReport {
                error: Some("Google Drive session expired".into()),
                session_expired: true,
                ..Default::default()
            });
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("sync-gdrive-expired").is_some());
    assert!(vcx.debug_bounds("sync-gdrive-reconnect").is_some());
    assert!(vcx.debug_bounds("sync-now").is_none());

    // Cleanup for sibling tests.
    let _ = backend.set_gdrive_oauth_app(None);
    backend.settings.update_app(|s| {
        s.sync.mode = SyncMode::Off;
        s.sync.copies = CopyPrefs::default();
    });
}
