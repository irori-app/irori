//! Immutable persistence compatibility corpus round-trip tests.
//!
//! Snapshots under `tests/compat_corpus/v*` are frozen by `.github/scripts/pr_rules.py`
//! so future schema refactors can never silently break or wipe existing user data.

use std::collections::BTreeMap;
use std::path::PathBuf;

use irori_core::{
    AppSettings, GameInfo, GameOverrides, GameSettings, GameSettingsOverrides, InstallPlatform,
    Runner, json_store,
};

fn corpus_dir(version: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/compat_corpus")
        .join(version)
}

#[test]
fn v1_6_8_settings_round_trip_preserves_invariants_and_accepts_unknown_keys() {
    let path = corpus_dir("v1_6_8").join("settings.json");
    let loaded: AppSettings = json_store::read(&path)
        .expect("read v1_6_8 settings.json")
        .expect("v1_6_8 settings.json exists");

    assert!(loaded.add_desktop_shortcuts);
    assert!(!loaded.add_start_menu_shortcuts);
    assert!(loaded.auto_update_games);
    assert_eq!(loaded.check_updates_interval, 60);
    assert_eq!(loaded.default_install_path, "/games/irori");
    assert!(loaded.install_per_store);
    assert_eq!(
        loaded.store_install_folders.get("gog").map(String::as_str),
        Some("/games/gog-custom")
    );
    assert_eq!(
        loaded
            .store_default_accounts
            .get("legendary")
            .map(String::as_str),
        Some("acct-main")
    );
    assert_eq!(
        loaded
            .game_accounts
            .get("legendary:sugar-123")
            .map(String::as_str),
        Some("acct-alt")
    );
    assert_eq!(loaded.library_folders.len(), 1);
    assert_eq!(loaded.library_folders[0].name, "Fast NVMe");
    assert_eq!(loaded.max_recent_games, 12);
    assert_eq!(loaded.max_workers, 4);
    assert!(loaded.battlenet);
    assert_eq!(loaded.battlenet_region, "eu");
    assert!(!loaded.ui.emulated_physical_media);
    assert!(loaded.game.sandbox.no_network);
    assert!(!loaded.game.sandbox.no_home);
    assert!(
        loaded
            .game
            .environment_options
            .iter()
            .any(|e| e.key == "DXVK_HUD" && e.value == "fps")
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let saved_path = tmp.path().join("settings.json");
    json_store::write(&saved_path, &loaded).expect("save settings");
    let reloaded: AppSettings = json_store::read(&saved_path)
        .expect("reload settings")
        .expect("saved settings exists");
    assert_eq!(loaded, reloaded);
}

#[test]
fn v1_6_8_game_overrides_round_trip_preserves_unknown_keys_and_migrates_legacy_prefix() {
    let path = corpus_dir("v1_6_8").join("game_overrides.json");
    let loaded: GameSettingsOverrides = json_store::read(&path)
        .expect("read v1_6_8 game_overrides.json")
        .expect("v1_6_8 game_overrides.json exists");

    // Legacy `ember*` keys migrate cleanly to `irori*`.
    assert_eq!(
        loaded.0.get("iroriCustomFlag").and_then(|v| v.as_str()),
        Some("migrated-to-irori")
    );
    assert!(!loaded.0.contains_key("emberCustomFlag"));

    // Unknown future keys survive round-trip verbatim.
    assert_eq!(
        loaded
            .0
            .get("futureUnknownOverrideKey")
            .and_then(|v| v.get("preserve"))
            .and_then(|v| v.as_str()),
        Some("verbatim")
    );

    let effective = loaded.apply(&GameSettings::default());
    assert!(effective.auto_install_dxvk);
    assert!(effective.sandbox.no_network);
    assert!(
        effective
            .environment_options
            .iter()
            .any(|e| e.key == "PROTON_ENABLE_NVAPI" && e.value == "1")
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let saved_path = tmp.path().join("game_overrides.json");
    json_store::write(&saved_path, &loaded).expect("save game_overrides");
    let reloaded: GameSettingsOverrides = json_store::read(&saved_path)
        .expect("reload game_overrides")
        .expect("saved game_overrides exists");
    assert_eq!(loaded, reloaded);
    assert!(reloaded.0.contains_key("futureUnknownOverrideKey"));
}

#[test]
fn v1_6_8_library_and_overrides_round_trip_preserve_invariants() {
    let lib_path = corpus_dir("v1_6_8").join("library.json");
    let games: Vec<GameInfo> = json_store::read(&lib_path)
        .expect("read v1_6_8 library.json")
        .expect("v1_6_8 library.json exists");
    assert_eq!(games.len(), 3);
    assert_eq!(games[0].runner, Some(Runner::Legendary));
    assert_eq!(games[0].app_name, "sugar-123");
    assert_eq!(games[0].title, "Celeste");
    assert!(games[0].is_installed);
    assert!(games[0].platforms.contains(&InstallPlatform::Linux));
    assert_eq!(games[1].runner, Some(Runner::Gog));
    assert_eq!(games[2].runner, Some(Runner::Sideload));

    let ov_path = corpus_dir("v1_6_8").join("overrides.json");
    let overrides: BTreeMap<String, GameOverrides> = json_store::read(&ov_path)
        .expect("read v1_6_8 overrides.json")
        .expect("v1_6_8 overrides.json exists");
    let celeste_ov = overrides
        .get("legendary:sugar-123")
        .expect("celeste override present");
    assert_eq!(celeste_ov.title.as_deref(), Some("Celeste (Custom Title)"));
    assert!(celeste_ov.default_copy);
    assert_eq!(celeste_ov.links.len(), 1);
    assert_eq!(celeste_ov.links[0].name, "Wiki");

    let gog_ov = overrides
        .get("gog:1207658924")
        .expect("gog override present");
    assert_eq!(gog_ov.copy_of.as_deref(), Some("legendary:sugar-123"));

    let tmp = tempfile::tempdir().expect("tempdir");
    let saved_lib = tmp.path().join("library.json");
    let saved_ov = tmp.path().join("overrides.json");
    json_store::write(&saved_lib, &games).expect("save library");
    json_store::write(&saved_ov, &overrides).expect("save overrides");

    let reloaded_games: Vec<GameInfo> = json_store::read(&saved_lib)
        .expect("reload library")
        .expect("saved library exists");
    let reloaded_overrides: BTreeMap<String, GameOverrides> = json_store::read(&saved_ov)
        .expect("reload overrides")
        .expect("saved overrides exists");
    assert_eq!(games, reloaded_games);
    assert_eq!(overrides, reloaded_overrides);
}

#[test]
fn v1_7_1_settings_round_trip_preserves_new_fields_and_explicit_battlenet_disable() {
    let path = corpus_dir("v1_7_1").join("settings.json");
    let loaded: AppSettings = json_store::read(&path)
        .expect("read v1_7_1 settings.json")
        .expect("v1_7_1 settings.json exists");

    assert!(!loaded.battlenet);
    assert_eq!(loaded.battlenet_region, "eu");
    assert!(loaded.ui.emulated_physical_media);
    assert!(loaded.add_desktop_shortcuts);
    assert!(loaded.install_per_store);
    assert!(loaded.game.sandbox.no_network);

    let tmp = tempfile::tempdir().expect("tempdir");
    let saved_path = tmp.path().join("settings.json");
    json_store::write(&saved_path, &loaded).expect("save settings");
    let reloaded: AppSettings = json_store::read(&saved_path)
        .expect("reload settings")
        .expect("saved settings exists");
    assert_eq!(loaded, reloaded);
    assert!(!reloaded.battlenet);
    assert!(reloaded.ui.emulated_physical_media);
}

#[test]
fn v1_7_1_game_overrides_library_and_overrides_round_trip() {
    let game_ov_path = corpus_dir("v1_7_1").join("game_overrides.json");
    let game_ov: GameSettingsOverrides = json_store::read(&game_ov_path)
        .expect("read v1_7_1 game_overrides.json")
        .expect("v1_7_1 game_overrides.json exists");
    assert_eq!(
        game_ov
            .0
            .get("futureUnknownOverrideKey")
            .and_then(|v| v.get("version"))
            .and_then(|v| v.as_u64()),
        Some(100)
    );

    let lib_path = corpus_dir("v1_7_1").join("library.json");
    let games: Vec<GameInfo> = json_store::read(&lib_path)
        .expect("read v1_7_1 library.json")
        .expect("v1_7_1 library.json exists");
    assert_eq!(games.len(), 3);
    assert_eq!(games[0].runner, Some(Runner::Legendary));
    assert_eq!(games[1].runner, Some(Runner::Emulation));
    assert_eq!(games[2].runner, Some(Runner::BattleNet));

    let ov_path = corpus_dir("v1_7_1").join("overrides.json");
    let overrides: BTreeMap<String, GameOverrides> = json_store::read(&ov_path)
        .expect("read v1_7_1 overrides.json")
        .expect("v1_7_1 overrides.json exists");
    assert!(overrides.contains_key("emulation:snes:chrono-trigger"));

    let tmp = tempfile::tempdir().expect("tempdir");
    let saved_game_ov = tmp.path().join("game_overrides.json");
    let saved_lib = tmp.path().join("library.json");
    let saved_ov = tmp.path().join("overrides.json");
    json_store::write(&saved_game_ov, &game_ov).expect("save game_overrides");
    json_store::write(&saved_lib, &games).expect("save library");
    json_store::write(&saved_ov, &overrides).expect("save overrides");

    let reloaded_game_ov: GameSettingsOverrides = json_store::read(&saved_game_ov)
        .expect("reload game_overrides")
        .expect("saved game_overrides exists");
    let reloaded_games: Vec<GameInfo> = json_store::read(&saved_lib)
        .expect("reload library")
        .expect("saved library exists");
    let reloaded_overrides: BTreeMap<String, GameOverrides> = json_store::read(&saved_ov)
        .expect("reload overrides")
        .expect("saved overrides exists");
    assert_eq!(game_ov, reloaded_game_ov);
    assert_eq!(games, reloaded_games);
    assert_eq!(overrides, reloaded_overrides);
}
