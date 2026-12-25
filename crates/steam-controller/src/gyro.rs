//! Deterministic 6-DoF gyroscope processor for the Valve Steam Controller.
//!
//! Translates scaled `deg/s` angular velocity from the Steam Controller's
//! MPU-6500 IMU into relative mouse deltas, virtual right-stick deflection, or
//! Cemuhook DSU passthrough samples, gated by configurable activation triggers
//! (such as right touchpad touch or trigger soft-pull).

use serde::{Deserialize, Serialize};

use crate::state::{Buttons, ImuReading, SteamControllerState};

/// Trigger condition controlling when gyro aiming is active.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GyroActivation {
    Off,
    #[default]
    RightPadTouch,
    LeftTriggerSoftPull,
    RightTriggerSoftPull,
    LeftGrip,
    RightGrip,
    AlwaysOn,
}

impl GyroActivation {
    pub const ALL: [Self; 7] = [
        Self::Off,
        Self::RightPadTouch,
        Self::LeftTriggerSoftPull,
        Self::RightTriggerSoftPull,
        Self::LeftGrip,
        Self::RightGrip,
        Self::AlwaysOn,
    ];

    /// Whether the activation trigger is currently satisfied by `state`.
    pub fn is_active(self, state: &SteamControllerState) -> bool {
        const SOFT_PULL_THRESHOLD: u8 = 48;
        match self {
            Self::Off => false,
            Self::RightPadTouch => state.buttons.right_pad_touched(),
            Self::LeftTriggerSoftPull => state.left_trigger >= SOFT_PULL_THRESHOLD,
            Self::RightTriggerSoftPull => state.right_trigger >= SOFT_PULL_THRESHOLD,
            Self::LeftGrip => state.buttons.contains(Buttons::LEFT_GRIP),
            Self::RightGrip => state.buttons.contains(Buttons::RIGHT_GRIP),
            Self::AlwaysOn => true,
        }
    }
}

/// Destination output for processed gyroscope velocity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GyroTarget {
    Off,
    #[default]
    RelativeMouse,
    RightStick,
    DsuPassthrough,
}

impl GyroTarget {
    pub const ALL: [Self; 4] = [
        Self::Off,
        Self::RelativeMouse,
        Self::RightStick,
        Self::DsuPassthrough,
    ];
}

/// User configuration for Steam Controller gyroscope aiming and motion output.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GyroConfig {
    pub target: GyroTarget,
    pub activation: GyroActivation,
    /// Angular-to-pointer sensitivity (`0.2..=4.0`, default `1.0`).
    pub sensitivity: f32,
    /// Angular velocity deadzone in `deg/s` to reject hand jitter.
    pub deadzone_dps: f32,
    /// Invert horizontal yaw axis.
    pub invert_x: bool,
    /// Invert vertical pitch axis.
    pub invert_y: bool,
}

impl Default for GyroConfig {
    fn default() -> Self {
        Self {
            target: GyroTarget::RelativeMouse,
            activation: GyroActivation::RightPadTouch,
            sensitivity: 1.0,
            deadzone_dps: 1.5,
            invert_x: false,
            invert_y: false,
        }
    }
}

impl GyroConfig {
    /// Whether this profile requires the Steam Controller firmware to stream IMU data.
    pub fn needs_imu_stream(self) -> bool {
        self.target != GyroTarget::Off && self.activation != GyroActivation::Off
    }
}

/// Output produced by one tick of [`GyroProcessor`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GyroOutput {
    pub mouse_delta: (f32, f32),
    pub right_stick_delta: (f32, f32),
    pub dsu_sample: Option<ImuReading>,
    pub active: bool,
}

/// Pure, jitter-filtered 6-DoF gyro processor.
#[derive(Debug, Default, Clone)]
pub struct GyroProcessor {
    smooth_x: f32,
    smooth_y: f32,
}

impl GyroProcessor {
    /// Pointer counts per degree of rotation at sensitivity `1.0`.
    const MOUSE_COUNTS_PER_DEG: f32 = 8.0;
    /// Full-deflection angular velocity (`deg/s`) when mapping to virtual right stick.
    const STICK_MAX_DPS: f32 = 180.0;

    pub fn reset(&mut self) {
        self.smooth_x = 0.0;
        self.smooth_y = 0.0;
    }

    /// Process the current controller snapshot and return gyro outputs.
    ///
    /// When `dsu_subscribed` is true, raw 6-DoF readings are also forwarded via
    /// `dsu_sample` whenever the IMU is streaming so emulators receive motion
    /// even if `target` is `DsuPassthrough` or `RelativeMouse`.
    pub fn update(
        &mut self,
        state: &SteamControllerState,
        cfg: &GyroConfig,
        dt_secs: f32,
        dsu_subscribed: bool,
    ) -> GyroOutput {
        let mut out = GyroOutput::default();
        if !state.imu.valid {
            self.reset();
            return out;
        }
        if dsu_subscribed || cfg.target == GyroTarget::DsuPassthrough {
            out.dsu_sample = Some(state.imu);
        }
        if cfg.target == GyroTarget::Off || !cfg.activation.is_active(state) {
            self.reset();
            return out;
        }

        out.active = true;
        let dt = dt_secs.clamp(0.0005, 0.1);
        let dz = cfg.deadzone_dps.clamp(0.0, 25.0);
        let sens = cfg.sensitivity.clamp(0.1, 5.0);

        // Steam Controller IMU axes: [0] = pitch (+up), [1] = roll, [2] = yaw (+left).
        let raw_yaw = -state.imu.gyro_dps[2];
        let raw_pitch = -state.imu.gyro_dps[0];

        let yaw = apply_deadzone(raw_yaw, dz) * if cfg.invert_x { -1.0 } else { 1.0 };
        let pitch = apply_deadzone(raw_pitch, dz) * if cfg.invert_y { -1.0 } else { 1.0 };

        // Light smoothing suppresses sensor quantization jitter without adding lag.
        self.smooth_x = self.smooth_x * 0.25 + yaw * 0.75;
        self.smooth_y = self.smooth_y * 0.25 + pitch * 0.75;

        match cfg.target {
            GyroTarget::RelativeMouse => {
                let dx = self.smooth_x * dt * Self::MOUSE_COUNTS_PER_DEG * sens;
                let dy = self.smooth_y * dt * Self::MOUSE_COUNTS_PER_DEG * sens;
                out.mouse_delta = (dx, dy);
            }
            GyroTarget::RightStick => {
                let sx = ((self.smooth_x / Self::STICK_MAX_DPS) * sens).clamp(-1.0, 1.0);
                let sy = ((self.smooth_y / Self::STICK_MAX_DPS) * sens).clamp(-1.0, 1.0);
                out.right_stick_delta = (sx, sy);
            }
            GyroTarget::DsuPassthrough | GyroTarget::Off => {}
        }
        out
    }
}

fn apply_deadzone(value: f32, deadzone: f32) -> f32 {
    let abs = value.abs();
    if abs <= deadzone {
        0.0
    } else {
        (abs - deadzone) * value.signum()
    }
}
