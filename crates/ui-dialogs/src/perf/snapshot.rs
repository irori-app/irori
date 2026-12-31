//! Read-only performance settings snapshot, host/tool availability summary,
//! and runtime conflict detection shared by Big Picture and Desktop settings.

use gpui_kit::App;
use irori_core::GameId;
use irori_runtime::perf_domain::{
    FrameGenMethod, PerfBoolId, PerfPercentId, PerfStrChoiceId, active_frame_gen_method,
};
use irori_services::{frame_gen::FrameGenToolStatus, vkbasalt::VkBasaltAvailability};
use irori_settings_schema::{
    AfmfSettings, GameHudMode, GameSettings, GamescopeSettings, GlobalHudMode, LsfgSettings,
    MangoHudProfile, OptiscalerDefaults, RtssFramePacing, VkBasaltSettings,
};

use irori_ui::models;

/// Whether performance edits apply to global defaults or a specific game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PerfScope {
    Global,
    Game(GameId, String),
}

impl PerfScope {
    pub fn game_id(&self) -> Option<&GameId> {
        match self {
            Self::Global => None,
            Self::Game(id, _) => Some(id),
        }
    }
}

/// Host binary and external tool availability summary for performance panels.
#[derive(Debug, Clone, Default)]
pub struct PerfAvailability {
    pub has_mangohud_bin: bool,
    pub has_gamescope_bin: bool,
    pub has_mesa_anti_lag: bool,
    pub has_gamemode_bin: bool,
    pub vkbasalt: VkBasaltAvailability,
    pub frame_gen: FrameGenToolStatus,
}

/// Effective read-only snapshot of all performance settings for a scope.
#[derive(Debug, Clone)]
pub struct PerfSnapshot {
    pub hud_enabled: bool,
    pub hud_profile: MangoHudProfile,
    pub rtss_frame_pacing: RtssFramePacing,
    pub rtss_max_precision: bool,
    pub lsfg: LsfgSettings,
    pub afmf: AfmfSettings,
    pub smooth_motion: bool,
    pub vkbasalt: VkBasaltSettings,
    pub gamescope: GamescopeSettings,
    pub optiscaler: OptiscalerDefaults,
    pub fsr4_upgrade: bool,
    pub fsr4_rdna3_upgrade: bool,
    pub xess_upgrade: bool,
    pub amd_anti_lag: bool,
    pub mesa_glthread: bool,
    pub game_mode: bool,
    pub bg_mute: bool,
    pub bg_fps_cap: u32,
    pub bg_pause_playtime: bool,
}

impl PerfSnapshot {
    /// Read the effective performance snapshot for `scope` using `game_override`
    /// when a per-game settings cache is loaded.
    pub fn read(scope: &PerfScope, game_override: Option<&GameSettings>, cx: &App) -> Self {
        let app = &models(cx).settings.read(cx).app;
        let scoped_game = scope.game_id().and(game_override);
        match scoped_game {
            Some(gs) => {
                let (hud_enabled, mut hud_profile) = match gs.game_hud.mode {
                    GameHudMode::Disabled | GameHudMode::MangoHudUserConfig => (
                        false,
                        gs.game_hud.custom_mangohud.clone().unwrap_or_default(),
                    ),
                    GameHudMode::InheritGlobal => (
                        app.hud.mode == GlobalHudMode::IroriProfile,
                        app.hud.mangohud.clone(),
                    ),
                    GameHudMode::Custom => (
                        true,
                        gs.game_hud
                            .custom_mangohud
                            .clone()
                            .unwrap_or_else(|| app.hud.mangohud.clone()),
                    ),
                };
                app.hud.hydrate_profile(&mut hud_profile);
                // Unified FPS cap parity: honor Desktop's `enable_dxvk_fps_limit` + `dxvk_fps_cap`
                // so Big Picture and Desktop always display the same frame rate limit.
                if gs.enable_dxvk_fps_limit
                    && let Some(cap) = gs
                        .dxvk_fps_cap
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|&n| n > 0)
                {
                    hud_profile.fps_limit = Some(cap);
                }
                Self {
                    hud_enabled,
                    hud_profile,
                    rtss_frame_pacing: gs.rtss_frame_pacing,
                    rtss_max_precision: gs.rtss_max_precision,
                    lsfg: gs.lsfg.clone(),
                    afmf: gs.afmf.clone(),
                    smooth_motion: gs.smooth_motion,
                    vkbasalt: gs.vkbasalt.clone(),
                    gamescope: gs.gamescope.clone(),
                    optiscaler: gs.optiscaler.clone(),
                    fsr4_upgrade: gs.fsr4_upgrade,
                    fsr4_rdna3_upgrade: gs.fsr4_rdna3_upgrade,
                    xess_upgrade: gs.xess_upgrade,
                    amd_anti_lag: gs.amd_anti_lag,
                    mesa_glthread: gs.mesa_glthread,
                    game_mode: gs.use_game_mode,
                    bg_mute: app.big_picture.mute_background_game,
                    bg_fps_cap: app.big_picture.background_fps_cap,
                    bg_pause_playtime: app.big_picture.pause_playtime_when_minimized,
                }
            }
            None => {
                let mut hud_profile = app.hud.mangohud.clone();
                app.hud.hydrate_profile(&mut hud_profile);
                if app.game.enable_dxvk_fps_limit
                    && let Some(cap) = app
                        .game
                        .dxvk_fps_cap
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|&n| n > 0)
                {
                    hud_profile.fps_limit = Some(cap);
                }
                Self {
                    hud_enabled: app.hud.mode == GlobalHudMode::IroriProfile,
                    hud_profile,
                    rtss_frame_pacing: app.game.rtss_frame_pacing,
                    rtss_max_precision: app.game.rtss_max_precision,
                    lsfg: app.game.lsfg.clone(),
                    afmf: app.game.afmf.clone(),
                    smooth_motion: app.game.smooth_motion,
                    vkbasalt: app.game.vkbasalt.clone(),
                    gamescope: app.game.gamescope.clone(),
                    optiscaler: app.game.optiscaler.clone(),
                    fsr4_upgrade: app.game.fsr4_upgrade,
                    fsr4_rdna3_upgrade: app.game.fsr4_rdna3_upgrade,
                    xess_upgrade: app.game.xess_upgrade,
                    amd_anti_lag: app.game.amd_anti_lag,
                    mesa_glthread: app.game.mesa_glthread,
                    game_mode: app.game.use_game_mode,
                    bg_mute: app.big_picture.mute_background_game,
                    bg_fps_cap: app.big_picture.background_fps_cap,
                    bg_pause_playtime: app.big_picture.pause_playtime_when_minimized,
                }
            }
        }
    }
}

/// Real runtime conflicts or missing dependencies surfaced in performance UIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfConflict {
    GamescopeAndFrameGen,
    FrameGenUncapped,
    LsfgMissingDll,
    MakoNotInstalled,
}

impl PerfSnapshot {
    /// Read a pure [`PerfBoolId`] toggle from this snapshot.
    pub fn bool_value(&self, id: PerfBoolId) -> bool {
        match id {
            PerfBoolId::LsfgPerfMode => self.lsfg.performance_mode,
            PerfBoolId::MakoAdaptive => self.lsfg.adaptive_mode,
            PerfBoolId::MakoUltraPerf => self.lsfg.ultra_performance,
            PerfBoolId::AfmfPacing => self.afmf.frame_pacing,
            PerfBoolId::AfmfHudDetect => self.afmf.hud_detect,
            PerfBoolId::GamescopeHdr => self.gamescope.enable_hdr,
            PerfBoolId::OptiPatcher => self.optiscaler.enable_optipatcher,
            PerfBoolId::XessUpgrade => self.xess_upgrade,
            PerfBoolId::OptiMlfgRdna3 => self.optiscaler.force_mlfg_rdna3,
            PerfBoolId::MesaGlthread => self.mesa_glthread,
        }
    }

    /// Read a pure [`PerfPercentId`] slider value from this snapshot.
    pub fn percent_value(&self, id: PerfPercentId) -> u8 {
        match id {
            PerfPercentId::LsfgFlowScale => {
                if self.lsfg.flow_scale == 0 {
                    100
                } else {
                    self.lsfg.flow_scale
                }
            }
            PerfPercentId::MakoScalingSharpness => self.lsfg.scaling_sharpness,
            PerfPercentId::VkCas => self.vkbasalt.cas,
            PerfPercentId::VkFxaa => self.vkbasalt.fxaa,
            PerfPercentId::VkSmaa => self.vkbasalt.smaa,
            PerfPercentId::VkDls => self.vkbasalt.dls,
        }
    }

    /// Read a pure [`PerfStrChoiceId`] value from this snapshot.
    pub fn str_choice_value(&self, id: PerfStrChoiceId) -> &str {
        match id {
            PerfStrChoiceId::MakoScalingMethod => self.lsfg.scaling_method.as_str(),
            PerfStrChoiceId::AfmfMode => self.afmf.performance_mode.as_str(),
            PerfStrChoiceId::AfmfSearch => self.afmf.search_mode.as_str(),
            PerfStrChoiceId::GamescopeWindow => self.gamescope.window_type.as_str(),
            PerfStrChoiceId::OptiProxyDll => self.optiscaler.proxy_dll.as_str(),
            PerfStrChoiceId::OptiDx12Upscaler => self.optiscaler.dx12_upscaler.as_str(),
            PerfStrChoiceId::OptiDx11Upscaler => self.optiscaler.dx11_upscaler.as_str(),
            PerfStrChoiceId::OptiLowLatency => {
                let raw = self.optiscaler.low_latency_output.trim();
                if raw.is_empty() { "auto" } else { raw }
            }
            PerfStrChoiceId::OptiFgInput => self.optiscaler.fg_input.as_str(),
            PerfStrChoiceId::OptiFgOutput => self.optiscaler.fg_output.as_str(),
        }
    }
}

/// Detect active performance conflicts for `snap` given `fg_status`.
pub fn detect_conflicts(snap: &PerfSnapshot, fg_status: &FrameGenToolStatus) -> Vec<PerfConflict> {
    let mut out = Vec::new();
    let fg = active_frame_gen_method(&snap.lsfg, &snap.afmf, false);
    if fg != FrameGenMethod::Off {
        if snap.gamescope.is_enabled() {
            out.push(PerfConflict::GamescopeAndFrameGen);
        }
        if snap.hud_profile.fps_limit.is_none() {
            out.push(PerfConflict::FrameGenUncapped);
        }
        if fg == FrameGenMethod::LsfgVk && !fg_status.lsfg_dll_found {
            out.push(PerfConflict::LsfgMissingDll);
        }
        if fg == FrameGenMethod::Mako && !fg_status.mako_installed {
            out.push(PerfConflict::MakoNotInstalled);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_settings_schema::LAYER_MAKO;

    fn base_snapshot() -> PerfSnapshot {
        PerfSnapshot {
            hud_enabled: false,
            hud_profile: MangoHudProfile::default(),
            rtss_frame_pacing: RtssFramePacing::default(),
            rtss_max_precision: false,
            lsfg: LsfgSettings::default(),
            afmf: AfmfSettings::default(),
            smooth_motion: false,
            vkbasalt: VkBasaltSettings::default(),
            gamescope: GamescopeSettings::default(),
            optiscaler: OptiscalerDefaults::default(),
            fsr4_upgrade: false,
            fsr4_rdna3_upgrade: false,
            xess_upgrade: false,
            amd_anti_lag: false,
            mesa_glthread: false,
            game_mode: false,
            bg_mute: false,
            bg_fps_cap: 0,
            bg_pause_playtime: false,
        }
    }

    #[test]
    fn detect_conflicts_flags_gamescope_uncapped_and_missing_mako() {
        let mut snap = base_snapshot();
        snap.lsfg.enabled = true;
        snap.lsfg.layer = LAYER_MAKO.into();
        snap.gamescope.enabled = Some(true);
        let status = FrameGenToolStatus::default();

        let conflicts = detect_conflicts(&snap, &status);
        assert!(conflicts.contains(&PerfConflict::GamescopeAndFrameGen));
        assert!(conflicts.contains(&PerfConflict::FrameGenUncapped));
        assert!(conflicts.contains(&PerfConflict::MakoNotInstalled));
        assert!(!conflicts.contains(&PerfConflict::LsfgMissingDll));
    }

    #[test]
    fn detect_conflicts_allows_anatase_gamescope_fg_alone_and_flags_external_fg() {
        let mut snap = base_snapshot();
        snap.gamescope.enabled = Some(true);
        snap.gamescope.enable_frame_gen = true;
        let status = FrameGenToolStatus {
            lsfg_dll_found: true,
            mako_installed: true,
            ..Default::default()
        };
        assert!(detect_conflicts(&snap, &status).is_empty());

        // Combining Anatase Gamescope FG with external LSFG-VK/MAKO/AFMF conflicts.
        snap.lsfg.enabled = true;
        snap.lsfg.layer = LAYER_MAKO.into();
        assert!(detect_conflicts(&snap, &status).contains(&PerfConflict::GamescopeAndFrameGen));

        snap.lsfg.enabled = false;
        snap.afmf.enabled = true;
        assert!(detect_conflicts(&snap, &status).contains(&PerfConflict::GamescopeAndFrameGen));
    }
}
