//! Classification and filtering of per-game setting override keys when
//! exporting, importing, or copying settings between games.
//!
//! Kept in `irori-core` so backend services, Desktop UI, and Big Picture share
//! one source of truth without depending on `irori-settings`.

use serde_json::Map;

use super::GameSettingsOverrides;

/// Applicability policy for a `GameSettings` JSON key during transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingKeyPolicy {
    /// Meaningful only for games running under Wine, Proton, CrossOver, or
    /// Game Porting Toolkit.
    pub wine_only: bool,
    /// Meaningful only for emulated games (`Runner::Emulation`).
    pub emulation_only: bool,
    /// Bound to a single game's install, prefix, save paths, or external IDs,
    /// so it is left out when importing or copying to a different game.
    pub game_instance_only: bool,
}

impl SettingKeyPolicy {
    const SHARED: Self = Self {
        wine_only: false,
        emulation_only: false,
        game_instance_only: false,
    };
    const WINE: Self = Self {
        wine_only: true,
        emulation_only: false,
        game_instance_only: false,
    };
    const WINE_INSTANCE: Self = Self {
        wine_only: true,
        emulation_only: false,
        game_instance_only: true,
    };
    const EMULATION: Self = Self {
        wine_only: false,
        emulation_only: true,
        game_instance_only: false,
    };
    const INSTANCE: Self = Self {
        wine_only: false,
        emulation_only: false,
        game_instance_only: true,
    };
}

/// Capabilities of the target game receiving imported or copied settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingTransferTarget {
    /// True when the export originated from the same `GameId` as the target.
    pub same_game: bool,
    /// True when the target game runs through Wine/Proton on this host.
    pub uses_wine: bool,
    /// True when the target game is an emulated ROM (`Runner::Emulation`).
    pub is_emulation: bool,
}

/// Why an imported or copied setting key was omitted for a target game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingSkipReason {
    /// Key belongs to a different game's executable, prefix, saves, or matches.
    OtherGame,
    /// Key applies only to Wine/Proton games, but the target runs natively.
    WineOnly,
    /// Key applies only to emulated games.
    EmulationOnly,
    /// Key contained an absolute path from another operating system.
    ForeignPath,
}

/// One key omitted during filtering, with the reason it did not fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedSetting {
    pub key: String,
    pub reason: SettingSkipReason,
}

/// Classify a `GameSettings` JSON key for cross-game and cross-platform
/// transfer. Unknown future keys default to `SHARED` so forward-compatible
/// settings travel intact.
pub fn setting_key_policy(key: &str) -> SettingKeyPolicy {
    match key {
        // Bound to one game's prefix / bottle AND Wine-only.
        "winePrefix" | "wineCrossoverBottle" => SettingKeyPolicy::WINE_INSTANCE,

        // Bound to one specific game's binary, saves, launch option, script, or
        // external catalogue match.
        "targetExe"
        | "savesPath"
        | "iroriSavesPathFound"
        | "gogSaves"
        | "lastUsedLaunchOption"
        | "iroriNoWine"
        | "iroriLutrisScript"
        | "iroriActions"
        | "iroriLudusaviTitle"
        | "iroriHltbId"
        | "iroriIgdbId"
        | "iroriVndbId"
        | "iroriSteamAppId"
        | "iroriUmuId"
        | "iroriRaGameId"
        | "iroriAureliaSteamMode"
        | "iroriGogLaunchMode" => SettingKeyPolicy::INSTANCE,

        // Wine / Proton / CrossOver / GPTK settings.
        "wineVersion"
        | "autoInstallDxvk"
        | "autoInstallVkd3d"
        | "autoInstallDxvkNvapi"
        | "battlEyeRuntime"
        | "eacRuntime"
        | "enableEsync"
        | "enableFSR"
        | "maxSharpness"
        | "enableMsync"
        | "enableFsync"
        | "iroriNtsync"
        | "enableWineWayland"
        | "enableHDR"
        | "enableWoW64"
        | "iroriProtonPreferSdl"
        | "iroriDllOverrides"
        | "disableUMU"
        | "iroriRetinaMode"
        | "iroriMetalFxDlss"
        | "iroriUseDxmt"
        | "iroriDxmtVersion"
        | "iroriDxvkVersion"
        | "iroriVkd3dVersion"
        | "iroriDescriptorHeap"
        | "iroriDlssUpgrade"
        | "iroriDlssIndicator"
        | "iroriFsr4Upgrade"
        | "iroriFsr4Rdna3Upgrade"
        | "iroriXessUpgrade"
        | "iroriNvidiaReflex"
        | "iroriAutoProxyDlls"
        | "iroriPrefixProfile" => SettingKeyPolicy::WINE,

        // Emulation-only settings.
        "iroriEngine"
        | "iroriEngineVersion"
        | "iroriEngineOptions"
        | "iroriEngineOwnSettings"
        | "iroriExoUseNativeScript" => SettingKeyPolicy::EMULATION,

        _ => SettingKeyPolicy::SHARED,
    }
}

/// Filter `overrides` for `target`, returning the applicable overrides and
/// every omitted key with its [`SettingSkipReason`].
pub fn filter_overrides_for_target(
    overrides: &GameSettingsOverrides,
    target: SettingTransferTarget,
) -> (GameSettingsOverrides, Vec<SkippedSetting>) {
    let mut kept = Map::new();
    let mut skipped = Vec::new();
    for (key, value) in &overrides.0 {
        let policy = setting_key_policy(key);
        if policy.wine_only && !target.uses_wine {
            skipped.push(SkippedSetting {
                key: key.clone(),
                reason: SettingSkipReason::WineOnly,
            });
            continue;
        }
        if policy.emulation_only && !target.is_emulation {
            skipped.push(SkippedSetting {
                key: key.clone(),
                reason: SettingSkipReason::EmulationOnly,
            });
            continue;
        }
        if policy.game_instance_only && !target.same_game {
            skipped.push(SkippedSetting {
                key: key.clone(),
                reason: SettingSkipReason::OtherGame,
            });
            continue;
        }
        kept.insert(key.clone(), value.clone());
    }
    (GameSettingsOverrides(kept), skipped)
}

#[cfg(test)]
mod tests {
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
}
