use std::path::Path;

use irori_core::{GameId, Runner, WineKind, async_trait};
use irori_scripts::model::RegType;
use irori_scripts::{
    AutosetupRequest, DosExecRequest, ExecRequest, GameEntry, PrefixRequest, RegistryRequest,
    Script, ScriptHost, ScriptRecord, ShellRequest, WineExecRequest, WineKillRequest,
    WinetricksRequest,
};
use irori_settings_schema::{AppSettings, LutrisScriptRecord};
use serde_json::{Map, Value, json};

use super::*;

fn build(name: &str, kind: WineKind) -> WineInstallation {
    WineInstallation {
        bin: format!("/w/{name}/bin/wine"),
        name: name.into(),
        kind,
        ..Default::default()
    }
}

#[test]
fn wine_builds_follow_the_script_then_the_default() {
    let available = vec![
        build("GE-Proton8-26", WineKind::Proton),
        build("Wine 9.0", WineKind::Wine),
        build("CrossOver 24", WineKind::Crossover),
    ];
    let default = build("Wine 9.0", WineKind::Wine);
    let pick = pick_wine(Some("wine-ge-8-26"), &available, Some(&default)).unwrap();
    assert_eq!(pick.build.name, "GE-Proton8-26");
    assert!(matches!(pick.matched, Some(WineMatch::Close { .. })));

    let pick = pick_wine(Some("lutris-7.2-x86_64"), &available, Some(&default)).unwrap();
    assert_eq!(pick.build.name, "Wine 9.0");
    assert!(matches!(pick.matched, Some(WineMatch::NotAvailable { .. })));

    let pick = pick_wine(None, &available, Some(&default)).unwrap();
    assert_eq!((pick.build.name.as_str(), pick.matched), ("Wine 9.0", None));

    // CrossOver runs bottles, never the script's prefix.
    let cx = [build("CrossOver 24", WineKind::Crossover)];
    assert_eq!(pick_wine(Some("CrossOver 24"), &cx, cx.first()), None);
}

fn outcome(runner: &str, f: impl FnOnce(&mut GameEntry)) -> Outcome {
    let mut game = GameEntry {
        name: "Example".into(),
        game_slug: "example".into(),
        runner: runner.into(),
        exe: None,
        main_file: None,
        iso: None,
        rom: None,
        path: None,
        args: None,
        working_dir: None,
        prefix: None,
        arch: None,
        wine_version: None,
        env: BTreeMap::new(),
        dll_overrides: Vec::new(),
        prefer_system_libs: false,
        options: Map::new(),
        runner_options: Map::new(),
    };
    f(&mut game);
    Outcome {
        game: Some(game),
        record: ScriptRecord {
            slug: "example".into(),
            installer_slug: Some("example-setup".into()),
            version: "Setup".into(),
            revision: Some("1234".into()),
            updated_at: None,
            source_url: Some("https://lutris.net/games/example/".into()),
        },
        complete_text: None,
        files: BTreeMap::new(),
    }
}

fn setting<'a>(game: &'a ScriptGame, key: &str) -> Option<&'a Value> {
    game.settings
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

#[test]
fn wine_games_become_windows_apps_with_their_prefix_and_build() {
    let dir = Path::new("/games/example");
    let out = outcome("wine", |g| {
        g.exe = Some(dir.join("drive_c/game.exe"));
        g.prefix = Some(dir.to_path_buf());
        g.args = Some("-windowed".into());
        g.arch = Some("win32".into());
        g.env.insert("DXVK_HUD".into(), "fps".into());
        g.dll_overrides = vec![irori_core::DllOverride::new("nvapi", "disabled").unwrap()];
    });
    let wine = build("Wine 9.0", WineKind::Wine);
    let game = script_game(&out, dir, Some(&wine), None, Default::default()).unwrap();
    assert_eq!(
        setting(&game, "iroriDllOverrides"),
        Some(&json!([{"dll": "nvapi", "mode": "d"}]))
    );
    assert_eq!(
        game.entry,
        ScriptLibraryEntry::App {
            title: "Example".into(),
            program: dir.join("drive_c/game.exe"),
            windows: true,
            args: "-windowed".into(),
            folder: dir.to_path_buf(),
        }
    );
    assert_eq!(setting(&game, "winePrefix"), Some(&json!("/games/example")));
    assert_eq!(
        setting(&game, "wineVersion").and_then(|v| v.get("name")),
        Some(&json!("Wine 9.0"))
    );
    assert_eq!(
        setting(&game, "enviromentOptions"),
        Some(&json!([
            {"key": "DXVK_HUD", "value": "fps"},
            {"key": "WINEARCH", "value": "win32"}
        ]))
    );
    let record = setting(&game, "iroriLutrisScript").unwrap();
    assert_eq!(
        record,
        &json!({
            "slug": "example",
            "installerSlug": "example-setup",
            "version": "Setup",
            "revision": "1234",
            "sourceUrl": "https://lutris.net/games/example/"
        })
    );
    // The record reads back as the setting it is stored as.
    let parsed: LutrisScriptRecord = serde_json::from_value(record.clone()).unwrap();
    assert_eq!(parsed.revision.as_deref(), Some("1234"));
}

#[test]
fn a_chosen_program_finishes_an_install_that_named_none() {
    let dir = Path::new("/games/open");
    let out = outcome("linux", |_| {});
    assert!(script_game(&out, dir, None, None, Default::default()).is_err());
    let game = script_game(
        &out,
        dir,
        None,
        Some(&dir.join("start.sh")),
        Default::default(),
    )
    .unwrap();
    assert!(matches!(
        game.entry,
        ScriptLibraryEntry::App { windows: false, ref program, .. } if program == &dir.join("start.sh")
    ));
    assert_eq!(setting(&game, "winePrefix"), None);
    assert_eq!(setting(&game, "iroriSandbox"), None);
}

#[test]
fn a_game_installed_in_a_sandbox_keeps_playing_in_it() {
    let dir = Path::new("/games/example");
    let out = outcome("linux", |g| g.exe = Some(dir.join("start.sh")));
    let sandbox = SandboxSettings {
        no_network: true,
        no_home: false,
    };
    let game = script_game(&out, dir, None, None, sandbox).unwrap();
    assert_eq!(
        setting(&game, "iroriSandbox"),
        Some(&json!({"noNetwork": true, "noHome": false}))
    );
}

#[test]
fn emulator_games_join_the_rom_library_with_their_engine() {
    // Engine manifests may be overridden in Irori's config folder.
    crate::test_support::init_test_paths();
    let dir = Path::new("/games/quake");
    let out = outcome("dosbox", |g| g.main_file = Some(dir.join("dosbox.conf")));
    let game = script_game(&out, dir, None, None, Default::default()).unwrap();
    assert_eq!(
        game.entry,
        ScriptLibraryEntry::Emulated {
            title: "Example".into(),
            file: dir.to_path_buf(),
            system: "dos".into(),
        }
    );
    assert_eq!(
        setting(&game, "iroriEngine"),
        Some(&json!("dosbox-staging"))
    );

    let out = outcome("libretro", |g| {
        g.main_file = Some(PathBuf::from("/roms/game.sfc"));
        g.options.insert("core".into(), json!("snes9x"));
    });
    let game = script_game(&out, Path::new("/roms"), None, None, Default::default()).unwrap();
    assert!(matches!(
        game.entry,
        ScriptLibraryEntry::Emulated { ref system, .. } if system == "snes"
    ));

    let out = outcome("steam", |g| g.exe = Some(PathBuf::from("/x")));
    assert!(script_game(&out, dir, None, None, Default::default()).is_err());
    assert!(!runner_supported("steam"));
    assert!(runner_supported("dosbox") && runner_supported("wine"));
}

fn reg(kind: RegType, value: &str) -> Result<String> {
    reg_text(&RegistryRequest {
        path: "HKEY_CURRENT_USER\\Software\\Wine\\Direct3D".into(),
        key: "MaxVersionGL".into(),
        value: value.into(),
        kind,
        prefix: PathBuf::from("/p"),
        arch: None,
    })
}

#[test]
fn registry_values_are_written_as_regedit_reads_them() {
    let text = reg(RegType::Dword, "30002").unwrap();
    assert_eq!(
        text,
        "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\Wine\\Direct3D]\r\n\"MaxVersionGL\"=dword:00030002\r\n"
    );
    assert!(
        reg(RegType::Sz, r#"C:\a "b""#)
            .unwrap()
            .contains(r#""MaxVersionGL"="C:\\a \"b\"""#)
    );
    assert!(
        reg(RegType::Binary, "01 ff")
            .unwrap()
            .contains("=hex:01,ff")
    );
    assert!(
        reg(RegType::ExpandSz, "A")
            .unwrap()
            .contains("=hex(2):41,00,00,00")
    );
    assert!(
        reg(RegType::Qword, "1")
            .unwrap()
            .contains("=hex(b):01,00,00,00,00,00,00,00")
    );
    assert!(reg(RegType::Dword, "zz").is_err());
    assert!(reg(RegType::Sz, "a\nb").is_err());
    let bad = reg_text(&RegistryRequest {
        path: "Software\\x".into(),
        key: String::new(),
        value: "1".into(),
        kind: RegType::Sz,
        prefix: PathBuf::from("/p"),
        arch: None,
    });
    assert!(bad.is_err());
    assert_eq!(wine_path(Path::new("/tmp/a.reg")), "Z:\\tmp\\a.reg");
}

#[test]
fn wine_scripts_are_told_apart() {
    let text = "name: X\ngame_slug: x\nversion: Linux\nslug: x-linux\nrunner: linux\nscript:\n  game:\n    exe: x\n  installer:\n  - mkdir: $GAMEDIR/a\n";
    let script = Script::parse(text).unwrap();
    assert!(!uses_wine(&script));
    let script = Script::parse(&text.replace("runner: linux", "runner: wine")).unwrap();
    assert!(uses_wine(&script));
}

#[test]
fn discs_are_found_in_any_letter_case() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("SETUP")).unwrap();
    std::fs::write(tmp.path().join("SETUP/Install.EXE"), b"").unwrap();
    assert!(find_any_case(tmp.path(), "setup/install.exe").is_some());
    assert!(find_any_case(tmp.path(), "setup/missing.exe").is_none());
}

#[test]
fn star_citizen_script_persists_prefix_overrides_and_umu_id() {
    crate::test_support::init_test_paths();
    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("Games").join("Irori").join("Star Citizen");
    let exe_path = game_dir
        .join("drive_c")
        .join("Program Files")
        .join("Roberts Space Industries")
        .join("RSI Launcher")
        .join("RSI Launcher.exe");
    std::fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
    std::fs::write(&exe_path, b"MZ").unwrap();

    let script_json = json!({
        "id": 38430,
        "game_slug": "star-citizen",
        "name": "Star Citizen",
        "slug": "star-citizen-liversi480",
        "version": "LIVE/RSI/4.8.0",
        "runner": "wine",
        "script": {
            "files": [],
            "game": {
                "exe": "$GAMEDIR/drive_c/Program Files/Roberts Space Industries/RSI Launcher/RSI Launcher.exe",
                "prefix": "$GAMEDIR"
            },
            "installer": [],
            "system": {
                "env": {
                    "DXVK_HUD": 0,
                    "GAMEID": "umu-starcitizen",
                    "MESA_SHADER_CACHE_DIR": "$GAMEDIR",
                    "MESA_SHADER_CACHE_MAX_SIZE": "10G",
                    "__GL_SHADER_DISK_CACHE": 1,
                    "__GL_SHADER_DISK_CACHE_PATH": "$GAMEDIR",
                    "__GL_SHADER_DISK_CACHE_SIZE": 10737418240_u64,
                    "__GL_SHADER_DISK_CACHE_SKIP_CLEANUP": 1
                },
                "prefer_system_libs": true
            },
            "wine": {
                "overrides": {
                    "libglesv2": "builtin"
                }
            }
        }
    });
    let script = Script::from_value(&script_json).unwrap();
    let app = AppSettings::default();
    let ctx = script_context(&app, &script, &game_dir);
    let approvals = Approvals::all(&irori_scripts::consent(&script, &ctx));

    struct NoopHost;
    #[async_trait]
    impl ScriptHost for NoopHost {
        async fn pick_file(&self, _: &FileRequest) -> Result<Option<PathBuf>> {
            Ok(None)
        }
        async fn steam_file(&self, _: &str, _: &str, _: &CancellationToken) -> Result<PathBuf> {
            anyhow::bail!("unused")
        }
        async fn choose(&self, _: &MenuRequest) -> Result<Option<String>> {
            Ok(None)
        }
        async fn insert_disc(&self, _: &DiscRequest) -> Result<Option<PathBuf>> {
            Ok(None)
        }
        async fn wine_bin(&self) -> Result<PathBuf> {
            Ok(PathBuf::from("/w/wine"))
        }
        async fn create_prefix(&self, _: &PrefixRequest, _: &CancellationToken) -> Result<()> {
            Ok(())
        }
        async fn wineexec(&self, _: &WineExecRequest, _: &CancellationToken) -> Result<i32> {
            Ok(0)
        }
        async fn winetricks(&self, _: &WinetricksRequest, _: &CancellationToken) -> Result<()> {
            Ok(())
        }
        async fn set_regedit(&self, _: &RegistryRequest, _: &CancellationToken) -> Result<()> {
            Ok(())
        }
        async fn winekill(&self, _: &WineKillRequest, _: &CancellationToken) -> Result<()> {
            Ok(())
        }
        async fn dosexec(&self, _: &DosExecRequest, _: &CancellationToken) -> Result<i32> {
            Ok(0)
        }
        async fn execute(&self, _: &ExecRequest, _: &CancellationToken) -> Result<i32> {
            Ok(0)
        }
        async fn run_shell(&self, _: &ShellRequest, _: &CancellationToken) -> Result<i32> {
            Ok(0)
        }
        async fn store_autosetup(&self, _: &AutosetupRequest, _: &CancellationToken) -> Result<()> {
            Ok(())
        }
    }

    let b = crate::Backend::start_headless(|_, _| Vec::new()).unwrap();
    let outcome = b
        .runtime()
        .block_on(irori_scripts::run(
            &script,
            &ctx,
            &NoopHost,
            &approvals,
            &CancellationToken::new(),
            Arc::new(|_| {}),
        ))
        .unwrap();
    let wine = build("Proton-CachyOS", WineKind::Proton);
    let script_entry =
        script_game(&outcome, &game_dir, Some(&wine), None, Default::default()).unwrap();

    let id = GameId::new(Runner::Sideload, "star-citizen-test");
    for (key, value) in script_entry.settings {
        b.settings.set_game_value(&id, key, Some(value));
    }

    let effective = b.settings.game(&id);
    let game_info = irori_core::GameInfo {
        app_name: id.app_name.to_string(),
        runner: Some(Runner::Sideload),
        title: "Star Citizen".into(),
        install: Some(irori_core::InstalledInfo {
            install_path: game_dir.to_string_lossy().into_owned(),
            platform: irori_core::InstallPlatform::Windows,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(PathBuf::from(&effective.wine_prefix), game_dir);
    assert_eq!(effective.wine_prefix, game_dir.to_string_lossy());
    assert_eq!(
        irori_runtime::prefix_path(&app, &effective, &game_info),
        game_dir
    );
    assert!(effective.prefer_system_libs);
    assert_eq!(effective.umu_id, "umu-starcitizen");
    assert_eq!(
        effective.dll_overrides,
        vec![irori_core::DllOverride::new("libglesv2", "b").unwrap()]
    );
}
