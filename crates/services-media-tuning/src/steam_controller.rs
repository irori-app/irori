//! Native Valve Steam Controller service lifecycle hosted in Layer 4b
//! (`irori-services-media-tuning`), coordinating per-game launch/exit hooks,
//! Linux bubblewrap hidraw exclusion, `SDL_JOYSTICK_HIDAPI_STEAM=0` injection,
//! and clean yielding when external `scc-daemon` is assigned to a game.

use std::collections::BTreeMap;

use anyhow::Result;
use irori_core::GameId;
use irori_gamepad::{SteamControllerDaemon, SteamHidStatus};
use irori_settings_schema::GameSettings;
use irori_steam_controller::{SteamControllerConfig, load_config, save_config};
use parking_lot::Mutex;

use crate::Svc;

/// Per-backend Steam Controller manager stored via `Backend::get_or_init_extension`.
pub(crate) struct SteamControllerService {
    daemon: SteamControllerDaemon,
    config: Mutex<SteamControllerConfig>,
    active_game: Mutex<Option<GameId>>,
}

impl SteamControllerService {
    pub(crate) fn new() -> Self {
        let cfg = load_config();
        let daemon = SteamControllerDaemon::new(cfg.clone());
        daemon.reprobe();
        let svc = Self {
            daemon,
            config: Mutex::new(cfg),
            active_game: Mutex::new(None),
        };
        svc.sync_sandbox_exclusions();
        svc
    }

    pub(crate) fn config(&self) -> SteamControllerConfig {
        self.config.lock().clone()
    }

    pub(crate) fn set_config(&self, next: SteamControllerConfig) -> Result<()> {
        save_config(&next)?;
        *self.config.lock() = next.clone();
        self.daemon.apply_config(next);
        self.sync_sandbox_exclusions();
        Ok(())
    }

    pub(crate) fn status(&self) -> SteamHidStatus {
        self.daemon.status()
    }

    pub(crate) fn toggle_desktop_mode(&self) {
        self.daemon.toggle_desktop_mode();
    }

    pub(crate) fn trigger_haptic(&self, left: bool) {
        self.daemon.trigger_haptic(left);
    }

    pub(crate) fn reprobe(&self) {
        self.daemon.reprobe();
        self.sync_sandbox_exclusions();
    }

    /// Inject `SDL_JOYSTICK_HIDAPI_STEAM=0` when native Steam Controller mode is
    /// enabled and configured to suppress in-game SDL HIDAPI contention.
    pub(crate) fn apply_launch_env(
        &self,
        settings: Option<&GameSettings>,
        env: &mut BTreeMap<String, String>,
    ) {
        if has_external_scc_profile(settings) {
            return;
        }
        let cfg = self.config.lock().clone();
        if cfg.native_enabled && cfg.disable_sdl_hidapi_steam {
            env.insert("SDL_JOYSTICK_HIDAPI_STEAM".to_owned(), "0".to_owned());
        }
    }

    /// Activate native Steam Controller game mode before spawning a game,
    /// yielding cleanly whenever an external `scc-daemon` profile is assigned.
    pub(crate) fn before_game_spawn(&self, id: &GameId, settings: &GameSettings) {
        if has_external_scc_profile(Some(settings)) {
            tracing::debug!(
                game = %id.key(),
                profile = ?settings.sc_controller_profile,
                "yielding native Steam Controller HID mode to external scc-daemon profile"
            );
            return;
        }
        let cfg = self.config.lock().clone();
        if !cfg.native_enabled {
            return;
        }
        if self.daemon.start_game_session(id.key()) {
            *self.active_game.lock() = Some(id.clone());
            self.sync_sandbox_exclusions();
        }
    }

    /// End the active game session and restore desktop/lizard mode.
    pub(crate) fn end_game_session(&self, id: &GameId) {
        let mut active = self.active_game.lock();
        if active.as_ref() == Some(id) {
            *active = None;
            drop(active);
            self.daemon.end_game_session();
            self.sync_sandbox_exclusions();
        }
    }

    /// Restore hardware lizard mode and clear sandbox hidraw exclusions on shutdown.
    pub(crate) fn shutdown(&self) {
        *self.active_game.lock() = None;
        self.daemon.shutdown();
        irori_runtime::sandbox::set_excluded_hidraw_devices(Vec::new());
    }

    fn sync_sandbox_exclusions(&self) {
        let cfg = self.config.lock().clone();
        if cfg.native_enabled && cfg.hide_hidraw_in_sandbox {
            let paths = self.daemon.hidraw_paths_to_exclude();
            irori_runtime::sandbox::set_excluded_hidraw_devices(paths);
        } else {
            irori_runtime::sandbox::set_excluded_hidraw_devices(Vec::new());
        }
    }
}

fn has_external_scc_profile(settings: Option<&GameSettings>) -> bool {
    settings.is_some_and(|s| {
        s.sc_controller_profile
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
    })
}

impl Svc {
    pub(crate) fn steam_controller_config(&self) -> SteamControllerConfig {
        self.steam_controller().config()
    }

    pub(crate) fn set_steam_controller_config(&self, next: SteamControllerConfig) -> Result<()> {
        self.steam_controller().set_config(next)
    }

    pub(crate) fn steam_controller_status(&self) -> SteamHidStatus {
        self.steam_controller().status()
    }

    pub(crate) fn toggle_steam_controller_desktop_mode(&self) {
        self.steam_controller().toggle_desktop_mode();
    }

    pub(crate) fn trigger_steam_controller_haptic(&self, left: bool) {
        self.steam_controller().trigger_haptic(left);
    }

    pub(crate) fn reprobe_steam_controller(&self) {
        self.steam_controller().reprobe();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;

    #[test]
    fn launch_env_injects_sdl_flag_only_when_native_enabled_and_not_yielding_to_scc() {
        let svc = SteamControllerService::new();
        let mut env = BTreeMap::new();
        let mut gs = GameSettings::default();

        // Off by default: never touches env.
        svc.apply_launch_env(Some(&gs), &mut env);
        assert!(!env.contains_key("SDL_JOYSTICK_HIDAPI_STEAM"));

        // Enable native mode in memory.
        {
            let mut cfg = svc.config.lock();
            cfg.native_enabled = true;
            cfg.disable_sdl_hidapi_steam = true;
        }
        svc.apply_launch_env(Some(&gs), &mut env);
        assert_eq!(
            env.get("SDL_JOYSTICK_HIDAPI_STEAM").map(String::as_str),
            Some("0")
        );

        // External scc-daemon profile assigned -> yields cleanly.
        env.clear();
        gs.sc_controller_profile = Some("Desktop".to_owned());
        svc.apply_launch_env(Some(&gs), &mut env);
        assert!(!env.contains_key("SDL_JOYSTICK_HIDAPI_STEAM"));

        let id = GameId::new(Runner::Sideload, "test-game");
        svc.before_game_spawn(&id, &gs);
        assert!(svc.active_game.lock().is_none());

        // Shutdown always clears bubblewrap hidraw exclusions.
        irori_runtime::sandbox::set_excluded_hidraw_devices(vec![std::path::PathBuf::from(
            "/dev/hidraw99",
        )]);
        assert!(!irori_runtime::sandbox::excluded_hidraw_devices().is_empty());
        svc.shutdown();
        assert!(irori_runtime::sandbox::excluded_hidraw_devices().is_empty());
    }
}
