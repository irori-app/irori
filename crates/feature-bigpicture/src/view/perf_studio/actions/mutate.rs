//! Thin delegates onto `irori_ui::perf::mutate` for `Overlay::PerfStudio`.

use gpui_kit::Context;
use irori_core::{FpsLimitMethod, GameSettings, MangoHudProfile};
use irori_ui::perf::PerfScope;

use crate::view::BigPictureView;

impl BigPictureView {
    fn with_perf_scope<R>(
        &mut self,
        clear_status: bool,
        f: impl FnOnce(&PerfScope, &mut Option<GameSettings>) -> R,
    ) -> R {
        if let Some(st) = self.perf_studio.as_mut() {
            if clear_status {
                st.status_msg = None;
            }
            f(&st.scope, &mut st.game_settings)
        } else {
            let mut none = None;
            f(&PerfScope::Global, &mut none)
        }
    }

    fn finish_perf_mutation(&mut self, restart_needed: bool, cx: &mut Context<Self>) {
        if restart_needed {
            self.enhancer_restart_needed = true;
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(crate) fn set_unified_fps_limit(&mut self, cap: Option<u32>, cx: &mut Context<Self>) {
        self.with_perf_scope(false, |scope, gs| {
            irori_ui::perf::set_unified_fps_limit(scope, gs, cap, cx);
        });
        self.finish_perf_mutation(false, cx);
    }

    pub(crate) fn set_unified_fps_limit_method(
        &mut self,
        method: FpsLimitMethod,
        cx: &mut Context<Self>,
    ) {
        self.with_perf_scope(false, |scope, gs| {
            irori_ui::perf::set_unified_fps_limit_method(scope, gs, method, cx);
        });
        self.finish_perf_mutation(false, cx);
    }

    pub(crate) fn set_rtss_limiter(
        &mut self,
        limiter: irori_core::RtssLimiterOptions,
        cx: &mut Context<Self>,
    ) {
        let scope_game = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.scope.game_id().cloned());
        let b = irori_ui::backend(cx);
        match scope_game {
            None => {
                b.settings.update_app(|app| {
                    app.game.rtss_frame_pacing = limiter.pacing;
                    app.game.rtss_max_precision = limiter.max_precision;
                });
                b.set_rtss_limiter_live(None, limiter);
            }
            Some(id) => {
                if let Some(st) = self.perf_studio.as_mut() {
                    let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                    gs.rtss_frame_pacing = limiter.pacing;
                    gs.rtss_max_precision = limiter.max_precision;
                }
                if let Ok(val) = serde_json::to_value(limiter.pacing) {
                    b.settings
                        .set_game_value(&id, "iroriRtssFramePacing", Some(val));
                }
                b.settings.set_game_value(
                    &id,
                    "iroriRtssMaxPrecision",
                    Some(serde_json::Value::Bool(limiter.max_precision)),
                );
                b.set_rtss_limiter_live(Some(id), limiter);
            }
        }
        cx.notify();
    }

    pub(crate) fn mutate_hud_enabled(&mut self, enable: bool, cx: &mut Context<Self>) {
        self.with_perf_scope(true, |scope, gs| {
            irori_ui::perf::mutate_hud_enabled(scope, gs, enable, cx);
        });
        self.finish_perf_mutation(false, cx);
    }

    pub(crate) fn mutate_hud_profile(
        &mut self,
        sync_fps_limit: bool,
        no_display_update: Option<bool>,
        f: impl FnOnce(&mut MangoHudProfile) + Send + 'static,
        enable_hud: bool,
        cx: &mut Context<Self>,
    ) {
        self.with_perf_scope(true, |scope, gs| {
            irori_ui::perf::mutate_hud_profile(
                scope,
                gs,
                sync_fps_limit,
                no_display_update,
                enable_hud,
                Box::new(f),
                cx,
            );
        });
        self.finish_perf_mutation(false, cx);
    }

    pub(crate) fn mutate_optiscaler_game(
        &mut self,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let effects = self.with_perf_scope(true, |scope, gs| {
            irori_ui::perf::mutate_optiscaler_game(scope, gs, Box::new(f), cx)
        });
        if let Some(task) = effects.optiscaler_sync_task {
            cx.spawn(async move |this, cx| {
                if let Ok(true) = task.await {
                    let _ = this.update(cx, |this, cx| {
                        this.refresh_perf_game_probes(cx);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        self.finish_perf_mutation(effects.restart_needed, cx);
    }

    pub(crate) fn mutate_game_perf(
        &mut self,
        is_vulkan_layer: bool,
        sync_vkbasalt: bool,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let effects = self.with_perf_scope(true, |scope, gs| {
            irori_ui::perf::mutate_game_perf(
                scope,
                gs,
                is_vulkan_layer,
                sync_vkbasalt,
                Box::new(f),
                cx,
            )
        });
        self.finish_perf_mutation(effects.restart_needed, cx);
    }
}
