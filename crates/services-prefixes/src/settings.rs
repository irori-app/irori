//! 3-layer settings inheritance (`Global defaults -> Prefix overrides -> Game overrides`),
//! prefix-inheritable key allowlist, provenance inspection for SettingsForm,
//! and shared-build conflict detection.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_core::{Event, GameId, InstallPlatform, Runner};
use irori_services::extensions::SaveSnapshotHookRef;
use irori_settings_schema::{
    WineInstallation,
    settings::{GameSettings, GameSettingsOverrides},
};
use serde_json::Value;

use crate::Svc;
use crate::registry::{PrefixRecord, folder_name, normalize_prefix_key};

/// Explicit allowlist of `GameSettings` JSON keys that a Wine/Proton prefix
/// can own and pass down to games inside it.
///
/// Explicitly excludes `winePrefix` (prevents recursion) and game-identity keys
/// (`targetExe`, `launcherArgs`, `workingDir`, `iroriRaGameId`, etc.).
pub const PREFIX_INHERITABLE_KEYS: &[&str] = &[
    "wineVersion",
    "enviromentOptions",
    "iroriDllOverrides",
    "autoInstallDxvk",
    "autoInstallVkd3d",
    "autoInstallDxvkNvapi",
    "dxvkVersion",
    "vkd3dVersion",
    "dxvkNvapiVersion",
    "enableEsync",
    "enableFsync",
    "enableMsync",
    "iroriNtsync",
    "enableWineWayland",
    "enableHDR",
    "enableWoW64",
    "iroriProtonPreferSdl",
    "disableUmu",
    "wrapperOptions",
    "useGameMode",
    "showFps",
    "showMangohud",
    "gamescope",
    "nvidiaPrime",
    "preferSystemLibs",
    "useSteamRuntime",
    "iroriDxmt",
    "iroriDxmtVersion",
    "iroriMacDriver",
    "iroriMetalfx",
    "iroriRosetta",
    "iroriWineLog",
    "iroriPrefixProfile",
    "iroriCncDdraw",
];

/// Whether `key` is allowed in a prefix's settings layer.
pub fn is_prefix_inheritable_key(key: &str) -> bool {
    PREFIX_INHERITABLE_KEYS.contains(&key)
}

/// Strip any key not in [`PREFIX_INHERITABLE_KEYS`] (such as `winePrefix` or
/// `targetExe`) from `raw`.
pub fn filter_prefix_overrides(raw: &GameSettingsOverrides) -> GameSettingsOverrides {
    GameSettingsOverrides(
        raw.0
            .iter()
            .filter(|(k, _)| is_prefix_inheritable_key(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    )
}

/// Which layer supplied a setting's effective value for a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingSource {
    /// Inherited from global `AppSettings::game` defaults.
    Default,
    /// Inherited from the game's managed Wine/Proton prefix.
    Prefix {
        prefix_id: String,
        prefix_name: String,
        prefix_path: PathBuf,
    },
    /// Explicitly overridden on the game itself.
    Game {
        /// `true` when the prefix also specifies this key and the game overrides it.
        overrides_prefix: bool,
    },
}

/// Provenance summary for one game's settings UI (`SettingsForm` / `GameSettingsView`).
#[derive(Debug, Clone, PartialEq)]
pub struct GamePrefixProvenance {
    pub prefix_id: Option<String>,
    pub prefix_name: String,
    pub prefix_path: PathBuf,
    pub is_managed: bool,
    pub is_shared: bool,
    pub shared_games: Vec<String>,
    pub prefix_overrides: GameSettingsOverrides,
    /// `Global defaults` with `prefix_overrides` applied (the reset target for
    /// per-game overrides).
    pub base_with_prefix: GameSettings,
    /// Source of every key present in either prefix overrides or game overrides.
    pub sources: HashMap<String, SettingSource>,
}

/// Warning returned when a game overrides `wineVersion` inside a prefix shared
/// by other installed games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedBuildConflict {
    pub prefix_name: String,
    pub other_games: Vec<String>,
}

impl Svc {
    /// Set (`Some`) or clear (`None`) one inheritable setting key on the prefix
    /// at `path`, promoting an unmanaged prefix into `prefixes.json` if needed,
    /// emitting change events for every game using that prefix, and taking an
    /// auto-snapshot if `wineVersion` changed.
    pub async fn update_prefix_settings(
        &self,
        path: &Path,
        key: &str,
        value: Option<Value>,
    ) -> Result<PrefixRecord> {
        anyhow::ensure!(
            is_prefix_inheritable_key(key),
            "Setting '{key}' cannot be stored at the prefix level."
        );
        let prev_wine = self
            .registry()
            .find_by_path(path)
            .and_then(|r| r.settings.0.get("wineVersion").cloned());
        let wine_changing = key == "wineVersion" && prev_wine != value;
        if wine_changing && let Some(hook) = self.extension::<SaveSnapshotHookRef>() {
            hook.0
                .before_prefix_tool(self, path, "wine-version-change")
                .await?;
        }
        let rec = self
            .registry()
            .mutate_or_promote(path, None, |rec| match value {
                Some(v) => rec.settings.set(key, v),
                None => rec.settings.reset(key),
            })?;
        self.notify_prefix_changed(&rec.path);
        Ok(rec)
    }

    /// Replace all prefix-level settings overrides for `path`.
    pub async fn replace_prefix_settings(
        &self,
        path: &Path,
        overrides: GameSettingsOverrides,
    ) -> Result<PrefixRecord> {
        let filtered = filter_prefix_overrides(&overrides);
        let prev_wine = self
            .registry()
            .find_by_path(path)
            .and_then(|r| r.settings.0.get("wineVersion").cloned());
        let next_wine = filtered.0.get("wineVersion").cloned();
        if prev_wine != next_wine
            && let Some(hook) = self.extension::<SaveSnapshotHookRef>()
        {
            hook.0
                .before_prefix_tool(self, path, "wine-version-change")
                .await?;
        }
        let rec = self.registry().mutate_or_promote(path, None, |rec| {
            rec.settings = filtered;
        })?;
        self.notify_prefix_changed(&rec.path);
        Ok(rec)
    }

    /// Compute 3-layer provenance for `id`, or `None` for non-Wine games
    /// (native, Steam, emulation, browser).
    pub fn game_prefix_provenance(&self, id: &GameId) -> Option<GamePrefixProvenance> {
        if id.runner == Runner::Steam || id.runner == Runner::Emulation {
            return None;
        }
        let game = self.game(id)?;
        if game.browser_url.is_some() {
            return None;
        }
        let platform = game
            .installed_platform()
            .unwrap_or(InstallPlatform::Windows);
        if !irori_core::HostPlatform::current().needs_wine(platform) {
            return None;
        }
        let app = self.settings.app();
        let game_overrides = self.settings.overrides(id);
        let effective = self.settings.game(id);
        let raw_prefix_path = irori_runtime::prefix_path(&app, &effective, &game);
        let prefix_path = normalize_prefix_key(&raw_prefix_path);
        let rec = self.registry().find_by_path(&prefix_path);
        let prefix_overrides = rec.as_ref().map(|r| r.settings.clone()).unwrap_or_default();
        let prefix_name = rec
            .as_ref()
            .map(|r| r.name.clone())
            .unwrap_or_else(|| folder_name(&prefix_path));
        let prefix_id = rec.as_ref().map(|r| r.id.clone());

        let mut defaults = app.game.clone();
        defaults.sandbox = app.store_sandbox_for(&id.runner);
        let base_with_prefix = prefix_overrides.apply(&defaults);

        let shared_games = self.games_sharing_prefix(id, &prefix_path);
        let is_shared = !shared_games.is_empty()
            || irori_runtime::prefix_is_shared(&app, &game, &raw_prefix_path)
            || irori_runtime::prefix_is_shared(&app, &game, &prefix_path);

        let mut sources = HashMap::new();
        for key in prefix_overrides.0.keys() {
            if game_overrides.is_overridden(key) {
                sources.insert(
                    key.clone(),
                    SettingSource::Game {
                        overrides_prefix: true,
                    },
                );
            } else {
                sources.insert(
                    key.clone(),
                    SettingSource::Prefix {
                        prefix_id: prefix_id.clone().unwrap_or_default(),
                        prefix_name: prefix_name.clone(),
                        prefix_path: prefix_path.clone(),
                    },
                );
            }
        }
        for key in game_overrides.0.keys() {
            sources.entry(key.clone()).or_insert(SettingSource::Game {
                overrides_prefix: false,
            });
        }

        Some(GamePrefixProvenance {
            prefix_id,
            prefix_name,
            prefix_path,
            is_managed: rec.is_some(),
            is_shared,
            shared_games,
            prefix_overrides,
            base_with_prefix,
            sources,
        })
    }

    /// Check whether setting `next_wine` on `id` overrides the Wine/Proton build
    /// on a prefix shared by other installed games.
    pub fn check_shared_build_override(
        &self,
        id: &GameId,
        next_wine: Option<&WineInstallation>,
    ) -> Option<SharedBuildConflict> {
        let prov = self.game_prefix_provenance(id)?;
        if prov.shared_games.is_empty() {
            return None;
        }
        let target_wine = match next_wine {
            Some(w) => w,
            None => {
                // Check existing per-game override.
                let overrides = self.settings.overrides(id);
                if !overrides.is_overridden("wineVersion") {
                    return None;
                }
                return Some(SharedBuildConflict {
                    prefix_name: prov.prefix_name,
                    other_games: prov.shared_games,
                });
            }
        };
        let base_bin = prov.base_with_prefix.wine_version.bin.trim();
        let next_bin = target_wine.bin.trim();
        if !next_bin.is_empty() && next_bin != base_bin {
            Some(SharedBuildConflict {
                prefix_name: prov.prefix_name,
                other_games: prov.shared_games,
            })
        } else {
            None
        }
    }

    pub(crate) fn notify_prefix_changed(&self, prefix_path: &Path) {
        let canon = normalize_prefix_key(prefix_path);
        let app = self.settings.app();
        let lib = self.library();
        self.sync_registry_defaults();
        for game in lib.all_games() {
            if game.is_dlc || !game.is_installed {
                continue;
            }
            let gid = game.id();
            if gid.runner == Runner::Steam || gid.runner == Runner::Emulation {
                continue;
            }
            let gs = self.settings.game(&gid);
            let p = normalize_prefix_key(&irori_runtime::prefix_path(&app, &gs, game));
            if p == canon {
                self.bus.emit(Event::GameSettingsChanged(gid));
            }
        }
        self.bus.emit(Event::PrefixesChanged);
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
