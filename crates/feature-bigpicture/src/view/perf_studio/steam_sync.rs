//! Steam `localconfig.vdf` Launch Options inspection, live sync-state diffing,
//! sidecar flushing, and 1-click controller apply (close Steam, write config,
//! relaunch Steam silently in the background) for `Overlay::PerfStudio`.

use gpui_kit::{App, Context, SharedString};
use irori_core::{GameId, Runner};
use irori_services::steam_launch_compose::{
    SteamLaunchComposition, SteamLaunchScope, cached_mako_bin,
};
use irori_ui::i18n::t;
use irori_ui::models;

use super::PerfScope;
use crate::view::BigPictureView;

/// Effective Steam Launch Options sync status for the Studio's active scope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum SteamSyncStatus {
    /// Global scope or non-Steam game (no Steam Launch Options sync needed).
    #[default]
    NotSteam,
    /// Steam game configured for Aurelia direct launch (Irori injects env/wrappers directly).
    AureliaDirect,
    /// Reading `localconfig.vdf` and Steam running state off the UI thread.
    Loading,
    /// `localconfig.vdf` matches Irori's composed Launch Options for this game.
    Synced,
    /// `localconfig.vdf` differs from the active Performance Studio settings.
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
pub(crate) struct SteamProbeCache {
    pub current_line: Option<String>,
    pub steam_running: bool,
    pub can_close_steam: bool,
    pub error: Option<SharedString>,
}

fn normalized_line(line: Option<&str>) -> Option<&str> {
    line.map(str::trim).filter(|s| !s.is_empty())
}

fn cached_has_mangohud_bin() -> bool {
    static HAS_BIN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS_BIN.get_or_init(|| cfg!(target_os = "linux") && which::which("mangohud").is_ok())
}

pub(crate) fn compose_steam_for_game(
    id: &GameId,
    game_override: Option<&irori_core::GameSettings>,
    cx: &App,
) -> SteamLaunchComposition {
    let app = models(cx).settings.read(cx).app.clone();
    let backend = irori_ui::backend(cx);
    let game = game_override
        .cloned()
        .unwrap_or_else(|| backend.settings.game(id));
    let is_proton_build = backend
        .game(id)
        .map(|g| g.default_platform() == irori_core::InstallPlatform::Windows)
        .unwrap_or(true);
    let extras = irori_services::steam_launch_compose::SteamGameLaunchExtras {
        is_proton_build,
        has_gamemode_bin: irori_services::steam_launch_compose::cached_has_gamemode_bin(),
        ..Default::default()
    };
    irori_services::steam_launch_compose::compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &SteamLaunchScope::PerGame(id.clone()),
        irori_core::HudBackend::current(),
        cached_has_mangohud_bin(),
        cached_mako_bin(),
        &extras,
    )
}

impl BigPictureView {
    /// Probe Steam `localconfig.vdf` and local OptiScaler install state for the
    /// Studio's current scope without blocking the UI thread.
    pub(crate) fn refresh_perf_game_probes(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        let scope_id = st.scope.game_id().cloned();
        st.steam_confirm = None;
        st._steam_probe_task = None;
        st._opti_probe_task = None;

        let Some(id) = scope_id else {
            st.optiscaler_installed = None;
            st.steam_probe = None;
            st.steam_sync = SteamSyncStatus::NotSteam;
            return;
        };

        // 1. Local OptiScaler manifest status (zero network or directory scans).
        let b = irori_ui::backend(cx);
        let opti_id = id.clone();
        let b_opti = b.clone();
        let opti_task = b.spawn(async move { b_opti.is_optiscaler_installed(&opti_id).await });
        let expected_opti_id = id.clone();
        st._opti_probe_task = Some(cx.spawn(async move |this, cx| {
            let installed = opti_task.await.ok();
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut()
                    && st.scope.game_id() == Some(&expected_opti_id)
                {
                    st.optiscaler_installed = installed;
                    cx.notify();
                }
            });
        }));

        // 2. Steam Launch Options probe (only for Steam games not using Aurelia launch).
        if id.runner != Runner::Steam {
            st.steam_probe = None;
            st.steam_sync = SteamSyncStatus::NotSteam;
            return;
        }
        let app = models(cx).settings.read(cx).app.clone();
        if app.steam_use_aurelia && app.steam_aurelia_launch {
            st.steam_probe = None;
            st.steam_sync = SteamSyncStatus::AureliaDirect;
            return;
        }
        let app_id = id.app_name.to_string();
        let Some(probe_task) = irori_ui::hooks::steam_launch_state(app_id.clone(), cx) else {
            st.steam_probe = None;
            st.steam_sync = SteamSyncStatus::Unavailable(t("bigpicture.perf.steam_unavailable"));
            return;
        };
        st.steam_sync = SteamSyncStatus::Loading;
        let expected_id = id.clone();
        st._steam_probe_task = Some(cx.spawn(async move |this, cx| {
            let res = probe_task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(st) = this.perf_studio.as_mut() else {
                    return;
                };
                if st.scope.game_id() != Some(&expected_id) {
                    return;
                }
                match res {
                    Ok(state) => {
                        st.steam_probe = Some(SteamProbeCache {
                            current_line: state.line,
                            steam_running: state.steam_running,
                            can_close_steam: state.can_close_steam,
                            error: None,
                        });
                    }
                    Err(err) => {
                        st.steam_probe = Some(SteamProbeCache {
                            current_line: None,
                            steam_running: false,
                            can_close_steam: false,
                            error: Some(SharedString::from(format!("{err:#}"))),
                        });
                    }
                }
                this.recompute_steam_sync_status(cx);
                cx.notify();
            });
        }));
    }

    /// Recompute `st.steam_sync` immediately from the cached `localconfig.vdf`
    /// probe and current in-memory Performance Studio settings.
    pub(crate) fn recompute_steam_sync_status(&mut self, cx: &App) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        let PerfScope::Game(ref id, _) = st.scope else {
            st.steam_sync = SteamSyncStatus::NotSteam;
            return;
        };
        if id.runner != Runner::Steam {
            st.steam_sync = SteamSyncStatus::NotSteam;
            return;
        }
        let app = models(cx).settings.read(cx).app.clone();
        if app.steam_use_aurelia && app.steam_aurelia_launch {
            st.steam_sync = SteamSyncStatus::AureliaDirect;
            return;
        }
        let Some(probe) = st.steam_probe.as_ref() else {
            return;
        };
        if let Some(err) = probe.error.as_ref() {
            st.steam_sync = SteamSyncStatus::Unavailable(err.clone());
            return;
        }
        let composed = compose_steam_for_game(id, st.game_settings.as_ref(), cx);
        let desired = normalized_line(composed.command.as_deref());
        let current = normalized_line(probe.current_line.as_deref());
        st.steam_sync = if desired == current {
            SteamSyncStatus::Synced
        } else {
            SteamSyncStatus::OutOfSync {
                steam_running: probe.steam_running,
                can_close_steam: probe.can_close_steam,
            }
        };
    }

    /// Trigger `Apply to Steam`: if Steam is running, open the inline 10-foot
    /// confirmation first unless `confirmed` is true.
    pub(crate) fn trigger_perf_steam_apply(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if st.busy_label.is_some() {
            return;
        }
        let PerfScope::Game(id, _) = st.scope.clone() else {
            return;
        };
        if id.runner != Runner::Steam {
            return;
        }
        let (steam_running, can_close_steam) = match st.steam_sync {
            SteamSyncStatus::OutOfSync {
                steam_running,
                can_close_steam,
            } => (steam_running, can_close_steam),
            _ => return,
        };
        if steam_running && !can_close_steam {
            st.steam_confirm = None;
            st.status_msg = Some((t("bigpicture.perf.steam_deck_note"), true));
            cx.notify();
            return;
        }
        if steam_running && !confirmed {
            st.steam_confirm = Some(0);
            st.status_msg = None;
            cx.notify();
            return;
        }
        st.steam_confirm = None;

        let comp = compose_steam_for_game(&id, st.game_settings.as_ref(), cx);
        let next_line = comp.command.clone();
        let app_id = id.app_name.to_string();

        // Flush sidecar config files referenced by the Steam command so Steam
        // launches with valid files on disk immediately.
        let b = irori_ui::backend(cx);
        if let Some((profile_id, path)) = comp.controller_file.clone() {
            let ctrl = models(cx).settings.read(cx).app.controller.clone();
            b.spawn_blocking(move || {
                let _ = ctrl.write_profile_file(&profile_id, &path);
            });
        }
        if comp.vkbasalt_file.is_some() {
            let vk = st
                .game_settings
                .as_ref()
                .map(|g| g.vkbasalt.clone())
                .unwrap_or_else(|| b.settings.game(&id).vkbasalt);
            let b_vk = b.clone();
            let id_vk = id.clone();
            b.spawn(async move {
                let _ = b_vk.sync_vkbasalt_config(Some(&id_vk), vk).await;
            });
        }
        let b_hud = b.clone();
        let id_hud = id.clone();
        let gs_hud = st
            .game_settings
            .clone()
            .unwrap_or_else(|| b.settings.game(&id));
        b.spawn(async move {
            if gs_hud.game_hud.mode == irori_core::GameHudMode::Custom
                && let Some(profile) = gs_hud.game_hud.custom_mangohud.as_ref()
            {
                let _ = b_hud
                    .sync_game_mangohud_live(&id_hud, profile, None, None)
                    .await;
            } else {
                let _ = b_hud.sync_global_mangohud_live(None, None).await;
            }
        });

        let Some(apply_task) = irori_ui::hooks::apply_steam_launch(
            app_id,
            next_line.clone(),
            steam_running,
            steam_running,
            cx,
        ) else {
            if let Some(st) = self.perf_studio.as_mut() {
                st.status_msg = Some((t("bigpicture.perf.steam_unavailable"), true));
            }
            cx.notify();
            return;
        };

        if let Some(st) = self.perf_studio.as_mut() {
            st.busy_label = Some(t("bigpicture.perf.steam_applying"));
            st.status_msg = None;
            let expected_id = id.clone();
            st._install_task = Some(cx.spawn(async move |this, cx| {
                let res = apply_task.await;
                let _ = this.update(cx, |this, cx| {
                    let Some(st) = this.perf_studio.as_mut() else {
                        return;
                    };
                    st.busy_label = None;
                    if st.scope.game_id() != Some(&expected_id) {
                        cx.notify();
                        return;
                    }
                    match res {
                        Ok(()) => {
                            st.steam_probe = Some(SteamProbeCache {
                                current_line: next_line,
                                steam_running,
                                can_close_steam,
                                error: None,
                            });
                            this.recompute_steam_sync_status(cx);
                            if let Some(st) = this.perf_studio.as_mut() {
                                st.status_msg = Some((t("bigpicture.perf.steam_saved_ok"), false));
                            }
                        }
                        Err(err) => {
                            st.status_msg = Some((SharedString::from(format!("{err:#}")), true));
                        }
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }
}
