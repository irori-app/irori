// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit tests for `autologin.rs`: helper staging (including macOS
//! `Contents/Resources/`), login request JSON serialization, and World of
//! Warcraft multi-license selection.

use super::*;

const SAMPLE_TOKEN: &str = "US-fedcba9876543210fedcba9876543210-42";

#[test]
fn stages_helper_from_override_beside_exe_and_libexec() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_dir = dir.path().join("data");

    // 1. Missing everywhere returns actionable error.
    let missing_exe = dir.path().join("bin/irori");
    let err = stage_helper_from(&data_dir, None, None, Some(&missing_exe))
        .expect_err("missing helper must fail");
    assert!(err.to_string().contains(GAMELOGIN_HELPER));

    // 2. Discovered from ../libexec/irori/irori-bnet-gamelogin.exe.
    let libexec = dir.path().join("libexec/irori");
    fs::create_dir_all(&libexec).expect("mkdir libexec");
    fs::write(libexec.join(GAMELOGIN_HELPER), b"MZ-libexec-v1").expect("write libexec");
    let staged =
        stage_helper_from(&data_dir, None, None, Some(&missing_exe)).expect("stage from libexec");
    assert_eq!(staged, launch_dir(&data_dir).join(GAMELOGIN_HELPER));
    assert_eq!(fs::read(&staged).expect("read staged"), b"MZ-libexec-v1");

    // 3. Discovered beside current_exe takes precedence over libexec and updates atomically.
    let bin_dir = dir.path().join("bin");
    fs::create_dir_all(&bin_dir).expect("mkdir bin");
    fs::write(bin_dir.join(GAMELOGIN_HELPER), b"MZ-beside-v2").expect("write beside");
    let updated =
        stage_helper_from(&data_dir, None, None, Some(&missing_exe)).expect("stage from beside");
    assert_eq!(fs::read(&updated).expect("read updated"), b"MZ-beside-v2");

    // 4. Explicit override takes highest precedence.
    let custom = dir.path().join("custom-helper.exe");
    fs::write(&custom, b"MZ-custom-v3").expect("write custom");
    let custom_staged = stage_helper_from(&data_dir, Some(&custom), None, Some(&missing_exe))
        .expect("stage from override");
    assert_eq!(
        fs::read(&custom_staged).expect("read custom"),
        b"MZ-custom-v3"
    );
}

#[test]
fn writes_private_complete_login_request_and_redacts_debug() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_dir = dir.path().join("data");
    let token = GameToken::parse(SAMPLE_TOKEN).expect("valid token");
    let req = AutoLoginRequest {
        program: "WTCG".into(),
        region: "US".into(),
        game_account: String::new(),
        locale: "enUS".into(),
        token,
        exe: PathBuf::from("/games/Hearthstone/Hearthstone.exe"),
        args: vec!["-uid".into(), "hs_beta".into()],
        uses_wine: true,
    };
    assert!(!format!("{req:?}").contains(SAMPLE_TOKEN));

    // Calling twice verifies stale files are cleanly replaced.
    let first = write_login_request(&data_dir, "hsb", &req).expect("first write");
    let path = write_login_request(&data_dir, "hsb", &req).expect("second write");
    assert_eq!(first, path);
    assert_eq!(
        path.file_name().and_then(|n| n.to_str()),
        Some("login-hsb.json")
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "login JSON must be 0600");
    }

    let parsed: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("read json")).expect("parse json");
    assert_eq!(parsed["key"], "WTCG");
    assert_eq!(parsed["values"]["REGION"], "US");
    assert_eq!(parsed["values"]["GAME_ACCOUNT"], "");
    assert_eq!(parsed["values"]["LOCALE"], "enUS");
    assert_eq!(parsed["values"]["LOCALE_AUDIO"], "enUS");
    assert_eq!(parsed["values"]["LAUNCH_64BIT"], "false");
    assert_eq!(parsed["values"]["CONNECTION_STRING"], "");
    assert!(
        parsed["values"]["ACCOUNT_TS"]
            .as_str()
            .is_some_and(|ts| ts.parse::<u64>().is_ok())
    );
    assert_eq!(parsed["secrets"]["WEB_TOKEN"], SAMPLE_TOKEN);
    assert_eq!(
        parsed["shared"]["BNA"]["CONNECTION_STRING_US"],
        "us.actual.battle.net"
    );
    assert_eq!(
        parsed["shared"]["BNA"]["CONNECTION_STRING_EU"],
        "eu.actual.battle.net"
    );
    assert_eq!(
        parsed["shared"]["BNA"]["CONNECTION_STRING_KR"],
        "kr.actual.battle.net"
    );
    assert_eq!(parsed["exe"], r"Z:\games\Hearthstone\Hearthstone.exe");
    assert_eq!(parsed["args"], serde_json::json!(["-uid", "hs_beta"]));
}

#[test]
fn format_windows_path_maps_posix_and_windows_paths_cleanly_for_wine() {
    assert_eq!(
        format_windows_path(Path::new("/games/Hearthstone/Hearthstone.exe"), true),
        r"Z:\games\Hearthstone\Hearthstone.exe"
    );
    assert_eq!(
        format_windows_path(Path::new(r"C:\Users\runner\login-hsb.json"), true),
        r"Z:\Users\runner\login-hsb.json"
    );
    assert_eq!(
        format_windows_path(Path::new(r"\\?\D:\Games\Hearthstone.exe"), true),
        r"Z:\Games\Hearthstone.exe"
    );
}

#[test]
fn stages_helper_from_macos_app_resources() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_dir = dir.path().join("data");
    let app_contents = dir.path().join("Irori.app/Contents");
    let macos_exe = app_contents.join("MacOS/irori");
    let resources_dir = app_contents.join("Resources");
    fs::create_dir_all(&resources_dir).expect("mkdir Resources");
    fs::write(resources_dir.join(GAMELOGIN_HELPER), b"MZ-macos-resources")
        .expect("write Resources helper");

    let staged = stage_helper_from(&data_dir, None, None, Some(&macos_exe))
        .expect("stage from Contents/Resources");
    assert_eq!(staged, launch_dir(&data_dir).join(GAMELOGIN_HELPER));
    assert_eq!(
        fs::read(&staged).expect("read staged"),
        b"MZ-macos-resources"
    );

    // ../libexec/irori takes precedence over ../Resources if both exist.
    let libexec = app_contents.join("libexec/irori");
    fs::create_dir_all(&libexec).expect("mkdir libexec");
    fs::write(libexec.join(GAMELOGIN_HELPER), b"MZ-libexec-higher").expect("write libexec helper");
    let updated = stage_helper_from(&data_dir, None, None, Some(&macos_exe))
        .expect("stage from libexec over Resources");
    assert_eq!(
        fs::read(&updated).expect("read updated"),
        b"MZ-libexec-higher"
    );
}

fn sample_game_account(
    program_code: Option<&str>,
    product_code: Option<&str>,
    account_name: Option<&str>,
    status: Option<&str>,
    region: Option<&str>,
) -> GameAccount {
    GameAccount {
        program_code: program_code.map(str::to_owned),
        product_code: product_code.map(str::to_owned),
        account_name: account_name.map(str::to_owned),
        status: status.map(str::to_owned),
        region: region.map(str::to_owned),
        ..Default::default()
    }
}

#[test]
fn wow_licenses_sort_dedup_format_and_resolve_game_account() {
    for code in [
        "wow",
        "wow_classic",
        "wow_classic_era",
        "wow_anniversary",
        "wowt",
    ] {
        assert!(is_wow_product(code), "{code} must be a WoW product");
    }
    assert!(!is_wow_product("hsb"));
    assert!(!is_wow_product("fenris"));
    assert!(!is_wow_product(""));

    // 0 licenses
    let empty = AccountLibrary::default();
    assert!(wow_launch_options(&empty, "wow").is_empty());
    assert_eq!(resolve_game_account("wow", None, Some(&empty)), "");

    // 1 license -> launch_options empty, resolves automatically
    let one = AccountLibrary {
        game_accounts: vec![
            sample_game_account(
                Some("Fen"),
                Some("fenris"),
                Some("D4"),
                Some("ACTIVE"),
                Some("US"),
            ),
            sample_game_account(
                Some("WoW"),
                Some("wow"),
                Some("WoW1"),
                Some("ACTIVE"),
                Some("US"),
            ),
            sample_game_account(
                Some("WoW"),
                Some("wow"),
                Some("  "),
                Some("ACTIVE"),
                Some("US"),
            ),
        ],
        ..Default::default()
    };
    assert!(wow_launch_options(&one, "wow").is_empty());
    assert_eq!(resolve_game_account("wow", None, Some(&one)), "WoW1");
    assert_eq!(
        resolve_game_account("wow_classic", None, Some(&one)),
        "WoW1"
    );
    assert_eq!(resolve_game_account("fenris", None, Some(&one)), "");

    // 2+ licenses -> active sorted first, case-insensitive dedup, readable labels
    let multi = AccountLibrary {
        game_accounts: vec![
            sample_game_account(
                Some("WoW"),
                Some("wow"),
                Some("WoW1"),
                Some("INACTIVE"),
                Some("US"),
            ),
            sample_game_account(
                Some("WoW"),
                Some("wow"),
                Some("WoW2"),
                Some("ACTIVE"),
                Some("EU"),
            ),
            sample_game_account(
                Some("WoW"),
                Some("wow"),
                Some("wow2"),
                Some("INACTIVE"),
                Some("EU"),
            ),
            sample_game_account(Some("WoW"), None, Some("WoW3"), None, None),
        ],
        ..Default::default()
    };
    let opts = wow_launch_options(&multi, "wow");
    assert_eq!(
        opts,
        vec![
            LaunchOption::Basic {
                name: "WoW2 (Active, EU)".into(),
                parameters: "irori-bnet-account:WoW2".into(),
            },
            LaunchOption::Basic {
                name: "WoW1 (Inactive, US)".into(),
                parameters: "irori-bnet-account:WoW1".into(),
            },
            LaunchOption::Basic {
                name: "WoW3".into(),
                parameters: "irori-bnet-account:WoW3".into(),
            },
        ]
    );
    assert!(wow_launch_options(&multi, "hsb").is_empty());
    assert_eq!(resolve_game_account("wow", None, Some(&multi)), "WoW2");
    assert_eq!(
        resolve_game_account("wow", Some("WoW1"), Some(&multi)),
        "WoW1"
    );
    assert_eq!(
        extract_game_account_option(opts.get(1)).as_deref(),
        Some("WoW1")
    );
    assert_eq!(
        extract_game_account_option(Some(&LaunchOption::Basic {
            name: "Windowed".into(),
            parameters: "-windowed".into(),
        })),
        None
    );

    // Exact product match preferred over generic WoW program match when present.
    let exact_vs_family = AccountLibrary {
        game_accounts: vec![
            sample_game_account(
                Some("WoW"),
                Some("wow"),
                Some("WoW1"),
                Some("ACTIVE"),
                Some("US"),
            ),
            sample_game_account(
                Some("WoW"),
                Some("wow_classic"),
                Some("WoW2"),
                Some("ACTIVE"),
                Some("US"),
            ),
        ],
        ..Default::default()
    };
    assert_eq!(
        resolve_game_account("wow_classic", None, Some(&exact_vs_family)),
        "WoW2"
    );
    assert_eq!(
        resolve_game_account("wow_classic_era", None, Some(&exact_vs_family)),
        "WoW1"
    );
}

#[tokio::test]
async fn wow_multi_license_launch_options_autologin_and_no_arg_leak() {
    use crate::Endpoints;
    use crate::records::{AccountCache, InstalledRecord, Layout};
    use irori_battlenet_api::bgs::mock::{MockBgsBehavior, MockBgsServer};
    use irori_core::{LaunchEnvironment, Store as _, WineKind, WineLaunch};
    use irori_settings_schema::{AppSettings, GameSettings, OpContext, SettingsFn};

    const ST: &str = "US-0123456789abcdef0123456789abcdef-123456";

    let dir = tempfile::tempdir().expect("tempdir");
    let wow_dir = dir.path().join("World of Warcraft");
    fs::create_dir_all(&wow_dir).expect("mkdir wow");
    let wow_exe = wow_dir.join("Wow.exe");
    fs::write(&wow_exe, b"MZ-wow").expect("write wow exe");
    let helper = dir.path().join(GAMELOGIN_HELPER);
    fs::write(&helper, b"MZ-helper").expect("write helper");

    let make_req = |option: Option<LaunchOption>| LaunchRequest {
        settings: GameSettings {
            launcher_args: "--windowed".into(),
            ..Default::default()
        },
        environment: LaunchEnvironment {
            wine: Some(WineLaunch {
                bin: PathBuf::from("/usr/bin/umu-run"),
                build_bin: PathBuf::from("/opt/GE-Proton/proton"),
                kind: WineKind::Proton,
                prefix: dir.path().join("pfx"),
                uses_umu: true,
                proton_verb: "waitforexitandrun",
            }),
            ..Default::default()
        },
        option,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("launch.log"),
    };

    let make_store = |bgs_ws_url: String,
                      services_flag: Arc<RwLock<AppSettings>>,
                      accounts: Vec<GameAccount>| {
        let settings_fn: SettingsFn = Arc::new(move || Arc::new(services_flag.read().clone()));
        let store = BattleNetStore::with_endpoints(
            EventBus::new(),
            settings_fn,
            Layout::new(dir.path().join("cfg"), dir.path().join("cache")),
            Endpoints {
                bgs_ws_url: Some(bgs_ws_url),
                gamelogin_helper_override: Some(helper.clone()),
                data_dir_override: Some(dir.path().join("data")),
                host_override: Some(HostPlatform::Linux),
                skip_host_scan: true,
                ..Default::default()
            },
        );
        {
            let mut state = store.state.write();
            state.auth = Some(AuthRecord {
                account_id: "42".into(),
                display_name: "Thrall#1234".into(),
                region: "us".into(),
                cookies: Vec::new(),
                st_token: Some(ST.into()),
            });
            state.account = Some(AccountCache {
                library: AccountLibrary {
                    game_accounts: accounts,
                    ..Default::default()
                },
            });
            state.installed.insert(
                "wow".into(),
                InstalledRecord {
                    product_code: "wow".into(),
                    uid: "wow".into(),
                    title: "World of Warcraft".into(),
                    install_path: wow_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    executable: "Wow.exe".into(),
                    locale: "enUS".into(),
                    ..Default::default()
                },
            );
            state.recompose();
        }
        store
    };

    let new_settings = || {
        Arc::new(RwLock::new(AppSettings {
            battlenet: true,
            battlenet_services: true,
            battlenet_region: "us".into(),
            ..AppSettings::default()
        }))
    };

    let login_json_path = launch_dir(&dir.path().join("data")).join("login-wow.json");

    // 1. 0 licenses -> launch_options empty, GAME_ACCOUNT == "".
    let mock0 = MockBgsServer::start(MockBgsBehavior::IssueV1 {
        account_id: 42,
        game_token: SAMPLE_TOKEN.to_owned(),
    })
    .await
    .expect("start mock bgs 0");
    let store0 = make_store(mock0.ws_url().to_owned(), new_settings(), Vec::new());
    assert!(
        store0
            .launch_options("wow")
            .await
            .expect("opts 0")
            .is_empty()
    );
    store0
        .launch("wow", &make_req(None), OpContext::detached())
        .await
        .expect("launch 0 licenses");
    let _ = mock0.finish().await;
    let parsed: serde_json::Value =
        serde_json::from_slice(&fs::read(&login_json_path).expect("read json 0"))
            .expect("parse json 0");
    assert_eq!(parsed["values"]["GAME_ACCOUNT"], "");

    // 2. 1 license (WoW1) -> launch_options empty, GAME_ACCOUNT == "WoW1" automatically.
    let mock1 = MockBgsServer::start(MockBgsBehavior::IssueV1 {
        account_id: 42,
        game_token: SAMPLE_TOKEN.to_owned(),
    })
    .await
    .expect("start mock bgs 1");
    let store1 = make_store(
        mock1.ws_url().to_owned(),
        new_settings(),
        vec![sample_game_account(
            Some("WoW"),
            Some("wow"),
            Some("WoW1"),
            Some("ACTIVE"),
            Some("US"),
        )],
    );
    assert!(
        store1
            .launch_options("wow")
            .await
            .expect("opts 1")
            .is_empty()
    );
    store1
        .launch("wow", &make_req(None), OpContext::detached())
        .await
        .expect("launch 1 license");
    let _ = mock1.finish().await;
    let parsed: serde_json::Value =
        serde_json::from_slice(&fs::read(&login_json_path).expect("read json 1"))
            .expect("parse json 1");
    assert_eq!(parsed["values"]["GAME_ACCOUNT"], "WoW1");

    // 3. 2+ licenses (WoW1, WoW2) -> launch_options lists both; picking WoW2 writes
    //    GAME_ACCOUNT == "WoW2" and never leaks irori-bnet-account:WoW2 into exe args.
    let mock2 = MockBgsServer::start(MockBgsBehavior::IssueV1 {
        account_id: 42,
        game_token: SAMPLE_TOKEN.to_owned(),
    })
    .await
    .expect("start mock bgs 2");
    let services_flag = new_settings();
    let store2 = make_store(
        mock2.ws_url().to_owned(),
        Arc::clone(&services_flag),
        vec![
            sample_game_account(
                Some("WoW"),
                Some("wow"),
                Some("WoW1"),
                Some("ACTIVE"),
                Some("US"),
            ),
            sample_game_account(
                Some("WoW"),
                Some("wow"),
                Some("WoW2"),
                Some("ACTIVE"),
                Some("US"),
            ),
        ],
    );
    let options = store2.launch_options("wow").await.expect("opts 2");
    assert_eq!(options.len(), 2);
    assert_eq!(
        options[0],
        LaunchOption::Basic {
            name: "WoW1 (Active, US)".into(),
            parameters: "irori-bnet-account:WoW1".into(),
        }
    );
    assert_eq!(
        options[1],
        LaunchOption::Basic {
            name: "WoW2 (Active, US)".into(),
            parameters: "irori-bnet-account:WoW2".into(),
        }
    );

    let chosen_wow2 = options[1].clone();
    store2
        .launch(
            "wow",
            &make_req(Some(chosen_wow2.clone())),
            OpContext::detached(),
        )
        .await
        .expect("launch WoW2 with auto-login ON");
    let _ = mock2.finish().await;
    let parsed: serde_json::Value =
        serde_json::from_slice(&fs::read(&login_json_path).expect("read json 2"))
            .expect("parse json 2");
    assert_eq!(parsed["values"]["GAME_ACCOUNT"], "WoW2");
    let args = parsed["args"].as_array().expect("args array");
    assert!(
        args.iter().all(|a| !a
            .as_str()
            .unwrap_or_default()
            .contains(GAME_ACCOUNT_OPTION_PREFIX)),
        "internal marker leaked into auto-login args: {args:?}"
    );
    assert_eq!(
        parsed["args"],
        serde_json::json!(["-launcherlogin", "-uid", "wow", "--windowed"])
    );

    // 4. With auto-login OFF, picking WoW2 still NEVER leaks irori-bnet-account:WoW2.
    services_flag.write().battlenet_services = false;
    let direct_plan = store2
        .launch("wow", &make_req(Some(chosen_wow2)), OpContext::detached())
        .await
        .expect("launch WoW2 with auto-login OFF");
    let cmd_args: Vec<String> = direct_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(
        cmd_args
            .iter()
            .all(|a| !a.contains(GAME_ACCOUNT_OPTION_PREFIX)),
        "internal marker leaked into direct launch args: {cmd_args:?}"
    );
    assert!(cmd_args.iter().any(|a| a == "--windowed"));
}
