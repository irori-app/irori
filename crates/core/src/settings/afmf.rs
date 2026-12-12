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
    /// Frame pacing (`AFMF_PACING`, upstream default `1`).
    pub frame_pacing: bool,
    /// Adaptive GPU load governor (`AFMF_GOVERNOR`, upstream default `1`).
    pub gpu_governor: bool,
    /// Swapchain present mode (`""` = Auto, `"keep"`).
    pub present_mode: String,
    /// Minimum base FPS floor before pausing interpolation (`30` default, `0` = off).
    pub min_fps: u16,
    /// Protect HUD/UI elements from interpolation artifacts (`AFMF_HUD_DETECT`, upstream default `1`).
    pub hud_detect: bool,
    /// Gamescope nested compositor compatibility (`AFMF_GAMESCOPE`, upstream default unset).
    pub gamescope_compat: bool,
    /// Direct frame ingest path (`AFMF_DIRECT_INGEST`, upstream default `1`).
    pub direct_ingest: bool,
    /// Direct output presentation path (`AFMF_DIRECT_OUTPUT`, upstream default `0`).
    pub direct_output: bool,
    /// Run optical flow on async compute queue (`AFMF_ASYNC`, upstream default `1`).
    pub async_compute: bool,
    /// Extra swapchain images override (`0` = auto, `1..=8` -> `AFMF_EXTRA_IMAGES`).
    pub extra_images: u8,
    /// Static block SAD threshold (upstream default `128`; `0` searches every block).
    pub static_block_sad: u16,
    /// Diagnostic log verbosity (`""` / `"0"` = errors, `"1"` = warn, `"2"` = info, `"3"` = debug).
    pub log_level: String,
    /// Enable profiling timers (`AFMF_PROFILE`, upstream default `0`).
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
            gpu_governor: true,
            present_mode: String::new(),
            min_fps: 30,
            hud_detect: true,
            gamescope_compat: false,
            direct_ingest: true,
            direct_output: false,
            async_compute: true,
            extra_images: 0,
            static_block_sad: 128,
            log_level: String::new(),
            profiling_timers: false,
        }
    }
}
