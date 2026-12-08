//! Per-game and global `afmf-linux` (`VK_LAYER_AFMF`) frame generation settings
//! (`iroriAfmf`).

use serde::{Deserialize, Serialize};

/// Linux Vulkan implicit layer settings for `afmf-linux` (`VK_LAYER_AFMF`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AfmfSettings {
    pub enabled: bool,
    /// Performance preset (`""` = Auto, `"quality"`, `"performance"`).
    pub performance_mode: String,
    /// Motion search mode (`""` = Auto, `"standard"`, `"high"`).
    pub search_mode: String,
    /// Fast motion fallback (`""` = Blend / smoother, `"repeat"`).
    pub fast_motion_response: String,
    /// Frame pacing (`AFMF_PACING`, default `true`).
    pub frame_pacing: bool,
    /// Adaptive GPU load governor (`AFMF_GOVERNOR`, default `false`).
    pub gpu_governor: bool,
    /// Swapchain present mode (`""` = Auto, `"keep"`).
    pub present_mode: String,
    /// Minimum base FPS floor before pausing interpolation (`30` default, `0` = off).
    pub min_fps: u16,
    /// Protect HUD/UI elements from interpolation artifacts (`AFMF_HUD_DETECT`, default `true`).
    pub hud_detect: bool,
    /// Gamescope nested compositor compatibility (`AFMF_GAMESCOPE`, default `false`).
    pub gamescope_compat: bool,
    /// Direct frame ingest path (`AFMF_DIRECT_INGEST`, default `false`).
    pub direct_ingest: bool,
    /// Direct output presentation path (`AFMF_DIRECT_OUTPUT`, default `false`).
    pub direct_output: bool,
    /// Run optical flow on async compute queue (`AFMF_ASYNC`, default `false`).
    pub async_compute: bool,
    /// Static block SAD threshold (`0` = auto, higher reduces shimmer on static scenes).
    pub static_block_sad: u16,
    /// Diagnostic log verbosity (`""` = None, `"error"`, `"warn"`, `"info"`, `"debug"`).
    pub log_level: String,
    /// Enable profiling timers (`AFMF_PROFILE`, default `false`).
    pub profiling_timers: bool,
}

impl Default for AfmfSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            performance_mode: String::new(),
            search_mode: String::new(),
            fast_motion_response: String::new(),
            frame_pacing: true,
            gpu_governor: false,
            present_mode: String::new(),
            min_fps: 30,
            hud_detect: true,
            gamescope_compat: false,
            direct_ingest: false,
            direct_output: false,
            async_compute: false,
            static_block_sad: 0,
            log_level: String::new(),
            profiling_timers: false,
        }
    }
}
