//! Offline cross-platform unit tests for macOS Windows Steam bottle detection,
//! Windows-to-POSIX path translation, `libraryfolders.vdf` parsing, `user.reg`
//! account switching, scoped process matching, and command generation.

use std::path::{Path, PathBuf};

use irori_core::{
    AppSettings, MacSteamBottleConfig, MacSteamBottleKind, WineInstallation, WineKind,
};
use irori_runtime::discovery::{DiscoveredWine, WineSource};

use super::ops::pick_best_mac_runtime;
use super::*;

fn create_steam_bottle(root: &Path) -> PathBuf {
    let steam_dir = root.join("drive_c/Program Files (x86)/Steam");
    std::fs::create_dir_all(steam_dir.join("steamapps/common")).unwrap();
    std::fs::create_dir_all(steam_dir.join("config")).unwrap();
    std::fs::write(steam_dir.join("steam.exe"), b"MZ").unwrap();
    std::fs::create_dir_all(root.join("dosdevices")).unwrap();
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink("../drive_c", root.join("dosdevices/c:"));
        let _ = std::os::unix::fs::symlink("/", root.join("dosdevices/z:"));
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

    // Custom D: drive pointing at an external SSD folder.
    let ext_drive = tmp.path().join("ExternalSSD");
    let ext_lib = ext_drive.join("Games/SteamLibrary");
    std::fs::create_dir_all(ext_lib.join("steamapps")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&ext_drive, bottle.join("dosdevices/d:")).unwrap();

    // Standard C:\ path and case-insensitive segment resolution.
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

    // Z:\ maps to POSIX root.
    let z_path = format!("Z:{}", ext_lib.to_string_lossy().replace('/', "\\"));
    assert_eq!(windows_to_posix(&bottle, &z_path), Some(ext_lib.clone()));

    // Custom D:\ drive on Unix where symlinks are supported.
    #[cfg(unix)]
    assert_eq!(
        windows_to_posix(&bottle, r"D:\games\steamlibrary"),
        Some(ext_lib.clone())
    );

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

    // Second library mapped via Z:\ and a malicious traversal entry that must be skipped.
    let second = tmp.path().join("SecondLib");
    write_manifest(&second, "1086940", "Baldur's Gate 3", "Baldurs Gate 3");
    let second_win = format!("Z:{}", second.to_string_lossy().replace('/', r"\\"));

    let vdf = format!(
        r#""libraryfolders"
{{
	"0"
	{{
		"path"		"C:\\Program Files (x86)\\Steam"
	}}
	"1"
	{{
		"path"		"{second_win}"
	}}
	"2"
	{{
		"path"		"C:\\Steam\\..\\..\\evil"
	}}
}}"#
    );
    std::fs::write(steam_dir.join("steamapps/libraryfolders.vdf"), vdf).unwrap();

    let libs = bottle_libraries(&bottle);
    assert_eq!(libs.len(), 2);

    let apps = crate::scan::installed_apps_in_bottle(&bottle);
    assert_eq!(apps.len(), 2);
    assert!(apps.iter().all(|a| a.in_bottle && a.windows_build));
    assert_eq!(apps[0].app_id, "1086940");
    assert_eq!(apps[1].app_id, "1245620");
}

#[test]
fn detects_crossover_whisky_and_managed_bottles_and_skips_incomplete() {
    let tmp = tempfile::tempdir().unwrap();
    let crossover_root = tmp.path().join("CrossOver/Bottles");
    let whisky_root = tmp.path().join("Whisky/Bottles");
    let managed_prefix = tmp.path().join("Prefixes/Steam");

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
    assert_eq!(&args[3..], ["-applaunch", "1245620", "-novid"]);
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

    // Runtime selection prefers Irori GPTK/Wine for Managed and CrossOver for CrossOver.
    let discovered = vec![
        DiscoveredWine {
            installation: cx_runtime.clone(),
            source: WineSource::System,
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
        "GPTK-3"
    );
    assert_eq!(
        pick_best_mac_runtime(&discovered, Some(MacSteamBottleKind::CrossOver))
            .unwrap()
            .name,
        "CrossOver"
    );
}

#[tokio::test]
async fn steam_store_merges_bottle_games_without_duplicating_native_and_routes_launches() {
    use std::sync::Arc;

    use irori_core::{
        ClientAction, EventBus, InstallPlatform, LaunchRequest, OpContext, Store as _,
    };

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
    let settings: irori_core::SettingsFn = Arc::new(move || Arc::new(app.clone()));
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
