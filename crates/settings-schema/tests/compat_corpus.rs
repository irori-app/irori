//! Immutable persistence compatibility corpus round-trip tests for settings
//! schemas.
//!
//! Snapshots under `tests/compat_corpus/v*` are frozen by `.github/scripts/pr_rules.py`
//! so future schema refactors can never silently break or wipe existing user data.

use std::path::PathBuf;

use irori_settings_schema::{AppSettings, GameSettings, GameSettingsOverrides};

fn corpus_dir(version: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/compat_corpus")
        .join(version)
}

#[test]
fn v1_6_8_settings_round_trip_preserves_invariants_and_accepts_unknown_keys() {
    let path = corpus_dir("v1_6_8").join("settings.json");
    let raw = std::fs::read(&path).expect("read v1_6_8 settings.json");
    let loaded: AppSettings = serde_json::from_slice(&raw).expect("parse v1_6_8 settings.json");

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

    let encoded = serde_json::to_vec_pretty(&loaded).expect("serialize settings");
    let reloaded: AppSettings = serde_json::from_slice(&encoded).expect("reload settings");
    assert_eq!(loaded, reloaded);
}

#[test]
fn v1_6_8_game_overrides_round_trip_preserves_unknown_keys_and_migrates_legacy_prefix() {
    let path = corpus_dir("v1_6_8").join("game_overrides.json");
    let raw = std::fs::read(&path).expect("read v1_6_8 game_overrides.json");
    let loaded: GameSettingsOverrides =
        serde_json::from_slice(&raw).expect("parse v1_6_8 game_overrides.json");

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

    let encoded = serde_json::to_vec_pretty(&loaded).expect("serialize game_overrides");
    let reloaded: GameSettingsOverrides =
        serde_json::from_slice(&encoded).expect("reload game_overrides");
    assert_eq!(loaded, reloaded);
    assert!(reloaded.0.contains_key("futureUnknownOverrideKey"));
}

#[test]
fn v1_7_1_settings_round_trip_preserves_new_fields_and_explicit_battlenet_disable() {
    let path = corpus_dir("v1_7_1").join("settings.json");
    let raw = std::fs::read(&path).expect("read v1_7_1 settings.json");
    let loaded: AppSettings = serde_json::from_slice(&raw).expect("parse v1_7_1 settings.json");

    assert!(!loaded.battlenet);
    assert_eq!(loaded.battlenet_region, "eu");
    assert!(loaded.ui.emulated_physical_media);
    assert!(loaded.add_desktop_shortcuts);
    assert!(loaded.install_per_store);
    assert!(loaded.game.sandbox.no_network);

    let encoded = serde_json::to_vec_pretty(&loaded).expect("serialize settings");
    let reloaded: AppSettings = serde_json::from_slice(&encoded).expect("reload settings");
    assert_eq!(loaded, reloaded);
    assert!(!reloaded.battlenet);
    assert!(reloaded.ui.emulated_physical_media);
}

#[test]
fn v1_7_1_game_overrides_round_trip_preserves_unknown_keys() {
    let path = corpus_dir("v1_7_1").join("game_overrides.json");
    let raw = std::fs::read(&path).expect("read v1_7_1 game_overrides.json");
    let loaded: GameSettingsOverrides =
        serde_json::from_slice(&raw).expect("parse v1_7_1 game_overrides.json");

    assert_eq!(
        loaded
            .0
            .get("futureUnknownOverrideKey")
            .and_then(|v| v.get("version"))
            .and_then(|v| v.as_u64()),
        Some(100)
    );

    let encoded = serde_json::to_vec_pretty(&loaded).expect("serialize game_overrides");
    let reloaded: GameSettingsOverrides =
        serde_json::from_slice(&encoded).expect("reload game_overrides");
    assert_eq!(loaded, reloaded);
}
