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
fn test_backend() -> Backend {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
}

fn open<V: gpui_kit::Render>(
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
        // controller connect, and the unified Shortcuts panel surface under "controller".
        assert_eq!(app_form.read(cx).visible_count(), 6);
        assert!(general > 20);
    });
}

#[gpui_kit::test]
fn the_controller_page_draws_the_button_map_and_saves_choices(cx: &mut TestAppContext) {
    use irori_core::controller_prefs::{ConfirmButton, GlyphStyle};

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
fn the_renodx_panel_draws_for_a_game_it_cannot_change(cx: &mut TestAppContext) {
    let id = GameId::new(Runner::Sideload, "renodx-panel-test");
    let (handle, panel) = open(cx, move |window, cx| {
        crate::renodx::RenodxPanel::new(id, window, cx)
    });
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.activate(window, cx));
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_replay_panel_shows_each_way_to_get_the_shortcuts(cx: &mut TestAppContext) {
    use irori_services::ShortcutState;
    use irori_services::replay::bindings::{Binding, Compositor, Program};

    use crate::replay::ReplayPanel;

    let (handle, panel) = open(cx, |window, cx| ReplayPanel::new(None, window, cx));
    let sway = Binding::new(Some(Compositor::Sway), &Program(vec!["irori".into()]));
    let states = [
        ShortcutState::Off,
        ShortcutState::Portal {
            clip: Some("Alt+F10".into()),
            screenshot: None,
        },
        ShortcutState::Portal {
            clip: Some(String::new()),
            screenshot: Some("Alt+F12".into()),
        },
        ShortcutState::Grabbed {
            clip: "Alt+F10".into(),
            screenshot: "Alt+F12".into(),
        },
        ShortcutState::Commands(sway.clone()),
        ShortcutState::Commands(Binding::new(None, &Program(vec!["irori".into()]))),
        ShortcutState::Unavailable,
    ];
    for state in states {
        cx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| p.set_shortcut(state, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    }
    // Even while the replay buffer is off and shortcuts are Off, the setup
    // section is still rendered so Alt+F12 screenshots can be configured.
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.set_shortcut(ShortcutState::Off, cx));
        window.refresh();
        let _ = window.draw(cx);
        assert!(!irori_ui::backend(cx).settings.app().game.replay.enabled);
    })
    .unwrap();
    assert!(
        vcx.debug_bounds("replay-shortcut-setup").is_some(),
        "shortcuts section must stay visible when replay buffer is disabled"
    );
    // Copy puts the exact lines for Sway's configuration on the clipboard.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.copy_binding(sway.lines.clone(), window, cx))
    })
    .unwrap();
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some(
            "bindsym Mod1+F10 exec irori --save-clip\nbindsym Mod1+F12 exec irori --screenshot"
                .to_string()
        )
    );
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
    use irori_services::QuickLaunchShortcut;
    use irori_services::replay::bindings::{Binding, Compositor, Program};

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

    // Appearance options render directly without a disclosure toggle.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("appearance", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("row-iroriUi.coverHover").is_some());
    assert!(vcx.debug_bounds("row-iroriUi.wallpaperColors").is_some());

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

    // Library: unified install folders show Change... on Default and hide Move when < 2 folders.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_subtab_for_test("library", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("library-folder-change-default").is_some());
    assert!(vcx.debug_bounds("library-folder-move-0").is_none());

    // Downloads: speed presets and segmented network mode control render cleanly.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_subtab_for_test("downloads", window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(vcx.debug_bounds("speed-preset-15360").is_some());
    assert!(vcx.debug_bounds("network-mode-offline").is_some());

    // Integrations: achievement notices are ON by default so detail chips render immediately,
    // and disappear when turned off.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_subtab_for_test("integrations", window, cx)
        });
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
        version: "9.9.9".into(),
        url: "https://github.com/irori-app/irori/releases/tag/v9.9.9".into(),
    };
    let cases = [
        AppUpdateStatus {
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
        ["wine", "performance", "gamescope", "launch", "replay"]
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
        ("launchbox", "search-page-advanced"),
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
    use irori_core::SyncMode;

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

    // Library backup opens the Save copy to file modal; Reset all settings moved to Advanced -> System.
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

    // Reset all settings now lives in Advanced -> System, and deep-link opens it directly.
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
        SettingsSection::Advanced
    );
    assert_eq!(
        vcx.read(|cx| view.read(cx).advanced_tab_for_test()),
        "system"
    );
    assert!(vcx.debug_bounds("row-action.reset-settings").is_some());

    // Search keywords for reset/factory/redefinir surface Advanced, while ludusavi surfaces Saves & backup.
    for (query, expected_btn) in [
        ("reset", "search-page-advanced"),
        ("factory", "search-page-advanced"),
        ("redefinir", "search-page-advanced"),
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

    // Sync renders cleanly across all four transport modes.
    vcx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_section("backup/sync", window, cx));
    })
    .unwrap();
    for mode in [
        SyncMode::Off,
        SyncMode::Folder,
        SyncMode::Webdav,
        SyncMode::Rclone,
    ] {
        vcx.update_window(handle, |_, window, cx| {
            let sync = view.read(cx).backup_panel().read(cx).sync_panel_for_test();
            sync.update(cx, |s, cx| s.set_mode_for_test(mode, window, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    }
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
        assert!(subtabs.iter().any(|s| s.route_id == "controller/overlay"));
        assert!(subtabs.iter().any(|s| s.route_id == "advanced/artwork"));
        assert!(subtabs.iter().any(|s| s.route_id == "advanced/system"));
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
            bp.breadcrumb.contains("App"),
            "expected General breadcrumb to include App sub-tab: {}",
            bp.breadcrumb
        );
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
            art_cache.breadcrumb.contains("Storage"),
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
    use irori_services::storage::{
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

    // Settings -> Advanced -> Artwork & metadata shortcut opens Free Up Space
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
    use irori_core::TrayIconMode;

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
fn advanced_subtabs_order_igdb_and_link_to_stores(cx: &mut TestAppContext) {
    use gpui_kit::{App, VisualTestContext, Window};

    let (handle, view) = open(cx, |window, cx| {
        SettingsView::new("advanced".into(), window, cx)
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

    // Default sub-tab is Artwork & metadata; IGDB and LaunchBox panels stay
    // hidden while their toggles are off and nothing is stored.
    redraw(&mut vcx, &mut |_, _| {});
    assert_eq!(
        vcx.read(|cx| view.read(cx).section()),
        SettingsSection::Advanced
    );
    assert_eq!(
        vcx.read(|cx| view.read(cx).advanced_tab_for_test()),
        "artwork"
    );
    let paths_off = vcx.read(|cx| view.read(cx).app_form().read(cx).visible_paths());
    assert!(paths_off.contains(&"steamGridDbApiKey"));
    assert!(paths_off.contains(&"iroriIgdb"));
    assert!(!paths_off.contains(&"iroriArtCacheLimit"));
    assert!(!paths_off.contains(&"panel.igdb"));
    assert!(!paths_off.contains(&"panel.launchbox"));
    assert!(!paths_off.contains(&"allowInstallationBrokenAnticheat"));

    // Turning IGDB on reveals panel.igdb directly underneath iroriIgdb,
    // ahead of Steam title matching.
    redraw(&mut vcx, &mut |window, cx| {
        let app_form = view.read(cx).app_form().clone();
        app_form.update(cx, |f, cx| {
            f.write_for_test("iroriIgdb", Value::Bool(true), window, cx)
        });
    });
    let paths_on = vcx.read(|cx| view.read(cx).app_form().read(cx).visible_paths());
    let pos = |p| paths_on.iter().position(|&x| x == p).unwrap();
    assert_eq!(pos("panel.igdb"), pos("iroriIgdb") + 1);
    assert!(pos("panel.igdb") < pos("iroriSteamTitleMatch"));

    // Deep-linking legacy "advanced/compat" switches directly to System.
    redraw(&mut vcx, &mut |window, cx| {
        view.update(cx, |v, cx| v.set_section("advanced/compat", window, cx));
    });
    assert_eq!(
        vcx.read(|cx| view.read(cx).advanced_tab_for_test()),
        "system"
    );
    let compat_paths = vcx.read(|cx| view.read(cx).app_form().read(cx).visible_paths());
    assert!(compat_paths.contains(&"defaultSteamPath"));
    assert_eq!(
        compat_paths.contains(&"allowInstallationBrokenAnticheat"),
        cfg!(target_os = "linux")
    );
    assert!(!compat_paths.contains(&"steamGridDbApiKey"));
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
        view.update(cx, |v, cx| v.set_subtab_for_test("library", w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("library-folder-open-0").is_some(),
        "Default install folder row should show a one-click Open folder button"
    );

    // Directory input in General -> Downloads should render the open-folder button.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.set_subtab_for_test("downloads", w, cx));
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
fn renodx_not_installed_controls_stay_within_card_bounds(cx: &mut TestAppContext) {
    use std::sync::Arc;

    use gpui_kit::{
        Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, VisualTestContext,
        Window, div, rems,
    };
    use irori_reshade::renodx::{Catalog, DOWNLOADS_URL};
    use irori_services::RenodxStatus;

    let index = serde_json::json!({"games": [{"title": "Hades II", "mods": [
        {"id": "hades2", "title": "Hades II",
         "artifacts": [{"name": "renodx-hades2.addon64", "arch": "x64"}]}
    ]}]});
    let release = serde_json::json!({"assets": [{
        "name": "renodx-hades2.addon64",
        "digest": format!("sha256:{}", "a".repeat(64)),
        "updated_at": "2026-11-10T00:00:00Z",
        "browser_download_url": format!("{DOWNLOADS_URL}renodx-hades2.addon64"),
    }]});
    let catalog = Arc::new(
        Catalog::parse(
            index.to_string().as_bytes(),
            release.to_string().as_bytes(),
            DOWNLOADS_URL,
        )
        .expect("catalog"),
    );

    struct Host {
        width: f32,
        panel: Entity<crate::renodx::RenodxPanel>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(rems(self.width)).child(self.panel.clone())
        }
    }

    // 1. Matched 1-click hero card (Exact + Engine) keeps CTA and footer inside card bounds.
    for (width, match_kind) in [
        (48.0_f32, Some(irori_services::RenodxMatchKind::Exact)),
        (
            32.0_f32,
            Some(irori_services::RenodxMatchKind::Engine(
                irori_services::RenodxDetectedEngine::Unreal,
            )),
        ),
        (26.0_f32, Some(irori_services::RenodxMatchKind::Exact)),
    ] {
        let status = RenodxStatus {
            catalog: Some(catalog.clone()),
            suggested: vec!["hades2".into()],
            match_kind,
            ..Default::default()
        };
        let (handle, _) = open(cx, move |window, cx| {
            let id = GameId::new(Runner::Sideload, "renodx-layout-test");
            let panel = cx.new(|cx| {
                let mut p = crate::renodx::RenodxPanel::new(id, window, cx);
                p.set_status_for_test(status, window, cx);
                p
            });
            Host { width, panel }
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let card = vcx.debug_bounds("renodx-panel-card").expect("card bounds");
        let actions = vcx.debug_bounds("renodx-actions").expect("actions bounds");
        let install = vcx.debug_bounds("renodx-install").expect("renodx-install");
        let choose = vcx.debug_bounds("renodx-choose").expect("renodx-choose");
        let list = vcx.debug_bounds("renodx-list").expect("renodx-list");
        for (btn_id, btn) in [
            ("renodx-install", install),
            ("renodx-choose", choose),
            ("renodx-list", list),
            ("renodx-actions", actions),
        ] {
            assert!(
                btn.left() >= card.left()
                    && btn.right() <= card.right()
                    && btn.top() >= card.top()
                    && btn.bottom() <= card.bottom(),
                "width={width}rem: {btn_id} {btn:?} escaped card {card:?}"
            );
        }
        assert!(
            actions.top() >= install.bottom(),
            "width={width}rem: footer actions {actions:?} overlapped hero install CTA {install:?}"
        );
    }

    // 2. Manual no-match state shows the searchable select + install button + footer inside card bounds.
    for width in [48.0_f32, 32.0_f32, 26.0_f32] {
        let status = RenodxStatus {
            catalog: Some(catalog.clone()),
            suggested: Vec::new(),
            match_kind: None,
            ..Default::default()
        };
        let (handle, _) = open(cx, move |window, cx| {
            let id = GameId::new(Runner::Sideload, "renodx-nomatch-layout-test");
            let panel = cx.new(|cx| {
                let mut p = crate::renodx::RenodxPanel::new(id, window, cx);
                p.set_status_for_test(status, window, cx);
                p
            });
            Host { width, panel }
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let card = vcx.debug_bounds("renodx-panel-card").expect("card bounds");
        let select = vcx
            .debug_bounds("renodx-select-wrap")
            .expect("select bounds");
        let actions = vcx.debug_bounds("renodx-actions").expect("actions bounds");
        let install = vcx.debug_bounds("renodx-install").expect("renodx-install");
        let choose = vcx.debug_bounds("renodx-choose").expect("renodx-choose");
        let list = vcx.debug_bounds("renodx-list").expect("renodx-list");
        for (btn_id, btn) in [
            ("renodx-select-wrap", select),
            ("renodx-install", install),
            ("renodx-choose", choose),
            ("renodx-list", list),
            ("renodx-actions", actions),
        ] {
            assert!(
                btn.left() >= card.left()
                    && btn.right() <= card.right()
                    && btn.top() >= card.top()
                    && btn.bottom() <= card.bottom(),
                "no-match width={width}rem: {btn_id} {btn:?} escaped card {card:?}"
            );
        }
        assert!(
            actions.top() >= select.bottom(),
            "no-match width={width}rem: actions {actions:?} overlapped select {select:?}"
        );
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
        vcx.debug_bounds("settings-general-tabs").is_some(),
        "General sub-tabs capsule container should render"
    );
    let downloads_pill = vcx
        .debug_bounds("settings-general-tabs-2")
        .expect("Downloads capsule pill should render");
    vcx.simulate_click(downloads_pill.center(), Default::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("row-iroriWebDownloads.defaultFolder")
            .is_some(),
        "Clicking the Downloads capsule pill should switch to the Downloads sub-tab"
    );

    // Controller sub-tabs render as a capsule bar and switch between Overview, In-game remaps, Test, Big Picture, and In-game overlay.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.open_section(SettingsSection::Controller, w, cx)
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("settings-controller-tabs").is_some(),
        "Controller sub-tabs capsule container should render"
    );
    let overlay_pill = vcx
        .debug_bounds("settings-controller-tabs-3")
        .expect("Overlay capsule pill should render");
    vcx.simulate_click(overlay_pill.center(), Default::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("overlay-open-with").is_some(),
        "Clicking the Shortcuts capsule pill should show the Open with Big Picture trigger"
    );
    assert!(
        vcx.debug_bounds("overlay-vol-indicator").is_some(),
        "Clicking the Shortcuts capsule pill should show the inline volume indicator toggle"
    );

    // Advanced sub-tabs should render as a capsule bar with count badges.
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| v.open_section(SettingsSection::Advanced, w, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("settings-advanced-tabs").is_some(),
        "Advanced sub-tabs capsule container should render"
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
        DynStore, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
        InstallRequest, InstalledInfo, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome,
        RemoveArgs, Store, UpdateRequest, UserInfo, async_trait,
    };

    use crate::game_view::{GameSection, GameSettingsView};

    struct PerfTestStore {
        runner: Runner,
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store for PerfTestStore {
        fn runner(&self) -> Runner {
            self.runner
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
        assert_eq!(v.active_subtab_for_test(), None);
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

        // Switch back to the dedicated OptiScaler sidebar section.
        vcx.update(|w, cx| {
            view.update(cx, |v, cx| v.set_section("optiscaler", w, cx));
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.section(), GameSection::OptiScaler);
            assert_eq!(v.active_subtab_for_test(), None);
            assert_eq!(v.form().read(cx).visible_paths(), vec!["panel.optiscaler"]);
        });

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
            assert_eq!(v.active_subtab_for_test(), None);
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
fn reshade_panel_renders_config_controls_when_installed(cx: &mut TestAppContext) {
    let id = GameId::new(Runner::Sideload, "reshade-config-ui-test");
    let (handle, panel) = open(cx, move |window, cx| {
        crate::reshade::ReshadePanel::new(id, window, cx)
    });
    let manifest: irori_reshade::Manifest = serde_json::from_value(serde_json::json!({
        "version": "6.8.0",
        "exe": "/tmp/game/Game.exe",
        "machine": "x64",
        "api": "dxgi",
        "dll": "dxgi.dll",
        "dir": "/tmp/game",
        "enabled": true,
        "complete": true,
        "overrides": ["dxgi", "d3dcompiler_47"],
        "files": []
    }))
    .expect("manifest");
    let status = irori_services::ReshadeStatus {
        manifest: Some(manifest),
        latest: Some("6.8.0".to_string()),
        anticheat: Vec::new(),
        renodx: None,
        config: Some(irori_reshade::ReshadeConfig {
            overlay_key: irori_reshade::ReshadeKey::from_gpui_key("insert", false, false, false),
            effects_key: irori_reshade::ReshadeKey::from_gpui_key("f2", false, true, false),
            preset_path: Some("ReShadePreset.ini".to_string()),
            performance_mode: true,
            skip_tutorial: true,
            show_fps: false,
            show_clock: true,
        }),
        presets: vec!["ReShadePreset.ini".to_string(), "Vivid.ini".to_string()],
        target_exe: Some("Game.exe".to_string()),
    };
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.set_status_for_test(status, window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn hex_patches_panel_renders_custom_and_restore_button(cx: &mut TestAppContext) {
    use irori_services::hex_patch::{
        HexBackupState, HexCandidateBinary, HexFileEntry, HexFileStatus, HexGameStatus,
        HexPatchMode, HexPatchRecord,
    };
    let id = GameId::new(Runner::Steam, "hex-ui-test");
    let (handle, panel) = open(cx, move |window, cx| {
        crate::hex_patches::HexPatchesPanel::new(id, window, cx)
    });
    let exe = std::path::PathBuf::from("/tmp/game/Binaries/Win64/Game-Win64-Shipping.exe");
    let status = HexGameStatus {
        game_root: std::path::PathBuf::from("/tmp/game"),
        candidates: vec![HexCandidateBinary {
            path: exe.clone(),
            rel_path: "Binaries/Win64/Game-Win64-Shipping.exe".into(),
            size_bytes: 64 * 1024 * 1024,
            recommended: true,
        }],
        entries: vec![HexFileStatus {
            entry: HexFileEntry {
                rel_path: "Binaries/Win64/Game-Win64-Shipping.exe".into(),
                abs_path: exe,
                backup_file: "0123456789abcdef-Game-Win64-Shipping.exe".into(),
                original_sha256: "0123456789abcdef0123456789abcdef".into(),
                patched_sha256: "fedcba9876543210fedcba9876543210".into(),
                patches: vec![HexPatchRecord {
                    id: "p1".into(),
                    label: "Aspect ratio 3440×1440".into(),
                    mode: HexPatchMode::FindReplace {
                        find: "39 8E E3 3F".into(),
                        replace: "8E E3 18 40".into(),
                    },
                    offsets: vec![0x24B810],
                    applied_at: "2026-12-07T00:00:00Z".into(),
                }],
            },
            state: HexBackupState::BackedUp,
            backup_exists: true,
        }],
        anticheat: Vec::new(),
    };
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.set_status_for_test(status, window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn frame_gen_and_vkbasalt_panels_render_cleanly(cx: &mut TestAppContext) {
    let id = GameId::new(Runner::Steam, "framegen-vkbasalt-ui-test");
    let id_vk = id.clone();
    let (h1, _fg) = open(cx, move |_, _| crate::frame_gen::FrameGenPanel::new(id));
    let mut vcx = gpui_kit::VisualTestContext::from_window(h1, cx);
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    if cfg!(target_os = "linux") {
        assert!(vcx.debug_bounds("fg-method-none").is_some());
        assert!(vcx.debug_bounds("fg-method-lsfg").is_some());
        assert!(vcx.debug_bounds("fg-method-mako").is_some());
        let lsfg_center = vcx.debug_bounds("fg-method-lsfg").unwrap().center();
        vcx.simulate_click(lsfg_center, gpui_kit::Modifiers::default());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        assert!(vcx.debug_bounds("fg-lsfg-mult-0").is_some());
    }
    drop(vcx);

    let (h2, _vk) = open(cx, move |window, cx| {
        crate::vkbasalt_panel::VkBasaltPanel::new(id_vk, window, cx)
    });
    cx.update_window(h2, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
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
        assert_eq!(v.section(), SettingsSection::Advanced);
        assert_eq!(v.advanced_tab_for_test(), "system");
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
        assert_eq!(v.section(), SettingsSection::Advanced);
        assert_eq!(v.advanced_tab_for_test(), "system");
        assert!(v.defaults_form().is_none());
    });
}

#[gpui_kit::test]
fn game_settings_tools_shows_create_prefix_for_uninstalled_windows_game(cx: &mut TestAppContext) {
    use std::path::Path;
    use std::sync::Arc;

    use crate::GameSettingsView;
    use irori_core::{
        DynStore, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
        InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, RemoveArgs,
        Runner, Store, UpdateRequest, UserInfo, async_trait,
    };

    struct UninstalledStore {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store for UninstalledStore {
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
            .replace_app(irori_core::AppSettings::default());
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
        DynStore, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
        InstallRequest, InstalledInfo, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome,
        RemoveArgs, Runner, Store, UpdateRequest, UserInfo, async_trait,
    };
    use std::path::Path;
    use std::sync::Arc;

    struct HighlightTestStore {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store for HighlightTestStore {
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
        .replace_app(irori_core::AppSettings::default());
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
        if !cfg!(windows) {
            assert!(idx.has_subtab(GameSection::DisplayPerformance, "display-gpu"));
        }
        assert_eq!(idx.total_count(), 4);
    });
    if cfg!(target_os = "linux") {
        assert!(
            vcx.debug_bounds("game-subtab-changed-dot-display-gpu")
                .is_some()
        );
        assert!(
            vcx.debug_bounds("game-subtab-changed-dot-gamescope")
                .is_some()
        );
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
            assert_eq!(v.active_subtab_for_test(), Some("gamescope"));
        });
    }

    // Reset global preference cleanly for sibling tests.
    backend
        .settings
        .update_app(|s| s.ui.highlight_changed_settings = false);
}
