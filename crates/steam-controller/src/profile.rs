//! Steam Controller profiles, rear grip paddle bindings, built-in presets,
//! and persistent global + per-game configuration schema.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::gyro::{GyroActivation, GyroConfig, GyroTarget};
use crate::trackpad::{TrackpadConfig, TrackpadMode};

/// Behavior when switching away from a running game to the desktop or browser
/// (or when no game is running).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopSwitchMode {
    /// Restore Steam Controller firmware lizard mode (native mouse + click + scroll).
    #[default]
    HardwareLizard,
    /// Keep HID active and drive a software trackball mouse + scroll wheel.
    VirtualTrackballMouse,
}

impl DesktopSwitchMode {
    pub const ALL: [Self; 2] = [Self::HardwareLizard, Self::VirtualTrackballMouse];
}

/// Action assigned to a Steam Controller rear grip paddle (`L-Grip` or `R-Grip`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaddleBinding {
    #[default]
    None,
    South,
    East,
    West,
    North,
    LeftShoulder,
    RightShoulder,
    LeftStickClick,
    RightStickClick,
    MouseLeft,
    MouseRight,
    MouseMiddle,
    /// Temporarily shifts the right pad into precision/scroll mode while held.
    ModeShift,
}

impl PaddleBinding {
    pub const ALL: [Self; 13] = [
        Self::None,
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::LeftShoulder,
        Self::RightShoulder,
        Self::LeftStickClick,
        Self::RightStickClick,
        Self::MouseLeft,
        Self::MouseRight,
        Self::MouseMiddle,
        Self::ModeShift,
    ];
}

/// Identifier for Irori's built-in Steam Controller profile presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetId {
    DesktopMouse,
    GamepadWithGyroMouse,
    GamepadDualStick,
    ShooterTrackballGyro,
}

impl PresetId {
    pub const ALL: [Self; 4] = [
        Self::GamepadWithGyroMouse,
        Self::GamepadDualStick,
        Self::ShooterTrackballGyro,
        Self::DesktopMouse,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::DesktopMouse => "desktop_mouse",
            Self::GamepadWithGyroMouse => "gamepad_gyro_mouse",
            Self::GamepadDualStick => "gamepad_dual_stick",
            Self::ShooterTrackballGyro => "shooter_trackball_gyro",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "desktop_mouse" => Some(Self::DesktopMouse),
            "gamepad_gyro_mouse" => Some(Self::GamepadWithGyroMouse),
            "gamepad_dual_stick" => Some(Self::GamepadDualStick),
            "shooter_trackball_gyro" => Some(Self::ShooterTrackballGyro),
            _ => None,
        }
    }
}

/// Complete input mapping profile for a Valve Steam Controller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteamControllerProfile {
    pub id: String,
    pub name: String,
    pub left_pad: TrackpadConfig,
    pub right_pad: TrackpadConfig,
    pub gyro: GyroConfig,
    pub left_grip: PaddleBinding,
    pub right_grip: PaddleBinding,
    /// Clicking right pad fires `MouseLeft` when right pad is in Mouse/Trackball mode.
    pub right_pad_click_is_mouse_left: bool,
    /// Clicking left pad fires `MouseRight` when left pad is in ScrollWheel/Mouse mode.
    pub left_pad_click_is_mouse_right: bool,
}

impl Default for SteamControllerProfile {
    fn default() -> Self {
        builtin_profile(PresetId::GamepadWithGyroMouse)
    }
}

/// Construct one of Irori's built-in Steam Controller profiles.
pub fn builtin_profile(preset: PresetId) -> SteamControllerProfile {
    match preset {
        PresetId::DesktopMouse => SteamControllerProfile {
            id: preset.id().to_owned(),
            name: "Desktop Mouse".to_owned(),
            left_pad: TrackpadConfig {
                mode: TrackpadMode::ScrollWheel,
                sensitivity: 1.0,
                haptics_enabled: true,
                ..TrackpadConfig::default()
            },
            right_pad: TrackpadConfig {
                mode: TrackpadMode::Trackball,
                sensitivity: 1.15,
                trackball_friction: 0.22,
                haptics_enabled: true,
                ..TrackpadConfig::default()
            },
            gyro: GyroConfig {
                target: GyroTarget::Off,
                activation: GyroActivation::Off,
                ..GyroConfig::default()
            },
            left_grip: PaddleBinding::MouseRight,
            right_grip: PaddleBinding::MouseLeft,
            right_pad_click_is_mouse_left: true,
            left_pad_click_is_mouse_right: true,
        },
        PresetId::GamepadWithGyroMouse => SteamControllerProfile {
            id: preset.id().to_owned(),
            name: "Gamepad + Gyro".to_owned(),
            left_pad: TrackpadConfig {
                mode: TrackpadMode::DPad8,
                dpad_requires_click: false,
                deadzone: 0.2,
                haptics_enabled: true,
                ..TrackpadConfig::default()
            },
            right_pad: TrackpadConfig {
                mode: TrackpadMode::JoystickCamera,
                sensitivity: 1.0,
                deadzone: 0.12,
                haptics_enabled: true,
                ..TrackpadConfig::default()
            },
            gyro: GyroConfig {
                target: GyroTarget::RelativeMouse,
                activation: GyroActivation::RightPadTouch,
                sensitivity: 1.0,
                deadzone_dps: 1.5,
                invert_x: false,
                invert_y: false,
            },
            left_grip: PaddleBinding::South,
            right_grip: PaddleBinding::East,
            right_pad_click_is_mouse_left: false,
            left_pad_click_is_mouse_right: false,
        },
        PresetId::GamepadDualStick => SteamControllerProfile {
            id: preset.id().to_owned(),
            name: "Dual Stick".to_owned(),
            left_pad: TrackpadConfig {
                mode: TrackpadMode::DPad4,
                dpad_requires_click: true,
                deadzone: 0.22,
                haptics_enabled: true,
                ..TrackpadConfig::default()
            },
            right_pad: TrackpadConfig {
                mode: TrackpadMode::JoystickCamera,
                sensitivity: 1.0,
                deadzone: 0.12,
                haptics_enabled: true,
                ..TrackpadConfig::default()
            },
            gyro: GyroConfig {
                target: GyroTarget::DsuPassthrough,
                activation: GyroActivation::AlwaysOn,
                sensitivity: 1.0,
                deadzone_dps: 1.0,
                invert_x: false,
                invert_y: false,
            },
            left_grip: PaddleBinding::LeftStickClick,
            right_grip: PaddleBinding::RightStickClick,
            right_pad_click_is_mouse_left: false,
            left_pad_click_is_mouse_right: false,
        },
        PresetId::ShooterTrackballGyro => SteamControllerProfile {
            id: preset.id().to_owned(),
            name: "Trackball + Gyro Aim".to_owned(),
            left_pad: TrackpadConfig {
                mode: TrackpadMode::DPad4,
                dpad_requires_click: false,
                deadzone: 0.22,
                haptics_enabled: true,
                ..TrackpadConfig::default()
            },
            right_pad: TrackpadConfig {
                mode: TrackpadMode::Trackball,
                sensitivity: 1.35,
                trackball_friction: 0.2,
                haptics_enabled: true,
                ..TrackpadConfig::default()
            },
            gyro: GyroConfig {
                target: GyroTarget::RelativeMouse,
                activation: GyroActivation::RightPadTouch,
                sensitivity: 1.15,
                deadzone_dps: 1.2,
                invert_x: false,
                invert_y: false,
            },
            left_grip: PaddleBinding::South,
            right_grip: PaddleBinding::West,
            right_pad_click_is_mouse_left: false,
            left_pad_click_is_mouse_right: false,
        },
    }
}

/// Return all 4 built-in Steam Controller presets in UI display order.
pub fn builtin_profiles() -> Vec<SteamControllerProfile> {
    PresetId::ALL.into_iter().map(builtin_profile).collect()
}

/// Persistent Steam Controller configuration stored in `<config>/steam-controller.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteamControllerConfig {
    /// Opt-in toggle for Irori's native Steam Controller HID driver.
    /// Off by default so Steam Input and external `scc-daemon` are never
    /// conflicted with unexpectedly.
    pub native_enabled: bool,
    /// Desktop / browser focus-switch behavior (`HardwareLizard` default).
    pub desktop_switch_mode: DesktopSwitchMode,
    /// Active global profile id (matches a [`PresetId`] or custom profile id).
    pub active_profile_id: String,
    /// Editable global profile overrides (when customized in the Controller Hub).
    pub active_profile: SteamControllerProfile,
    /// Optional user-defined profiles keyed by id.
    pub custom_profiles: Vec<SteamControllerProfile>,
    /// Per-game profile overrides keyed by `GameId::key()` -> profile id.
    pub game_profiles: BTreeMap<String, String>,
    /// Omit active Valve `0x28de` `/dev/hidraw*` nodes from Linux bubblewrap
    /// sandboxes while native Steam Controller mode owns the device.
    pub hide_hidraw_in_sandbox: bool,
    /// Set `SDL_JOYSTICK_HIDAPI_STEAM=0` for launched games while native Steam
    /// Controller mode owns the device so SDL HIDAPI cannot fight over reports.
    pub disable_sdl_hidapi_steam: bool,
}

impl Default for SteamControllerConfig {
    fn default() -> Self {
        let profile = builtin_profile(PresetId::GamepadWithGyroMouse);
        Self {
            native_enabled: false,
            desktop_switch_mode: DesktopSwitchMode::HardwareLizard,
            active_profile_id: profile.id.clone(),
            active_profile: profile,
            custom_profiles: Vec::new(),
            game_profiles: BTreeMap::new(),
            hide_hidraw_in_sandbox: true,
            disable_sdl_hidapi_steam: true,
        }
    }
}

impl SteamControllerConfig {
    /// Resolve the effective [`SteamControllerProfile`] for an optional game key.
    pub fn resolve_profile(&self, game_key: Option<&str>) -> SteamControllerProfile {
        if let Some(key) = game_key
            && let Some(profile_id) = self.game_profiles.get(key)
            && let Some(found) = self.find_profile_by_id(profile_id)
        {
            return found;
        }
        self.active_profile.clone()
    }

    /// Look up a profile by id across active, custom, and built-in presets.
    pub fn find_profile_by_id(&self, id: &str) -> Option<SteamControllerProfile> {
        if self.active_profile.id == id {
            return Some(self.active_profile.clone());
        }
        if let Some(custom) = self.custom_profiles.iter().find(|p| p.id == id) {
            return Some(custom.clone());
        }
        PresetId::from_id(id).map(builtin_profile)
    }

    /// Apply a built-in preset as the active global profile.
    pub fn select_preset(&mut self, preset: PresetId) {
        let profile = builtin_profile(preset);
        self.active_profile_id = profile.id.clone();
        self.active_profile = profile;
    }
}
