//! Shared Steam `localconfig.vdf` Launch Options composition, sync-status
//! diffing, and sidecar flushing for Big Picture Performance Studio and
//! Desktop settings. Keeps UI crates decoupled from `store-steam`.

use gpui_kit::{App, SharedString};
use irori_core::{GameId, InstallPlatform, Runner};
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchScope, cached_has_gamemode_bin,
    cached_mako_bin, compose_steam_launch_for_settings_with_extras,
};
use irori_settings_schema::{GameSettings, HudBackend};

use irori_ui::{backend, models};

use super::snapshot::PerfScope;

/// Effective Steam Launch Options sync status for a performance scope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SteamSyncStatus {
    /// Global scope or non-Steam game (no Steam Launch Options sync needed).
    #[default]
    NotSteam,
    /// Steam game configured for Aurelia direct launch (Irori injects env/wrappers directly).
    AureliaDirect,
    /// Reading `localconfig.vdf` and Steam running state off the UI thread.
    Loading,
    /// `localconfig.vdf` matches Irori's composed Launch Options for this game.
    Synced,
    /// `localconfig.vdf` differs from the active performance settings.
    OutOfSync {
        steam_running: bool,
        can_close_steam: bool,
    },
    /// Steam store hook unavailable or `localconfig.vdf` could not be read.
    Unavailable(SharedString),
}

impl SteamSyncStatus {
    pub fn is_out_of_sync(&self) -> bool {
        matches!(self, Self::OutOfSync { .. })
    }
}

/// Cached result of the last async `steam_launch_state` probe for a Steam game.
#[derive(Debug, Clone, Default)]
pub struct SteamProbeCache {
    pub current_line: Option<String>,
    pub steam_running: bool,
    pub can_close_steam: bool,
    pub error: Option<SharedString>,
}

fn normalized_line(line: Option<&str>) -> Option<&str> {
    line.map(str::trim).filter(|s| !s.is_empty())
}

/// Compose Steam Launch Options for `id` using `game_override`, optional
/// preloaded `extras`, and caller-provided `has_mangohud_bin`.
pub fn compose_steam_for_game(
    id: &GameId,
    game_override: Option<&GameSettings>,
    extras: Option<&SteamGameLaunchExtras>,
    has_mangohud_bin: bool,
    cx: &App,
) -> SteamLaunchComposition {
    let app = models(cx).settings.read(cx).app.clone();
    let b = backend(cx);
    let game = game_override
        .cloned()
        .unwrap_or_else(|| b.settings.game(id));
    let fallback_extras;
    let effective_extras = match extras {
        Some(e) => e,
        None => {
            let is_proton_build = b
                .game(id)
                .map(|g| g.default_platform() == InstallPlatform::Windows)
                .unwrap_or(true);
            fallback_extras = SteamGameLaunchExtras {
                is_proton_build,
                has_gamemode_bin: cached_has_gamemode_bin(),
                ..Default::default()
            };
            &fallback_extras
        }
    };
    compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &SteamLaunchScope::PerGame(id.clone()),
        HudBackend::current(),
        has_mangohud_bin,
        cached_mako_bin(),
        effective_extras,
    )
}

/// Compute the next [`SteamSyncStatus`] from `scope`, cached `probe`, and
/// current in-memory settings. Returns `None` if `probe` has not arrived yet
/// (caller keeps its current `Loading` status).
pub fn recompute_steam_sync(
    scope: &PerfScope,
    game_override: Option<&GameSettings>,
    extras: &SteamGameLaunchExtras,
    probe: Option<&SteamProbeCache>,
    has_mangohud_bin: bool,
    cx: &App,
) -> Option<SteamSyncStatus> {
    let PerfScope::Game(id, _) = scope else {
        return Some(SteamSyncStatus::NotSteam);
    };
    if id.runner != Runner::Steam {
        return Some(SteamSyncStatus::NotSteam);
    }
    let app = models(cx).settings.read(cx).app.clone();
    if app.steam_use_aurelia && app.steam_aurelia_launch {
        return Some(SteamSyncStatus::AureliaDirect);
    }
    let probe = probe?;
    if let Some(err) = probe.error.as_ref() {
        return Some(SteamSyncStatus::Unavailable(err.clone()));
    }
    let composed = compose_steam_for_game(id, game_override, Some(extras), has_mangohud_bin, cx);
    let current = normalized_line(probe.current_line.as_deref());
    let merged =
        irori_services::steam_launch_compose::merge_into_steam_line(current, &composed, extras);
    let desired = normalized_line(merged.as_deref());
    Some(if desired == current {
        SteamSyncStatus::Synced
    } else {
        SteamSyncStatus::OutOfSync {
            steam_running: probe.steam_running,
            can_close_steam: probe.can_close_steam,
        }
    })
}

/// Flush sidecar config files (controller remap JSON, vkBasalt config,
/// MangoHud config) referenced by `comp` so Steam launches with valid files on
/// disk immediately.
pub fn flush_steam_sidecars(
    comp: &SteamLaunchComposition,
    scope: &SteamLaunchScope,
    game_override: Option<&GameSettings>,
    cx: &App,
) {
    let b = backend(cx);
    if let Some((profile_id, path)) = comp.controller_file.clone() {
        let ctrl = models(cx).settings.read(cx).app.controller.clone();
        b.spawn_blocking(move || {
            let _ = ctrl.write_profile_file(&profile_id, &path);
        });
    }
    if comp.vkbasalt_file.is_some() {
        let (target_id, vk) = match scope {
            SteamLaunchScope::Global => {
                (None, models(cx).settings.read(cx).app.game.vkbasalt.clone())
            }
            SteamLaunchScope::PerGame(id) => (
                Some(id.clone()),
                game_override
                    .map(|g| g.vkbasalt.clone())
                    .unwrap_or_else(|| b.settings.game(id).vkbasalt),
            ),
        };
        let b_vk = b.clone();
        b.spawn(async move {
            let _ = b_vk.sync_vkbasalt_config(target_id.as_ref(), vk).await;
        });
    }
    let b_hud = b.clone();
    let sidecar = comp
        .mangohud_sidecar
        .as_ref()
        .map(|s| (s.conf_name.clone(), *s.profile.clone()));
    let scope_id = match scope {
        SteamLaunchScope::Global => None,
        SteamLaunchScope::PerGame(id) => Some(id.clone()),
    };
    b.spawn(async move {
        if let Some((conf_name, profile)) = sidecar {
            let res = if conf_name == "global" {
                b_hud
                    .sync_global_mangohud_live(None, Some(profile.no_display))
                    .await
            } else if let Some(id) = scope_id {
                b_hud
                    .sync_game_mangohud_live(&id, &profile, None, Some(profile.no_display))
                    .await
            } else {
                Ok(())
            };
            if let Err(err) = res {
                tracing::debug!(?err, "failed to sync Steam MangoHud sidecar");
            }
        } else if let Err(err) = b_hud.sync_global_mangohud_live(None, None).await {
            tracing::debug!(?err, "failed to sync global MangoHud sidecar for Steam");
        }
    });
}
