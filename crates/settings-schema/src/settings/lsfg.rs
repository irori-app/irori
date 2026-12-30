//! Per-game and global `lsfg-vk` v2 and MAKO Renderer frame generation settings
//! (`iroriLsfg`).

use serde::{Deserialize, Serialize};

/// Lossless Scaling (`lsfg-vk` v2) and MAKO Renderer frame generation settings
/// of one game (`iroriLsfg`), passed through environment variables so user
/// TOML profiles remain untouched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LsfgSettings {
    pub enabled: bool,
    /// Frames shown per rendered frame (2 doubles the frame rate).
    pub multiplier: u8,
    /// Resolution the motion is estimated at, in percent (25 to 100); lower
    /// is faster and less accurate.
    pub flow_scale: u8,
    /// Lighter frame-generation model (`LSFGVK_PERFORMANCE_MODE` / LSFG Performance).
    pub performance_mode: bool,
    /// The Vulkan layer that generates the frames: [`LAYER_LSFG_VK`] or
    /// [`LAYER_MAKO`] (MAKO Renderer, lsfg-vk's descendant). Settings
    /// written before the choice existed lack the key and keep lsfg-vk.
    pub layer: String,
    /// MAKO adaptive frame-generation mode (`MAKO_ADAPTIVE=1`).
    pub adaptive_mode: bool,
    /// Target FPS when MAKO adaptive mode is enabled (`MAKO_TARGET_FPS`).
    pub target_fps: u16,
    /// Adaptive multiplier ceiling (`2..=5`, default `3` -> `MAKO_ADAPTIVE_MAX_MULTIPLIER`).
    pub adaptive_max_multiplier: u8,
    /// Sync Adaptive target to Gamescope display refresh (`MAKO_ADAPTIVE_TARGET_REFRESH_RATE=1`).
    pub adaptive_target_refresh_rate: bool,
    /// Steady automatic base FPS cap in Adaptive mode (`false` emits `MAKO_ADAPTIVE_AUTO_BASE_FPS_CAP=0`).
    pub adaptive_auto_base_fps_cap: bool,
    /// GPU headroom reserve percentage for MAKO (`0` = off, `5`/`10`/`15`/`20`).
    pub gpu_headroom_percent: u8,
    /// Dynamic cadence recovery (`MAKO_DYNAMIC_CADENCE_RECOVERY=1`, mutually exclusive with GPU headroom).
    pub dynamic_cadence_recovery: bool,
    /// Target GPU device identifier for MAKO (`""` = Auto primary display GPU).
    pub target_gpu: String,
    /// Optional base FPS cap (`0` = disabled -> `MAKO_BASE_FPS_CAP`).
    pub base_fps_cap: u16,
    /// Refresh-rate threshold in Hz (`0` = disabled -> `MAKO_FRAME_GENERATION_REFRESH_THRESHOLD`).
    pub refresh_threshold: u16,
    /// MAKO frame generation model (`""` / `"mako-fg"` default, or `"lossless-scaling"`).
    pub fg_model: String,
    /// MAKO FG mode (`""` / `"balanced"` default, `"quality"`, `"performance"`, `"extra-performance"`).
    pub fg_mode: String,
    /// MAKO ultra-performance optical flow preset (`MAKO_ULTRA_PERFORMANCE=1`).
    pub ultra_performance: bool,
    /// FP16 shader acceleration (`false` emits `LSFGVK_NO_FP16=1` / `MAKO_NO_FP16=1`).
    pub fp16_acceleration: bool,
    /// Provision live in-game FG toggle (`false` emits `MAKO_FRAME_GENERATION_PROVISIONED=0`).
    pub live_fg_switch: bool,
    /// Override swapchain present mode in lsfg-vk (`false` emits `LSFGVK_OVERRIDE_PRESENT_MODE=0`).
    pub override_present_mode: bool,
    /// Preserve game swapchain image minimum (`LSFGVK_PRESERVE_SWAPCHAIN_IMAGE_COUNT=1` /
    /// `MAKO_SWAPCHAIN_IMAGE_COUNT_COMPATIBILITY=1`).
    pub preserve_swapchain_image_count: bool,
    /// Present ordered MAKO frames via MAILBOX (`MAKO_MAILBOX_PRESENTATION_COMPATIBILITY=1`).
    pub mailbox_presentation_compat: bool,
    /// MAKO spatial scaling method (`""` = disabled, `"mako"`, `"ls1"`, `"ls1-performance"`, `"native"`).
    pub scaling_method: String,
    /// Spatial scaling factor in hundredths (`100..=200`, e.g. `150` = `1.50x`).
    pub scaling_factor: u16,
    /// Spatial scaling sharpness in percent (`0..=100`, e.g. `80` = `0.80`).
    pub scaling_sharpness: u8,
    /// Allow Gamescope surfaces to render above display target before downsampling
    /// (`MAKO_SCALING_SUPERSAMPLING=1`).
    pub scaling_supersampling: bool,
    /// MAKO built-in overlay style (`""` = off, `"bar"`, `"rectangle"`, `"fps-only"`).
    pub overlay_style: String,
    /// MAKO HDR buffer precision (`""` / `"performance"` default, `"balanced"`, `"quality"`).
    pub hdr_quality: String,
    /// `lsfg-vk` 2.1+ frame generation model (`""` = Auto/Default: prefer LSFG 4.0 with 3.1
    /// fallback, `"lsfg-4.0"`, or `"lsfg-3.1"`).
    pub lsfg_model: String,
    /// `lsfg-vk` 2.1+ HDR color space (`""` / `"srgb"` default SDR, `"scrgb"` for HDR games,
    /// `"hdr10"` for Rec. 2020 HDR10, `"dcip3"` for DCI-P3).
    pub color_space: String,
    /// `lsfg-vk` 2.1+ transfer function (`""` / `"srgb"` default non-linear, `"linear"`,
    /// `"pq"`, `"hlg"`, `"scrgbnl"`, `"dcip3"`).
    pub transfer_function: String,
}

/// [`LsfgSettings::layer`] for lsfg-vk.
pub const LAYER_LSFG_VK: &str = "lsfg-vk";
/// [`LsfgSettings::layer`] for MAKO Renderer.
pub const LAYER_MAKO: &str = "mako";

/// `lsfg-vk` 2.1+ model values accepted by `LSFGVK_MODEL`.
pub const LSFG_MODEL_4_0: &str = "lsfg-4.0";
pub const LSFG_MODEL_3_1: &str = "lsfg-3.1";

/// `lsfg-vk` 2.1+ color space values accepted by `LSFGVK_COLOR_SPACE`.
pub const LSFG_COLOR_SPACE_SRGB: &str = "srgb";
pub const LSFG_COLOR_SPACE_SCRGB: &str = "scrgb";
pub const LSFG_COLOR_SPACE_HDR10: &str = "hdr10";
pub const LSFG_COLOR_SPACE_DCIP3: &str = "dcip3";

/// `lsfg-vk` 2.1+ transfer function values accepted by `LSFGVK_TRANSFER_FUNCTION`.
pub const LSFG_TRANSFER_SRGB: &str = "srgb";
pub const LSFG_TRANSFER_LINEAR: &str = "linear";
pub const LSFG_TRANSFER_PQ: &str = "pq";
pub const LSFG_TRANSFER_HLG: &str = "hlg";
pub const LSFG_TRANSFER_SCRGBNL: &str = "scrgbnl";
pub const LSFG_TRANSFER_DCIP3: &str = "dcip3";

/// The frame generation layer [`LsfgSettings::layer`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameGenLayer {
    LsfgVk,
    Mako,
}

impl LsfgSettings {
    /// The chosen layer. A value this Irori doesn't know (a newer one's)
    /// is no layer at all, so the game starts without frame generation
    /// rather than with a layer the user didn't pick.
    pub fn chosen_layer(&self) -> Option<FrameGenLayer> {
        match self.layer.trim() {
            "" | LAYER_LSFG_VK => Some(FrameGenLayer::LsfgVk),
            LAYER_MAKO => Some(FrameGenLayer::Mako),
            _ => None,
        }
    }

    /// The layer that runs for this game, when frame generation is on.
    pub fn active_layer(&self) -> Option<FrameGenLayer> {
        self.enabled.then(|| self.chosen_layer()).flatten()
    }

    /// Canonical `LSFGVK_MODEL` value, or `""` for upstream `Default`
    /// (prefer LSFG 4.0, fallback to LSFG 3.1).
    pub fn normalized_lsfg_model(&self) -> &'static str {
        match self.lsfg_model.trim().to_ascii_lowercase().as_str() {
            LSFG_MODEL_4_0 => LSFG_MODEL_4_0,
            LSFG_MODEL_3_1 => LSFG_MODEL_3_1,
            _ => "",
        }
    }

    /// Canonical `LSFGVK_COLOR_SPACE` value, or `""` for default `srgb`.
    pub fn normalized_color_space(&self) -> &'static str {
        match self.color_space.trim().to_ascii_lowercase().as_str() {
            LSFG_COLOR_SPACE_SCRGB => LSFG_COLOR_SPACE_SCRGB,
            LSFG_COLOR_SPACE_HDR10 => LSFG_COLOR_SPACE_HDR10,
            LSFG_COLOR_SPACE_DCIP3 => LSFG_COLOR_SPACE_DCIP3,
            _ => "",
        }
    }

    /// Canonical `LSFGVK_TRANSFER_FUNCTION` value, or `""` for default `srgb`.
    pub fn normalized_transfer_function(&self) -> &'static str {
        match self.transfer_function.trim().to_ascii_lowercase().as_str() {
            LSFG_TRANSFER_LINEAR => LSFG_TRANSFER_LINEAR,
            LSFG_TRANSFER_PQ => LSFG_TRANSFER_PQ,
            LSFG_TRANSFER_HLG => LSFG_TRANSFER_HLG,
            LSFG_TRANSFER_SCRGBNL => LSFG_TRANSFER_SCRGBNL,
            LSFG_TRANSFER_DCIP3 => LSFG_TRANSFER_DCIP3,
            _ => "",
        }
    }

    /// Whether an HDR color space (`scrgb` or `hdr10`) is selected for `lsfg-vk`.
    pub fn is_hdr_color_space(&self) -> bool {
        matches!(
            self.normalized_color_space(),
            LSFG_COLOR_SPACE_SCRGB | LSFG_COLOR_SPACE_HDR10
        )
    }

    /// Recommended default transfer function when switching `color_space` in UI.
    ///
    /// Matches `lsfg-vk` 2.1.0 HDR recommendations: HDR games (`scrgb`) default
    /// to `linear`, HDR10 defaults to `pq`, DCI-P3 defaults to `dcip3`, and
    /// standard sRGB defaults to `""` (`srgb` non-linear).
    pub fn default_transfer_for_color_space(space: &str) -> &'static str {
        match space.trim().to_ascii_lowercase().as_str() {
            LSFG_COLOR_SPACE_SCRGB => LSFG_TRANSFER_LINEAR,
            LSFG_COLOR_SPACE_HDR10 => LSFG_TRANSFER_PQ,
            LSFG_COLOR_SPACE_DCIP3 => LSFG_TRANSFER_DCIP3,
            _ => "",
        }
    }
}

impl Default for LsfgSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            multiplier: 2,
            flow_scale: 100,
            performance_mode: false,
            layer: LAYER_LSFG_VK.into(),
            adaptive_mode: false,
            target_fps: 120,
            adaptive_max_multiplier: 3,
            adaptive_target_refresh_rate: false,
            adaptive_auto_base_fps_cap: true,
            gpu_headroom_percent: 0,
            dynamic_cadence_recovery: false,
            target_gpu: String::new(),
            base_fps_cap: 0,
            refresh_threshold: 0,
            fg_model: String::new(),
            fg_mode: String::new(),
            ultra_performance: false,
            fp16_acceleration: true,
            live_fg_switch: true,
            override_present_mode: true,
            preserve_swapchain_image_count: false,
            mailbox_presentation_compat: false,
            scaling_method: String::new(),
            scaling_factor: 150,
            scaling_sharpness: 80,
            scaling_supersampling: false,
            overlay_style: String::new(),
            hdr_quality: String::new(),
            lsfg_model: String::new(),
            color_space: String::new(),
            transfer_function: String::new(),
        }
    }
}
