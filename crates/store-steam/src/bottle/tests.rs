//! Offline cross-platform unit tests for macOS Windows Steam bottle detection,
//! Windows-to-POSIX path translation, `libraryfolders.vdf` parsing, `user.reg`
//! account switching, scoped process matching, and command generation.

use std::path::{Path, PathBuf};

use irori_core::WineKind;
use irori_runtime::discovery::{DiscoveredWine, WineSource};
use irori_settings_schema::{
    AppSettings, MacSteamBottleConfig, MacSteamBottleKind, WineInstallation,
};

use super::ops::pick_best_mac_runtime;
use super::*;

fn create_steam_bottle(root: &Path) -> PathBuf {
    let steam_dir = root
        .join("drive_c")
        .join("Program Files (x86)")
        .join("Steam");
    std::fs::create_dir_all(steam_dir.join("steamapps").join("common")).unwrap();
    std::fs::create_dir_all(steam_dir.join("config")).unwrap();
    std::fs::write(steam_dir.join("steam.exe"), b"MZ").unwrap();
    std::fs::create_dir_all(root.join("dosdevices")).unwrap();
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink("../drive_c", root.join("dosdevices").join("c:"));
        let _ = std::os::unix::fs::symlink("/", root.join("dosdevices").join("z:"));
    }
    steam_dir
}

fn write_manifest(lib_root: &Path, app_id: &str, name: &str, install_dir: &str) {
    let steamapps = lib_root.join("steamapps");
    std::fs::create_dir_all(steamapps.join("common").join(install_dir)).unwrap();
    let manifest = format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"{install_dir}\"\n\t\"SizeOnDisk\"\t\t\"1024\"\n\t\"buildid\"\t\t\"99\"\n}}\n"
    );
    std::fs::write(
        steamapps.join(format!("appmanifest_{app_id}.acf")),
        manifest,
    )
    .unwrap();
}

#[test]
fn translates_windows_paths_via_dosdevices_and_rejects_traversal() {
    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("bottle");
    let steam_dir = create_steam_bottle(&bottle);

    // Standard C:\ path and case-insensitive segment resolution returning
    // canonical on-disk casing on both case-sensitive and case-insensitive filesystems.
    assert_eq!(
        windows_to_posix(&bottle, r"C:\Program Files (x86)\Steam"),
        Some(steam_dir.clone())
    );
    assert_eq!(
        windows_to_posix(&bottle, r"c:\program files (x86)\STEAM\steamapps"),
        Some(steam_dir.join("steamapps"))
    );
    assert_eq!(
        windows_to_posix(&bottle, "C:/Program Files (x86)/Steam"),
        Some(steam_dir.clone())
    );

    // POSIX root (Z:\) and custom dosdevices/d: symlinks on Unix/macOS.
    #[cfg(unix)]
    {
        let ext_drive = tmp.path().join("ExternalSSD");
        let ext_lib = ext_drive.join("Games").join("SteamLibrary");
        std::fs::create_dir_all(ext_lib.join("steamapps")).unwrap();
        std::os::unix::fs::symlink(&ext_drive, bottle.join("dosdevices").join("d:")).unwrap();

        let z_path = format!("Z:{}", ext_lib.to_string_lossy().replace('/', "\\"));
        assert_eq!(windows_to_posix(&bottle, &z_path), Some(ext_lib.clone()));
        assert_eq!(
            windows_to_posix(&bottle, r"D:\games\steamlibrary"),
            Some(ext_lib)
        );
    }

    // Rejects traversal, UNC, device paths, drive-relative paths, unknown drives, NUL bytes.
    for bad in [
        "",
        "relative/path",
        r"C:relative\path",
        r"C:\Program Files (x86)\Steam\..\..\etc\passwd",
        r"Z:\tmp\..\etc\passwd",
        r"\\server\share\Steam",
        r"\\?\C:\Steam",
        "C:\\Steam\0evil",
        r"Q:\UnknownDrive\Steam",
    ] {
        assert_eq!(
            windows_to_posix(&bottle, bad),
            None,
            "expected None for {bad:?}"
        );
    }
}

#[test]
fn parses_bottle_libraryfolders_vdf_and_scans_installed_games() {
    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("SteamBottle");
    let steam_dir = create_steam_bottle(&bottle);
    write_manifest(&steam_dir, "1245620", "ELDEN RING", "ELDEN RING");

    // Second library under drive_c plus a malicious traversal entry that must be skipped.
    let second = bottle.join("drive_c").join("Games").join("SteamLibrary");
    write_manifest(&second, "1086940", "Baldur's Gate 3", "Baldurs Gate 3");

    let vdf = r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
	}
	"1"
	{
		"path"		"C:\\Games\\SteamLibrary"
	}
	"2"
	{
		"path"		"C:\\Steam\\..\\..\\evil"
	}
}"#;
    std::fs::write(steam_dir.join("steamapps").join("libraryfolders.vdf"), vdf).unwrap();

    let libs = bottle_libraries(&bottle);
    assert_eq!(libs.len(), 2);

    let apps = crate::scan::installed_apps_in_bottle(&bottle);
    assert_eq!(apps.len(), 2);
    assert!(apps.iter().all(|a| a.in_bottle && a.windows_build));
    assert_eq!(apps[0].app_id, "1086940");
    assert_eq!(apps[1].app_id, "1245620");
}

#[cfg(unix)]
#[test]
fn parses_bottle_libraryfolders_vdf_with_unix_z_drive_and_dosdevices_symlink() {
    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("SteamBottle");
    let steam_dir = create_steam_bottle(&bottle);
    write_manifest(&steam_dir, "1245620", "ELDEN RING", "ELDEN RING");

    let z_lib = tmp.path().join("SecondLib");
    write_manifest(&z_lib, "1086940", "Baldur's Gate 3", "Baldurs Gate 3");
    let z_win = format!("Z:{}", z_lib.to_string_lossy().replace('/', r"\\"));

    let d_drive = tmp.path().join("ExternalSSD");
    let d_lib = d_drive.join("SteamLibrary");
    write_manifest(&d_lib, "413150", "Stardew Valley", "Stardew Valley");
    std::os::unix::fs::symlink(&d_drive, bottle.join("dosdevices").join("d:")).unwrap();

    let vdf = format!(
        r#""libraryfolders"
{{
	"0"
	{{
		"path"		"C:\\Program Files (x86)\\Steam"
	}}
	"1"
	{{
		"path"		"{z_win}"
	}}
	"2"
	{{
		"path"		"D:\\steamlibrary"
	}}
}}"#
    );
    std::fs::write(steam_dir.join("steamapps").join("libraryfolders.vdf"), vdf).unwrap();

    let libs = bottle_libraries(&bottle);
    assert_eq!(libs.len(), 3);

    let apps = crate::scan::installed_apps_in_bottle(&bottle);
    assert_eq!(apps.len(), 3);
    assert!(apps.iter().all(|a| a.in_bottle && a.windows_build));
    assert_eq!(apps[0].app_id, "1086940");
    assert_eq!(apps[1].app_id, "1245620");
    assert_eq!(apps[2].app_id, "413150");
}

#[test]
fn detects_crossover_whisky_and_managed_bottles_and_skips_incomplete() {
    let tmp = tempfile::tempdir().unwrap();
    let crossover_root = tmp.path().join("CrossOver").join("Bottles");
    let whisky_root = tmp.path().join("Whisky").join("Bottles");
    let managed_prefix = tmp.path().join("Prefixes").join("Steam");

    // 1. Valid CrossOver bottle with 1 game.
    let cx_steam = crossover_root.join("SteamCX");
    let cx_steam_dir = create_steam_bottle(&cx_steam);
    std::fs::write(cx_steam.join("cxbottle.conf"), "[Bottle]\n").unwrap();
    write_manifest(&cx_steam_dir, "620", "Portal 2", "Portal 2");

    // 2. Incomplete CrossOver bottle (missing cxbottle.conf) and one without steam.exe.
    let cx_no_conf = crossover_root.join("NotCrossOver");
    create_steam_bottle(&cx_no_conf);
    let cx_empty = crossover_root.join("EmptyCX");
    std::fs::create_dir_all(&cx_empty).unwrap();
    std::fs::write(cx_empty.join("cxbottle.conf"), "[Bottle]\n").unwrap();

    // 3. Valid Whisky bottle with Metadata.plist display name.
    let whisky_dir = whisky_root.join("UUID-1234");
    create_steam_bottle(&whisky_dir);
    std::fs::write(
        whisky_dir.join("Metadata.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>info</key><dict><key>name</key><string>Whisky Steam</string></dict></dict></plist>"#,
    )
    .unwrap();

    // 4. Valid Irori-managed prefix.
    create_steam_bottle(&managed_prefix);

    let roots = BottleScanRoots {
        crossover_bottles_dir: crossover_root,
        whisky_bottles_dirs: vec![whisky_root],
        managed_prefix: managed_prefix.clone(),
        crossover_wine: Some(PathBuf::from(
            "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine",
        )),
        whisky_wine: Some(PathBuf::from(
            "/Users/u/Library/Application Support/com.isaacmarovitz.Whisky/Libraries/Wine/bin/wine64",
        )),
        managed_wine: Some(PathBuf::from("/Users/u/tools/wine/bin/wine64")),
    };

    let found = detect_bottles_in(&roots);
    assert_eq!(found.len(), 3);
    assert_eq!(found[0].kind, MacSteamBottleKind::Managed);
    assert_eq!(found[0].prefix_path, managed_prefix);
    assert_eq!(found[1].kind, MacSteamBottleKind::CrossOver);
    assert_eq!(found[1].name, "SteamCX");
    assert_eq!(found[1].installed_games, 1);
    assert_eq!(found[2].kind, MacSteamBottleKind::Whisky);
    assert_eq!(found[2].name, "Whisky Steam");
}

#[test]
fn updates_user_reg_auto_login_user_with_backup_and_verification() {
    let original = concat!(
        "WINE REGISTRY Version 2\n",
        "\n",
        "[Software\\\\Wine\\\\Mac Driver] 1700000000\n",
        "\"RetinaMode\"=\"y\"\n",
        "\n",
        "[Software\\\\Valve\\\\Steam] 1700000001\n",
        "#time=1da123456\n",
        "\"AutoLoginUser\"=\"alice_old\"\n",
        "\"RememberPassword\"=dword:00000001\n",
    );

    assert_eq!(read_auto_login_user(original).as_deref(), Some("alice_old"));
    let updated = set_auto_login_user_text(original, "bob_new").unwrap();
    assert_eq!(read_auto_login_user(&updated).as_deref(), Some("bob_new"));
    assert!(updated.contains("\"RetinaMode\"=\"y\""));
    assert!(updated.contains("\"RememberPassword\"=dword:00000001"));
    assert!(updated.contains("#time=1da123456"));

    // Creates section if missing.
    let without_section = "WINE REGISTRY Version 2\n\n[Software\\\\Wine] 1\n\"Version\"=\"1\"\n";
    let added = set_auto_login_user_text(without_section, r#"user\"slash"#).unwrap();
    assert_eq!(
        read_auto_login_user(&added).as_deref(),
        Some(r#"user\"slash"#)
    );

    // Rejects invalid names.
    for bad in ["", " ", "has\nnewline", "has\0nul", " leading"] {
        assert!(set_auto_login_user_text(original, bad).is_err(), "{bad:?}");
    }

    // End-to-end file switch: loginusers.vdf + user.reg + backups.
    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("Bottle");
    let steam_dir = create_steam_bottle(&bottle);
    std::fs::write(bottle.join("user.reg"), original).unwrap();
    let loginusers = r#""users"
{
	"76561198000000001"
	{
		"AccountName"		"alice_old"
		"PersonaName"		"Alice"
		"RememberPassword"		"1"
		"AllowAutoLogin"		"1"
		"MostRecent"		"1"
		"Timestamp"		"1700000000"
	}
	"76561198000000002"
	{
		"AccountName"		"bob_new"
		"PersonaName"		"Bob"
		"RememberPassword"		"1"
		"MostRecent"		"0"
		"Timestamp"		"1690000000"
	}
}
"#;
    std::fs::write(steam_dir.join("config/loginusers.vdf"), loginusers).unwrap();

    let changed = switch_bottle_account(&bottle, "76561198000000002", 1_800_000_000).unwrap();
    assert!(changed);
    assert_eq!(
        std::fs::read_to_string(bottle.join("user.reg.irori-backup")).unwrap(),
        original
    );
    assert_eq!(
        read_auto_login_user(&std::fs::read_to_string(bottle.join("user.reg")).unwrap()).as_deref(),
        Some("bob_new")
    );
    assert!(
        steam_dir
            .join("config/loginusers.vdf.irori-backup")
            .is_file()
    );
    let users = crate::compat::login_switch::local_users(&steam_dir);
    let bob = users
        .iter()
        .find(|u| u.steamid == "76561198000000002")
        .unwrap();
    assert!(bob.most_recent && bob.allow_auto_login);
}

#[test]
fn scopes_bottle_steam_processes_and_never_matches_native_macos_steam() {
    let prefix = Path::new("/Users/u/Library/Application Support/CrossOver/Bottles/Steam");
    let other_prefix = Path::new("/Users/u/Library/Application Support/CrossOver/Bottles/Other");

    // Native macOS Steam must NEVER match.
    assert!(!is_bottle_steam_process(
        prefix,
        Some("Steam"),
        Some(Path::new(
            "/Applications/Steam.app/Contents/MacOS/steam_osx"
        )),
        &["/Applications/Steam.app/Contents/MacOS/steam_osx".into()],
        &[],
    ));

    // steamwebhelper.exe must NEVER match.
    assert!(!is_bottle_steam_process(
        prefix,
        Some("Steam"),
        Some(Path::new("/opt/wine/bin/wine64-preloader")),
        &[r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe".into()],
        &[format!("WINEPREFIX={}", prefix.display())],
    ));

    // Managed Wine steam.exe with matching WINEPREFIX matches.
    assert!(is_bottle_steam_process(
        prefix,
        Some("Steam"),
        Some(Path::new("/opt/wine/bin/wine64-preloader")),
        &[
            r"C:\Program Files (x86)\Steam\steam.exe".into(),
            "-silent".into()
        ],
        &[format!("WINEPREFIX={}", prefix.display())],
    ));

    // Another bottle's WINEPREFIX does NOT match.
    assert!(!is_bottle_steam_process(
        prefix,
        Some("Steam"),
        Some(Path::new("/opt/wine/bin/wine64-preloader")),
        &[r"C:\Program Files (x86)\Steam\steam.exe".into()],
        &[format!("WINEPREFIX={}", other_prefix.display())],
    ));

    // CrossOver steam.exe with matching CX_BOTTLE matches; other CX_BOTTLE does not.
    assert!(is_bottle_steam_process(
        prefix,
        Some("Steam"),
        Some(Path::new(
            "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wineloader"
        )),
        &[r"C:\Program Files (x86)\Steam\steam.exe".into()],
        &["CX_BOTTLE=Steam".into()],
    ));
    assert!(!is_bottle_steam_process(
        prefix,
        Some("Steam"),
        Some(Path::new(
            "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wineloader"
        )),
        &[r"C:\Program Files (x86)\Steam\steam.exe".into()],
        &["CX_BOTTLE=Other".into()],
    ));
}

#[test]
fn builds_crossover_and_managed_commands_and_selects_best_runtime() {
    let tmp = tempfile::tempdir().unwrap();
    let app = AppSettings::default();

    let cx_bottle = tmp.path().join("Bottles/SteamCX");
    create_steam_bottle(&cx_bottle);
    let cx_cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::CrossOver,
        bottle_name: Some("SteamCX".into()),
        prefix_path: cx_bottle.clone(),
        wine_bin: None,
        enabled: true,
    };
    let cx_runtime = WineInstallation {
        bin: "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine".into(),
        name: "CrossOver".into(),
        kind: WineKind::Crossover,
        ..Default::default()
    };
    let launch =
        launch_game_command(&cx_cfg, &app, &cx_runtime, "1245620", &["-novid".into()]).unwrap();
    let args: Vec<String> = launch
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args[0], "--bottle");
    assert_eq!(args[1], "SteamCX");
    assert_eq!(args[2], r"C:\Program Files (x86)\Steam\steam.exe");
    assert_eq!(&args[3..], ["-silent", "-applaunch", "1245620", "-novid"]);

    let loud_app = AppSettings {
        steam_silent_launch: false,
        ..app.clone()
    };
    let loud_launch = launch_game_command(
        &cx_cfg,
        &loud_app,
        &cx_runtime,
        "1245620",
        &["-novid".into()],
    )
    .unwrap();
    let loud_args: Vec<String> = loud_launch
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(&loud_args[3..], ["-applaunch", "1245620", "-novid"]);
    assert_eq!(
        launch.env.get("CX_BOTTLE").map(String::as_str),
        Some("SteamCX")
    );
    assert_eq!(
        launch.env.get("CX_BOTTLE_PATH").map(String::as_str),
        Some(tmp.path().join("Bottles").to_string_lossy().as_ref())
    );

    let shutdown = shutdown_command(&cx_cfg, &app, &cx_runtime).unwrap();
    assert_eq!(
        shutdown
            .args
            .last()
            .map(|a| a.to_string_lossy().into_owned()),
        Some("-shutdown".into())
    );

    let link = client_link_command(&cx_cfg, &app, &cx_runtime, "steam://install/1245620").unwrap();
    assert_eq!(
        link.args.last().map(|a| a.to_string_lossy().into_owned()),
        Some("steam://install/1245620".into())
    );

    let china_app = AppSettings {
        steam_client_args: "-steamchina -silent".into(),
        ..app.clone()
    };
    let china_launch =
        launch_game_command(&cx_cfg, &china_app, &cx_runtime, "1245620", &[]).unwrap();
    let china_args: Vec<String> = china_launch
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        &china_args[3..],
        ["-steamchina", "-silent", "-applaunch", "1245620"]
    );
    let china_link =
        client_link_command(&cx_cfg, &china_app, &cx_runtime, "steam://install/1245620").unwrap();
    let china_link_args: Vec<String> = china_link
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        &china_link_args[3..],
        ["-steamchina", "-silent", "steam://install/1245620"]
    );
    let china_shutdown = shutdown_command(&cx_cfg, &china_app, &cx_runtime).unwrap();
    let china_shutdown_args: Vec<String> = china_shutdown
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(&china_shutdown_args[3..], ["-shutdown"]);

    let china_toggle_app = AppSettings {
        steam_china: true,
        steam_client_args: "-nochatui".into(),
        ..app.clone()
    };
    let toggle_launch =
        launch_game_command(&cx_cfg, &china_toggle_app, &cx_runtime, "1245620", &[]).unwrap();
    let toggle_args: Vec<String> = toggle_launch
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        &toggle_args[3..],
        [
            "-steamchina",
            "-nochatui",
            "-silent",
            "-applaunch",
            "1245620"
        ]
    );
    let toggle_link =
        client_link_command(&cx_cfg, &china_toggle_app, &cx_runtime, "steam://open/main").unwrap();
    let toggle_link_args: Vec<String> = toggle_link
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        &toggle_link_args[3..],
        ["-steamchina", "-nochatui", "steam://open/main"]
    );
    let toggle_shutdown = shutdown_command(&cx_cfg, &china_toggle_app, &cx_runtime).unwrap();
    let toggle_shutdown_args: Vec<String> = toggle_shutdown
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(&toggle_shutdown_args[3..], ["-shutdown"]);

    // Runtime selection prioritizes Sikarugir and Wine >= 9 ahead of
    // Wine-Crossover FOSS for Managed, never auto-selects WineKind::Toolkit,
    // and selects CrossOver for CrossOver bottles.
    let discovered = vec![
        DiscoveredWine {
            installation: cx_runtime.clone(),
            source: WineSource::System,
        },
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/Users/u/Library/Application Support/irori/tools/wine/Wine-Crossover-23.7.1/Contents/Resources/wine/bin/wine64".into(),
                name: "Wine-Crossover-23.7.1".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            source: WineSource::Irori,
        },
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/Users/u/Applications/Sikarugir/Steam.app/Contents/SharedSupport/wine/bin/wine64".into(),
                name: "Steam (Sikarugir)".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            source: WineSource::System,
        },
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/Users/u/Library/Application Support/irori/tools/game-porting-toolkit/GPTK-3/bin/wine64".into(),
                name: "GPTK-3".into(),
                kind: WineKind::Toolkit,
                ..Default::default()
            },
            source: WineSource::Irori,
        },
    ];
    assert_eq!(
        pick_best_mac_runtime(&discovered, Some(MacSteamBottleKind::Managed))
            .unwrap()
            .name,
        "Steam (Sikarugir)"
    );
    assert_eq!(
        pick_best_mac_runtime(&discovered, Some(MacSteamBottleKind::CrossOver))
            .unwrap()
            .name,
        "CrossOver"
    );

    // Wine-Staging >= 9 beats Wine-Crossover FOSS; Toolkit alone is never auto-selected.
    let staging_and_crossover = vec![
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/tools/Wine-Crossover-23.7.1/bin/wine64".into(),
                name: "Wine-Crossover-23.7.1".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            source: WineSource::Irori,
        },
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/tools/Wine-Staging-macOS-10.0/bin/wine64".into(),
                name: "Wine-Staging-macOS-10.0".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            source: WineSource::Irori,
        },
    ];
    assert_eq!(
        pick_best_mac_runtime(&staging_and_crossover, Some(MacSteamBottleKind::Managed))
            .unwrap()
            .name,
        "Wine-Staging-macOS-10.0"
    );
    let toolkit_only = vec![discovered[3].clone()];
    assert!(pick_best_mac_runtime(&toolkit_only, Some(MacSteamBottleKind::Managed)).is_none());
    assert!(pick_best_mac_runtime(&toolkit_only, None).is_none());

    // Non-CrossOver bottle commands prepend -no-cef-sandbox and CEF GPU disable
    // flags except for -shutdown, and never duplicate existing flags.
    let managed_bottle = tmp.path().join("Prefixes/Steam");
    create_steam_bottle(&managed_bottle);
    let managed_cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: managed_bottle,
        wine_bin: None,
        enabled: true,
    };
    let wine_runtime = WineInstallation {
        bin: "/opt/wine/bin/wine64".into(),
        name: "Wine-Staging-macOS-10.0".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    let m_launch = launch_game_command(&managed_cfg, &app, &wine_runtime, "1245620", &[]).unwrap();
    let m_args: Vec<String> = m_launch
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        m_args,
        [
            r"C:\Program Files (x86)\Steam\steam.exe",
            "-no-cef-sandbox",
            "-cef-disable-gpu",
            "-cef-disable-gpu-compositing",
            "-silent",
            "-applaunch",
            "1245620"
        ]
    );
    let m_loud =
        launch_game_command(&managed_cfg, &loud_app, &wine_runtime, "1245620", &[]).unwrap();
    let m_loud_args: Vec<String> = m_loud
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        m_loud_args,
        [
            r"C:\Program Files (x86)\Steam\steam.exe",
            "-no-cef-sandbox",
            "-cef-disable-gpu",
            "-cef-disable-gpu-compositing",
            "-applaunch",
            "1245620"
        ]
    );
    let m_open = open_steam_command(&managed_cfg, &app, &wine_runtime).unwrap();
    assert_eq!(
        m_open
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        [
            r"C:\Program Files (x86)\Steam\steam.exe",
            "-no-cef-sandbox",
            "-cef-disable-gpu",
            "-cef-disable-gpu-compositing",
        ]
    );
    let m_shutdown = shutdown_command(&managed_cfg, &app, &wine_runtime).unwrap();
    assert_eq!(
        m_shutdown
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        [r"C:\Program Files (x86)\Steam\steam.exe", "-shutdown"]
    );
    let m_dedup = bottle_command(
        &managed_cfg,
        &app,
        &wine_runtime,
        &["-no-cef-sandbox".into(), "-silent".into()],
    )
    .unwrap();
    assert_eq!(
        m_dedup
            .args
            .iter()
            .filter(|a| a.to_string_lossy() == "-no-cef-sandbox")
            .count(),
        1
    );
}

#[tokio::test]
async fn steam_store_merges_bottle_games_without_duplicating_native_and_routes_launches() {
    use std::sync::Arc;

    use irori_core::{ClientAction, EventBus, InstallPlatform, Store as _};
    use irori_settings_schema::{LaunchRequest, OpContext};

    let tmp = tempfile::tempdir().unwrap();
    let native_steam = tmp.path().join("native_steam");
    write_manifest(&native_steam, "440", "Team Fortress 2", "Team Fortress 2");

    let bottle_prefix = tmp.path().join("CrossOver/Bottles/Steam");
    let bottle_steam = create_steam_bottle(&bottle_prefix);
    std::fs::write(bottle_prefix.join("cxbottle.conf"), "[Bottle]\n").unwrap();
    // 440 is also in the bottle, but native must win without duplication;
    // 1245620 is Windows-only in the bottle.
    write_manifest(&bottle_steam, "440", "Team Fortress 2", "Team Fortress 2");
    write_manifest(&bottle_steam, "1245620", "ELDEN RING", "ELDEN RING");

    let fake_wine = tmp.path().join("fake-crossover-wine");
    std::fs::write(&fake_wine, b"#!/bin/sh\n").unwrap();

    let app = AppSettings {
        mac_steam_bottle: Some(MacSteamBottleConfig {
            kind: MacSteamBottleKind::CrossOver,
            bottle_name: Some("Steam".into()),
            prefix_path: bottle_prefix.clone(),
            wine_bin: Some(fake_wine.clone()),
            enabled: true,
        }),
        ..AppSettings::default()
    };
    let settings: irori_settings_schema::SettingsFn = Arc::new(move || Arc::new(app.clone()));
    let store = crate::SteamStore::with_layout(
        EventBus::new(),
        settings,
        native_steam,
        &tmp.path().join("irori-data"),
        irori_steam_api::Endpoints::default(),
    );
    store.init().await.unwrap();

    let games = store.games();
    assert_eq!(games.len(), 2, "native app 440 must not be duplicated");
    let tf2 = store.game("440").unwrap();
    let elden = store.game("1245620").unwrap();
    assert!(tf2.is_installed);
    assert!(elden.is_installed);
    assert_eq!(elden.installed_platform(), Some(InstallPlatform::Windows));
    assert!(!elden.is_mac_native);

    let req = LaunchRequest {
        settings: Default::default(),
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: tmp.path().join("launch.log"),
    };
    // Launching native game routes through native Steam (rungameid link).
    store
        .launch("440", &req, OpContext::detached())
        .await
        .unwrap();
    // Launching bottle game routes through CrossOver bottle wine + steam.exe -applaunch.
    store
        .launch("1245620", &req, OpContext::detached())
        .await
        .unwrap();
    // Client actions for bottle games route through the bottle too.
    store
        .client_action("1245620", ClientAction::Verify)
        .await
        .unwrap();

    let opened = store.opener.opened();
    assert_eq!(opened.len(), 3);
    assert_ne!(opened[0].program, fake_wine);
    assert_eq!(opened[1].program, fake_wine);
    let bottle_args: Vec<String> = opened[1]
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(bottle_args.contains(&"-applaunch".to_string()));
    assert!(bottle_args.contains(&"1245620".to_string()));
    assert_eq!(opened[2].program, fake_wine);
    assert_eq!(
        opened[2]
            .args
            .last()
            .map(|a| a.to_string_lossy().into_owned()),
        Some("steam://validate/1245620".into())
    );
}

#[test]
fn parses_wine_versions_and_rejects_incompatible_builds() {
    use super::ops::{check_bottle_runtime_compatibility, parse_wine_version};

    assert_eq!(parse_wine_version("wine-7.7"), Some((7, 7)));
    assert_eq!(parse_wine_version("wine-8.0.1"), Some((8, 0)));
    assert_eq!(parse_wine_version("wine-9.0"), Some((9, 0)));
    assert_eq!(parse_wine_version("wine-10.12 (Staging)"), Some((10, 12)));
    assert_eq!(parse_wine_version("wine-11"), Some((11, 0)));
    assert_eq!(parse_wine_version(""), None);

    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: PathBuf::from("/tmp/Steam"),
        wine_bin: None,
        enabled: true,
    };

    let toolkit = WineInstallation {
        bin: "/tools/game-porting-toolkit/GPTK-3/bin/wine64".into(),
        name: "GPTK-3".into(),
        kind: WineKind::Toolkit,
        ..Default::default()
    };
    let err = check_bottle_runtime_compatibility(&cfg, &toolkit, Some("wine-7.7")).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("CrossOver") && msg.contains("Sikarugir"),
        "{msg}"
    );

    let old_wine = WineInstallation {
        bin: "/opt/wine-8/bin/wine64".into(),
        name: "Wine-8.0".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert!(check_bottle_runtime_compatibility(&cfg, &old_wine, Some("wine-8.0")).is_err());

    // Wine-Crossover FOSS (23.7.1 / Wine 8.0.1) cannot boot modern Steam and is rejected.
    let crossover_foss = WineInstallation {
        bin: "/tools/Wine-Crossover-23.7.1/Contents/Resources/wine/bin/wine64".into(),
        name: "Wine-Crossover-23.7.1".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert!(check_bottle_runtime_compatibility(&cfg, &crossover_foss, Some("wine-8.0.1")).is_err());
    assert!(check_bottle_runtime_compatibility(&cfg, &crossover_foss, None).is_err());

    let wine_10 = WineInstallation {
        bin: "/tools/Wine-Staging-macOS-10.0/bin/wine64".into(),
        name: "Wine-Staging-macOS-10.0".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert!(
        check_bottle_runtime_compatibility(&cfg, &wine_10, Some("wine-10.0 (Staging)")).is_ok()
    );

    // Toolkit-kind builds are judged by version: the maintained Whisky fork
    // ships Wine 11.x under a path that classifies as Toolkit, while the
    // Apple Game Porting Toolkit 7.7 build stays rejected.
    let whisky_wine = WineInstallation {
        bin: "/Users/u/Library/Application Support/com.franke.Whisky/Libraries/Wine/bin/wine64"
            .into(),
        name: "Whisky".into(),
        kind: WineKind::Toolkit,
        ..Default::default()
    };
    assert!(check_bottle_runtime_compatibility(&cfg, &whisky_wine, Some("wine-11.19")).is_ok());
    assert!(check_bottle_runtime_compatibility(&cfg, &whisky_wine, Some("wine-7.7")).is_err());
    assert!(check_bottle_runtime_compatibility(&cfg, &whisky_wine, None).is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn probes_and_caches_wine_version_off_ui_thread() {
    use super::ops::{probe_wine_version, validate_bottle_runtime};
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().unwrap();
    let marker = tmp.path().join("probe-count");
    let script = tmp.path().join("fake-wine");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho x >> \"{}\"\necho \"wine-7.7\"\n",
            marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(
        probe_wine_version(&script).await.as_deref(),
        Some("wine-7.7")
    );
    // Second probe hits the (PathBuf, Option<SystemTime>) cache without re-running the script.
    assert_eq!(
        probe_wine_version(&script).await.as_deref(),
        Some("wine-7.7")
    );
    let count = std::fs::read_to_string(&marker).unwrap().lines().count();
    assert_eq!(count, 1);

    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: tmp.path().join("Steam"),
        wine_bin: Some(script.clone()),
        enabled: true,
    };
    let rt = WineInstallation {
        bin: script.to_string_lossy().into_owned(),
        name: "Custom Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert!(validate_bottle_runtime(&cfg, &rt).await.is_err());
}

#[tokio::test]
async fn bottle_account_prep_verifies_autologin_and_conflicting_accounts() {
    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("SteamBottle");
    let steam_dir = create_steam_bottle(&bottle);
    std::fs::write(
        bottle.join("user.reg"),
        "WINE REGISTRY Version 2\n\n[Software\\\\Valve\\\\Steam] 1\n\"AutoLoginUser\"=\"alice_main\"\n",
    )
    .unwrap();
    // Conflicting state: Alice has MostRecent=1/AllowAutoLogin=1 without AutoLogin=1,
    // while Bob has AutoLogin=1.
    let vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AccountName\"\t\t\"alice_main\"\n\t\t\"PersonaName\"\t\t\"Alice\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"AllowAutoLogin\"\t\t\"1\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t\t\"Timestamp\"\t\t\"1700000000\"\n\t}\n\t\"76561198000000002\"\n\t{\n\t\t\"AccountName\"\t\t\"bob_alt\"\n\t\t\"PersonaName\"\t\t\"Bob\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"AutoLogin\"\t\t\"1\"\n\t\t\"Timestamp\"\t\t\"1690000000\"\n\t}\n}\n";
    std::fs::write(steam_dir.join("config/loginusers.vdf"), vdf).unwrap();

    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: bottle.clone(),
        wine_bin: None,
        enabled: true,
    };
    let app = AppSettings::default();

    // Must NOT early-return while Bob has AutoLogin=1 or Alice lacks AutoLogin=1.
    let err = prepare_bottle_account_for_launch(&cfg, &app, "76561198000000001", true)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Another Steam game"));

    let switched = prepare_bottle_account_for_launch(&cfg, &app, "76561198000000001", false)
        .await
        .unwrap();
    assert!(switched);

    let updated_vdf = std::fs::read_to_string(steam_dir.join("config/loginusers.vdf")).unwrap();
    let doc = irori_runtime::vdf::parse(&updated_vdf);
    let users = doc.get("users").unwrap();
    assert_eq!(
        users
            .get("76561198000000001")
            .unwrap()
            .get("AutoLogin")
            .and_then(irori_runtime::vdf::Vdf::as_str),
        Some("1")
    );
    assert_eq!(
        users
            .get("76561198000000002")
            .unwrap()
            .get("AutoLogin")
            .and_then(irori_runtime::vdf::Vdf::as_str),
        Some("0")
    );
    // RememberPassword is never written to user.reg.
    assert!(
        !std::fs::read_to_string(bottle.join("user.reg"))
            .unwrap()
            .contains("RememberPassword")
    );

    // Once repaired, launching Alice again returns Ok(false) early.
    assert!(
        !prepare_bottle_account_for_launch(&cfg, &app, "76561198000000001", false)
            .await
            .unwrap()
    );

    // Manual non-remembered active sign-in is not disrupted.
    let manual_vdf = "\"users\"\n{\n\t\"76561198000000003\"\n\t{\n\t\t\"AccountName\"\t\t\"carol\"\n\t\t\"RememberPassword\"\t\t\"0\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n";
    std::fs::write(steam_dir.join("config/loginusers.vdf"), manual_vdf).unwrap();
    std::fs::write(
        bottle.join("user.reg"),
        "WINE REGISTRY Version 2\n\n[Software\\\\Valve\\\\Steam] 1\n\"AutoLoginUser\"=\"carol\"\n",
    )
    .unwrap();
    assert!(
        !prepare_bottle_account_for_launch(&cfg, &app, "76561198000000003", false)
            .await
            .unwrap()
    );
}

#[test]
fn parses_appinfo_vdf_v27_v28_v29_and_handles_corrupt_inputs() {
    use super::appinfo::{parse_appinfo_oslist, parse_oslist};
    use irori_core::InstallPlatform;

    fn build_vdf_legacy(app_id: u32, oslist: &str, magic: u32, meta_len: usize) -> Vec<u8> {
        let mut vdf = Vec::new();
        vdf.push(0x00);
        vdf.extend_from_slice(b"appinfo\0");
        vdf.push(0x00);
        vdf.extend_from_slice(b"common\0");
        vdf.push(0x01);
        vdf.extend_from_slice(b"oslist\0");
        vdf.extend_from_slice(oslist.as_bytes());
        vdf.push(0);
        vdf.push(0x08);
        vdf.push(0x08);
        vdf.push(0x08);

        let mut out = Vec::new();
        out.extend_from_slice(&magic.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&app_id.to_le_bytes());
        let size = (meta_len + vdf.len()) as u32;
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&vec![0u8; meta_len]);
        out.extend_from_slice(&vdf);
        out.extend_from_slice(&0u32.to_le_bytes());
        out
    }

    fn build_vdf_v29(app_id: u32, oslist: &str) -> Vec<u8> {
        let mut vdf = Vec::new();
        // Root -> "appinfo" (0) -> "common" (1) -> "oslist" (2)
        vdf.push(0x00);
        vdf.extend_from_slice(&0u32.to_le_bytes());
        vdf.push(0x00);
        vdf.extend_from_slice(&1u32.to_le_bytes());
        vdf.push(0x01);
        vdf.extend_from_slice(&2u32.to_le_bytes());
        vdf.extend_from_slice(oslist.as_bytes());
        vdf.push(0);
        vdf.push(0x08);
        vdf.push(0x08);
        vdf.push(0x08);

        let mut out = Vec::new();
        out.extend_from_slice(&0x0756_4429u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        let offset_pos = out.len();
        out.extend_from_slice(&0i64.to_le_bytes());
        // Precede with a skipped app entry first to verify cursor jumping.
        out.extend_from_slice(&999u32.to_le_bytes());
        out.extend_from_slice(&60u32.to_le_bytes());
        out.extend_from_slice(&[0u8; 60]);

        out.extend_from_slice(&app_id.to_le_bytes());
        let size = (60 + vdf.len()) as u32;
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&[0u8; 60]);
        out.extend_from_slice(&vdf);
        out.extend_from_slice(&0u32.to_le_bytes());

        let str_table_off = out.len() as i64;
        out[offset_pos..offset_pos + 8].copy_from_slice(&str_table_off.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(b"appinfo\0common\0oslist\0");
        out
    }

    let v27 = build_vdf_legacy(1245620, "windows", 0x0756_4427, 40);
    assert_eq!(
        parse_oslist(&parse_appinfo_oslist(&v27, 1245620).unwrap()),
        vec![InstallPlatform::Windows]
    );
    let v28 = build_vdf_legacy(620, "windows,macos,linux", 0x0756_4428, 60);
    assert_eq!(
        parse_oslist(&parse_appinfo_oslist(&v28, 620).unwrap()),
        vec![
            InstallPlatform::Windows,
            InstallPlatform::Mac,
            InstallPlatform::Linux
        ]
    );
    let v29 = build_vdf_v29(2358720, "windows");
    assert_eq!(
        parse_oslist(&parse_appinfo_oslist(&v29, 2358720).unwrap()),
        vec![InstallPlatform::Windows]
    );
    assert!(parse_appinfo_oslist(&v29, 12345).is_none());

    // Corrupt, truncated, wrong magic, and deep nesting inputs return None without panicking.
    assert!(parse_appinfo_oslist(b"", 1).is_none());
    assert!(parse_appinfo_oslist(b"bad!", 1).is_none());
    assert!(parse_appinfo_oslist(&v29[..20], 2358720).is_none());

    // Deep nesting > MAX_VDF_DEPTH (16).
    let mut deep_vdf = Vec::new();
    for _ in 0..20 {
        deep_vdf.push(0x00);
        deep_vdf.extend_from_slice(b"n\0");
    }
    deep_vdf.extend(std::iter::repeat_n(0x08, 20));
    let mut deep_file = Vec::new();
    deep_file.extend_from_slice(&0x0756_4427u32.to_le_bytes());
    deep_file.extend_from_slice(&1u32.to_le_bytes());
    deep_file.extend_from_slice(&42u32.to_le_bytes());
    deep_file.extend_from_slice(&((40 + deep_vdf.len()) as u32).to_le_bytes());
    deep_file.extend_from_slice(&[0u8; 40]);
    deep_file.extend_from_slice(&deep_vdf);
    deep_file.extend_from_slice(&0u32.to_le_bytes());
    assert!(parse_appinfo_oslist(&deep_file, 42).is_none());
}

#[tokio::test]
async fn bottle_install_routing_uses_appdetails_appinfo_playtime_and_override() {
    use irori_core::{ClientAction, EventBus, Store as _};
    use irori_test_server::{Resp, TestServer};
    use std::sync::Arc;

    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/appdetails?appids=100") {
            Resp::json(serde_json::json!({
                "100": { "success": true, "data": {
                    "name": "WinOnly",
                    "platforms": { "windows": true, "mac": false, "linux": false }
                }}
            }))
        } else if req.path.starts_with("/api/appdetails?appids=200") {
            Resp::json(serde_json::json!({
                "200": { "success": true, "data": {
                    "name": "DualPlat",
                    "platforms": { "windows": true, "mac": true, "linux": false }
                }}
            }))
        } else {
            Resp::json(serde_json::json!({}))
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let native_steam = tmp.path().join("native_steam");
    std::fs::create_dir_all(native_steam.join("appcache")).unwrap();
    std::fs::create_dir_all(native_steam.join("steamapps")).unwrap();

    // Write local appinfo.vdf (v27) for app 300 ("windows" only) and 301 ("windows,macos").
    let mut appinfo = Vec::new();
    appinfo.extend_from_slice(&0x0756_4427u32.to_le_bytes());
    appinfo.extend_from_slice(&1u32.to_le_bytes());
    for (id, oslist) in [(300u32, "windows"), (301u32, "windows,macos")] {
        let mut vdf_payload = Vec::new();
        vdf_payload.extend_from_slice(b"\x00appinfo\0\x00common\0\x01oslist\0");
        vdf_payload.extend_from_slice(oslist.as_bytes());
        vdf_payload.extend_from_slice(b"\0\x08\x08\x08");
        appinfo.extend_from_slice(&id.to_le_bytes());
        appinfo.extend_from_slice(&((40 + vdf_payload.len()) as u32).to_le_bytes());
        appinfo.extend_from_slice(&[0u8; 40]);
        appinfo.extend_from_slice(&vdf_payload);
    }
    appinfo.extend_from_slice(&0u32.to_le_bytes());
    std::fs::write(native_steam.join("appcache/appinfo.vdf"), appinfo).unwrap();

    let bottle_prefix = tmp.path().join("CrossOver/Bottles/Steam");
    create_steam_bottle(&bottle_prefix);
    std::fs::write(bottle_prefix.join("cxbottle.conf"), "[Bottle]\n").unwrap();
    let fake_wine = tmp.path().join("fake-crossover-wine");
    std::fs::write(&fake_wine, b"#!/bin/sh\n").unwrap();

    let app = AppSettings {
        mac_steam_bottle: Some(MacSteamBottleConfig {
            kind: MacSteamBottleKind::CrossOver,
            bottle_name: Some("Steam".into()),
            prefix_path: bottle_prefix,
            wine_bin: Some(fake_wine.clone()),
            enabled: true,
        }),
        ..AppSettings::default()
    };
    let endpoints = irori_steam_api::Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    };
    let data = tmp.path().join("irori-data");
    // Pre-seed cached library.json for 100 (appdetails Win), 200 (appdetails Mac+Win),
    // 300 (appinfo Win), 400 (Windows playtime only), 500 (unknown -> bottle).
    let cache = crate::account::LibraryCache {
        steamid: "76561198000000001".into(),
        games: vec![
            crate::account::LibraryGame {
                app_id: "100".into(),
                name: "WinOnly".into(),
                ..Default::default()
            },
            crate::account::LibraryGame {
                app_id: "200".into(),
                name: "DualPlat".into(),
                ..Default::default()
            },
            crate::account::LibraryGame {
                app_id: "300".into(),
                name: "AppInfoWin".into(),
                ..Default::default()
            },
            crate::account::LibraryGame {
                app_id: "301".into(),
                name: "AppInfoDual".into(),
                ..Default::default()
            },
            crate::account::LibraryGame {
                app_id: "400".into(),
                name: "PlaytimeWin".into(),
                playtime_windows_forever: 120,
                playtime_mac_forever: 0,
                ..Default::default()
            },
            crate::account::LibraryGame {
                app_id: "401".into(),
                name: "PlaytimeMac".into(),
                playtime_windows_forever: 0,
                playtime_mac_forever: 60,
                ..Default::default()
            },
            crate::account::LibraryGame {
                app_id: "500".into(),
                name: "UnknownPlat".into(),
                ..Default::default()
            },
        ],
        art: Default::default(),
    };
    let cfg_dir = data.join("config");
    let cache_dir = data.join("cache");
    std::fs::create_dir_all(&cfg_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();
    let files = crate::account::AccountFiles::new(&cfg_dir, &cache_dir);
    let sess = crate::account::parse_login_input(&crate::account::api_key_login_input(
        76561198000000001,
        "0123456789abcdef0123456789abcdef",
    ))
    .unwrap();
    files.write_session(&sess).unwrap();
    files.write_library(&cache).unwrap();

    let store = crate::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(app.clone())),
        native_steam,
        &data,
        endpoints,
    );
    store.init().await.unwrap();

    // 100: on-demand appdetails Windows-only -> bottle.
    store
        .client_action("100", ClientAction::Install)
        .await
        .unwrap();
    // 200: on-demand appdetails dual-platform -> native Steam.
    store
        .client_action("200", ClientAction::Install)
        .await
        .unwrap();
    // 300: appdetails empty -> appinfo.vdf Windows-only -> bottle.
    store
        .client_action("300", ClientAction::Install)
        .await
        .unwrap();
    // 301: appdetails empty -> appinfo.vdf windows,macos -> native Steam.
    store
        .client_action("301", ClientAction::Install)
        .await
        .unwrap();
    // 400: appdetails & appinfo missing -> Windows playtime only -> bottle.
    store
        .client_action("400", ClientAction::Install)
        .await
        .unwrap();
    // 401: appdetails & appinfo missing -> Mac playtime > 0 -> native Steam.
    store
        .client_action("401", ClientAction::Install)
        .await
        .unwrap();
    // 500: all unknown -> active bottle fallback -> bottle.
    store
        .client_action("500", ClientAction::Install)
        .await
        .unwrap();
    // 200 explicit install_in_bottle -> bottle despite Mac support.
    store.install_in_bottle("200").await.unwrap();

    let opened = store.opener.opened();
    assert_eq!(opened.len(), 8);
    assert_eq!(opened[0].program, fake_wine, "100 -> bottle");
    assert_ne!(opened[1].program, fake_wine, "200 -> native");
    assert_eq!(opened[2].program, fake_wine, "300 -> bottle via appinfo");
    assert_ne!(opened[3].program, fake_wine, "301 -> native via appinfo");
    assert_eq!(opened[4].program, fake_wine, "400 -> bottle via playtime");
    assert_ne!(
        opened[5].program, fake_wine,
        "401 -> native via mac playtime"
    );
    assert_eq!(opened[6].program, fake_wine, "500 -> bottle fallback");
    assert_eq!(opened[7].program, fake_wine, "200 explicit -> bottle");
}

#[test]
fn appinfo_edge_cases_offsets_oob_indices_oversized_non_utf8_and_oslist() {
    use super::appinfo::{
        parse_appinfo_oslist, parse_oslist, read_app_platforms, read_platforms_from_steam_dirs,
    };
    use irori_core::InstallPlatform;

    // Multi-platform oslist orderings and Linux-only.
    assert_eq!(
        parse_oslist("macos,windows"),
        vec![InstallPlatform::Mac, InstallPlatform::Windows]
    );
    assert_eq!(
        parse_oslist("windows,macos"),
        vec![InstallPlatform::Windows, InstallPlatform::Mac]
    );
    assert_eq!(parse_oslist("windows"), vec![InstallPlatform::Windows]);
    assert_eq!(parse_oslist("linux"), vec![InstallPlatform::Linux]);

    // Truncated headers across v27, v28, v29.
    for magic in [0x0756_4427u32, 0x0756_4428u32, 0x0756_4429u32] {
        let m = magic.to_le_bytes();
        assert!(parse_appinfo_oslist(&m, 1).is_none());
        let mut hdr = Vec::from(m);
        hdr.extend_from_slice(&1u32.to_le_bytes());
        assert!(parse_appinfo_oslist(&hdr, 1).is_none());
        // Truncated entry header (< 40/60 bytes).
        hdr.extend_from_slice(&0i64.to_le_bytes());
        hdr.extend_from_slice(&1u32.to_le_bytes());
        hdr.extend_from_slice(&10u32.to_le_bytes());
        hdr.extend_from_slice(&[0u8; 10]);
        assert!(parse_appinfo_oslist(&hdr, 1).is_none());
    }

    // Build a valid v29 buffer helper so we can mutate offsets/indices/UTF-8.
    let build_v29_raw =
        |vdf: &[u8], table_count: u32, table_bytes: &[u8], off_override: Option<i64>| {
            let mut out = Vec::new();
            out.extend_from_slice(&0x0756_4429u32.to_le_bytes());
            out.extend_from_slice(&1u32.to_le_bytes());
            let offset_pos = out.len();
            out.extend_from_slice(&0i64.to_le_bytes());
            out.extend_from_slice(&42u32.to_le_bytes());
            out.extend_from_slice(&((60 + vdf.len()) as u32).to_le_bytes());
            out.extend_from_slice(&[0u8; 60]);
            out.extend_from_slice(vdf);
            out.extend_from_slice(&0u32.to_le_bytes());
            let str_off = off_override.unwrap_or(out.len() as i64);
            out[offset_pos..offset_pos + 8].copy_from_slice(&str_off.to_le_bytes());
            out.extend_from_slice(&table_count.to_le_bytes());
            out.extend_from_slice(table_bytes);
            out
        };

    let mut valid_v29_vdf = Vec::new();
    valid_v29_vdf.push(0x00);
    valid_v29_vdf.extend_from_slice(&0u32.to_le_bytes());
    valid_v29_vdf.push(0x00);
    valid_v29_vdf.extend_from_slice(&1u32.to_le_bytes());
    valid_v29_vdf.push(0x01);
    valid_v29_vdf.extend_from_slice(&2u32.to_le_bytes());
    valid_v29_vdf.extend_from_slice(b"windows,macos\0");
    valid_v29_vdf.extend_from_slice(&[0x08, 0x08, 0x08]);

    // Corrupt v29 string table offsets: negative, inside header (< 16), past EOF, exact EOF.
    let base = build_v29_raw(&valid_v29_vdf, 3, b"appinfo\0common\0oslist\0", None);
    let eof_off = base.len() as i64;
    for bad_off in [-1i64, 4, 15, eof_off, eof_off + 100] {
        let mut bad = base.clone();
        bad[8..16].copy_from_slice(&bad_off.to_le_bytes());
        assert!(
            parse_appinfo_oslist(&bad, 42).is_none(),
            "expected None for offset {bad_off}"
        );
    }

    // Excessive string table entry count (> MAX_STRING_TABLE_ENTRIES) rejected cleanly.
    let huge_count = build_v29_raw(&valid_v29_vdf, 2_000_001, b"a\0", None);
    assert!(parse_appinfo_oslist(&huge_count, 42).is_none());

    // Out-of-bounds string table index in v29 binary VDF.
    let mut oob_vdf = Vec::new();
    oob_vdf.push(0x00);
    oob_vdf.extend_from_slice(&99u32.to_le_bytes());
    oob_vdf.push(0x08);
    let oob_v29 = build_v29_raw(&oob_vdf, 1, b"appinfo\0", None);
    assert!(parse_appinfo_oslist(&oob_v29, 42).is_none());

    // Non-UTF8 key and value in v27 and v29 return None without panicking.
    let non_utf8_v29_table = build_v29_raw(
        &valid_v29_vdf,
        3,
        b"appinfo\0common\0\xff\xfeoslist\0",
        None,
    );
    assert!(parse_appinfo_oslist(&non_utf8_v29_table, 42).is_none());

    // An unused non-UTF8 entry in the v29 string table must not abort parsing valid apps.
    let unused_non_utf8_v29_table = build_v29_raw(
        &valid_v29_vdf,
        4,
        b"appinfo\0common\0oslist\0\xff\xfeUnusedTitle\0",
        None,
    );
    assert_eq!(
        parse_oslist(&parse_appinfo_oslist(&unused_non_utf8_v29_table, 42).unwrap()),
        vec![InstallPlatform::Windows, InstallPlatform::Mac]
    );

    let mut non_utf8_val_v29 = Vec::new();
    non_utf8_val_v29.push(0x00);
    non_utf8_val_v29.extend_from_slice(&0u32.to_le_bytes());
    non_utf8_val_v29.push(0x00);
    non_utf8_val_v29.extend_from_slice(&1u32.to_le_bytes());
    non_utf8_val_v29.push(0x01);
    non_utf8_val_v29.extend_from_slice(&2u32.to_le_bytes());
    non_utf8_val_v29.extend_from_slice(b"win\xff\0");
    non_utf8_val_v29.extend_from_slice(&[0x08, 0x08, 0x08]);
    let non_utf8_val_file = build_v29_raw(&non_utf8_val_v29, 3, b"appinfo\0common\0oslist\0", None);
    assert!(parse_appinfo_oslist(&non_utf8_val_file, 42).is_none());

    // Oversized file (> 128 MiB) and mixed-case AppCache/AppInfo.vdf via read_app_platforms.
    let tmp = tempfile::tempdir().unwrap();
    let oversized_dir = tmp.path().join("oversized");
    std::fs::create_dir_all(oversized_dir.join("appcache")).unwrap();
    let big_file = std::fs::File::create(oversized_dir.join("appcache/appinfo.vdf")).unwrap();
    big_file.set_len(128 * 1024 * 1024 + 1).unwrap();
    assert!(read_app_platforms(&oversized_dir, 42).is_none());

    let mixed_dir = tmp.path().join("mixed");
    std::fs::create_dir_all(mixed_dir.join("AppCache")).unwrap();
    std::fs::write(mixed_dir.join("AppCache/AppInfo.vdf"), &base).unwrap();
    assert_eq!(
        read_platforms_from_steam_dirs(&[oversized_dir, mixed_dir], 42),
        Some(vec![InstallPlatform::Windows, InstallPlatform::Mac])
    );
}

#[tokio::test]
async fn bottle_registry_autologin_and_user_reg_edge_cases() {
    // 1. AutoLogin="1" without MostRecent/AllowAutoLogin returns Ok(false) early when user.reg matches.
    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("Bottle");
    let steam_dir = create_steam_bottle(&bottle);
    let autologin_only_vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AccountName\"\t\t\"alice_auto\"\n\t\t\"PersonaName\"\t\t\"Alice\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"AutoLogin\"\t\t\"1\"\n\t}\n}\n";
    std::fs::write(steam_dir.join("config/loginusers.vdf"), autologin_only_vdf).unwrap();
    std::fs::write(
        bottle.join("user.reg"),
        "WINE REGISTRY Version 2\n\n[Software\\\\Valve\\\\Steam] 1\n\"AutoLoginUser\"=\"alice_auto\"\n",
    )
    .unwrap();
    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: bottle.clone(),
        wine_bin: None,
        enabled: true,
    };
    let app = AppSettings::default();
    assert!(
        !prepare_bottle_account_for_launch(&cfg, &app, "76561198000000001", false)
            .await
            .unwrap()
    );

    // 2. AllowAutoLogin="0" with RememberPassword="1" and MostRecent="1" (no AutoLogin):
    // must NOT early-return; must repair AllowAutoLogin="1" and AutoLogin="1".
    let allow_zero_vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AccountName\"\t\t\"alice_auto\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"AllowAutoLogin\"\t\t\"0\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n";
    std::fs::write(steam_dir.join("config/loginusers.vdf"), allow_zero_vdf).unwrap();
    assert!(
        prepare_bottle_account_for_launch(&cfg, &app, "76561198000000001", false)
            .await
            .unwrap()
    );
    let repaired = std::fs::read_to_string(steam_dir.join("config/loginusers.vdf")).unwrap();
    let doc = irori_runtime::vdf::parse(&repaired);
    let u = doc.get("users").unwrap().get("76561198000000001").unwrap();
    assert_eq!(
        u.get("AllowAutoLogin")
            .and_then(irori_runtime::vdf::Vdf::as_str),
        Some("1")
    );
    assert_eq!(
        u.get("AutoLogin").and_then(irori_runtime::vdf::Vdf::as_str),
        Some("1")
    );

    // 3. RememberPassword="0" with MostRecent="1" AND a conflicting second AutoLogin="1" account:
    // must NOT early-return and must fail asking to enable Remember my password.
    let conflict_noremem = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AccountName\"\t\t\"alice\"\n\t\t\"RememberPassword\"\t\t\"0\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n\t\"76561198000000002\"\n\t{\n\t\t\"AccountName\"\t\t\"bob\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"AutoLogin\"\t\t\"1\"\n\t}\n}\n";
    std::fs::write(steam_dir.join("config/loginusers.vdf"), conflict_noremem).unwrap();
    let err = prepare_bottle_account_for_launch(&cfg, &app, "76561198000000001", false)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Remember my password"), "{err}");

    // 4. user.reg escaping, CRLF, prefix-colliding subsections, and missing AutoLoginUser key.
    let crlf_with_subsection = concat!(
        "WINE REGISTRY Version 2\r\n",
        "\r\n",
        "[Software\\\\Valve\\\\Steam\\\\Apps\\\\440] 1\r\n",
        "\"AutoLoginUser\"=\"wrong_section\"\r\n",
        "\r\n",
        "[software\\\\valve\\\\steam] 2\r\n",
        "#time=1234\r\n",
        "\"Language\"=\"english\"",
    );
    assert_eq!(read_auto_login_user(crlf_with_subsection), None);
    let tricky_name = r#"a\b"c\\d"#;
    let edited = set_auto_login_user_text(crlf_with_subsection, tricky_name).unwrap();
    assert_eq!(read_auto_login_user(&edited).as_deref(), Some(tricky_name));
    assert!(edited.contains("\r\n"));
    assert!(edited.contains("\"AutoLoginUser\"=\"wrong_section\""));
    assert!(edited.contains("#time=1234\r\n\"AutoLoginUser\"="));

    let missing_reg_dir = tmp.path().join("NoUserReg");
    std::fs::create_dir_all(&missing_reg_dir).unwrap();
    assert!(write_auto_login_user(&missing_reg_dir, "alice").is_err());
}

#[test]
fn runtime_ranking_version_parsing_and_no_cef_sandbox_edge_cases() {
    use super::ops::{
        check_bottle_runtime_compatibility, parse_wine_version, pick_best_mac_runtime,
    };

    // Version parsing edge cases.
    assert_eq!(parse_wine_version("wine-10.0-rc1"), Some((10, 0)));
    assert_eq!(parse_wine_version("Wine-Staging"), None);
    assert_eq!(parse_wine_version("wine-9.0 (Staging)"), Some((9, 0)));

    // Ordering: Sikarugir (including WS12 engines) > Irori Wine >= 9 > System Wine >= 9 > Wine < 9 / Wine-Crossover FOSS.
    let old_irori = DiscoveredWine {
        installation: WineInstallation {
            bin: "/tools/Wine-GE-8-26/bin/wine64".into(),
            name: "Wine-GE-8-26".into(),
            kind: WineKind::Wine,
            ..Default::default()
        },
        source: WineSource::Irori,
    };
    let sys_wine_10 = DiscoveredWine {
        installation: WineInstallation {
            bin: "/opt/homebrew/bin/wine64".into(),
            name: "Wine 10.0".into(),
            kind: WineKind::Wine,
            ..Default::default()
        },
        source: WineSource::System,
    };
    let cx_foss = DiscoveredWine {
        installation: WineInstallation {
            bin: "/tools/Wine-Crossover-23.7.1/bin/wine64".into(),
            name: "Wine-Crossover-23.7.1".into(),
            kind: WineKind::Wine,
            ..Default::default()
        },
        source: WineSource::Irori,
    };
    let ws12 = DiscoveredWine {
        installation: WineInstallation {
            bin: "/tools/wine/WS12WineCX24.0.7_7/bin/wine".into(),
            name: "WS12WineCX24.0.7_7".into(),
            kind: WineKind::Wine,
            ..Default::default()
        },
        source: WineSource::Irori,
    };
    assert_eq!(
        pick_best_mac_runtime(&[old_irori.clone(), sys_wine_10.clone()], None)
            .unwrap()
            .name,
        "Wine 10.0"
    );
    assert_eq!(
        pick_best_mac_runtime(&[cx_foss.clone(), sys_wine_10.clone()], None)
            .unwrap()
            .name,
        "Wine 10.0"
    );
    assert_eq!(
        pick_best_mac_runtime(&[sys_wine_10, ws12], Some(MacSteamBottleKind::Whisky))
            .unwrap()
            .name,
        "WS12WineCX24.0.7_7"
    );

    // Wine 8.0.1 and Wine-Crossover FOSS are rejected; Wine 10 is permitted.
    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: PathBuf::from("/tmp/Steam"),
        wine_bin: None,
        enabled: true,
    };
    let plain_8_0_1 = WineInstallation {
        bin: "/opt/wine-8/bin/wine64".into(),
        name: "Wine 8.0.1".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert!(check_bottle_runtime_compatibility(&cfg, &plain_8_0_1, Some("wine-8.0.1")).is_err());
    assert!(check_bottle_runtime_compatibility(&cfg, &plain_8_0_1, Some("wine-10.0-rc1")).is_ok());
    assert!(
        check_bottle_runtime_compatibility(&cfg, &cx_foss.installation, Some("wine-8.0.1"))
            .is_err()
    );

    // Case-insensitive -SHUTDOWN and -NO-CEF-SANDBOX handling.
    let tmp = tempfile::tempdir().unwrap();
    let managed = tmp.path().join("Managed");
    create_steam_bottle(&managed);
    let m_cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: managed,
        wine_bin: None,
        enabled: true,
    };
    let app = AppSettings::default();
    let wine_10 = WineInstallation {
        bin: "/opt/wine/bin/wine64".into(),
        name: "Wine-10.0".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    let shutdown_upper = bottle_command(&m_cfg, &app, &wine_10, &["-SHUTDOWN".into()]).unwrap();
    assert!(
        !shutdown_upper
            .args
            .iter()
            .any(|a| a.to_string_lossy().eq_ignore_ascii_case("-no-cef-sandbox"))
    );
    let dedup_upper = bottle_command(&m_cfg, &app, &wine_10, &["-NO-CEF-SANDBOX".into()]).unwrap();
    assert_eq!(
        dedup_upper
            .args
            .iter()
            .filter(|a| a.to_string_lossy().eq_ignore_ascii_case("-no-cef-sandbox"))
            .count(),
        1
    );
}

#[cfg(unix)]
#[tokio::test]
async fn whisky_bottle_with_compatible_wine_bin_passes_runtime_validation() {
    use super::ops::validate_bottle_runtime;
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("WhiskyBottle");
    create_steam_bottle(&bottle);
    let wine10 = tmp.path().join("sikarugir-wine10");
    std::fs::write(&wine10, "#!/bin/sh\necho \"wine-10.0\"\n").unwrap();
    std::fs::set_permissions(&wine10, std::fs::Permissions::from_mode(0o755)).unwrap();

    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Whisky,
        bottle_name: Some("Whisky Steam".into()),
        prefix_path: bottle,
        wine_bin: Some(wine10),
        enabled: true,
    };
    let app = AppSettings::default();
    let runtime = select_runtime_for_bottle(&app, &cfg).unwrap();
    validate_bottle_runtime(&cfg, &runtime).await.unwrap();
}

#[test]
fn paths_missing_tail_segments_mixed_case_and_posix_to_windows_edge_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("Bottle");
    let steam_dir = create_steam_bottle(&bottle);

    // Existing prefix resolved case-insensitively; missing tail appended verbatim.
    assert_eq!(
        windows_to_posix(&bottle, r"c:\program files (x86)\steam\NewSub\Deep.exe"),
        Some(steam_dir.join("NewSub").join("Deep.exe"))
    );
    // Bare drive root.
    assert_eq!(
        windows_to_posix(&bottle, "c:"),
        Some(bottle.join("drive_c"))
    );
    assert_eq!(
        windows_to_posix(&bottle, r"C:\"),
        Some(bottle.join("drive_c"))
    );
    // posix_to_windows rejects relative paths and .. traversal.
    assert_eq!(posix_to_windows(&bottle, Path::new("relative/path")), None);
    assert_eq!(
        posix_to_windows(&bottle, Path::new("/tmp/foo/../bar")),
        None
    );
}

#[tokio::test]
async fn bottle_uninstall_and_install_in_bottle_error_paths() {
    use irori_core::{ClientAction, EventBus, Store as _};
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let native_steam = tmp.path().join("native_steam");
    std::fs::create_dir_all(native_steam.join("steamapps")).unwrap();

    // Error path 1: install_in_bottle with no bottle configured.
    let no_bottle_store = crate::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        native_steam.clone(),
        &tmp.path().join("data1"),
        irori_steam_api::Endpoints::default(),
    );
    no_bottle_store.init().await.unwrap();
    let err = no_bottle_store.install_in_bottle("620").await.unwrap_err();
    assert!(err.to_string().contains("No Windows Steam bottle"), "{err}");

    // Error path 2: install_in_bottle with incompatible Whisky/GPTK Wine 7.7 runtime.
    let bottle_prefix = tmp.path().join("Managed/Steam");
    let bottle_steam = create_steam_bottle(&bottle_prefix);
    write_manifest(&bottle_steam, "1245620", "ELDEN RING", "ELDEN RING");
    let bad_wine = tmp.path().join("game-porting-toolkit-wine");
    std::fs::write(&bad_wine, b"#!/bin/sh\necho wine-7.7\n").unwrap();
    let bad_app = AppSettings {
        mac_steam_bottle: Some(MacSteamBottleConfig {
            kind: MacSteamBottleKind::Custom,
            bottle_name: Some("Steam".into()),
            prefix_path: bottle_prefix.clone(),
            wine_bin: Some(bad_wine),
            enabled: true,
        }),
        ..AppSettings::default()
    };
    let bad_store = crate::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(bad_app.clone())),
        native_steam.clone(),
        &tmp.path().join("data2"),
        irori_steam_api::Endpoints::default(),
    );
    bad_store.init().await.unwrap();
    assert!(bad_store.install_in_bottle("1245620").await.is_err());

    // Success path: ClientAction::Uninstall on bottle-installed game routes through bottle,
    // and Linux-only appinfo.vdf game does NOT route Install to Windows bottle.
    let cx_wine = tmp.path().join("fake-crossover-wine");
    std::fs::write(&cx_wine, b"#!/bin/sh\n").unwrap();
    std::fs::write(bottle_prefix.join("cxbottle.conf"), "[Bottle]\n").unwrap();
    std::fs::create_dir_all(native_steam.join("appcache")).unwrap();
    let mut appinfo = Vec::new();
    appinfo.extend_from_slice(&0x0756_4427u32.to_le_bytes());
    appinfo.extend_from_slice(&1u32.to_le_bytes());
    let payload = b"\x00appinfo\0\x00common\0\x01oslist\0linux\0\x08\x08\x08";
    appinfo.extend_from_slice(&777u32.to_le_bytes());
    appinfo.extend_from_slice(&((40 + payload.len()) as u32).to_le_bytes());
    appinfo.extend_from_slice(&[0u8; 40]);
    appinfo.extend_from_slice(payload);
    appinfo.extend_from_slice(&0u32.to_le_bytes());
    std::fs::write(native_steam.join("appcache/appinfo.vdf"), appinfo).unwrap();

    let ok_app = AppSettings {
        mac_steam_bottle: Some(MacSteamBottleConfig {
            kind: MacSteamBottleKind::CrossOver,
            bottle_name: Some("Steam".into()),
            prefix_path: bottle_prefix,
            wine_bin: Some(cx_wine.clone()),
            enabled: true,
        }),
        ..AppSettings::default()
    };
    let ok_store = crate::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(ok_app.clone())),
        native_steam,
        &tmp.path().join("data3"),
        irori_steam_api::Endpoints::default(),
    );
    ok_store.init().await.unwrap();
    ok_store
        .client_action("1245620", ClientAction::Uninstall)
        .await
        .unwrap();
    ok_store
        .client_action("777", ClientAction::Install)
        .await
        .unwrap();

    let opened = ok_store.opener.opened();
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[0].program, cx_wine);
    assert_eq!(
        opened[0]
            .args
            .last()
            .map(|a| a.to_string_lossy().into_owned()),
        Some("steam://uninstall/1245620".into())
    );
    assert_ne!(
        opened[1].program, cx_wine,
        "linux-only must not route to bottle"
    );
}

#[test]
fn parses_reg_query_auto_login_and_skips_non_utf8_unrelated_appinfo_strings() {
    let sample = "\r\nHKEY_CURRENT_USER\\Software\\Valve\\Steam\r\n    AutoLoginUser    REG_SZ    bob_alt\r\n";
    assert_eq!(
        parse_reg_query_auto_login_user(sample).as_deref(),
        Some("bob_alt")
    );
    assert_eq!(
        parse_reg_query_auto_login_user("    autologinuser\treg_sz\talice with spaces\n")
            .as_deref(),
        Some("alice with spaces")
    );
    assert_eq!(
        parse_reg_query_auto_login_user("    AutoLoginUser    REG_SZ    \n"),
        None
    );
    assert_eq!(parse_reg_query_auto_login_user("ERROR: not found\n"), None);

    // Non-UTF-8 string in an unrelated field before common.oslist must not abort v27 parsing.
    let mut vdf = Vec::new();
    vdf.push(0x00);
    vdf.extend_from_slice(b"appinfo\0");
    vdf.push(0x00);
    vdf.extend_from_slice(b"common\0");
    vdf.push(0x01);
    vdf.extend_from_slice(b"name\0");
    vdf.extend_from_slice(b"Caf\xe9\0");
    vdf.push(0x01);
    vdf.extend_from_slice(b"oslist\0");
    vdf.extend_from_slice(b"windows\0");
    vdf.extend_from_slice(&[0x08, 0x08, 0x08]);

    let mut raw = Vec::new();
    raw.extend_from_slice(&0x0756_4427u32.to_le_bytes());
    raw.extend_from_slice(&1u32.to_le_bytes());
    raw.extend_from_slice(&99u32.to_le_bytes());
    raw.extend_from_slice(&((40 + vdf.len()) as u32).to_le_bytes());
    raw.extend_from_slice(&[0u8; 40]);
    raw.extend_from_slice(&vdf);
    raw.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        super::appinfo::parse_appinfo_oslist(&raw, 99).as_deref(),
        Some("windows")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn wait_bottle_idle_drains_cleanly_and_times_out_when_busy() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("IdleBottle");
    create_steam_bottle(&bottle);
    let bin_dir = tmp.path().join("wine/bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let fake_wine = bin_dir.join("wine");
    let fake_server = bin_dir.join("wineserver");
    let wait_log = tmp.path().join("wait.log");
    std::fs::write(&fake_wine, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::write(
        &fake_server,
        format!(
            "#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 0\n",
            wait_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&fake_server, std::fs::Permissions::from_mode(0o755)).unwrap();

    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: bottle.clone(),
        wine_bin: Some(fake_wine.clone()),
        enabled: true,
    };
    let app = AppSettings::default();
    assert!(
        wait_bottle_idle(&cfg, &app, Duration::from_secs(5))
            .await
            .unwrap()
    );
    assert_eq!(std::fs::read_to_string(&wait_log).unwrap().trim(), "-w");

    // A hung wineserver must error promptly within the timeout.
    std::fs::write(&fake_server, "#!/bin/sh\nexec sleep 30\n").unwrap();
    std::fs::set_permissions(&fake_server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let err = wait_bottle_idle(&cfg, &app, Duration::from_millis(200))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("did not go idle"), "{err:#}");
}

#[cfg(unix)]
#[tokio::test]
async fn sync_bottle_auto_login_live_writes_on_mismatch_and_skips_when_current() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("LiveRegBottle");
    create_steam_bottle(&bottle);
    let bin_dir = tmp.path().join("wine/bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let state_file = tmp.path().join("live_autologin.txt");
    let add_log = tmp.path().join("reg_add.log");
    let fake_wine = bin_dir.join("wine");
    std::fs::write(
        &fake_wine,
        format!(
            r#"#!/bin/sh
STATE="{state}"
ADD_LOG="{log}"
if [ "$1" = "reg" ] && [ "$2" = "query" ]; then
  if [ -f "$STATE" ]; then
    VAL=$(cat "$STATE")
    printf 'HKEY_CURRENT_USER\Software\Valve\Steam\n    AutoLoginUser    REG_SZ    %s\n' "$VAL"
    exit 0
  fi
  exit 1
fi
if [ "$1" = "reg" ] && [ "$2" = "add" ]; then
  echo "$*" >> "$ADD_LOG"
  while [ "$#" -gt 0 ]; do
    if [ "$1" = "/d" ]; then
      printf '%s' "$2" > "$STATE"
      exit 0
    fi
    shift
  done
  exit 1
fi
exit 1
"#,
            state = state_file.display(),
            log = add_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();

    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: bottle,
        wine_bin: Some(fake_wine),
        enabled: true,
    };
    let app = AppSettings::default();

    // Absent live value -> runs `reg add`, verifies, returns Ok(true).
    assert!(
        sync_bottle_auto_login_live(&cfg, &app, "bob_alt")
            .await
            .unwrap()
    );
    assert_eq!(std::fs::read_to_string(&state_file).unwrap(), "bob_alt");
    assert_eq!(
        std::fs::read_to_string(&add_log).unwrap().lines().count(),
        1
    );

    // Already matching live value -> no `reg add`, returns Ok(false).
    assert!(
        !sync_bottle_auto_login_live(&cfg, &app, "bob_alt")
            .await
            .unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(&add_log).unwrap().lines().count(),
        1
    );
}

#[cfg(unix)]
#[tokio::test]
async fn prepare_bottle_account_for_launch_drains_server_and_syncs_disk_and_live_registry() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().unwrap();
    let bottle = tmp.path().join("EndToEndBottle");
    let steam_dir = create_steam_bottle(&bottle);
    std::fs::write(
        bottle.join("user.reg"),
        "WINE REGISTRY Version 2\n\n[Software\\\\Valve\\\\Steam] 1\n\"AutoLoginUser\"=\"alice_main\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(steam_dir.join("config")).unwrap();
    std::fs::write(
        steam_dir.join("config/loginusers.vdf"),
        r#""users"
{
	"76561198000000001"
	{
		"AccountName"		"alice_main"
		"PersonaName"		"Alice"
		"RememberPassword"		"1"
		"AllowAutoLogin"		"1"
		"AutoLogin"		"1"
		"MostRecent"		"1"
		"Timestamp"		"1700000000"
	}
	"76561198000000002"
	{
		"AccountName"		"bob_alt"
		"PersonaName"		"Bob"
		"RememberPassword"		"1"
		"AllowAutoLogin"		"1"
		"AutoLogin"		"0"
		"MostRecent"		"0"
		"Timestamp"		"1690000000"
	}
}
"#,
    )
    .unwrap();

    let bin_dir = tmp.path().join("wine/bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let state_file = tmp.path().join("live_state.txt");
    let server_log = tmp.path().join("server.log");
    std::fs::write(&state_file, "alice_main").unwrap();
    let fake_wine = bin_dir.join("wine");
    let fake_server = bin_dir.join("wineserver");
    std::fs::write(
        &fake_server,
        format!(
            "#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 0\n",
            server_log.display()
        ),
    )
    .unwrap();
    std::fs::write(
        &fake_wine,
        format!(
            r#"#!/bin/sh
STATE="{state}"
if [ "$1" = "reg" ] && [ "$2" = "query" ]; then
  VAL=$(cat "$STATE")
  printf 'HKEY_CURRENT_USER\Software\Valve\Steam\n    AutoLoginUser    REG_SZ    %s\n' "$VAL"
  exit 0
fi
if [ "$1" = "reg" ] && [ "$2" = "add" ]; then
  while [ "$#" -gt 0 ]; do
    if [ "$1" = "/d" ]; then
      printf '%s' "$2" > "$STATE"
      exit 0
    fi
    shift
  done
fi
exit 1
"#,
            state = state_file.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&fake_server, std::fs::Permissions::from_mode(0o755)).unwrap();

    let cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".into()),
        prefix_path: bottle.clone(),
        wine_bin: Some(fake_wine),
        enabled: true,
    };
    let app = AppSettings::default();

    let switched = prepare_bottle_account_for_launch(&cfg, &app, "76561198000000002", false)
        .await
        .unwrap();
    assert!(switched);
    assert_eq!(std::fs::read_to_string(&server_log).unwrap().trim(), "-w");
    let reg_disk = std::fs::read_to_string(bottle.join("user.reg")).unwrap();
    assert_eq!(read_auto_login_user(&reg_disk).as_deref(), Some("bob_alt"));
    assert_eq!(std::fs::read_to_string(&state_file).unwrap(), "bob_alt");
}

#[test]
fn lists_compatible_mac_bottle_runtimes_in_rank_order_and_infers_names() {
    use super::ops::pick_mac_bottle_runtimes;

    let found = vec![
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine".into(),
                name: "CrossOver".into(),
                kind: WineKind::Crossover,
                ..Default::default()
            },
            source: WineSource::System,
        },
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/tools/gptk/bin/wine64".into(),
                name: "GPTK-3".into(),
                kind: WineKind::Toolkit,
                ..Default::default()
            },
            source: WineSource::Irori,
        },
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/tools/Wine-Crossover-23.7.1/bin/wine64".into(),
                name: "Wine-Crossover-23.7.1".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            source: WineSource::Irori,
        },
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/opt/homebrew/bin/wine64".into(),
                name: "System Wine 10.0".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            source: WineSource::System,
        },
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/tools/wine/Wine-Staging-macOS-11.21/bin/wine".into(),
                name: "Wine-Staging-macOS-11.21".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            source: WineSource::Irori,
        },
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/tools/wine/WS12WineSikarugir11.0_1/bin/wine".into(),
                name: "WS12WineSikarugir11.0_1".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            source: WineSource::Irori,
        },
        // Duplicate bin path should be deduplicated.
        DiscoveredWine {
            installation: WineInstallation {
                bin: "/tools/wine/WS12WineSikarugir11.0_1/bin/wine".into(),
                name: "WS12WineSikarugir11.0_1 dup".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            source: WineSource::System,
        },
    ];

    let listed = pick_mac_bottle_runtimes(&found);
    let names: Vec<&str> = listed.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "WS12WineSikarugir11.0_1",
            "Wine-Staging-macOS-11.21",
            "System Wine 10.0"
        ]
    );

    assert_eq!(
        runtime_display_name(Path::new("/tools/wine/WS12WineSikarugir11.0_1/bin/wine")).as_deref(),
        Some("WS12WineSikarugir11.0_1")
    );
    assert_eq!(
        runtime_display_name(Path::new(
            "/tools/wine/WS12WineCX24.0.7_7/wswine.bundle/bin/wine"
        ))
        .as_deref(),
        Some("WS12WineCX24.0.7_7")
    );
    assert_eq!(
        runtime_display_name(Path::new(
            "/Applications/Wine Staging.app/Contents/Resources/wine/bin/wine"
        ))
        .as_deref(),
        Some("Wine Staging")
    );
    assert_eq!(
        runtime_display_name(Path::new("/opt/homebrew/bin/wine64")),
        None
    );
}

#[test]
fn resolves_and_detects_multiple_managed_steam_prefixes_with_persisted_runtimes() {
    let tmp = tempfile::tempdir().unwrap();
    let prefixes = tmp.path().join("Prefixes");
    std::fs::create_dir_all(&prefixes).unwrap();

    let sikarugir = WineInstallation {
        bin: "/tools/wine/WS12WineSikarugir11.0_1/bin/wine".into(),
        name: "WS12WineSikarugir11.0_1".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    let staging = WineInstallation {
        bin: "/tools/wine/Wine-Staging-macOS-11.21/bin/wine".into(),
        name: "Wine-Staging-macOS-11.21".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };

    // First auto-named managed bottle uses `<prefixes>/Steam`.
    let (name1, path1) = resolve_managed_prefix(&prefixes, None, &sikarugir);
    assert_eq!(name1, "Steam");
    assert_eq!(path1, prefixes.join("Steam"));
    create_steam_bottle(&path1);
    super::detect::write_managed_meta(&path1, Path::new(&sikarugir.bin)).unwrap();

    // Second auto-named bottle derives `Steam-<runtime>` so both coexist.
    let (name2, path2) = resolve_managed_prefix(&prefixes, None, &staging);
    assert_eq!(name2, "Steam-Wine-Staging-macOS-11.21");
    assert_eq!(path2, prefixes.join("Steam-Wine-Staging-macOS-11.21"));
    create_steam_bottle(&path2);
    super::detect::write_managed_meta(&path2, Path::new(&staging.bin)).unwrap();

    // Calling again with the same runtime appends `-2`.
    let (name3, path3) = resolve_managed_prefix(&prefixes, None, &staging);
    assert_eq!(name3, "Steam-Wine-Staging-macOS-11.21-2");
    assert_eq!(path3, prefixes.join("Steam-Wine-Staging-macOS-11.21-2"));

    // Explicit custom name is sanitized and detected via `.irori-steam-bottle.json`.
    let (custom_name, custom_path) =
        resolve_managed_prefix(&prefixes, Some("My Test/Lab"), &sikarugir);
    assert!(!custom_name.contains('/'));
    create_steam_bottle(&custom_path);
    super::detect::write_managed_meta(&custom_path, Path::new(&sikarugir.bin)).unwrap();

    // Unrelated game prefix without Steam or marker is ignored.
    std::fs::create_dir_all(prefixes.join("EldenRing/drive_c")).unwrap();

    let roots = BottleScanRoots {
        crossover_bottles_dir: tmp.path().join("CrossOver"),
        whisky_bottles_dirs: Vec::new(),
        managed_prefix: prefixes.join("Steam"),
        crossover_wine: None,
        whisky_wine: None,
        managed_wine: Some(PathBuf::from("/fallback/bin/wine")),
    };
    let detected = detect_bottles_in(&roots);
    assert_eq!(detected.len(), 3);
    assert!(
        detected
            .iter()
            .all(|b| b.kind == MacSteamBottleKind::Managed)
    );
    let by_name: std::collections::HashMap<&str, Option<&Path>> = detected
        .iter()
        .map(|b| (b.name.as_str(), b.wine_bin.as_deref()))
        .collect();
    assert_eq!(by_name["Steam"], Some(Path::new(&sikarugir.bin)));
    assert_eq!(
        by_name["Steam-Wine-Staging-macOS-11.21"],
        Some(Path::new(&staging.bin))
    );
    assert_eq!(
        by_name[custom_name.as_str()],
        Some(Path::new(&sikarugir.bin))
    );
}

#[test]
fn whisky_bottle_dirs_cover_fork_and_installed_bundle_identifier() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let info = home.join("Applications/Whisky.app/Contents/Info.plist");
    std::fs::create_dir_all(info.parent().unwrap()).unwrap();
    let mut dict = plist::Dictionary::new();
    dict.insert(
        "CFBundleIdentifier".into(),
        plist::Value::String("com.example.Whisky".into()),
    );
    plist::Value::Dictionary(dict).to_file_xml(&info).unwrap();

    let dirs = super::detect::whisky_bottles_dirs(home);
    assert!(dirs.contains(&home.join("Library/Containers/com.isaacmarovitz.Whisky/Bottles")));
    assert!(dirs.contains(&home.join("Library/Application Support/com.franke.Whisky/Bottles")));
    assert!(dirs.contains(&home.join("Library/Containers/com.franke.Whisky/Bottles")));
    assert!(dirs.contains(&home.join("Library/Containers/com.example.Whisky/Bottles")));
}
