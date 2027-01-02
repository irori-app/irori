//! Gamescope compositor settings.

use serde::{Deserialize, Serialize};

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
    /// "fsr" | "nis" | "integer" | "stretch" | ""
    pub upscale_method: String,
    pub fps_limiter: String,
    pub fps_limiter_no_focus: String,
    /// Display refresh rate (`-r <hz>`, `24..=500`) decoupled from the game FPS
    /// cap (`--framerate-limit`). Empty keeps legacy `-r` behavior. Irori-only.
    #[serde(rename = "iroriRefreshRate", default)]
    pub refresh_rate: String,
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
    fn gamescope_refresh_defaults_and_serde() {
        let def = GamescopeSettings::default();
        assert_eq!(def.parsed_refresh_rate(), None);
        assert!(!def.is_enabled());

        // Legacy JSON without `iroriRefreshRate` deserializes cleanly with defaults.
        let legacy: GamescopeSettings = serde_json::from_str(r#"{"enableHdr":true}"#).unwrap();
        assert!(legacy.enable_hdr);
        assert!(legacy.refresh_rate.is_empty());

        let custom = GamescopeSettings {
            refresh_rate: "120".into(),
            ..Default::default()
        };
        assert!(custom.is_enabled());
        assert_eq!(custom.parsed_refresh_rate(), Some(120));

        let json = serde_json::to_value(&custom).unwrap();
        assert_eq!(json["iroriRefreshRate"], "120");
    }
}
