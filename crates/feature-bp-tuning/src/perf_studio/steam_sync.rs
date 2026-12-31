//! Steam `localconfig.vdf` Launch Options inspection, live sync-state diffing,
//! sidecar flushing, and 1-click controller apply for `Overlay::PerfStudio`.

use crate::picker::PickerKind;
use gpui_kit::{App, Context, SharedString};
use irori_core::{GameId, Runner};
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchScope, merge_into_steam_line,
};
use irori_services_media_tuning::{
    ExistingDllKind, MediaTuningServiceExt as _, OptiscalerInstallParams,
};
use irori_ui::hooks::{SteamLaunchAction, SteamLaunchResult};
use irori_ui::i18n::t;
use irori_ui::models;
pub(crate) use irori_ui_dialogs::perf::steam::{SteamProbeCache, SteamSyncStatus};

use super::{PerfScope, has_mangohud_bin};
use crate::BpTuningView;

pub(crate) fn compose_steam_for_game(
    id: &GameId,
    game_override: Option<&irori_settings_schema::GameSettings>,
    extras: Option<&SteamGameLaunchExtras>,
    cx: &App,
) -> SteamLaunchComposition {
    irori_ui_dialogs::perf::compose_steam_for_game(
        id,
        game_override,
        extras,
        has_mangohud_bin(),
        cx,
    )
}

fn clear_steam_status(st: &mut super::PerfStudioState, status: SteamSyncStatus) {
    st.steam_probe = None;
    st.steam_sync = status;
}

impl BpTuningView {
    /// Probe Steam `localconfig.vdf`, real `SteamGameLaunchExtras`, and local
    /// OptiScaler install/enabled state for the Studio's current scope without
    /// blocking the UI thread.
    #[doc(hidden)]
    pub fn refresh_perf_game_probes(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        let scope_id = st.scope.game_id().cloned();
        st.steam_confirm = None;
        if st.verifying_apply.as_ref() != scope_id.as_ref() {
            st.verifying_apply = None;
            st.exit_after_apply = false;
        }
        st.extras_ready = false;
        st.steam_probe = None;
        st._steam_probe_task = None;
        st._opti_probe_task = None;

        let Some(id) = scope_id else {
            (st.optiscaler_installed, st.optiscaler_enabled) = (None, None);
            (
                st.optiscaler_version,
                st.optiscaler_unmanaged,
                st.optiscaler_anr_fg,
                st.optiscaler_agility_sdk,
            ) = (None, None, false, false);
            st.optiscaler_anticheat.clear();
            st.dlss_status = None;
            st.steam_extras = Default::default();
            return clear_steam_status(st, SteamSyncStatus::NotSteam);
        };

        let b = irori_ui::backend(cx);
        let opti_defaults = st
            .game_settings
            .as_ref()
            .map(|g| g.optiscaler.clone())
            .unwrap_or_else(|| b.settings.game(&id).optiscaler);
        let opti_params = OptiscalerInstallParams::from_defaults(&opti_defaults, false);
        let opti_channel = opti_params.config.channel;
        let opti_proxy = opti_params.config.proxy_dll.file_name().to_string();
        let (opti_id, b_opti) = (id.clone(), b.clone());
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
                let kind = b_opti
                    .inspect_optiscaler_conflict(&opti_id, &opti_proxy, None)
                    .await;
                (kind == ExistingDllKind::Optiscaler).then_some(kind)
            };
            let dlss = b_opti.dlss_game_status(&opti_id).await.ok();
            let extras = b_opti.load_steam_launch_extras(&opti_id).await;
            (local, unmanaged, dlss, extras)
        });
        let expected_opti_id = id.clone();
        st._opti_probe_task = Some(cx.spawn(async move |this, cx| {
            let Ok((local, unmanaged, dlss, extras)) = opti_task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut()
                    && st.scope.game_id() == Some(&expected_opti_id)
                {
                    let manifest = local
                        .as_ref()
                        .ok()
                        .and_then(|s| s.manifest.as_ref())
                        .filter(|m| m.complete);
                    st.optiscaler_installed = Some(manifest.is_some());
                    st.optiscaler_enabled = Some(manifest.is_some_and(|m| m.enabled));
                    st.optiscaler_version = manifest.map(|m| SharedString::from(m.version.clone()));
                    st.optiscaler_anr_fg = manifest
                        .and_then(|m| m.optiscaler.as_ref())
                        .is_some_and(|c| c.enable_anr_fg);
                    st.optiscaler_agility_sdk =
                        local.as_ref().ok().is_some_and(|s| s.agility_sdk.detected);
                    st.optiscaler_anticheat = local
                        .as_ref()
                        .ok()
                        .map(|s| s.anticheat.clone())
                        .unwrap_or_default();
                    st.optiscaler_unmanaged = unmanaged;
                    st.dlss_status = dlss;
                    st.steam_extras = extras;
                    st.extras_ready = true;
                    this.recompute_steam_sync_status(cx);
                    this.finish_verified_exit(cx);
                    cx.notify();
                }
            });
        }));

        if id.runner != Runner::Steam {
            return clear_steam_status(st, SteamSyncStatus::NotSteam);
        }
        let app = models(cx).settings.read(cx).app.clone();
        if app.steam_use_aurelia && app.steam_aurelia_launch {
            return clear_steam_status(st, SteamSyncStatus::AureliaDirect);
        }
        let Some(probe_task) = irori_ui::hooks::steam_launch_state(id.app_name.to_string(), cx)
        else {
            return clear_steam_status(
                st,
                SteamSyncStatus::Unavailable(t("bigpicture.perf.steam_unavailable")),
            );
        };
        st.steam_sync = SteamSyncStatus::Loading;
        st._steam_probe_task = Some(cx.spawn(async move |this, cx| {
            let res = probe_task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut()
                    && st.scope.game_id() == Some(&id)
                {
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
                    this.finish_verified_exit(cx);
                    cx.notify();
                }
            });
        }));
    }

    /// Recompute `st.steam_sync` immediately from the cached `localconfig.vdf`
    /// probe and current in-memory Performance Studio settings.
    pub(crate) fn recompute_steam_sync_status(&mut self, cx: &App) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if !st.extras_ready && matches!(st.steam_sync, SteamSyncStatus::Loading) {
            return;
        }
        if let Some(next) = irori_ui_dialogs::perf::recompute_steam_sync(
            &st.scope,
            st.game_settings.as_ref(),
            &st.steam_extras,
            st.steam_probe.as_ref(),
            has_mangohud_bin(),
            cx,
        ) {
            st.steam_sync = next;
            if let Some(id) = st.verifying_apply.take()
                && st.scope.game_id() == Some(&id)
            {
                if matches!(st.steam_sync, SteamSyncStatus::Synced) {
                    st.set_toast(t("bigpicture.perf.steam_saved_ok"), false);
                } else {
                    st.set_toast(t("bigpicture.perf.steam_out_of_sync"), true);
                }
            }
        }
    }

    fn finish_verified_exit(&mut self, cx: &mut Context<Self>) {
        if let Some(st) = self.perf_studio.as_mut()
            && st.exit_after_apply
            && st.verifying_apply.is_none()
            && st.busy_label.is_none()
        {
            st.exit_after_apply = false;
            if st.steam_sync == SteamSyncStatus::Synced {
                self.host.exit_page_options_to_hero(cx);
            }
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
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            merge_into_steam_line(
                st.steam_probe
                    .as_ref()
                    .and_then(|p| p.current_line.as_deref())
                    .map(str::trim),
                &comp,
                &st.steam_extras,
            )
            .unwrap_or_default(),
        ));
        if let Some(st) = self.perf_studio.as_mut() {
            st.set_toast(t("bigpicture.perf.steam_copied"), false);
        }
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
        cx.notify();
    }

    pub(crate) fn retry_reopen_steam(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        let Some(id) = st.scope.game_id().cloned() else {
            return;
        };
        if st.busy_label.is_some() || id.runner != Runner::Steam {
            return;
        }
        let Some(task) = irori_ui::hooks::apply_steam_launch(
            id.app_name.to_string(),
            SteamLaunchAction::Reopen,
            cx,
        ) else {
            st.set_toast(t("bigpicture.perf.steam_unavailable"), true);
            return;
        };
        st.busy_label = Some(t("bigpicture.perf.steam_reopen"));
        st._install_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut() {
                    st.busy_label = None;
                    if st.scope.game_id() == Some(&id) {
                        if let Err(err) = result {
                            tracing::warn!(%err,"Steam retry failed");
                            this.open_picker(PickerKind::SteamReopen, cx);
                        } else {
                            this.refresh_perf_game_probes(cx);
                        }
                    }
                    cx.notify();
                }
            }) {
                tracing::debug!(%err,"Steam dialog closed");
            }
        }));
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
        let SteamSyncStatus::OutOfSync {
            steam_running,
            can_close_steam,
        } = st.steam_sync
        else {
            return;
        };
        if steam_running && !can_close_steam {
            st.steam_confirm = None;
            st.set_toast(t("bigpicture.perf.steam_deck_note"), true);
            cx.notify();
            return;
        }
        if steam_running && !confirmed {
            st.steam_confirm = Some(1);
            st.status_msg = None;
            cx.notify();
            return;
        }
        st.steam_confirm = None;

        let comp =
            compose_steam_for_game(&id, st.game_settings.as_ref(), Some(&st.steam_extras), cx);
        let next_line = merge_into_steam_line(
            st.steam_probe
                .as_ref()
                .and_then(|p| p.current_line.as_deref())
                .map(str::trim),
            &comp,
            &st.steam_extras,
        );
        irori_ui_dialogs::perf::flush_steam_sidecars(
            &comp,
            &SteamLaunchScope::PerGame(id.clone()),
            st.game_settings.as_ref(),
            cx,
        );

        let Some(apply_task) = irori_ui::hooks::apply_steam_launch(
            id.app_name.to_string(),
            SteamLaunchAction::Apply {
                expected: st.steam_probe.as_ref().and_then(|p| p.current_line.clone()),
                line: next_line,
                restart: steam_running,
            },
            cx,
        ) else {
            if let Some(st) = self.perf_studio.as_mut() {
                st.set_toast(t("bigpicture.perf.steam_unavailable"), true);
            }
            cx.notify();
            return;
        };

        if let Some(st) = self.perf_studio.as_mut() {
            st.busy_label = Some(t("bigpicture.perf.steam_applying"));
            st.status_msg = None;
            st._install_task = Some(cx.spawn(async move |this, cx| {
                let res = apply_task.await;
                let _ = this.update(cx, |this, cx| {
                    let Some(st) = this.perf_studio.as_mut() else {
                        return;
                    };
                    st.busy_label = None;
                    if st.scope.game_id() == Some(&id) {
                        match res {
                            Ok(SteamLaunchResult::SavedButClosed) => {
                                st.exit_after_apply = false;
                                this.refresh_perf_game_probes(cx);
                                this.open_picker(PickerKind::SteamReopen, cx);
                            }
                            Ok(SteamLaunchResult::Complete) => {
                                st.verifying_apply = Some(id.clone());
                                st.steam_probe = None;
                                this.refresh_perf_game_probes(cx);
                            }
                            Err(err) => {
                                st.exit_after_apply = false;
                                st.set_toast(SharedString::from(format!("{err:#}")), true);
                            }
                        }
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }
}
