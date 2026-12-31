use std::path::{Path, PathBuf};

use irori_core::{GameInfo, GameMode, GameOverrides, Runner};
use irori_settings_schema::EnvVar;
use irori_ui::store_ports::sideload::{SideloadApp, SideloadPlatform};

use super::helpers::*;
use super::openers::{dropped_app, rom_as_app};
use super::*;

impl SideloadDialog {
    pub(crate) fn toggle_more_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        self.more = open;
        cx.notify();
    }

    pub(crate) fn toggle_compat_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        self.compat_expanded = open;
        cx.notify();
    }

    pub(crate) fn set_env_vars_for_test(
        &mut self,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.to_string();
        self.env_vars
            .update(cx, |s, cx| s.set_value(value, window, cx));
        cx.notify();
    }

    pub(crate) fn find_online_flash_for_test(&self) -> Option<u64> {
        self.find_online_flash
    }

    pub(crate) fn error_for_test(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn installer_error_for_test(&self) -> Option<SharedString> {
        match &self.installer {
            InstallerState::Manual {
                exit_error: Some(failure),
                ..
            } => Some(super::installer::format_sideload_installer_failure(failure)),
            _ => None,
        }
    }

    pub(crate) fn picker_for_test(&self) -> Option<Entity<ArtPicker>> {
        self.picker.clone()
    }

    pub(crate) fn set_art_for_test(
        &mut self,
        cover: Option<&str>,
        background: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(cover) = cover {
            let cover = cover.to_string();
            self.cover
                .update(cx, |s, cx| s.set_value(cover, window, cx));
        }
        if let Some(background) = background {
            let background = background.to_string();
            self.background
                .update(cx, |s, cx| s.set_value(background, window, cx));
        }
        cx.notify();
    }

    pub(crate) fn set_title_for_test(
        &mut self,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.to_string();
        self.title
            .update(cx, |s, cx| s.set_value(value, window, cx));
        cx.notify();
    }

    pub(crate) fn browse_executable_for_test(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_browse(
            |d| &d.executable,
            std::future::ready(Some(path)),
            window,
            cx,
        );
    }

    pub(crate) fn browse_install_folder_for_test(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_browse(
            |d| &d.install_folder,
            std::future::ready(Some(path)),
            window,
            cx,
        );
    }

    pub(crate) fn save_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(window, cx);
    }

    pub(crate) fn wine_setup_for_test(&self, cx: &App) -> Option<WineSetup> {
        self.wine_setup(cx)
    }

    pub(crate) fn created_prefix_for_test(&self) -> Option<&irori_runtime::CreatedPrefix> {
        self.created_prefix.as_ref()
    }
}

#[test]
fn save_modes() {
    assert_eq!(save_mode(None, None), SaveMode::Add);
    assert_eq!(save_mode(None, Some("p")), SaveMode::Finish("p".into()));
    assert_eq!(save_mode(Some("e"), Some("p")), SaveMode::Edit("e".into()));
}

#[test]
fn a_dropped_file_fills_in_the_form() {
    use irori_ui::store_ports::sideload::{FoundGame, FoundKind};
    let rom = dropped_app(Path::new("/roms/Super_Mario.sfc"), None);
    assert_eq!(rom.title, "Super Mario");
    assert_eq!(
        rom.executable.as_deref(),
        Some(Path::new("/roms/Super_Mario.sfc"))
    );
    let entry = dropped_app(
        Path::new("/apps/tux.desktop"),
        Some(FoundGame {
            title: "SuperTux".into(),
            executable: "/usr/games/supertux2".into(),
            platform: SideloadPlatform::Linux,
            args: "--fullscreen".into(),
            install_folder: None,
            icon: Some("/icons/tux.png".into()),
            kind: FoundKind::DesktopEntry,
            others: Vec::new(),
        }),
    );
    assert_eq!(entry.title, "SuperTux");
    assert_eq!(
        entry.executable.as_deref(),
        Some(Path::new("/usr/games/supertux2"))
    );
    assert_eq!(entry.platform, SideloadPlatform::Linux);
    assert_eq!(entry.launcher_args, "--fullscreen");
    assert_eq!(entry.cover_art.as_deref(), Some("/icons/tux.png"));
}

#[test]
fn a_rom_entry_becomes_an_added_program() {
    let rom = |file: &str| GameInfo {
        runner: Some(Runner::Emulation),
        app_name: "abc".into(),
        title: "Doom".into(),
        art_cover: Some("https://example.com/doom.png".into()),
        is_installed: true,
        install: Some(irori_core::InstalledInfo {
            install_path: "/roms/dos".into(),
            executable: file.into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let app = rom_as_app(&rom("/roms/dos/DOOM.EXE"));
    assert_eq!(app.title, "Doom");
    assert_eq!(app.executable, Some(PathBuf::from("/roms/dos/DOOM.EXE")));
    assert_eq!(app.platform, SideloadPlatform::Windows);
    assert_eq!(
        app.cover_art.as_deref(),
        Some("https://example.com/doom.png")
    );
    let native = rom_as_app(&rom("/roms/linux/game.x86_64"));
    assert_eq!(
        native.platform,
        match irori_core::HostPlatform::current() {
            irori_core::HostPlatform::Mac => SideloadPlatform::Mac,
            irori_core::HostPlatform::Windows => SideloadPlatform::Windows,
            irori_core::HostPlatform::Linux => SideloadPlatform::Linux,
        }
    );
}

#[test]
fn suggests_titles() {
    assert_eq!(
        title_from_executable(Path::new("/games/Hollow_Knight.exe")).as_deref(),
        Some("Hollow Knight")
    );
    assert_eq!(
        title_from_executable(Path::new("/opt/celeste/Celeste.bin.x86_64")).as_deref(),
        Some("Celeste bin")
    );
    assert_eq!(
        title_from_executable(Path::new(
            "/home/edward/Downloads/Void Reaver [FitGirl Repack]/setup.exe"
        ))
        .as_deref(),
        Some("Void Reaver")
    );
    assert_eq!(title_from_executable(Path::new("/")), None);
}

#[test]
fn env_vars_parse_and_format_round_trip() {
    let parsed = parse_env_vars("PROTON_ENABLE_NVAPI=1 DXVK_HUD=\"fps,frametimes\" MANGOHUD=1")
        .expect("valid env pairs");
    assert_eq!(
        parsed,
        vec![
            EnvVar {
                key: "PROTON_ENABLE_NVAPI".into(),
                value: "1".into(),
            },
            EnvVar {
                key: "DXVK_HUD".into(),
                value: "fps,frametimes".into(),
            },
            EnvVar {
                key: "MANGOHUD".into(),
                value: "1".into(),
            },
        ]
    );
    let formatted = format_env_vars(&[
        EnvVar {
            key: "A".into(),
            value: "1".into(),
        },
        EnvVar {
            key: "GAME_TITLE".into(),
            value: "Hollow Knight".into(),
        },
    ]);
    assert_eq!(formatted, "A=1 GAME_TITLE=\"Hollow Knight\"");
    assert_eq!(
        parse_env_vars(&formatted).expect("round-trip parses"),
        vec![
            EnvVar {
                key: "A".into(),
                value: "1".into(),
            },
            EnvVar {
                key: "GAME_TITLE".into(),
                value: "Hollow Knight".into(),
            },
        ]
    );
    assert!(parse_env_vars("   ").expect("empty parses").is_empty());
    assert!(parse_env_vars("NOT_A_PAIR").is_err());
    assert!(parse_env_vars("1BAD=value").is_err());
    assert!(parse_env_vars("=value").is_err());
}

#[test]
fn double_flash_curve_peaks_twice_and_settles_at_zero() {
    assert!(double_flash_strength(0.0) < 0.01);
    assert!((double_flash_strength(0.25) - 1.0).abs() < 1e-5);
    assert!(double_flash_strength(0.5) < 0.01);
    assert!((double_flash_strength(0.75) - 1.0).abs() < 1e-5);
    assert!(double_flash_strength(1.0) < 0.01);
}

#[test]
fn effective_sideload_art_prefers_overrides_over_store_values() {
    let existing = SideloadApp {
        cover_art: Some("/store/cover.png".into()),
        background_art: Some("/store/bg.png".into()),
        icon_art: Some("/store/icon.png".into()),
        ..Default::default()
    };
    assert_eq!(
        effective_sideload_art(&existing, None),
        (
            Some("/store/cover.png".into()),
            Some("/store/bg.png".into()),
            Some("/store/icon.png".into()),
        )
    );

    let overrides = GameOverrides {
        art_cover: Some("https://cdn.example/new-cover.png".into()),
        art_background: Some("   ".into()),
        art_icon: Some("https://cdn.example/new-icon.png".into()),
        ..Default::default()
    };
    assert_eq!(
        effective_sideload_art(&existing, Some(&overrides)),
        (
            Some("https://cdn.example/new-cover.png".into()),
            Some("/store/bg.png".into()),
            Some("https://cdn.example/new-icon.png".into()),
        )
    );
}

#[test]
fn effective_sideload_title_and_metadata_prefer_overrides_over_store_values() {
    let existing = SideloadApp {
        title: "Store Title".into(),
        developer: Some("Store Dev".into()),
        genres: vec!["RPG".into()],
        ..Default::default()
    };
    assert_eq!(effective_sideload_title(&existing, None), "Store Title");
    assert_eq!(
        effective_sideload_developer(&existing, None).as_deref(),
        Some("Store Dev")
    );
    assert_eq!(effective_sideload_genres(&existing, None), vec!["RPG"]);

    let overrides = GameOverrides {
        title: Some("  Override Title  ".into()),
        developer: Some("Override Dev".into()),
        genres: Some(vec!["Action".into(), "Indie".into()]),
        ..Default::default()
    };
    assert_eq!(
        effective_sideload_title(&existing, Some(&overrides)),
        "Override Title"
    );
    assert_eq!(
        effective_sideload_developer(&existing, Some(&overrides)).as_deref(),
        Some("Override Dev")
    );
    assert_eq!(
        effective_sideload_genres(&existing, Some(&overrides)),
        vec!["Action", "Indie"]
    );
}

#[test]
fn saving_sideload_clears_title_and_art_overrides_but_keeps_other_overrides() {
    let mut overrides = GameOverrides {
        title: Some("Stale Override Title".into()),
        art_cover: Some("/old/override-cover.png".into()),
        art_background: Some("/old/override-bg.png".into()),
        art_icon: Some("/old/override-icon.png".into()),
        art_wide: Some("/keep/wide.png".into()),
        art_logo: Some("/keep/logo.png".into()),
        cleared_art: [
            irori_core::ArtSlotKind::Cover,
            irori_core::ArtSlotKind::Wide,
        ]
        .into_iter()
        .collect(),
        game_modes: Some(vec![GameMode::Single]),
        ..Default::default()
    };

    assert!(sync_saved_sideload_overrides(
        &mut overrides,
        Some(vec![GameMode::Single]),
        (true, false, false),
    ));
    assert_eq!(overrides.title, None);
    assert_eq!(overrides.art_cover, None);
    assert_eq!(overrides.art_background, None);
    assert_eq!(overrides.art_icon, None);
    assert!(!overrides.is_art_cleared(irori_core::ArtSlotKind::Cover));
    assert!(overrides.is_art_cleared(irori_core::ArtSlotKind::Wide));
    assert_eq!(overrides.art_wide.as_deref(), Some("/keep/wide.png"));
    assert_eq!(overrides.art_logo.as_deref(), Some("/keep/logo.png"));
    assert_eq!(overrides.game_modes, Some(vec![GameMode::Single]));

    // Calling again with identical state reports no changes.
    assert!(!sync_saved_sideload_overrides(
        &mut overrides,
        Some(vec![GameMode::Single]),
        (true, false, false),
    ));
}

struct TestDir(PathBuf);

impl TestDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("irori-sideload-{tag}-{}-{n}", std::process::id()));
        let _ = irori_core_io::fs_guard::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = irori_core_io::fs_guard::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn portable_exe_detector_picks_main_exe_and_skips_redistributables() {
    use super::prefix::{PortableExeMatch, detect_portable_executable};

    let dir = TestDir::new("redist");
    let root = dir.path();
    let touch = |rel: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"MZ").unwrap();
        p
    };

    // Only ignored installers/uninstallers/redistributables -> None.
    touch("unins000.exe");
    touch("vcredist_x64.exe");
    touch("vc_redist.x86.exe");
    touch("DXSETUP.exe");
    touch("setup.exe");
    touch("dotNetFx40_Full_x86_x64.exe");
    touch("DirectX_Redist.exe");
    touch("_CommonRedist/vcredist/2019/VC_redist.x64.exe");
    assert_eq!(
        detect_portable_executable(root, "Hollow Knight").await,
        PortableExeMatch::None
    );

    // Adding the real game exe picks it cleanly despite all redistributables.
    let game = touch("HollowKnight.exe");
    assert_eq!(
        detect_portable_executable(root, "Hollow Knight").await,
        PortableExeMatch::Found(game.clone())
    );

    // A secondary config tool does not make the main game exe ambiguous.
    touch("HollowKnightConfig.exe");
    assert_eq!(
        detect_portable_executable(root, "Hollow Knight").await,
        PortableExeMatch::Found(game)
    );
}

#[tokio::test]
async fn portable_exe_detector_uses_title_match_and_flags_ambiguous_multi_exe() {
    use super::prefix::{PortableExeMatch, detect_portable_executable};

    let dir = TestDir::new("ambiguous");
    let root = dir.path();
    let touch = |rel: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"MZ").unwrap();
        p
    };

    let main_exe = touch("ChronoTrigger.exe");
    let bonus_exe = touch("BonusArtViewer.exe");

    // Unique exact title match wins automatically.
    assert_eq!(
        detect_portable_executable(root, "Chrono Trigger").await,
        PortableExeMatch::Found(main_exe.clone())
    );

    // When neither exe uniquely matches the title, report Ambiguous so the UI opens the picker.
    assert_eq!(
        detect_portable_executable(root, "Retro Collection").await,
        PortableExeMatch::Ambiguous(vec![bonus_exe, main_exe])
    );
}

#[test]
fn sideload_sandbox_inherits_store_default_without_writing_override() {
    use super::sandbox::plan_sideload_sandbox_override;
    use irori_settings_schema::SandboxSettings;

    let store_default = SandboxSettings {
        no_network: true,
        no_home: false,
    };

    // Unchanged from store default on initial add -> no per-game override written.
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Linux,
            false,
            store_default,
            store_default,
            false,
            true,
        ),
        None
    );

    // Explicitly toggling both flags off when store default enables both writes a `false` override.
    let store_all_on = SandboxSettings {
        no_network: true,
        no_home: true,
    };
    let explicit_off = SandboxSettings {
        no_network: false,
        no_home: false,
    };
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Windows,
            false,
            explicit_off,
            store_all_on,
            false,
            true,
        ),
        Some(Some(explicit_off))
    );
    // Keeping the explicit `false` override unchanged on edit preserves `Some(explicit_off)`.
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Windows,
            false,
            explicit_off,
            store_all_on,
            true,
            true,
        ),
        Some(Some(explicit_off))
    );
    // Explicitly toggling `no_network` off when store default enables it writes `false` override.
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Windows,
            false,
            explicit_off,
            store_default,
            false,
            true,
        ),
        Some(Some(explicit_off))
    );

    // Editing a previously customized game and resetting back to store default clears override.
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Linux,
            false,
            store_default,
            store_default,
            true,
            true,
        ),
        Some(None)
    );

    // Browser platform and Flatpak mode do not persist a sandbox override (clear stale override on edit).
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Browser,
            false,
            SandboxSettings {
                no_network: true,
                no_home: true,
            },
            store_default,
            false,
            true,
        ),
        None
    );
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Browser,
            false,
            SandboxSettings::default(),
            store_default,
            true,
            true,
        ),
        Some(None)
    );
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Linux,
            true,
            SandboxSettings {
                no_network: true,
                no_home: true,
            },
            store_default,
            true,
            true,
        ),
        Some(None)
    );

    // Unsupported host platform does not write an override.
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Linux,
            false,
            explicit_off,
            store_default,
            false,
            false,
        ),
        None
    );
}

#[test]
fn editing_unoverridden_sideload_game_inherits_store_sandbox_default() {
    use super::sandbox::{initial_sideload_sandbox, plan_sideload_sandbox_override};
    use irori_settings_schema::SandboxSettings;

    let store_default = SandboxSettings {
        no_network: true,
        no_home: false,
    };
    let stale_global = SandboxSettings::default();

    // Editing an un-overridden sideload game inherits `store_default` even if
    // the raw game config lacks an `iroriSandbox` entry.
    let initial = initial_sideload_sandbox(false, stale_global, store_default);
    assert_eq!(initial, store_default);
    assert_eq!(
        plan_sideload_sandbox_override(
            SideloadPlatform::Windows,
            false,
            initial,
            store_default,
            false,
            true,
        ),
        None
    );

    // An explicitly overridden sideload game preserves its explicit `false` flags.
    let initial_override = initial_sideload_sandbox(true, stale_global, store_default);
    assert_eq!(initial_override, stale_global);
}

#[test]
fn detect_emulator_executable_matches_known_emulators_without_rom_false_positives() {
    use super::rom_systems::detect_emulator_executable;
    // `detect_emulator_executable` reads `irori_engines::engines()`, which
    // initializes process-wide `Paths` for manifest overrides.
    crate::ui_tests::isolate_paths();

    assert_eq!(
        detect_emulator_executable(Path::new(r"D:\Emulators\PCSX2\pcsx2-qt.exe"), Some("ps2"))
            .map(|m| m.id.clone())
            .as_deref(),
        Some("pcsx2")
    );
    assert_eq!(
        detect_emulator_executable(Path::new(r"D:\Emulators\RPCS3\rpcs3.exe"), Some("ps3"))
            .map(|m| m.id.clone())
            .as_deref(),
        Some("rpcs3")
    );
    assert_eq!(
        detect_emulator_executable(
            Path::new("/opt/pcsx2-v2.4.0-linux-appimage-x64-Qt.AppImage"),
            None
        )
        .map(|m| m.id.clone())
        .as_deref(),
        Some("pcsx2")
    );
    assert_eq!(
        detect_emulator_executable(Path::new("/Applications/RPCS3.app"), Some("ps3"))
            .map(|m| m.id.clone())
            .as_deref(),
        Some("rpcs3")
    );
    assert_eq!(
        detect_emulator_executable(Path::new(r"C:\Tools\PPSSPPWindows64.exe"), None)
            .map(|m| m.id.clone())
            .as_deref(),
        Some("ppsspp")
    );

    // ROMs and regular DOS/PC game executables must NOT trigger false positives.
    for path in [
        r"D:\ROMs\ps2\Shadow of the Colossus.iso",
        r"D:\ROMs\ps2\pcsx2-qt.iso",
        r"D:\ROMs\psx\scph5501.bin",
        r"D:\ROMs\snes\Super Mario World.sfc",
        r"D:\Games\DOS\KEEN1.EXE",
        r"D:\Games\DOS\DOOM.EXE",
    ] {
        assert!(
            detect_emulator_executable(Path::new(path), Some("ps2")).is_none(),
            "unexpected emulator match for {path}"
        );
    }
}

#[gpui_kit::test]
fn sideload_apply_fetched_metadata_keeps_all_six_art_slots_extras_and_replaces_pins(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

    let _backend = crate::ui_tests::start(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(700.)),
        ))),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, None, w, cx))
            })
        })
        .unwrap();

    // First candidate (Steam #620) populates all 6 art slots, extras, and Steam pin.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.apply_fetched_metadata(
                super::super::metadata_fetch::FetchedMetadata {
                    matched_name: "Portal 2".into(),
                    title: Some("Portal 2".into()),
                    developer: Some("Valve".into()),
                    publisher: Some("Valve".into()),
                    genres: Some(vec!["Puzzle".into()]),
                    release_date: Some("2011-04-19".into()),
                    description: Some("Test with portals.".into()),
                    series: Some("Portal".into()),
                    themes: Some(vec!["Sci-Fi".into()]),
                    screenshots: Some(vec!["https://cdn/s1.jpg".into()]),
                    steam_app_id: Some(620),
                    art: [
                        Some("https://cdn/cover.jpg".into()),
                        Some("https://cdn/square.jpg".into()),
                        Some("https://cdn/wide.jpg".into()),
                        Some("https://cdn/bg.jpg".into()),
                        Some("https://cdn/logo.png".into()),
                        Some("https://cdn/icon.png".into()),
                    ],
                    ..Default::default()
                },
                w,
                cx,
            );
        });
    })
    .unwrap();

    cx.read(|cx| {
        let d = dialog.read(cx);
        let extra = d.collect_pending_extra(cx);
        assert_eq!(
            d.s.pending_square.as_deref(),
            Some("https://cdn/square.jpg")
        );
        assert_eq!(d.s.pending_wide.as_deref(), Some("https://cdn/wide.jpg"));
        assert_eq!(d.s.pending_logo.as_deref(), Some("https://cdn/logo.png"));
        assert_eq!(text(&d.publisher, cx), "Valve");
        assert_eq!(text(&d.series, cx), "Portal");
        assert_eq!(text(&d.themes, cx), "Sci-Fi");
        assert_eq!(extra.publisher.as_deref(), Some("Valve"));
        assert_eq!(extra.series.as_deref(), Some("Portal"));
        assert_eq!(extra.themes, Some(vec!["Sci-Fi".into()]));
        assert_eq!(extra.screenshots, Some(vec!["https://cdn/s1.jpg".into()]));
        assert_eq!(d.s.pending_links.steam_link, Some(620));
        assert_eq!(d.s.auto_match_query, "Portal 2");
        assert!(d.s.auto_match_applied);
        assert!(d.s.auto_match.is_some());
    });

    // Switching to a GameDB candidate replaces the old Steam pin cleanly.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.apply_fetched_metadata(
                super::super::metadata_fetch::FetchedMetadata {
                    matched_name: "Portal 2 (GameDB)".into(),
                    gamedb_id: Some(72),
                    ..Default::default()
                },
                w,
                cx,
            );
        });
    })
    .unwrap();

    cx.read(|cx| {
        let d = dialog.read(cx);
        assert_eq!(d.s.pending_links.steam_link, None);
        assert_eq!(d.s.pending_links.gamedb_id, Some(72));
    });
}

#[gpui_kit::test]
fn live_auto_match_applies_and_clear_preserves_manual_edits(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

    let _backend = crate::ui_tests::start(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(700.)),
        ))),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, None, w, cx))
            })
        })
        .unwrap();

    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            set_input(&d.title, "tibia".into(), w, cx);
            d.apply_auto_match_live(
                super::super::metadata_fetch::FetchedMetadata {
                    matched_name: "Tibia".into(),
                    source_label: "GameDB".into(),
                    exact_match: true,
                    title: Some("Tibia".into()),
                    developer: Some("CipSoft".into()),
                    publisher: Some("CipSoft GmbH".into()),
                    release_date: Some("1997-01-07".into()),
                    genres: Some(vec!["RPG".into()]),
                    series: Some("Tibia".into()),
                    themes: Some(vec!["Fantasy".into()]),
                    art: [
                        Some("https://cdn/cover.jpg".into()),
                        None,
                        Some("https://cdn/wide.jpg".into()),
                        Some("https://cdn/bg.jpg".into()),
                        Some("https://cdn/logo.png".into()),
                        Some("https://cdn/icon.png".into()),
                    ],
                    ..Default::default()
                },
                w,
                cx,
            );
            // User manually edits developer and publisher after live auto-fill.
            set_input(&d.developer, "Custom Studio".into(), w, cx);
            set_input(&d.publisher, "Self-Published".into(), w, cx);
        });
    })
    .unwrap();

    cx.read(|cx| {
        let d = dialog.read(cx);
        assert!(d.s.auto_match_applied);
        assert_eq!(text(&d.title, cx), "Tibia");
        assert_eq!(text(&d.cover, cx), "https://cdn/cover.jpg");
        assert_eq!(text(&d.background, cx), "https://cdn/bg.jpg");
        assert_eq!(text(&d.icon, cx), "https://cdn/icon.png");
        assert_eq!(text(&d.publisher, cx), "Self-Published");
        assert_eq!(text(&d.series, cx), "Tibia");
        assert_eq!(text(&d.themes, cx), "Fantasy");
        assert_eq!(d.s.pending_wide.as_deref(), Some("https://cdn/wide.jpg"));
        assert_eq!(d.s.pending_logo.as_deref(), Some("https://cdn/logo.png"));
    });

    // Clicking Clear reverts auto-filled fields but keeps the user's manual edits.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| d.dismiss_auto_match(w, cx));
    })
    .unwrap();

    cx.read(|cx| {
        let d = dialog.read(cx);
        assert!(!d.s.auto_match_applied);
        assert!(d.s.auto_match.is_none());
        assert_eq!(text(&d.title, cx), "tibia");
        assert_eq!(text(&d.cover, cx), "");
        assert_eq!(text(&d.background, cx), "");
        assert_eq!(text(&d.icon, cx), "");
        assert_eq!(text(&d.developer, cx), "Custom Studio");
        assert_eq!(text(&d.publisher, cx), "Self-Published");
        assert_eq!(text(&d.release_date, cx), "");
        assert_eq!(text(&d.series, cx), "");
        assert_eq!(text(&d.themes, cx), "");
        assert_eq!(d.s.pending_wide, None);
        assert_eq!(d.s.pending_logo, None);
        assert!(!d.s.auto_match_expanded);
    });

    assert_eq!(
        super::metadata::truncate_snippet("  Hello\n   world  ", 20),
        "Hello world"
    );
    assert_eq!(
        super::metadata::truncate_snippet("Ação rápida no Tibia clássico", 10),
        "Ação rápid…"
    );
}

#[gpui_kit::test]
fn flatpak_mode_autofills_title_collects_session_track_and_switches_to_command(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

    let _backend = crate::ui_tests::start(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(700.)),
        ))),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, None, w, cx))
            })
        })
        .unwrap();

    // Enter Flatpak mode: readiness asks to pick a Flatpak first.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.enter_flatpak_mode(w, cx);
            let (_, ready) = d.readiness_hint(cx);
            assert!(!ready);
            assert!(!d.shows_sandbox_card());
            d.select_flatpak_app(
                irori_core_io::flatpak::InstalledFlatpak {
                    app_id: "org.prismlauncher.PrismLauncher".into(),
                    name: "Prism Launcher".into(),
                    version: "9.4".into(),
                    origin: "flathub".into(),
                    icon_path: Some(PathBuf::from("/tmp/prism.png")),
                    is_game: true,
                },
                w,
                cx,
            );
            d.track_mode = super::track::TrackMode::Process;
            d.track_process
                .update(cx, |s, cx| s.set_value("java".to_string(), w, cx));
        });
    })
    .unwrap();

    cx.read(|cx| {
        let d = dialog.read(cx);
        let (_, ready) = d.readiness_hint(cx);
        assert!(ready);
        let app = d.collect(cx);
        assert_eq!(app.title, "Prism Launcher");
        assert_eq!(
            app.flatpak_id.as_deref(),
            Some("org.prismlauncher.PrismLauncher")
        );
        assert!(app.executable.is_none());
        assert!(app.install_folder.is_none());
        assert_eq!(
            app.track,
            irori_ui::store_ports::sideload::SessionTrack::Process {
                query: "java".into()
            }
        );
    });

    // Fallback "Use a command" exits Flatpak mode into Linux with Launch & details open.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.switch_flatpak_to_command(w, cx);
        });
    })
    .unwrap();

    cx.read(|cx| {
        let d = dialog.read(cx);
        assert!(!d.s.flatpak_mode);
        assert_eq!(d.platform, SideloadPlatform::Linux);
        assert!(d.more);
    });
}

#[test]
fn flatpak_version_formatting_and_track_settings_hydration() {
    assert_eq!(
        super::flatpak::format_version("9.4").as_deref(),
        Some("v9.4")
    );
    assert_eq!(
        super::flatpak::format_version("v2.1.0").as_deref(),
        Some("v2.1.0")
    );
    assert_eq!(super::flatpak::format_version("   "), None);
    assert_eq!(
        super::flatpak::working_dir_placeholder(Some("org.flatpak.Builder")).as_ref(),
        "~/.var/app/org.flatpak.Builder"
    );

    let legacy = irori_ui::store_ports::sideload::SessionTrack::Process {
        query: "legacy".into(),
    };
    let mut gs = irori_settings_schema::GameSettings {
        working_dir: "/tmp/my-cwd".into(),
        ..Default::default()
    };
    let (mode, proc_q, folder, cwd) = super::track::initial_track_and_cwd(&legacy, Some(&gs));
    assert_eq!(mode, super::track::TrackMode::Process);
    assert_eq!(proc_q, "legacy");
    assert!(folder.is_empty());
    assert_eq!(cwd, "/tmp/my-cwd");

    gs.session_track_mode = irori_settings_schema::SessionTrackMode::Folder;
    gs.session_track_folder = "/games/hytale".into();
    let (mode, _, folder, _) = super::track::initial_track_and_cwd(&legacy, Some(&gs));
    assert_eq!(mode, super::track::TrackMode::Folder);
    assert_eq!(folder, "/games/hytale");
}

#[gpui_kit::test]
fn sideload_dialog_allows_editing_unlinked_synced_game_without_executable(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use irori_sideload::{SideloadApp, SideloadPlatform, SideloadStore};

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = irori_core_io::fs_guard::remove_dir_all(&self.0);
        }
    }

    let backend = crate::ui_tests::start(cx);
    let root =
        std::env::temp_dir().join(format!("irori-sideload-synced-test-{}", std::process::id()));
    let _ = irori_core_io::fs_guard::remove_dir_all(&root);
    let tmp = TempDirGuard(root);
    let settings = backend.settings.clone();
    let store = SideloadStore::with_config_dir(
        backend.bus.clone(),
        std::sync::Arc::new(move || settings.app()),
        tmp.0.join("sideload"),
    );
    let id = backend
        .runtime()
        .block_on(store.add_synced_app(
            "synced123".into(),
            SideloadApp {
                title: "Synced Game".into(),
                platform: SideloadPlatform::Windows,
                remote_path_hint: Some("~/Games/Synced/game.exe".into()),
                ..Default::default()
            },
        ))
        .unwrap();
    cx.update(|cx| crate::install_sideload_store(crate::test_ports::sideload_port(store), cx));

    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(700.)),
        ))),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(Some(id.app_name.to_string()), None, w, cx))
            })
        })
        .unwrap();

    cx.read(|cx| {
        let d = dialog.read(cx);
        assert!(d.editing_unlinked_synced);
        assert_eq!(
            d.remote_path_hint.as_deref(),
            Some("~/Games/Synced/game.exe")
        );
        let (_, ready) = d.readiness_hint(cx);
        assert!(
            ready,
            "unlinked synced entry should allow saving metadata edits"
        );
        let collected = d.collect(cx);
        assert!(d.saving_unlinked_synced(&collected));
        assert_eq!(
            collected.remote_path_hint.as_deref(),
            Some("~/Games/Synced/game.exe")
        );
    });
    let _ = window;
}

#[gpui_kit::test]
fn sideload_ms_store_picker_populates_fields_hides_sandbox_and_collects_aumid(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use irori_ui::store_ports::sideload::MsStoreApp;

    let _backend = crate::ui_tests::start(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(960.), px(720.)),
        ))),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, None, w, cx))
            })
        })
        .unwrap();

    let minecraft = MsStoreApp {
        aumid: "Microsoft.MinecraftUWP_8wekyb3d8bbwe!App".into(),
        family_name: "Microsoft.MinecraftUWP_8wekyb3d8bbwe".into(),
        title: "Minecraft".into(),
        publisher: Some("Mojang".into()),
        version: Some("1.21.4401.0".into()),
        install_dir: PathBuf::from("/windows/WindowsApps/Minecraft"),
        executable: Some("Minecraft.Windows.exe".into()),
        store_id: None,
        icon_path: Some(PathBuf::from("/windows/WindowsApps/Minecraft/icon.png")),
        square_art: Some(PathBuf::from("/windows/WindowsApps/Minecraft/tile.png")),
        wide_art: None,
        is_game: false,
    };

    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.enter_ms_store_mode(w, cx);
            d.select_ms_store_app(minecraft.clone(), w, cx);
            d.track_mode = super::track::TrackMode::Process;
            d.track_process
                .update(cx, |s, cx| s.set_value("Minecraft.Windows", w, cx));
        });
    })
    .unwrap();

    cx.read(|cx| {
        let d = dialog.read(cx);
        assert!(d.s.ms_store_mode);
        assert!(!d.shows_sandbox_card());
        let app = d.collect(cx);
        assert_eq!(app.title, "Minecraft");
        assert_eq!(app.platform, SideloadPlatform::Windows);
        assert_eq!(
            app.ms_store_aumid.as_deref(),
            Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App")
        );
        assert_eq!(
            app.install_folder,
            Some(PathBuf::from("/windows/WindowsApps/Minecraft"))
        );
        assert_eq!(app.executable, Some(PathBuf::from("Minecraft.Windows.exe")));
        assert!(app.launcher_args.is_empty());
        assert!(app.flatpak_id.is_none());
        assert_eq!(
            app.track,
            irori_ui::store_ports::sideload::SessionTrack::Process {
                query: "Minecraft.Windows".into()
            }
        );
    });
}

#[gpui_kit::test]
fn platform_drafts_and_art_apply_are_independent(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

    let _backend = crate::ui_tests::start(cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(900.), px(700.)),
        ))),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, None, w, cx))
            })
        })
        .unwrap();

    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            let first = d.platform;
            let other = if first == SideloadPlatform::Windows {
                SideloadPlatform::Linux
            } else {
                SideloadPlatform::Windows
            };
            set_input(&d.arguments, "-original".into(), w, cx);
            d.switch_launch_fields((other, false, false, false), w, cx);
            d.platform = other;
            assert!(d.arguments.read(cx).value().is_empty());
            set_input(&d.arguments, "-other".into(), w, cx);
            d.switch_launch_fields((first, false, false, false), w, cx);
            d.platform = first;
            assert_eq!(d.arguments.read(cx).value().as_str(), "-original");
            use crate::dialogs::steamgrid::ArtKind;
            d.s.preview_audio = Some("original.ogg".into());
            d.find_art(ArtKind::Cover, w, cx);
            set_input(&d.draft_images[0], "a".into(), w, cx);
            d.find_art(ArtKind::Background, w, cx);
            set_input(&d.draft_images[1], "b".into(), w, cx);
            d.s.preview_audio = None;
            d.s.preview_video = Some("new.mp4".into());
            assert_eq!(text(&d.draft_images[0], cx), "a");
            d.finish_art(false, w, cx);
            assert_eq!(d.s.preview_audio.as_deref(), Some("original.ogg"));
            assert!(d.s.preview_video.is_none());
            assert!(d.cover.read(cx).value().is_empty());
            assert!(d.background.read(cx).value().is_empty());
            d.find_art(ArtKind::Cover, w, cx);
            assert!(text(&d.draft_images[0], cx).is_empty());
            set_input(&d.draft_images[0], "a".into(), w, cx);
            set_input(&d.draft_images[1], "b".into(), w, cx);
            set_input(&d.icon, "automatic.png".into(), w, cx);
            d.s.preview_audio = None;
            d.finish_art(true, w, cx);
            assert_eq!(text(&d.icon, cx), "automatic.png");
            assert_eq!(d.cover.read(cx).value().as_str(), "a");
            assert_eq!(d.background.read(cx).value().as_str(), "b");
            assert!(d.s.preview_audio.is_none());
            assert!(d.picker.is_none());
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn sideload_web_icon_survives_apply_and_cancel(cx: &mut gpui_kit::TestAppContext) {
    use crate::dialogs::steamgrid::{ArtKind, ArtSource, Found};
    use gpui_kit::{AppContext as _, WindowOptions};
    use irori_extras::steamgrid::SgdbImage;
    struct Studio(
        Entity<SideloadDialog>,
        Entity<super::openers::SideloadFooter>,
    );
    impl Render for Studio {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .w_full()
                .child(self.0.clone())
                .child(self.1.clone())
        }
    }
    let _backend = crate::ui_tests::start(cx);
    let (window, root) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
                let dialog = cx.new(|cx| SideloadDialog::with_app(None, None, w, cx));
                let footer = super::openers::make_footer(&dialog, cx);
                cx.new(|_| Studio(dialog, footer))
            })
        })
        .unwrap();
    let dialog = cx.read(|cx| root.read(cx).0.clone());
    let source = "/missing/tibia.png";
    let thumbnail = "/missing/thumb.png";
    cx.update_window(window, |_, w, cx| {
        let picker = dialog.update(cx, |d, cx| {
            set_input(&d.cover, "cover.png".into(), w, cx);
            set_input(&d.background, "background.png".into(), w, cx);
            d.find_art(ArtKind::Icon, w, cx);
            d.picker.clone().unwrap()
        });
        picker.update(cx, |p, cx| {
            p.show_for_test(
                vec![Found {
                    source: ArtSource::Web,
                    image: SgdbImage {
                        id: 1,
                        url: source.into(),
                        thumb: thumbnail.into(),
                        width: Some(183),
                        height: Some(177),
                        mime: None,
                    },
                }],
                cx,
            );
        });
    })
    .unwrap();
    for id in ["art-result-0", "art-apply"] {
        cx.run_until_parked();
        cx.update_window(window, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
        let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
        let bounds = v.debug_bounds(id).expect(id);
        v.simulate_click(bounds.center(), Default::default());
    }
    cx.run_until_parked();
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            assert_eq!(text(&d.draft_images[2], cx), source);
            assert!(d.picker.is_none());
            assert_eq!(d.collect(cx).icon_art.as_deref(), Some(source));
            assert_eq!(d.current_art_count(cx), 3);
            assert_eq!(d.icon_preview.as_ref().unwrap().1, thumbnail);
            d.find_art(ArtKind::Icon, w, cx);
            set_input(&d.draft_images[2], String::new(), w, cx);
            d.finish_art(false, w, cx);
            assert_eq!(d.collect(cx).icon_art.as_deref(), Some(source));
        })
    })
    .unwrap();
}

fn wait_for_sideload_save(
    cx: &mut gpui_kit::TestAppContext,
    dialog: &gpui_kit::Entity<SideloadDialog>,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        let (saving, saved, error) = cx.read(|cx| {
            let d = dialog.read(cx);
            (d.s.saving, d.s.saved, d.error.clone())
        });
        if !saving {
            assert!(error.is_none(), "sideload save failed: {error:?}");
            assert!(saved, "sideload save did not complete");
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for sideload save"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn sideload_dialog_adds_and_edits_uninstalled_manual_game_without_executable(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use irori_core::Store as _;
    use irori_sideload::SideloadStore;

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = irori_core_io::fs_guard::remove_dir_all(&self.0);
        }
    }

    let backend = crate::ui_tests::start(cx);
    let root = std::env::temp_dir().join(format!(
        "irori-sideload-uninstalled-test-{}",
        std::process::id()
    ));
    let _ = irori_core_io::fs_guard::remove_dir_all(&root);
    let tmp = TempDirGuard(root);
    let settings = backend.settings.clone();
    let store = SideloadStore::with_config_dir(
        backend.bus.clone(),
        std::sync::Arc::new(move || settings.app()),
        tmp.0.join("sideload"),
    );
    backend.runtime().block_on(store.init()).unwrap();
    cx.update(|cx| {
        crate::install_sideload_store(crate::test_ports::sideload_port(store.clone()), cx)
    });

    let make_opts = || WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(960.), px(720.)),
        ))),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(make_opts(), cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(None, None, w, cx))
            })
        })
        .unwrap();

    // Without executable and with not_installed off, dialog is not ready.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.set_title_for_test("Silksong", w, cx);
        });
    })
    .unwrap();
    cx.read(|cx| {
        let d = dialog.read(cx);
        assert!(!d.readiness_hint(cx).1);
    });

    // Toggling not_installed on makes it ready without an executable and hides sandbox card.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.s.not_installed = true;
            d.set_art_for_test(Some("https://example.invalid/silksong.png"), None, w, cx);
            d.save_for_test(w, cx);
        });
    })
    .unwrap();
    wait_for_sideload_save(cx, &dialog);

    let games = store.games();
    assert_eq!(games.len(), 1);
    let added = &games[0];
    assert_eq!(added.title, "Silksong");
    assert!(!added.is_installed);
    assert_eq!(
        added.art_cover.as_deref(),
        Some("https://example.invalid/silksong.png")
    );

    // Reopening in Edit mode initializes `not_installed = true` and allows saving edits.
    let app_name = added.app_name.clone();
    let (edit_window, edit_dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(make_opts(), cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(Some(app_name.clone()), None, w, cx))
            })
        })
        .unwrap();
    cx.read(|cx| {
        let d = edit_dialog.read(cx);
        assert!(d.s.not_installed);
        assert!(!d.shows_sandbox_card());
        assert!(d.readiness_hint(cx).1);
    });

    // Toggling `not_installed` off and choosing an existing exe links it as installed.
    let exe = tmp.0.join("games/silksong/Silksong.exe");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"MZ").unwrap();
    cx.update_window(edit_window, |_, w, cx| {
        edit_dialog.update(cx, |d, cx| {
            d.s.not_installed = false;
            d.browse_executable_for_test(exe.clone(), w, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(edit_window, |_, w, cx| {
        edit_dialog.update(cx, |d, cx| d.save_for_test(w, cx));
    })
    .unwrap();
    wait_for_sideload_save(cx, &edit_dialog);

    let linked = store.game(&app_name).unwrap();
    assert!(linked.is_installed);
    assert_eq!(
        linked.install.as_ref().map(|i| i.executable.as_str()),
        Some(exe.to_string_lossy().as_ref())
    );
    let _ = (window, edit_window);
}

#[gpui_kit::test]
fn editing_kept_uninstalled_sideload_preserves_launch_settings(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use irori_core::Store as _;
    use irori_settings_schema::{SandboxSettings, SessionTrackMode};
    use irori_sideload::SideloadStore;

    let backend = crate::ui_tests::start(cx);
    let tmp = TestDir::new("kept-launch-settings");
    let settings = backend.settings.clone();
    let store = SideloadStore::with_config_dir(
        backend.bus.clone(),
        std::sync::Arc::new(move || settings.app()),
        tmp.path().join("sideload"),
    );
    backend.runtime().block_on(store.init()).unwrap();

    // Add an installed manual game, set launch overrides, then uninstall while keeping it in library.
    let exe = tmp.path().join("games/kept/run.sh");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"#!/bin/sh\n").unwrap();
    let id = backend
        .runtime()
        .block_on(store.add_app(irori_sideload::SideloadApp {
            title: "Kept Game".into(),
            executable: Some(exe),
            platform: irori_sideload::SideloadPlatform::Linux,
            ..Default::default()
        }))
        .unwrap();

    let expected_env = vec![EnvVar {
        key: "MANGOHUD".into(),
        value: "1".into(),
    }];
    let expected_sandbox = SandboxSettings {
        no_network: true,
        no_home: true,
    };
    backend.settings.set_game_value(
        &id,
        "enviromentOptions",
        Some(serde_json::to_value(&expected_env).unwrap()),
    );
    backend.settings.set_game_value(
        &id,
        "iroriSessionTrackMode",
        Some(serde_json::Value::String(
            SessionTrackMode::Process.as_str().into(),
        )),
    );
    backend.settings.set_game_value(
        &id,
        "iroriSessionTrackProcess",
        Some(serde_json::Value::String("kept-bin".into())),
    );
    backend.settings.set_game_value(
        &id,
        "iroriSessionTrackFolder",
        Some(serde_json::Value::String("/games/kept".into())),
    );
    backend.settings.set_game_value(
        &id,
        "iroriWorkingDir",
        Some(serde_json::Value::String("/games/kept/work".into())),
    );
    backend.settings.set_game_value(
        &id,
        "iroriSandbox",
        Some(serde_json::to_value(expected_sandbox).unwrap()),
    );

    backend
        .runtime()
        .block_on(store.unlink_app(&id.app_name, false))
        .unwrap();
    cx.update(|cx| {
        crate::install_sideload_store(crate::test_ports::sideload_port(store.clone()), cx)
    });

    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(960.), px(720.)),
        ))),
        ..Default::default()
    };
    let (window, dialog) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |w, cx| {
                cx.new(|cx| SideloadDialog::with_app(Some(id.app_name.to_string()), None, w, cx))
            })
        })
        .unwrap();

    cx.read(|cx| {
        let d = dialog.read(cx);
        assert!(d.s.not_installed);
        assert!(d.had_env_override);
        assert!(d.had_sandbox_override);
    });

    // Edit metadata/artwork only and save while still uninstalled.
    cx.update_window(window, |_, w, cx| {
        dialog.update(cx, |d, cx| {
            d.set_title_for_test("Kept Game Renamed", w, cx);
            d.set_art_for_test(Some("https://example.invalid/kept.png"), None, w, cx);
            d.save_for_test(w, cx);
        });
    })
    .unwrap();
    wait_for_sideload_save(cx, &dialog);

    let updated = store.game(&id.app_name).unwrap();
    assert_eq!(updated.title, "Kept Game Renamed");
    assert!(!updated.is_installed);
    assert_eq!(
        updated.art_cover.as_deref(),
        Some("https://example.invalid/kept.png")
    );

    // Preserved launch settings must remain intact.
    let ov = backend.settings.overrides(&id);
    assert!(ov.is_overridden("enviromentOptions"));
    assert!(ov.is_overridden("iroriSessionTrackMode"));
    assert!(ov.is_overridden("iroriSessionTrackProcess"));
    assert!(ov.is_overridden("iroriSessionTrackFolder"));
    assert!(ov.is_overridden("iroriWorkingDir"));
    assert!(ov.is_overridden("iroriSandbox"));

    let eff = backend.settings.game(&id);
    assert_eq!(eff.environment_options, expected_env);
    assert_eq!(eff.session_track_mode, SessionTrackMode::Process);
    assert_eq!(eff.session_track_process, "kept-bin");
    assert_eq!(eff.session_track_folder, "/games/kept");
    assert_eq!(eff.working_dir, "/games/kept/work");
    assert_eq!(eff.sandbox, expected_sandbox);
    let _ = window;
}

#[gpui_kit::test]
fn browsing_rom_or_ambiguous_disc_switches_to_emulator_and_cleans_region_tags(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Bounds, WindowBounds, WindowOptions, px, size};
    use irori_core::{Paths, Store as _};

    let backend = crate::ui_tests::start(cx);
    let root = Paths::get().cache.join("ui-sideload-rom-clean");
    let downloads = root.join("Downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    let snes_rom = downloads.join("Super Mario World (USA) (Rev 1).sfc");
    let chd_disc = downloads.join("God of War (USA).chd");
    std::fs::write(&snes_rom, b"snes").unwrap();
    std::fs::write(&chd_disc, b"disc").unwrap();

    let settings = backend.settings.clone();
    let emu_store = irori_emulation::EmulationStore::with_dirs(
        backend.bus.clone(),
        std::sync::Arc::new(move || settings.app()),
        root.join("config"),
        root.join("cache"),
    );
    backend.runtime().block_on(emu_store.init()).unwrap();
    cx.update(|cx| {
        crate::install_emulation_store(crate::test_ports::emulation_port(emu_store.clone()), cx);
    });

    // 1. Known ROM extension -> switches to Emulator, selects SNES, and strips "(USA) (Rev 1)".
    let (win1, dlg1) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(800.), px(700.)),
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| cx.new(|cx| SideloadDialog::with_app(None, None, w, cx)),
        )
        .unwrap()
    });
    cx.update_window(win1, |_, w, cx| {
        dlg1.update(cx, |d, cx| {
            d.browse_executable_for_test(snes_rom.clone(), w, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        let d = dlg1.read(cx);
        assert!(d.s.emulated, "SNES ROM should switch dialog to Emulator");
        assert_eq!(d.selected_rom_system(cx).as_deref(), Some("snes"));
        assert_eq!(text(&d.title, cx), "Super Mario World");
    });

    // 2. Ambiguous .chd in generic Downloads folder -> still switches to Emulator and cleans title.
    let (win2, dlg2) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(800.), px(700.)),
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| cx.new(|cx| SideloadDialog::with_app(None, None, w, cx)),
        )
        .unwrap()
    });
    cx.update_window(win2, |_, w, cx| {
        dlg2.update(cx, |d, cx| {
            d.browse_executable_for_test(chd_disc.clone(), w, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        let d = dlg2.read(cx);
        assert!(
            d.s.emulated,
            "ambiguous .chd disc should switch dialog to Emulator mode"
        );
        assert_eq!(text(&d.title, cx), "God of War");
    });
}
