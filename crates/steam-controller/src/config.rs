//! Atomic JSON persistence for [`SteamControllerConfig`] at
//! `<config>/steam-controller.json`.

use std::path::Path;

use anyhow::Result;
use irori_core::Paths;
use irori_core_io::json_store;

use crate::profile::SteamControllerConfig;

/// Load [`SteamControllerConfig`] from the process-wide [`Paths`] config folder,
/// falling back to [`SteamControllerConfig::default`] when the file is absent
/// or corrupted.
pub fn load_config() -> SteamControllerConfig {
    let Some(paths) = Paths::try_get() else {
        return SteamControllerConfig::default();
    };
    load_config_from(&paths.steam_controller_config())
}

/// Load [`SteamControllerConfig`] from an explicit path (used by offline tests).
pub fn load_config_from(path: &Path) -> SteamControllerConfig {
    json_store::read_or_default(path)
}

/// Persist [`SteamControllerConfig`] atomically to `<config>/steam-controller.json`.
pub fn save_config(cfg: &SteamControllerConfig) -> Result<()> {
    let path = Paths::get().steam_controller_config();
    save_config_to(&path, cfg)
}

/// Persist [`SteamControllerConfig`] atomically to an explicit path.
pub fn save_config_to(path: &Path, cfg: &SteamControllerConfig) -> Result<()> {
    json_store::write(path, cfg)
}
