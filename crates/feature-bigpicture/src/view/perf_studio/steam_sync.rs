//! Steam `localconfig.vdf` Launch Options inspection, live sync-state diffing,
//! sidecar flushing, and 1-click controller apply for `Overlay::PerfStudio`.

use gpui_kit::{App, Context, SharedString};
use irori_core::{GameId, Runner};
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchScope,
};
use irori_ui::i18n::t;
use irori_ui::models;
pub(crate) use irori_ui::perf::steam::{SteamProbeCache, SteamSyncStatus};

use super::{PerfScope, has_mangohud_bin};
use crate::view::BigPictureView;

pub(crate) fn compose_steam_for_game(
    id: &GameId,
    game_override: Option<&irori_core::GameSettings>,
    extras: Option<&SteamGameLaunchExtras>,
    cx: &App,
) -> SteamLaunchComposition {
    irori_ui::perf::compose_steam_for_game(id, game_override, extras, has_mangohud_bin(), cx)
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
        let Some(probe_task) = irori_ui::hooks::steam_launch_state(app_id, cx) else {
            st.steam_probe = None;
            st.steam_sync = SteamSyncStatus::Unavailable(t("bigpicture.perf.steam_unavailable"));
            return;
        };
        st.steam_sync = SteamSyncStatus::Loading;
        let expected_id = id;
        st._steam_probe_task = Some(cx.spawn(async move |this, cx| {
            let res = probe_task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(st) = this.perf_studio.as_mut() else {
                    return;
                };
                if st.scope.game_id() != Some(&expected_id) {
                    return;
                }
                st.steam_probe = Some(match res {
                    Ok(state) => SteamProbeCache {
                        current_line: state.line,
                        steam_running: state.steam_running,
                        can_close_steam: state.can_close_steam,
                        error: None,
                    },
                    Err(err) => SteamProbeCache {
                        current_line: None,
                        steam_running: false,
                        can_close_steam: false,
                        error: Some(SharedString::from(format!("{err:#}"))),
                    },
                });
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
        if let Some(next) = irori_ui::perf::recompute_steam_sync(
            &st.scope,
            st.game_settings.as_ref(),
            &st.steam_extras,
            st.steam_probe.as_ref(),
            has_mangohud_bin(),
            cx,
        ) {
            st.steam_sync = next;
        }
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

        irori_ui::perf::flush_steam_sidecars(
            &comp,
            &SteamLaunchScope::PerGame(id.clone()),
            st.game_settings.as_ref(),
            cx,
        );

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
            let expected_id = id;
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
