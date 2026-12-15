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

use super::{PerfScope, has_mangohud_bin};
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
    pub(crate) fn is_out_of_sync(&self) -> bool {
        matches!(self, Self::OutOfSync { .. })
    }
}

/// Cached result of the last async `steam_launch_state` probe for a Steam game.
#[derive(Debug, Clone, Default)]
pub(crate) struct SteamProbeCache {
    pub(crate) current_line: Option<String>,
    pub(crate) steam_running: bool,
    pub(crate) can_close_steam: bool,
    pub(crate) error: Option<SharedString>,
}

fn normalized_line(line: Option<&str>) -> Option<&str> {
    line.map(str::trim).filter(|s| !s.is_empty())
}

pub(crate) fn compose_steam_for_game(
    id: &GameId,
    game_override: Option<&irori_core::GameSettings>,
    extras: Option<&irori_services::steam_launch_compose::SteamGameLaunchExtras>,
    cx: &App,
) -> SteamLaunchComposition {
    let app = models(cx).settings.read(cx).app.clone();
    let backend = irori_ui::backend(cx);
    let game = game_override
        .cloned()
        .unwrap_or_else(|| backend.settings.game(id));
    let fallback_extras;
    let effective_extras = match extras {
        Some(e) => e,
        None => {
            let is_proton_build = backend
                .game(id)
                .map(|g| g.default_platform() == irori_core::InstallPlatform::Windows)
                .unwrap_or(true);
            fallback_extras = irori_services::steam_launch_compose::SteamGameLaunchExtras {
                is_proton_build,
                has_gamemode_bin: irori_services::steam_launch_compose::cached_has_gamemode_bin(),
                ..Default::default()
            };
            &fallback_extras
        }
    };
    irori_services::steam_launch_compose::compose_steam_launch_for_settings_with_extras(
        &app,
        &game,
        &SteamLaunchScope::PerGame(id.clone()),
        irori_core::HudBackend::current(),
        has_mangohud_bin(),
        cached_mako_bin(),
        effective_extras,
    )
}

impl BigPictureView {
    /// Probe Steam `localconfig.vdf`, real `SteamGameLaunchExtras`, and local
    /// OptiScaler install/enabled state for the Studio's current scope without
    /// blocking the UI thread.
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
            st.optiscaler_enabled = None;
            st.optiscaler_version = None;
            st.optiscaler_unmanaged = None;
            st.steam_extras = Default::default();
            st.steam_probe = None;
            st.steam_sync = SteamSyncStatus::NotSteam;
            return;
        };

        // 1. Local OptiScaler manifest status + unmanaged/manual install probe + real Steam launch extras.
        let b = irori_ui::backend(cx);
        let opti_defaults = st
            .game_settings
            .as_ref()
            .map(|g| g.optiscaler.clone())
            .unwrap_or_else(|| b.settings.game(&id).optiscaler);
        let opti_params =
            irori_services::OptiscalerInstallParams::from_defaults(&opti_defaults, false);
        let opti_channel = opti_params.config.channel;
        let opti_proxy = opti_params.config.proxy_dll.file_name().to_string();
        let opti_id = id.clone();
        let b_opti = b.clone();
        let opti_task = b.spawn(async move {
            let local = b_opti
                .optiscaler_local_status(&opti_id, opti_channel, None)
                .await;
            let managed = local
                .as_ref()
                .ok()
                .and_then(|s| s.manifest.as_ref())
                .is_some_and(|m| m.complete);
            let unmanaged = if managed {
                None
            } else {
                match b_opti
                    .inspect_optiscaler_conflict(&opti_id, &opti_proxy, None)
                    .await
                {
                    irori_services::ExistingDllKind::Optiscaler => {
                        Some(irori_services::ExistingDllKind::Optiscaler)
                    }
                    _ => None,
                }
            };
            let extras = b_opti.load_steam_launch_extras(&opti_id).await;
            (local, unmanaged, extras)
        });
        let expected_opti_id = id.clone();
        st._opti_probe_task = Some(cx.spawn(async move |this, cx| {
            let Ok((local, unmanaged, extras)) = opti_task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut()
                    && st.scope.game_id() == Some(&expected_opti_id)
                {
                    match local {
                        Ok(status) => {
                            let manifest = status.manifest.as_ref().filter(|m| m.complete);
                            st.optiscaler_installed = Some(manifest.is_some());
                            st.optiscaler_enabled = Some(manifest.is_some_and(|m| m.enabled));
                            st.optiscaler_version =
                                manifest.map(|m| SharedString::from(m.version.clone()));
                        }
                        Err(_) => {
                            st.optiscaler_installed = Some(false);
                            st.optiscaler_enabled = Some(false);
                            st.optiscaler_version = None;
                        }
                    }
                    st.optiscaler_unmanaged = unmanaged;
                    st.steam_extras = extras;
                    this.recompute_steam_sync_status(cx);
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
        let composed =
            compose_steam_for_game(id, st.game_settings.as_ref(), Some(&st.steam_extras), cx);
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

    /// Copy composed Steam Launch Options to clipboard (used on Steam Deck Game
    /// Mode where restarting Steam would terminate the Gamescope session).
    pub(crate) fn copy_steam_launch_options(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.perf_studio.as_ref() else {
            return;
        };
        let PerfScope::Game(ref id, _) = st.scope else {
            return;
        };
        let comp =
            compose_steam_for_game(id, st.game_settings.as_ref(), Some(&st.steam_extras), cx);
        let text = comp.command.unwrap_or_default();
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
        if let Some(st) = self.perf_studio.as_mut() {
            let msg = (t("bigpicture.perf.steam_copied"), false);
            st.status_msg = Some(msg.clone());
            st.pending_toast = Some(msg);
        }
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        cx.notify();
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
            let msg = (t("bigpicture.perf.steam_deck_note"), true);
            st.status_msg = Some(msg.clone());
            st.pending_toast = Some(msg);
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

        let comp =
            compose_steam_for_game(&id, st.game_settings.as_ref(), Some(&st.steam_extras), cx);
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
        let sidecar_profile = comp.mangohud_sidecar.map(|s| *s.profile);
        b.spawn(async move {
            if let Some(profile) = sidecar_profile {
                let _ = b_hud
                    .sync_game_mangohud_live(&id_hud, &profile, None, None)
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
                let msg = (t("bigpicture.perf.steam_unavailable"), true);
                st.status_msg = Some(msg.clone());
                st.pending_toast = Some(msg);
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
                                let msg = (t("bigpicture.perf.steam_saved_ok"), false);
                                st.status_msg = Some(msg.clone());
                                st.pending_toast = Some(msg);
                            }
                        }
                        Err(err) => {
                            let msg = (SharedString::from(format!("{err:#}")), true);
                            st.status_msg = Some(msg.clone());
                            st.pending_toast = Some(msg);
                        }
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }
}
