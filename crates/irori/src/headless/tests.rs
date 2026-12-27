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

#[test]
fn pack_cli_shim_dispatches_new_check_and_build_without_keyring() {
    let s = |list: &[&str]| -> Vec<String> { list.iter().map(|v| v.to_string()).collect() };
    assert!(COMMANDS.contains(&"pack"));
    assert!(!needs_os_keyring(&s(&["pack", "new", "demo"])));
    assert!(!needs_os_keyring(&s(&["pack", "check", "demo"])));
    assert!(!needs_os_keyring(&s(&["pack", "build", "demo"])));

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("community.ember-dusk");
    let zip = tmp.path().join("ember.irori-pack.zip");
    let dir_s = dir.to_string_lossy().into_owned();
    let zip_s = zip.to_string_lossy().into_owned();

    // `irori pack new`
    let created = addons::run_pack_command(&s(&[
        "new",
        &dir_s,
        "--name",
        "Ember Dusk",
        "--id",
        "community.ember-dusk",
        "--author",
        "Irori",
    ]))
    .unwrap();
    assert_eq!(created.exit_code, 0, "stderr: {}", created.stderr);
    assert!(dir.join("manifest.json").is_file());

    // `irori pack check --hub --json`
    let checked = addons::run_pack_command(&s(&["check", &dir_s, "--hub", "--json"])).unwrap();
    assert_eq!(checked.exit_code, 0, "stdout: {}", checked.stdout);
    let report: irori_packs::ValidationReport = serde_json::from_str(&checked.stdout).unwrap();
    assert_eq!(report.pack_id.as_deref(), Some("community.ember-dusk"));
    assert!(report.is_ok());

    // `irori pack build --output <zip>` + `run(&["pack", "check", ...])`
    let built = addons::run_pack_command(&s(&["build", &dir_s, "--output", &zip_s])).unwrap();
    assert_eq!(built.exit_code, 0, "stderr: {}", built.stderr);
    assert!(zip.is_file());
    assert_eq!(run(&s(&["pack", "check", &zip_s, "--hub"])).unwrap(), 0);

    // Invalid subcommand or missing path returns exit code 2.
    assert_eq!(addons::run_pack_command(&s(&[])).unwrap().exit_code, 2);
    assert_eq!(
        addons::run_pack_command(&s(&["unknown"]))
            .unwrap()
            .exit_code,
        2
    );
    assert_eq!(
        addons::run_pack_command(&s(&["check"])).unwrap().exit_code,
        2
    );
}

#[test]
fn ext_cli_shim_dispatches_new_check_and_build_without_keyring() {
    let s = |list: &[&str]| -> Vec<String> { list.iter().map(|v| v.to_string()).collect() };
    assert!(COMMANDS.contains(&"ext"));
    assert!(!needs_os_keyring(&s(&["ext", "new", "demo"])));
    assert!(!needs_os_keyring(&s(&["ext", "check", "demo"])));
    assert!(!needs_os_keyring(&s(&["ext", "build", "demo"])));

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("community.demo-store");
    let zip = tmp.path().join("demo.irori-ext.zip");
    let dir_s = dir.to_string_lossy().into_owned();
    let zip_s = zip.to_string_lossy().into_owned();

    let created = addons::run_ext_command(&s(&["new", &dir_s, "--kind", "store-adapter"])).unwrap();
    assert_eq!(created.exit_code, 0, "stderr: {}", created.stderr);
    assert!(dir.join("extension.json").is_file());
    assert!(dir.join("irori.d.ts").is_file());

    let checked = addons::run_ext_command(&s(&["check", &dir_s, "--hub", "--json"])).unwrap();
    assert_eq!(checked.exit_code, 0, "stdout: {}", checked.stdout);

    let built = addons::run_ext_command(&s(&["build", &dir_s, "--output", &zip_s])).unwrap();
    assert_eq!(built.exit_code, 0, "stderr: {}", built.stderr);
    assert!(zip.is_file());
    assert_eq!(run(&s(&["ext", "check", &zip_s, "--hub"])).unwrap(), 0);

    assert_eq!(addons::run_ext_command(&s(&[])).unwrap().exit_code, 2);
    assert_eq!(
        addons::run_ext_command(&s(&["unknown"])).unwrap().exit_code,
        2
    );
    assert_eq!(
        addons::run_ext_command(&s(&["new", &dir_s, "--kind", "nope"]))
            .unwrap()
            .exit_code,
        2
    );
}

#[test]
fn new_pack_cli_defaults_to_shareable_and_can_request_a_draft() {
    let tmp = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        addons::run_pack_command(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    };
    let share = tmp.path().join("aurora");
    let share = share.to_str().unwrap();
    assert_eq!(run(&["new", share, "--id"]).exit_code, 2);
    assert_eq!(
        run(&["new", share, "--draft", "--id", "community.aurora"]).exit_code,
        2
    );
    assert_eq!(run(&["new", share]).exit_code, 0);
    assert!(run(&["check", share]).stdout.contains("Ready to share"));
    assert_eq!(run(&["build", share]).exit_code, 0);
    let draft = tmp.path().join("draft");
    let draft = draft.to_str().unwrap();
    assert_eq!(run(&["new", "--draft", draft]).exit_code, 0);
    let preview = run(&["check", draft]);
    assert_eq!(preview.exit_code, 0);
    assert!(preview.stdout.contains("local preview only"));
    assert_eq!(run(&["check", draft, "--hub"]).exit_code, 1);
    assert_eq!(run(&["build", draft]).exit_code, 1);
}
