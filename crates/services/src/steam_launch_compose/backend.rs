//! Backend integration and cached binary lookups for Steam Launch Options.

use std::collections::BTreeMap;

use irori_core::{GameId, HudBackend, Runner};
use irori_reshade::GraphicsMod;
use irori_runtime::graphics::HostGraphics;

use crate::Backend;

use super::{
    SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchScope,
    compose_steam_launch_for_settings_with_extras, normalize_dll_name,
};

impl Backend {
    /// Load per-game Steam Launch Options extras asynchronously off the UI
    /// thread (Proton vs native build detection, ReShade / OptiScaler / Mod DLL
    /// overrides, OptiScaler `PROTON_*` vars, and host graphics adapters).
    pub async fn load_steam_launch_extras(&self, id: &GameId) -> SteamGameLaunchExtras {
        let app = self.settings.app();
        let game = self.game(id);
        let is_proton_build = cfg!(target_os = "linux")
            && id.runner == Runner::Steam
            && game.as_ref().is_some_and(|g| !g.is_linux_native);

        let graphics = if cfg!(target_os = "linux") {
            let app_clone = app.clone();
            self.spawn_blocking(move || HostGraphics::probe(&app_clone))
                .await
                .unwrap_or_default()
        } else {
            HostGraphics::default()
        };

        let has_gamemode_bin = cfg!(target_os = "linux")
            && irori_core::host::find_program("gamemoderun")
                .await
                .is_some();

        let mut extras = SteamGameLaunchExtras {
            is_proton_build,
            graphics,
            has_gamemode_bin,
            ..Default::default()
        };

        if !is_proton_build {
            return extras;
        }

        if let Ok(Some(m)) = crate::reshade::load(GraphicsMod::Reshade, id).await {
            let present = tokio::fs::try_exists(m.dll_path()).await.unwrap_or(false);
            if m.enabled && m.complete && present {
                for dll in &m.overrides {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.active_dll_overrides.push(norm);
                    }
                }
                extras.has_reshade = true;
            } else {
                for dll in &m.overrides {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.inactive_dll_overrides.push(norm);
                    }
                }
            }
        }

        if let Ok(Some(m)) = crate::reshade::load(GraphicsMod::Optiscaler, id).await {
            let present = tokio::fs::try_exists(m.dll_path()).await.unwrap_or(false);
            if m.enabled && m.complete && present {
                let mut opti_env = BTreeMap::new();
                self.optiscaler_launch_env(id, &mut opti_env).await;
                opti_env.remove("WINEDLLOVERRIDES");
                extras.optiscaler_env = opti_env;
                for dll in &m.overrides {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.active_dll_overrides.push(norm);
                    }
                }
                extras.has_optiscaler = true;
            } else {
                for dll in &m.overrides {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.inactive_dll_overrides.push(norm);
                    }
                }
            }
        }

        if let Some(game) = game.as_deref() {
            let mut mods_env = BTreeMap::new();
            self.mods_launch_env(id, game, &mut mods_env).await;
            if let Some(raw) = mods_env.get("WINEDLLOVERRIDES") {
                for entry in raw.split(';') {
                    let names = entry.split('=').next().unwrap_or("");
                    for dll in names.split(',') {
                        if let Some(norm) = normalize_dll_name(dll) {
                            extras.active_dll_overrides.push(norm);
                            extras.has_mod_dlls = true;
                        }
                    }
                }
            }
        }

        extras
    }

    /// Synchronous unified Steam Launch Options snapshot using pre-loaded extras.
    pub fn compose_steam_launch_with_extras_sync(
        &self,
        scope: &SteamLaunchScope,
        has_mangohud_bin: bool,
        mako_bin: Option<&str>,
        extras: &SteamGameLaunchExtras,
    ) -> SteamLaunchComposition {
        let app = self.settings.app();
        let game = match scope {
            SteamLaunchScope::PerGame(id) => self.settings.game(id),
            SteamLaunchScope::Global => app.game.clone(),
        };
        compose_steam_launch_for_settings_with_extras(
            &app,
            &game,
            scope,
            HudBackend::current(),
            has_mangohud_bin,
            mako_bin,
            extras,
        )
    }

    /// Synchronous unified Steam Launch Options snapshot for callers without
    /// async extras (zero blocking I/O).
    pub fn compose_steam_launch_sync(
        &self,
        scope: &SteamLaunchScope,
        has_mangohud_bin: bool,
        mako_bin: Option<&str>,
        extra_mod_args: &[String],
    ) -> SteamLaunchComposition {
        let extras = SteamGameLaunchExtras {
            extra_mod_args: extra_mod_args.to_vec(),
            has_gamemode_bin: cached_has_gamemode_bin(),
            ..Default::default()
        };
        self.compose_steam_launch_with_extras_sync(scope, has_mangohud_bin, mako_bin, &extras)
    }

    /// Async wrapper composing unified Steam Launch Options for `id`.
    pub async fn compose_steam_launch_options(
        &self,
        id: &GameId,
        extra_mod_args: &[String],
    ) -> Option<String> {
        let has_bin = irori_core::host::find_program("mangohud").await.is_some();
        let mut extras = self.load_steam_launch_extras(id).await;
        for arg in extra_mod_args {
            if !extras.extra_mod_args.contains(arg) {
                extras.extra_mod_args.push(arg.clone());
            }
        }
        self.compose_steam_launch_with_extras_sync(
            &SteamLaunchScope::PerGame(id.clone()),
            has_bin,
            cached_mako_bin(),
            &extras,
        )
        .command
    }
}

/// Process-cached lookup for `gamemoderun` on Linux.
pub fn cached_has_gamemode_bin() -> bool {
    static HAS_GAMEMODE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS_GAMEMODE.get_or_init(irori_runtime::has_gamemode_bin)
}

/// Process-cached lookup for `mako-launch` / `mako-run` on Linux.
pub fn cached_mako_bin() -> Option<&'static str> {
    static MAKO_BIN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    MAKO_BIN
        .get_or_init(|| {
            if !cfg!(target_os = "linux") {
                return None;
            }
            let home = dirs::home_dir().unwrap_or_default();
            irori_runtime::graphics::find_mako(&irori_runtime::env::HostEnv::current(), &home)
                .map(|p| p.to_string_lossy().into_owned())
        })
        .as_deref()
}
