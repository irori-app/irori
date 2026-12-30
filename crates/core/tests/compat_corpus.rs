//! Immutable persistence compatibility corpus round-trip tests for core
//! library and override models.
//!
//! Snapshots under `tests/compat_corpus/v*` are frozen by `.github/scripts/pr_rules.py`
//! so future schema refactors can never silently break or wipe existing user data.

use std::collections::BTreeMap;
use std::path::PathBuf;

use irori_core::{GameInfo, GameOverrides, InstallPlatform, Runner};

fn corpus_dir(version: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/compat_corpus")
        .join(version)
}

#[test]
fn v1_6_8_library_and_overrides_round_trip_preserve_invariants() {
    let lib_path = corpus_dir("v1_6_8").join("library.json");
    let lib_raw = std::fs::read(&lib_path).expect("read v1_6_8 library.json");
    let games: Vec<GameInfo> = serde_json::from_slice(&lib_raw).expect("parse v1_6_8 library.json");
    assert_eq!(games.len(), 3);
    assert_eq!(games[0].runner, Some(Runner::Legendary));
    assert_eq!(games[0].app_name, "sugar-123");
    assert_eq!(games[0].title, "Celeste");
    assert!(games[0].is_installed);
    assert!(games[0].platforms.contains(&InstallPlatform::Linux));
    assert_eq!(games[1].runner, Some(Runner::Gog));
    assert_eq!(games[2].runner, Some(Runner::Sideload));

    let ov_path = corpus_dir("v1_6_8").join("overrides.json");
    let ov_raw = std::fs::read(&ov_path).expect("read v1_6_8 overrides.json");
    let overrides: BTreeMap<String, GameOverrides> =
        serde_json::from_slice(&ov_raw).expect("parse v1_6_8 overrides.json");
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

    let saved_lib = serde_json::to_vec_pretty(&games).expect("serialize library");
    let saved_ov = serde_json::to_vec_pretty(&overrides).expect("serialize overrides");

    let reloaded_games: Vec<GameInfo> = serde_json::from_slice(&saved_lib).expect("reload library");
    let reloaded_overrides: BTreeMap<String, GameOverrides> =
        serde_json::from_slice(&saved_ov).expect("reload overrides");
    assert_eq!(games, reloaded_games);
    assert_eq!(overrides, reloaded_overrides);
}

#[test]
fn v1_7_1_library_and_overrides_round_trip_preserve_invariants() {
    let lib_path = corpus_dir("v1_7_1").join("library.json");
    let lib_raw = std::fs::read(&lib_path).expect("read v1_7_1 library.json");
    let games: Vec<GameInfo> = serde_json::from_slice(&lib_raw).expect("parse v1_7_1 library.json");
    assert_eq!(games.len(), 3);
    assert_eq!(games[0].runner, Some(Runner::Legendary));
    assert_eq!(games[1].runner, Some(Runner::Emulation));
    assert_eq!(games[2].runner, Some(Runner::BattleNet));

    let ov_path = corpus_dir("v1_7_1").join("overrides.json");
    let ov_raw = std::fs::read(&ov_path).expect("read v1_7_1 overrides.json");
    let overrides: BTreeMap<String, GameOverrides> =
        serde_json::from_slice(&ov_raw).expect("parse v1_7_1 overrides.json");
    assert!(overrides.contains_key("emulation:snes:chrono-trigger"));

    let saved_lib = serde_json::to_vec_pretty(&games).expect("serialize library");
    let saved_ov = serde_json::to_vec_pretty(&overrides).expect("serialize overrides");

    let reloaded_games: Vec<GameInfo> = serde_json::from_slice(&saved_lib).expect("reload library");
    let reloaded_overrides: BTreeMap<String, GameOverrides> =
        serde_json::from_slice(&saved_ov).expect("reload overrides");
    assert_eq!(games, reloaded_games);
    assert_eq!(overrides, reloaded_overrides);
}
