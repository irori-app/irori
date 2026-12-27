//! Pure-Rust Valve Steam Controller HID report codec, dual-touchpad/trackball
//! physics, 6-DoF gyro processor, rear grip paddles, haptic pulses, profile
//! persistence, and desktop/lizard-mode focus state machine.
//!
//! Enforces `#![forbid(unsafe_code)]` with zero OS FFI so every parser,
//! feature-report encoder, input mapper, and policy transition runs
//! deterministically in offline unit tests and `cargo-fuzz` targets.

#![forbid(unsafe_code)]

pub mod ble;
pub mod config;
pub mod focus_policy;
pub mod gyro;
pub mod ids;
pub mod mapper;
pub mod profile;
pub mod protocol;
pub mod state;
pub mod trackpad;

#[cfg(test)]
mod tests;

pub use ble::{BleChunkHeader, decode_ble_report};
pub use config::{load_config, load_config_from, save_config, save_config_to};
pub use focus_policy::{ControllerMode, FocusEvent, FocusPolicy, ModeTransition};
pub use gyro::{GyroActivation, GyroConfig, GyroOutput, GyroProcessor, GyroTarget};
pub use ids::{
    BLE_GATT_FEATURE_UUID, BLE_GATT_INPUT_UUID, BLE_GATT_SERVICE_UUID, BLE_REPORT_ID,
    DONGLE_INTERFACES, PID_BLE, PID_DONGLE, PID_WIRED, TransportKind, VALVE_VID,
    WIRED_CONTROL_INTERFACE, is_steam_controller_vid_pid, transport_for_vid_pid,
};
pub use mapper::{
    HapticBatch, MappedOutput, MouseButton, MouseDelta, SteamControllerMapper, VirtualPadState,
};
pub use profile::{
    DesktopSwitchMode, PaddleBinding, PresetId, SteamControllerConfig, SteamControllerProfile,
    builtin_profile, builtin_profiles,
};
pub use protocol::{
    FEATURE_REPORT_LEN, HapticPad, HapticPulse, INPUT_REPORT_LEN, ImuFlags, InputPacket,
    decode_input_report, encode_clear_digital_mappings, encode_dongle_wireless_state_query,
    encode_haptic_pulse, encode_imu_mode, encode_lizard_disable_batch, encode_lizard_enable_batch,
    encode_play_audio, encode_set_default_digital_mappings, encode_settings_values,
};
pub use state::{Buttons, ImuReading, SteamControllerState, battery_percent_from_mv};
pub use trackpad::{TrackpadConfig, TrackpadMode, TrackpadOutput, TrackpadProcessor};
