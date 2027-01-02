use super::*;
use serde_json::json;

#[test]
fn native_target_omits_wine_and_other_game_fields() {
    let overrides: GameSettingsOverrides = serde_json::from_value(json!({
        "launcherArgs": "-windowed",
        "useGameMode": true,
        "targetExe": "/games/foo/foo.exe",
        "winePrefix": "/prefixes/foo",
        "wineVersion": {"bin": "/opt/proton/proton", "name": "GE-Proton", "type": "proton"},
        "enableFsync": true,
        "iroriDllOverrides": [{"dll": "dinput8", "mode": "n,b"}],
        "iroriEngine": "duckstation",
    }))
    .unwrap();

    let (kept, skipped) = filter_overrides_for_target(
        &overrides,
        SettingTransferTarget {
            same_game: false,
            uses_wine: false,
            is_emulation: false,
        },
    );

    assert_eq!(kept.0.len(), 2);
    assert_eq!(kept.0.get("launcherArgs"), Some(&json!("-windowed")));
    assert_eq!(kept.0.get("useGameMode"), Some(&json!(true)));

    let reason_of = |k: &str| skipped.iter().find(|s| s.key == k).map(|s| s.reason);
    assert_eq!(reason_of("targetExe"), Some(SettingSkipReason::OtherGame));
    assert_eq!(reason_of("winePrefix"), Some(SettingSkipReason::WineOnly));
    assert_eq!(reason_of("wineVersion"), Some(SettingSkipReason::WineOnly));
    assert_eq!(reason_of("enableFsync"), Some(SettingSkipReason::WineOnly));
    assert_eq!(
        reason_of("iroriDllOverrides"),
        Some(SettingSkipReason::WineOnly)
    );
    assert_eq!(
        reason_of("iroriEngine"),
        Some(SettingSkipReason::EmulationOnly)
    );
}

#[test]
fn wine_target_keeps_wine_settings_and_drops_other_game_instance_fields() {
    let overrides: GameSettingsOverrides = serde_json::from_value(json!({
        "targetExe": "/games/a/a.exe",
        "winePrefix": "/prefixes/a",
        "savesPath": "/saves/a",
        "iroriHltbId": "1234",
        "wineVersion": {"bin": "/opt/proton/proton", "name": "GE-Proton", "type": "proton"},
        "enableFsync": true,
        "iroriNtsync": false,
        "launcherArgs": "--dx11",
    }))
    .unwrap();

    let (kept, skipped) = filter_overrides_for_target(
        &overrides,
        SettingTransferTarget {
            same_game: false,
            uses_wine: true,
            is_emulation: false,
        },
    );

    assert!(kept.0.contains_key("wineVersion"));
    assert!(kept.0.contains_key("enableFsync"));
    assert!(kept.0.contains_key("iroriNtsync"));
    assert!(kept.0.contains_key("launcherArgs"));
    assert!(!kept.0.contains_key("targetExe"));
    assert!(!kept.0.contains_key("winePrefix"));
    assert!(!kept.0.contains_key("savesPath"));
    assert!(!kept.0.contains_key("iroriHltbId"));
    assert_eq!(skipped.len(), 4);
    assert!(
        skipped
            .iter()
            .all(|s| s.reason == SettingSkipReason::OtherGame)
    );
}

#[test]
fn same_game_wine_restore_keeps_instance_fields() {
    let overrides: GameSettingsOverrides = serde_json::from_value(json!({
        "targetExe": "/games/a/a.exe",
        "winePrefix": "/prefixes/a",
        "enableEsync": true,
    }))
    .unwrap();

    let (kept, skipped) = filter_overrides_for_target(
        &overrides,
        SettingTransferTarget {
            same_game: true,
            uses_wine: true,
            is_emulation: false,
        },
    );

    assert_eq!(kept.0.len(), 3);
    assert!(skipped.is_empty());
}

#[test]
fn bypass_launcher_defaults_false_syncs_and_is_game_instance_only() {
    let parsed: crate::GameSettings = serde_json::from_value(json!({})).unwrap();
    assert!(!parsed.bypass_launcher);
    assert!(is_syncable_game_setting_key("iroriBypassLauncher"));

    let overrides: GameSettingsOverrides =
        serde_json::from_value(json!({ "iroriBypassLauncher": true })).unwrap();
    let (kept_other, skipped_other) = filter_overrides_for_target(
        &overrides,
        SettingTransferTarget {
            same_game: false,
            uses_wine: true,
            is_emulation: false,
        },
    );
    assert!(kept_other.0.is_empty());
    assert_eq!(skipped_other.len(), 1);
    assert_eq!(skipped_other[0].reason, SettingSkipReason::OtherGame);

    let (kept_same, skipped_same) = filter_overrides_for_target(
        &overrides,
        SettingTransferTarget {
            same_game: true,
            uses_wine: false,
            is_emulation: false,
        },
    );
    assert_eq!(kept_same.0.get("iroriBypassLauncher"), Some(&json!(true)));
    assert!(skipped_same.is_empty());
}
