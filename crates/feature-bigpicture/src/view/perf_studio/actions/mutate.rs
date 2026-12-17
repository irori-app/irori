//! Thin delegates onto `irori_ui::perf::mutate` for `Overlay::PerfStudio`.

use gpui_kit::Context;
use irori_core::{FpsLimitMethod, GameSettings, MangoHudProfile};
use irori_ui::perf::PerfScope;

use crate::view::BigPictureView;

impl BigPictureView {
    pub(crate) fn set_unified_fps_limit(&mut self, cap: Option<u32>, cx: &mut Context<Self>) {
        if let Some(st) = self.perf_studio.as_mut() {
            irori_ui::perf::set_unified_fps_limit(&st.scope, &mut st.game_settings, cap, cx);
        } else {
            let mut none = None;
            irori_ui::perf::set_unified_fps_limit(&PerfScope::Global, &mut none, cap, cx);
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(crate) fn set_unified_fps_limit_method(
        &mut self,
        method: FpsLimitMethod,
        cx: &mut Context<Self>,
    ) {
        if let Some(st) = self.perf_studio.as_mut() {
            irori_ui::perf::set_unified_fps_limit_method(
                &st.scope,
                &mut st.game_settings,
                method,
                cx,
            );
        } else {
            let mut none = None;
            irori_ui::perf::set_unified_fps_limit_method(&PerfScope::Global, &mut none, method, cx);
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(crate) fn mutate_hud_enabled(&mut self, enable: bool, cx: &mut Context<Self>) {
        if let Some(st) = self.perf_studio.as_mut() {
            st.status_msg = None;
            irori_ui::perf::mutate_hud_enabled(&st.scope, &mut st.game_settings, enable, cx);
        } else {
            let mut none = None;
            irori_ui::perf::mutate_hud_enabled(&PerfScope::Global, &mut none, enable, cx);
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(crate) fn mutate_hud_profile(
        &mut self,
        sync_fps_limit: bool,
        no_display_update: Option<bool>,
        f: impl FnOnce(&mut MangoHudProfile) + Send + 'static,
        enable_hud: bool,
        cx: &mut Context<Self>,
    ) {
        self.mutate_hud_profile_boxed(
            sync_fps_limit,
            no_display_update,
            enable_hud,
            Box::new(f),
            cx,
        );
    }

    pub(crate) fn mutate_hud_profile_boxed(
        &mut self,
        sync_fps_limit: bool,
        no_display_update: Option<bool>,
        enable_hud: bool,
        f: Box<dyn FnOnce(&mut MangoHudProfile) + Send>,
        cx: &mut Context<Self>,
    ) {
        if let Some(st) = self.perf_studio.as_mut() {
            st.status_msg = None;
            irori_ui::perf::mutate_hud_profile(
                &st.scope,
                &mut st.game_settings,
                sync_fps_limit,
                no_display_update,
                enable_hud,
                f,
                cx,
            );
        } else {
            let mut none = None;
            irori_ui::perf::mutate_hud_profile(
                &PerfScope::Global,
                &mut none,
                sync_fps_limit,
                no_display_update,
                enable_hud,
                f,
                cx,
            );
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(crate) fn mutate_optiscaler_game(
        &mut self,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.mutate_optiscaler_game_boxed(Box::new(f), cx);
    }

    pub(crate) fn mutate_optiscaler_game_boxed(
        &mut self,
        f: Box<dyn FnOnce(&mut GameSettings) + Send>,
        cx: &mut Context<Self>,
    ) {
        let effects = if let Some(st) = self.perf_studio.as_mut() {
            st.status_msg = None;
            irori_ui::perf::mutate_optiscaler_game(&st.scope, &mut st.game_settings, f, cx)
        } else {
            let mut none = None;
            irori_ui::perf::mutate_optiscaler_game(&PerfScope::Global, &mut none, f, cx)
        };
        if effects.restart_needed {
            self.enhancer_restart_needed = true;
        }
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
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(crate) fn mutate_game_perf(
        &mut self,
        is_vulkan_layer: bool,
        sync_vkbasalt: bool,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.mutate_game_perf_boxed(is_vulkan_layer, sync_vkbasalt, Box::new(f), cx);
    }

    pub(crate) fn mutate_game_perf_boxed(
        &mut self,
        is_vulkan_layer: bool,
        sync_vkbasalt: bool,
        f: Box<dyn FnOnce(&mut GameSettings) + Send>,
        cx: &mut Context<Self>,
    ) {
        let effects = if let Some(st) = self.perf_studio.as_mut() {
            st.status_msg = None;
            irori_ui::perf::mutate_game_perf(
                &st.scope,
                &mut st.game_settings,
                is_vulkan_layer,
                sync_vkbasalt,
                f,
                cx,
            )
        } else {
            let mut none = None;
            irori_ui::perf::mutate_game_perf(
                &PerfScope::Global,
                &mut none,
                is_vulkan_layer,
                sync_vkbasalt,
                f,
                cx,
            )
        };
        if effects.restart_needed {
            self.enhancer_restart_needed = true;
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }
}
