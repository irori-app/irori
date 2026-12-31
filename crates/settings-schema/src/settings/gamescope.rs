//! Gamescope compositor and optional Anatase frame-generation settings.

use serde::{Deserialize, Serialize};

/// Default Anatase optical-flow quality level (`1..=10`; `8` -> `80%` flow scale).
pub const DEFAULT_FRAME_GEN_QUALITY: u8 = 8;
/// Minimum Anatase optical-flow quality level (`1` -> `10%` flow scale).
pub const MIN_FRAME_GEN_QUALITY: u8 = 1;
/// Maximum Anatase optical-flow quality level (`10` -> `100%` flow scale).
pub const MAX_FRAME_GEN_QUALITY: u8 = 10;

fn default_frame_gen_quality() -> u8 {
    DEFAULT_FRAME_GEN_QUALITY
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GamescopeSettings {
    /// The on/off switch. `None` in settings saved before it existed:
    /// gamescope then runs when one of its options asks for it, as it did.
    /// Irori-only.
    #[serde(rename = "iroriEnabled")]
    pub enabled: Option<bool>,
    pub enable_upscaling: bool,
    pub enable_limiter: bool,
    pub enable_force_grab_cursor: bool,
    pub enable_hdr: bool,
    #[serde(default)]
    pub enable_adaptive_sync: bool,
    #[serde(default)]
    pub sharpness: String,
    #[serde(default)]
    pub prefer_output: String,
    #[serde(default)]
    pub expose_wayland: bool,
    #[serde(default)]
    pub steam_integration: bool,
    /// "fullscreen" | "borderless" | "windowed"
    pub window_type: String,
    pub game_width: String,
    pub game_height: String,
    pub upscale_width: String,
    pub upscale_height: String,
    /// "fsr" | "nis" | "sgsr" | "integer" | "stretch" | ""
    pub upscale_method: String,
    pub fps_limiter: String,
    pub fps_limiter_no_focus: String,
    /// Display refresh rate (`-r <hz>`, `24..=500`) decoupled from the game FPS
    /// cap (`--framerate-limit`). Empty keeps legacy `-r` behavior (or omits `-r`
    /// when `enable_frame_gen` is on so 2x interpolation has refresh headroom).
    /// Irori-only.
    #[serde(rename = "iroriRefreshRate", default)]
    pub refresh_rate: String,
    /// Universal 2x compositor frame generation via `anatase-org/gamescope`
    /// (`GAMESCOPE_FRAME_GENERATION_ENABLED`). Irori-only.
    #[serde(rename = "iroriFrameGen", default)]
    pub enable_frame_gen: bool,
    /// Optical-flow quality (`1..=10`, default `8` -> `80%` flow scale) for
    /// `anatase-org/gamescope` (`GAMESCOPE_FRAME_GENERATION_FLOW_SCALE`).
    /// Irori-only.
    #[serde(rename = "iroriFrameGenQuality", default = "default_frame_gen_quality")]
    pub frame_gen_quality: u8,
    pub additional_options: String,
}

impl Default for GamescopeSettings {
    fn default() -> Self {
        Self {
            enabled: None,
            enable_upscaling: false,
            enable_limiter: false,
            enable_force_grab_cursor: false,
            enable_hdr: false,
            enable_adaptive_sync: false,
            sharpness: String::new(),
            prefer_output: String::new(),
            expose_wayland: false,
            steam_integration: false,
            window_type: "fullscreen".into(),
            game_width: String::new(),
            game_height: String::new(),
            upscale_width: String::new(),
            upscale_height: String::new(),
            upscale_method: "fsr".into(),
            fps_limiter: String::new(),
            fps_limiter_no_focus: String::new(),
            refresh_rate: String::new(),
            enable_frame_gen: false,
            frame_gen_quality: DEFAULT_FRAME_GEN_QUALITY,
            additional_options: String::new(),
        }
    }
}

impl GamescopeSettings {
    /// Whether games run inside gamescope.
    pub fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or(
            self.enable_limiter
                || self.enable_upscaling
                || self.enable_force_grab_cursor
                || self.enable_hdr
                || self.enable_adaptive_sync
                || self.expose_wayland
                || self.steam_integration
                || self.enable_frame_gen
                || !self.refresh_rate.trim().is_empty()
                || !self.prefer_output.trim().is_empty()
                || !self.additional_options.trim().is_empty(),
        )
    }

    /// Whether the window type and resolutions apply. Without the switch
    /// they only ever applied together with upscaling.
    pub fn sets_window(&self) -> bool {
        self.enabled == Some(true) || self.enable_upscaling
    }

    /// Effective Anatase frame-generation quality clamped to `1..=10` (treating
    /// `0` as the default `8`).
    pub fn effective_frame_gen_quality(&self) -> u8 {
        if self.frame_gen_quality == 0 {
            DEFAULT_FRAME_GEN_QUALITY
        } else {
            self.frame_gen_quality
                .clamp(MIN_FRAME_GEN_QUALITY, MAX_FRAME_GEN_QUALITY)
        }
    }

    /// Optical-flow resolution scale (`10..=100`%) for
    /// `GAMESCOPE_FRAME_GENERATION_FLOW_SCALE`.
    pub fn frame_gen_flow_scale(&self) -> u32 {
        u32::from(self.effective_frame_gen_quality()) * 10
    }

    /// Parsed refresh rate in Hz (`24..=500`), if configured and valid.
    pub fn parsed_refresh_rate(&self) -> Option<u32> {
        let hz = self.refresh_rate.trim().parse::<u32>().ok()?;
        (24..=500).contains(&hz).then_some(hz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamescope_frame_gen_and_refresh_defaults_and_serde() {
        let def = GamescopeSettings::default();
        assert_eq!(def.frame_gen_quality, DEFAULT_FRAME_GEN_QUALITY);
        assert_eq!(def.effective_frame_gen_quality(), 8);
        assert_eq!(def.frame_gen_flow_scale(), 80);
        assert_eq!(def.parsed_refresh_rate(), None);
        assert!(!def.is_enabled());

        // Legacy JSON without new fields deserializes cleanly with defaults.
        let legacy: GamescopeSettings = serde_json::from_str(r#"{"enableHdr":true}"#).unwrap();
        assert!(legacy.enable_hdr);
        assert!(!legacy.enable_frame_gen);
        assert_eq!(legacy.frame_gen_quality, 8);
        assert!(legacy.refresh_rate.is_empty());

        // Clamping and implicit activation.
        let mut custom = GamescopeSettings {
            enable_frame_gen: true,
            frame_gen_quality: 0,
            refresh_rate: "120".into(),
            ..Default::default()
        };
        assert!(custom.is_enabled());
        assert_eq!(custom.effective_frame_gen_quality(), 8);
        assert_eq!(custom.frame_gen_flow_scale(), 80);
        assert_eq!(custom.parsed_refresh_rate(), Some(120));

        custom.frame_gen_quality = 99;
        assert_eq!(custom.effective_frame_gen_quality(), 10);
        assert_eq!(custom.frame_gen_flow_scale(), 100);

        let json = serde_json::to_value(&custom).unwrap();
        assert_eq!(json["iroriFrameGen"], true);
        assert_eq!(json["iroriFrameGenQuality"], 99);
        assert_eq!(json["iroriRefreshRate"], "120");
    }
}
