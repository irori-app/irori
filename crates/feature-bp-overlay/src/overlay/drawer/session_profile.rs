//! Keep the profile independent from the settings requested by this running process.
use super::OverlayDrawerView;
use gpui_kit::Context;
use irori_services_media_tuning::MediaTuningServiceExt as _;
use irori_ui_bigpicture::performance::Readiness;
use irori_ui_dialogs::perf::perf_domain::active_frame_gen_method;

impl OverlayDrawerView {
    pub(super) fn check_layers(&mut self, cx: &mut Context<Self>) {
        if !cfg!(target_os = "linux") || cfg!(test) || irori_ui_bigpicture::is_test_mode() {
            return;
        }
        let backend = irori_ui::backend(cx);
        let worker = backend.clone();
        let slots = backend.spawn_blocking(irori_services_media_tuning::performance::gpu_adapters);
        let probe = backend.spawn(async move { worker.frame_gen_status().await });
        self.layer_probe = Some(cx.spawn(async move |this, cx| {
            let status = probe.await.ok().flatten();
            let adapters = slots.await.unwrap_or_default();
            if let Err(err) = this.update(cx, |view, cx| {
                view.layers = status;
                view.sample.adapters = adapters;
                view.layer_probe = None;
                cx.notify();
            }) {
                tracing::debug!(?err, "drawer closed before layer check finished");
            }
        }));
    }

    pub(super) fn readiness(&self) -> Readiness {
        let gs = &self.game_settings;
        Readiness::for_method(
            active_frame_gen_method(&gs.lsfg, &gs.afmf, gs.smooth_motion),
            self.layers.as_ref(),
            self.layer_probe.is_some(),
        )
    }

    pub(super) fn hud_pending(&self) -> bool {
        use irori_settings_schema::GameHudMode;
        let gs = &self.game_settings;
        let enabled = match gs.game_hud.mode {
            GameHudMode::Custom => true,
            GameHudMode::InheritGlobal => gs.show_mangohud,
            GameHudMode::Disabled | GameHudMode::MangoHudUserConfig => false,
        };
        self.hud_needs_session_restart()
            && (enabled || (gs.enable_dxvk_fps_limit && !self.launch.limiter))
    }

    pub(super) fn restart_needed(&self) -> bool {
        self.launch.generator_changed(&self.game_settings)
            || self.launch.other_changed(&self.game_settings)
            || self.hud_pending()
    }

    pub(super) fn generator_pending(&self) -> bool {
        self.launch.generator_changed(&self.game_settings) && self.readiness() == Readiness::Ready
    }

    pub(super) fn restart_reasons(&self) -> String {
        use irori_ui::i18n::t;
        let gs = &self.game_settings;
        [
            (self.generator_pending(), "bigpicture.perf.tab.framegen"),
            (self.hud_pending(), "bigpicture.perf.tab.hud"),
            (
                self.launch.post_fx_changed(gs),
                "bigpicture.perf.tab.postfx",
            ),
            (
                self.launch.upscaling_changed(gs),
                "bigpicture.perf.tab.upscaling",
            ),
            (
                self.launch.controller_changed(gs),
                "bigpicture.options.tab.controller",
            ),
        ]
        .into_iter()
        .filter(|(pending, _)| *pending)
        .map(|(_, key)| t(key).to_string())
        .collect::<Vec<_>>()
        .join(" · ")
    }

    pub(super) fn can_restart(&self) -> bool {
        self.restart_needed()
            && (self.readiness() == Readiness::Ready
                || self.launch.other_changed(&self.game_settings)
                || self.hud_pending())
    }

    pub(super) fn show_hud_preview(&self) -> bool {
        self.hud_preview
            .unwrap_or_else(|| !self.live.hud.is_some_and(|state| state.visible))
    }
}
