//! Launch inputs for this particular process, independent of the mutable profile.
//! These are requested settings, not proof that an external layer was loaded.
mod sample;
#[cfg(any(windows, target_os = "linux"))]
mod stream;
use irori_core::GameId;
use irori_settings_schema::{
    AfmfSettings, GameSettings, GamescopeSettings, LsfgSettings, OptiscalerDefaults,
    VkBasaltSettings,
};
pub use sample::{FrameWindow, SystemSample, gpu_adapters, sample_system};
use std::sync::Arc;
#[cfg(any(windows, target_os = "linux"))]
pub use stream::LiveMeter;

/// Measured frames passed to the drawer and its headless previews.
#[derive(Clone, Copy, Debug)]
pub struct FrameReading {
    pub fps: f32,
    pub ms: f32,
    pub low: Option<f32>,
    pub source: &'static str,
}
#[derive(Default, Clone)]
pub struct Reading {
    pub system: SystemSample,
    pub frames: Option<FrameReading>,
    pub foreground: bool,
    #[cfg(windows)]
    pub target: Option<irori_platform::game_window::DrawerTarget>,
}

#[derive(Debug)]
pub struct LaunchPerformance {
    lsfg: LsfgSettings,
    afmf: AfmfSettings,
    smooth: bool,
    vk: VkBasaltSettings,
    opti: OptiscalerDefaults,
    gamescope: GamescopeSettings,
    upgrades: [bool; 3],
    controller: String,
    pub hud: bool,
    pub limiter: bool,
}

impl From<&GameSettings> for LaunchPerformance {
    fn from(g: &GameSettings) -> Self {
        Self {
            lsfg: g.lsfg.clone(),
            afmf: g.afmf.clone(),
            smooth: g.smooth_motion,
            vk: g.vkbasalt.clone(),
            opti: g.optiscaler.clone(),
            gamescope: g.gamescope.clone(),
            upgrades: [g.fsr4_upgrade, g.fsr4_rdna3_upgrade, g.xess_upgrade],
            controller: g.controller_profile.clone(),
            hud: g.show_mangohud,
            limiter: g.enable_dxvk_fps_limit,
        }
    }
}

impl LaunchPerformance {
    /// Ignore parameters belonging to inactive layers. They remain saved for next time.
    pub fn generator_changed(&self, g: &GameSettings) -> bool {
        use irori_runtime::perf_domain::{FrameGenMethod as F, active_frame_gen_method as method};
        let selected = method(&g.lsfg, &g.afmf, g.smooth_motion);
        if method(&self.lsfg, &self.afmf, self.smooth) != selected {
            return true;
        }
        match selected {
            F::Off | F::SmoothMotion => false,
            F::Afmf => self.afmf != g.afmf,
            F::LsfgVk | F::Mako => self.lsfg != g.lsfg,
        }
    }

    pub fn post_fx_changed(&self, g: &GameSettings) -> bool {
        (self.vk.enabled || g.vkbasalt.enabled) && self.vk != g.vkbasalt
    }

    pub fn upscaling_changed(&self, g: &GameSettings) -> bool {
        self.opti != g.optiscaler
            || self.upgrades != [g.fsr4_upgrade, g.fsr4_rdna3_upgrade, g.xess_upgrade]
            || self.gamescope != g.gamescope
    }

    pub fn controller_changed(&self, g: &GameSettings) -> bool {
        self.controller != g.controller_profile
    }

    pub fn other_changed(&self, g: &GameSettings) -> bool {
        self.post_fx_changed(g) || self.upscaling_changed(g) || self.controller_changed(g)
    }
}

/// Owned by the backend so reopening either surface retains this launch's baseline.
#[derive(Default)]
pub(crate) struct Profiles(
    parking_lot::Mutex<std::collections::HashMap<GameId, Arc<LaunchPerformance>>>,
);

impl Profiles {
    pub(crate) fn record_launch(&self, id: &GameId, settings: &GameSettings) {
        self.0
            .lock()
            .insert(id.clone(), Arc::new(LaunchPerformance::from(settings)));
    }

    pub(crate) fn forget_launch(&self, id: &GameId) {
        self.0.lock().remove(id);
    }

    fn for_game(&self, id: &GameId) -> Option<Arc<LaunchPerformance>> {
        self.0.lock().get(id).cloned()
    }
}

/// Adopted processes have no reliable launch snapshot.
pub fn launch_performance(
    backend: &irori_services::Backend,
    id: &GameId,
) -> Option<Arc<LaunchPerformance>> {
    backend
        .get_or_init_extension(Profiles::default)
        .for_game(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_pending_edits_and_use_a_new_baseline_after_relaunch() {
        let mut game = GameSettings::default();
        let id = GameId::new(irori_core::Runner::Steam, "test-profile");
        let sessions = Profiles::default();
        sessions.record_launch(&id, &game);
        let original = sessions.for_game(&id).unwrap();
        game.lsfg.multiplier = 4;
        assert!(!original.generator_changed(&game));
        game.lsfg.enabled = true;
        game.vkbasalt.enabled = true;
        assert!(original.generator_changed(&game) && original.other_changed(&game));
        game.lsfg.enabled = false;
        assert!(!original.generator_changed(&game) && original.other_changed(&game));
        assert!(Arc::ptr_eq(&original, &sessions.for_game(&id).unwrap()));
        sessions.forget_launch(&id);
        assert!(sessions.for_game(&id).is_none());
        sessions.record_launch(&id, &game);
        let relaunched = sessions.for_game(&id).unwrap();
        assert!(!relaunched.other_changed(&game));
        game.vkbasalt.enabled = false;
        assert!(relaunched.other_changed(&game));
    }
}
