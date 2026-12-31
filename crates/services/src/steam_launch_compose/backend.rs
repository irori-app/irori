//! Backend integration and cached binary lookups for Steam Launch Options.

use irori_core::{GameId, Runner};
use irori_runtime::graphics::HostGraphics;
use irori_settings_schema::HudBackend;

use crate::Backend;

use super::{
    SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchScope,
    compose_steam_launch_for_settings_with_extras,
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
            && irori_core_io::host::find_program("gamemoderun")
                .await
                .is_some();
        let gamescope_caps = if cfg!(target_os = "linux") {
            irori_runtime::wrappers::detect_gamescope_caps(&app.gamescope_path).await
        } else {
            irori_runtime::wrappers::GamescopeHelpCaps::default()
        };

        let mut extras = SteamGameLaunchExtras {
            is_proton_build,
            graphics,
            has_gamemode_bin,
            gamescope_caps,
            ..Default::default()
        };

        if !is_proton_build {
            return extras;
        }

        for hook in self.extensions.launch_hooks() {
            hook.steam_launch_extras(self, id, game.as_deref(), &mut extras)
                .await;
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

pub(super) fn steam_mangohud_will_load(
    is_linux: bool,
    hud_backend: irori_settings_schema::HudBackend,
    resolved_hud: &super::ResolvedHud,
    mangohud_fps_cap: Option<u32>,
    vsync_override: bool,
) -> bool {
    is_linux
        && hud_backend == irori_settings_schema::HudBackend::MangoHud
        && (matches!(
            resolved_hud,
            super::ResolvedHud::MangoHudProfile(_) | super::ResolvedHud::MangoHudUserConfig
        ) || (matches!(resolved_hud, super::ResolvedHud::Off)
            && (mangohud_fps_cap.is_some() || vsync_override)))
}

pub(super) fn push_steam_vkbasalt(
    scope: &SteamLaunchScope,
    paths: &irori_core::Paths,
    env_pairs: &mut Vec<(String, String)>,
    features: &mut Vec<super::SteamLaunchFeature>,
) -> (String, std::path::PathBuf) {
    let scope_id = match scope {
        SteamLaunchScope::PerGame(id) => Some(id),
        SteamLaunchScope::Global => None,
    };
    let scope_name = super::vkbasalt_scope_name(scope_id);
    let conf_path = paths.vkbasalt_config_file(&scope_name);
    if let Some(layer_dir) = irori_runtime::mako_env::cached_vkbasalt_extra_implicit_layer_dir() {
        super::push_unique_env(
            env_pairs,
            "VK_ADD_IMPLICIT_LAYER_PATH".into(),
            layer_dir.to_string_lossy().into_owned(),
        );
    }
    super::push_unique_env(env_pairs, "ENABLE_VKBASALT".into(), "1".into());
    super::push_unique_env(
        env_pairs,
        "VKBASALT_CONFIG_FILE".into(),
        conf_path.to_string_lossy().into_owned(),
    );
    features.push(super::SteamLaunchFeature::VkBasalt);
    (scope_name, conf_path)
}
