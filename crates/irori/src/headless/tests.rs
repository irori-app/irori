use super::*;

#[test]
fn reads_steam_shortcut_arguments() {
    let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
    assert_eq!(steam_shortcut_args(&[]).unwrap(), (false, Vec::new()));
    assert_eq!(
        steam_shortcut_args(&args(&["gog/1", "--remove", "epic/Fortnite"])).unwrap(),
        (
            true,
            vec![
                GameId::new(Runner::Gog, "1"),
                GameId::new(Runner::Legendary, "Fortnite")
            ]
        )
    );
    assert!(steam_shortcut_args(&args(&["--nope"])).is_err());
    assert!(steam_shortcut_args(&args(&["gog"])).is_err());
}

#[test]
fn syncs_installed_games_steam_doesnt_list() {
    let game = |runner, app: &str, installed, dlc| {
        Arc::new(GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: app.into(),
            is_installed: installed,
            is_dlc: dlc,
            ..Default::default()
        })
    };
    let games = [
        game(Runner::Gog, "installed", true, false),
        game(Runner::Gog, "not-installed", false, false),
        game(Runner::Gog, "dlc", true, true),
        game(Runner::Steam, "620", true, false),
        game(Runner::Sideload, "locked", true, false),
    ];
    let picked = steam_shortcut_games(&games, |id| id.app_name.as_ref() == "locked");
    let names: Vec<&str> = picked.iter().map(|g| g.app_name.as_str()).collect();
    assert_eq!(names, ["installed"]);
}

#[test]
fn displays_json_is_versioned() {
    use irori_services::displays::{Display, DisplayReport};
    let report = DisplayReport {
        displays: vec![Display {
            connector: "DP-1".into(),
            enabled: true,
            vrr_on: Some(true),
            vrr_range: Some((48, 144)),
            ..Default::default()
        }],
        source: "kscreen-doctor".into(),
        lists_modes: true,
    };
    let json: serde_json::Value = serde_json::from_str(&displays_json(&report).unwrap()).unwrap();
    assert_eq!(json["version"], 1);
    assert_eq!(json["source"], "kscreen-doctor");
    assert_eq!(json["displays"][0]["vrr_on"], true);
    assert_eq!(json["displays"][0]["vrr_range"][1], 144);
}

#[test]
fn picks_ui_language_then_english() {
    let langs: Vec<String> = ["ja-JP", "de-DE", "en-US"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(preferred_language(&langs, "de").as_deref(), Some("de-DE"));
    assert_eq!(preferred_language(&langs, "fr").as_deref(), Some("en-US"));
    assert_eq!(preferred_language(&[], "fr"), None);
}

#[test]
fn parses_list_arguments_and_rejects_unknown_flags() {
    let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
    assert_eq!(parse_list_args(&[]).unwrap(), ListArgs::default());
    assert_eq!(
        parse_list_args(&args(&["--installed"])).unwrap(),
        ListArgs {
            installed: true,
            json: false,
            include_clients: false,
        }
    );
    assert_eq!(
        parse_list_args(&args(&["--json"])).unwrap(),
        ListArgs {
            installed: false,
            json: true,
            include_clients: false,
        }
    );
    assert_eq!(
        parse_list_args(&args(&["--json", "--include-clients"])).unwrap(),
        ListArgs {
            installed: false,
            json: true,
            include_clients: true,
        }
    );
    assert_eq!(
        parse_list_args(&args(&["--include-clients", "--json", "--installed"])).unwrap(),
        ListArgs {
            installed: true,
            json: true,
            include_clients: true,
        }
    );
    assert!(parse_list_args(&args(&["--bogus"])).is_err());
    assert!(parse_list_args(&args(&["-x"])).is_err());
    assert!(parse_list_args(&args(&["extra"])).is_err());
    assert!(HELP.contains("--include-clients"));
}

#[test]
fn list_unknown_flag_exits_with_code_2() {
    let code = run(&["list".into(), "--bogus".into()]).unwrap();
    assert_eq!(code, 2);
    let code = run(&["list".into(), "--json".into(), "--nope".into()]).unwrap();
    assert_eq!(code, 2);
}

#[test]
fn store_init_warnings_report_timeout_and_store_errors() {
    assert!(store_init_warnings(false, &[]).is_empty());

    let warnings = store_init_warnings(true, &[(Runner::Legendary, "keyring locked".to_string())]);
    assert_eq!(warnings.len(), 2);
    assert!(warnings[0].contains("timed out waiting for every store"));
    assert!(warnings[1].contains(Runner::Legendary.store_name()));
    assert!(warnings[1].contains("keyring locked"));
}

#[test]
fn progress_label_shows_downloading_when_bytes_arrive() {
    let zero = irori_core::InstallProgress::default();
    let active = irori_core::InstallProgress {
        bytes_done: Some(4096),
        ..Default::default()
    };
    assert_eq!(
        progress_label(irori_core::StatusKind::Queued, &zero),
        "Queued"
    );
    assert_eq!(
        progress_label(irori_core::StatusKind::Queued, &active),
        "Downloading"
    );
    assert_eq!(
        progress_label(irori_core::StatusKind::Installing, &active),
        "Installing"
    );
}

#[test]
fn skips_os_keyring_for_read_only_headless_commands() {
    let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };

    assert!(!needs_os_keyring(&args(&["list"])));
    assert!(!needs_os_keyring(&args(&["list", "--installed"])));
    assert!(!needs_os_keyring(&args(&["list", "--json"])));
    assert!(!needs_os_keyring(&args(&[
        "list",
        "--json",
        "--include-clients"
    ])));
    assert!(!needs_os_keyring(&args(&["displays"])));
    assert!(!needs_os_keyring(&args(&["displays", "--json"])));
    assert!(!needs_os_keyring(&args(&["playtime", "epic/Sugar"])));
    assert!(!needs_os_keyring(&args(&["playtime", "steam/620"])));
    assert!(!needs_os_keyring(&args(&["playtime"])));

    // GOG playtime fetches the server total, so it keeps the keyring enabled.
    assert!(needs_os_keyring(&args(&["playtime", "gog/12345"])));

    for cmd in [
        "accounts",
        "refresh",
        "info",
        "install",
        "uninstall",
        "sunshine-sync",
        "steam-shortcuts",
        "import-heroic",
        "import-lutris",
        "import-bottles",
        "import-faugus",
        "import-playnite",
    ] {
        assert!(
            needs_os_keyring(&args(&[cmd])),
            "{cmd} should keep OS keyring enabled"
        );
    }
}

#[test]
fn list_games_filters_installed_and_hidden_games() {
    let game = |runner, app: &str, installed| {
        Arc::new(GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: app.into(),
            is_installed: installed,
            ..Default::default()
        })
    };
    let visible_installed = game(Runner::Gog, "visible-installed", true);
    let visible_uninstalled = game(Runner::Gog, "visible-uninstalled", false);
    let hidden_installed = game(Runner::Steam, "hidden-installed", true);
    let hidden_uninstalled = game(Runner::Legendary, "hidden-uninstalled", false);
    let games = [
        visible_installed.clone(),
        visible_uninstalled.clone(),
        hidden_installed.clone(),
        hidden_uninstalled.clone(),
    ];
    let hidden = BTreeSet::from([hidden_installed.id().key(), hidden_uninstalled.id().key()]);

    let all_games = list_games(&games, false, &hidden);
    let all: Vec<&str> = all_games.iter().map(|g| g.app_name.as_str()).collect();
    assert_eq!(all, ["visible-installed", "visible-uninstalled"]);

    let installed_games = list_games(&games, true, &hidden);
    let installed: Vec<&str> = installed_games
        .iter()
        .map(|g| g.app_name.as_str())
        .collect();
    assert_eq!(installed, ["visible-installed"]);
}
