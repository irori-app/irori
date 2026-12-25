use super::proto::*;
use super::*;
use crate::bbolt::tests::{Builder, inline_bucket_value, page_bucket_value};

/// Anonymized real TapTap `247283` (`无限暖暖`) protobuf fixture.
pub(crate) fn sample_247283_proto() -> Vec<u8> {
    GameEntry {
        app_id: 247283,
        record: Some(GameRecord {
            package_id: 28697,
            version: "3.0.1-3018".into(),
            title: "无限暖暖".into(),
            install_disk: "C".into(),
            install_folder_name: "247283".into(),
            install_status: 1,
            launch: Some(LaunchEntry {
                entry: "InfinityNikki Launcher/launcher.exe".into(),
                args: String::new(),
            }),
            launch_options: vec![LaunchEntry {
                entry: "InfinityNikki Launcher/launcher.exe".into(),
                args: String::new(),
            }],
            launch_options_loaded: 1,
        }),
    }
    .encode_to_vec()
}

/// Builds a synthetic `taptap.db` with the `247283` protobuf record and
/// optional `web/default -> appInfo` JSON.
pub(crate) fn sample_taptap_db(app_info_json: Option<&[u8]>) -> Vec<u8> {
    let mut b = Builder::new(4096);
    let nikki = sample_247283_proto();
    let not_installed = GameEntry {
        app_id: 999999,
        record: Some(GameRecord {
            title: "Not Installed".into(),
            install_disk: "C".into(),
            install_folder_name: "999999".into(),
            install_status: 0,
            ..Default::default()
        }),
    }
    .encode_to_vec();
    let game_leaf = b.add_leaf_page(&[(0, b"247283", &nikki), (0, b"999999", &not_installed)]);

    let mut root_entries: Vec<(u32, &[u8], Vec<u8>)> =
        vec![(1, b"game", page_bucket_value(game_leaf))];
    if let Some(json) = app_info_json {
        let default_inline = inline_bucket_value(&[(0, b"appInfo", json)]);
        let web_inline = inline_bucket_value(&[(1, b"default", &default_inline)]);
        root_entries.push((1, b"web", web_inline));
    }
    let root_refs: Vec<(u32, &[u8], &[u8])> = root_entries
        .iter()
        .map(|(f, k, v)| (*f, *k, v.as_slice()))
        .collect();
    let root = b.add_leaf_page(&root_refs);
    b.write_meta(0, root, 4);
    b.build()
}

#[test]
fn parses_real_247283_protobuf_and_app_info_json() {
    let app_info = r#"{
        "247283": {
            "title": "无限暖暖",
            "cover": "https://img-tc.tapimg.com/market/images/cover.jpg",
            "banner": { "url": "https://img-tc.tapimg.com/market/images/banner.jpg" },
            "icon": "https://img-tc.tapimg.com/market/images/icon.png",
            "running_state": {
                "managed_install_dir": "",
                "launch": {
                    "entry": "InfinityNikki Launcher/launcher.exe",
                    "args": "--from-taptap"
                }
            }
        }
    }"#;
    let report = parse_taptap_db(&sample_taptap_db(Some(app_info.as_bytes()))).expect("parse");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(report.games.len(), 1);

    let nikki = &report.games[0];
    assert_eq!(nikki.app_name(), "taptap:247283");
    assert_eq!(nikki.title, "无限暖暖");
    assert_eq!(
        nikki.install_dir,
        PathBuf::from(r"C:\TapTap\PC Games\247283")
    );
    assert_eq!(
        nikki.executable.as_deref(),
        Some("InfinityNikki Launcher/launcher.exe")
    );
    assert_eq!(
        nikki.launch,
        LaunchSpec::GameExe {
            executable: "InfinityNikki Launcher/launcher.exe".into(),
            args: vec!["--from-taptap".into()],
        }
    );

    assert_eq!(report.owned.len(), 1);
    assert_eq!(
        report.owned[0].art.cover.as_deref(),
        Some("https://img-tc.tapimg.com/market/images/cover.jpg")
    );
    assert_eq!(
        report.owned[0].art.background.as_deref(),
        Some("https://img-tc.tapimg.com/market/images/banner.jpg")
    );
    assert_eq!(
        report.owned[0].art.icon.as_deref(),
        Some("https://img-tc.tapimg.com/market/images/icon.png")
    );
}

#[test]
fn honors_managed_install_dir_and_handles_corrupt_entries_and_malformed_appinfo() {
    let mut b = Builder::new(4096);
    let nikki = sample_247283_proto();
    let d_drive = GameEntry {
        app_id: 777001,
        record: Some(GameRecord {
            title: "Drive D Game".into(),
            install_disk: "d:".into(),
            install_folder_name: "777001".into(),
            install_status: 1,
            launch_options: vec![LaunchEntry {
                entry: "bin/game.exe".into(),
                args: "-windowed \"--mode fast\"".into(),
            }],
            ..Default::default()
        }),
    }
    .encode_to_vec();
    let game_leaf = b.add_leaf_page(&[
        (0, b"247283", &nikki),
        (0, b"777001", &d_drive),
        (0, b"broken", &[0xFF, 0xFF, 0xFF]),
    ]);
    let app_info = br#"{
        "247283": {
            "running_state": { "managed_install_dir": "D:\\CustomGames\\InfinityNikki" }
        }
    }"#;
    let default_inline = inline_bucket_value(&[(0, b"appInfo", app_info)]);
    let web_inline = inline_bucket_value(&[(1, b"default", &default_inline)]);
    let root = b.add_leaf_page(&[
        (1, b"game", &page_bucket_value(game_leaf)),
        (1, b"web", &web_inline),
    ]);
    b.write_meta(0, root, 2);

    let report = parse_taptap_db(&b.build()).expect("parse with bad entry");
    assert_eq!(report.games.len(), 2);
    assert_eq!(
        report.games[0].install_dir,
        PathBuf::from(r"D:\CustomGames\InfinityNikki")
    );
    assert_eq!(
        report.games[1].install_dir,
        PathBuf::from(r"D:\TapTap\PC Games\777001")
    );
    assert_eq!(
        report.games[1].launch,
        LaunchSpec::GameExe {
            executable: "bin/game.exe".into(),
            args: vec!["-windowed".into(), "--mode fast".into()],
        }
    );
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("broken"));

    // Malformed appInfo JSON never fails the scan.
    let malformed = parse_taptap_db(&sample_taptap_db(Some(b"{not valid json"))).expect("parse");
    assert_eq!(malformed.games.len(), 1);
    assert!(malformed.owned.is_empty());
}

#[test]
fn scans_prefix_with_db_missing_folder_warning_and_directory_fallback() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prefix = tmp.path();
    let drive = drive_c(prefix);

    let db_path = drive.join("users/steamuser").join(USER_DB);
    std::fs::create_dir_all(db_path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&db_path, sample_taptap_db(None)).expect("write db");

    // 247283 folder is missing -> retain_present warns and drops it.
    // Fallback game folder exists with a launcher exe -> discovered.
    let fallback_exe = drive.join("TapTap/PC Games/555111/GameLauncher/launcher.exe");
    std::fs::create_dir_all(fallback_exe.parent().expect("parent")).expect("mkdir");
    std::fs::write(&fallback_exe, b"MZ").expect("write exe");
    // Uninstaller exe is ignored in favor of launcher.exe.
    std::fs::write(drive.join("TapTap/PC Games/555111/unins000.exe"), b"MZ").expect("write unins");
    // Empty folder is ignored.
    std::fs::create_dir_all(drive.join("TapTap/PC Games/EmptyLeftover")).expect("mkdir");

    let report = scan_prefix(prefix);
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert!(report.warnings[0].contains("无限暖暖"));
    assert_eq!(report.games.len(), 1);
    assert_eq!(report.games[0].app_name(), "taptap:555111");
    assert_eq!(
        report.games[0].executable.as_deref(),
        Some("GameLauncher/launcher.exe")
    );
    assert_eq!(
        report.games[0].launch,
        LaunchSpec::GameExe {
            executable: "GameLauncher/launcher.exe".into(),
            args: Vec::new(),
        }
    );
}

#[cfg(unix)]
#[test]
fn scans_secondary_drive_games_referenced_by_taptap_registry() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prefix = tmp.path().join("pfx");
    std::fs::create_dir_all(drive_c(&prefix)).expect("mkdir");
    let ssd = tmp.path().join("ssd");
    let game_exe = ssd.join("TapTap/PC Games/888001/Play.exe");
    std::fs::create_dir_all(game_exe.parent().expect("parent")).expect("mkdir");
    std::fs::write(&game_exe, b"MZ").expect("write");
    std::fs::create_dir_all(prefix.join("dosdevices")).expect("mkdir");
    std::os::unix::fs::symlink(&ssd, prefix.join("dosdevices/d:")).expect("symlink");

    let sys_reg =
        "WINE REGISTRY Version 2\n[Software\\\\TapTap] 1\n\"InstallPath\"=\"D:\\\\TapTap\"\n";
    std::fs::write(prefix.join(registry::SYSTEM_REG), sys_reg).expect("write reg");

    let report = scan_prefix(&prefix);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(report.games.len(), 1);
    assert_eq!(report.games[0].app_name(), "taptap:888001");
    assert_eq!(
        report.games[0].install_dir,
        PathBuf::from(r"D:\TapTap\PC Games\888001")
    );
    assert_eq!(report.games[0].executable.as_deref(), Some("Play.exe"));
}

#[test]
fn parses_taptap_protocol_command_and_unquoted_display_icon_with_spaces() {
    let user_reg = Registry::parse(
        "WINE REGISTRY Version 2\n\
         [Software\\\\Classes\\\\taptap\\\\shell\\\\open\\\\command] 1\n\
         @=\"\\\"C:\\\\Program Files\\\\TapTap\\\\TapTap.exe\\\" \\\"--\\\" \\\"%1\\\"\"\n",
    );
    assert_eq!(
        exe_from_user_reg(&user_reg).as_deref(),
        Some(r"C:\Program Files\TapTap\TapTap.exe")
    );
    assert_eq!(
        extract_command_exe(r"C:\Program Files\TapTap\TapTap.exe,0").as_deref(),
        Some(r"C:\Program Files\TapTap\TapTap.exe")
    );
    assert_eq!(
        extract_command_exe(r"C:\Program Files\TapTap\TapTap.exe -- %1").as_deref(),
        Some(r"C:\Program Files\TapTap\TapTap.exe")
    );
}

#[test]
fn rejects_invalid_managed_install_dir_and_falls_back_to_default() {
    for bad in [
        r"games\247283",
        r"C:\TapTap\PC Games\..\..\etc",
        "relative/path",
    ] {
        let json = format!(
            r#"{{"247283": {{"running_state": {{"managed_install_dir": {}}}}}}}"#,
            serde_json::to_string(bad).expect("json")
        );
        let report = parse_taptap_db(&sample_taptap_db(Some(json.as_bytes()))).expect("parse");
        assert_eq!(report.games.len(), 1);
        assert_eq!(
            report.games[0].install_dir,
            PathBuf::from(r"C:\TapTap\PC Games\247283"),
            "invalid managed_install_dir {bad:?} must fall back"
        );
    }
}

#[test]
fn rejects_oversized_taptap_db_without_allocating() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("taptap.db");
    std::fs::write(&path, vec![0u8; 64]).expect("write");
    let err = read_taptap_db(&path, 32).expect_err("oversized db must fail");
    assert!(format!("{err:#}").contains("safety limit"), "{err:#}");
    assert_eq!(read_taptap_db(&path, 64).expect("within limit").len(), 64);
}
