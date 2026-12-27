//! Normalized hardware state snapshot decoded from Steam Controller wired,
//! wireless dongle, and BLE HID reports.

use serde::{Deserialize, Serialize};

/// MPU-6500 accelerometer scale (`±2 g` full scale -> `16384 LSB/g`).
pub const ACCEL_COUNTS_PER_G: f32 = 16_384.0;

/// MPU-6500 gyroscope scale (`±2000 deg/s` full scale -> `16.384 LSB/(deg/s)`).
pub const GYRO_COUNTS_PER_DPS: f32 = 32_768.0 / 2_000.0;

/// Minimum battery voltage (2x AA cells depleted, in millivolts).
const BATTERY_MIN_MV: u16 = 2_000;
/// Full battery voltage (2x fresh AA cells, in millivolts).
const BATTERY_MAX_MV: u16 = 3_000;

/// Convert a Steam Controller battery voltage reading (in millivolts) to `0..=100%`.
pub fn battery_percent_from_mv(mv: u16) -> u8 {
    if mv <= BATTERY_MIN_MV {
        return 0;
    }
    if mv >= BATTERY_MAX_MV {
        return 100;
    }
    let span = u32::from(BATTERY_MAX_MV - BATTERY_MIN_MV);
    let above = u32::from(mv - BATTERY_MIN_MV);
    ((above * 100) / span) as u8
}

/// Digital button and touch-sensor state from the 24-bit Valve button bitfield.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Buttons(u32);

impl Buttons {
    // Byte 0 (report byte 8)
    pub const RIGHT_TRIGGER_CLICK: u32 = 1 << 0;
    pub const LEFT_TRIGGER_CLICK: u32 = 1 << 1;
    pub const RIGHT_BUMPER: u32 = 1 << 2;
    pub const LEFT_BUMPER: u32 = 1 << 3;
    pub const Y: u32 = 1 << 4;
    pub const B: u32 = 1 << 5;
    pub const X: u32 = 1 << 6;
    pub const A: u32 = 1 << 7;

    // Byte 1 (report byte 9)
    pub const DPAD_UP: u32 = 1 << 8;
    pub const DPAD_RIGHT: u32 = 1 << 9;
    pub const DPAD_LEFT: u32 = 1 << 10;
    pub const DPAD_DOWN: u32 = 1 << 11;
    pub const BACK: u32 = 1 << 12;
    pub const STEAM: u32 = 1 << 13;
    pub const START: u32 = 1 << 14;
    pub const LEFT_GRIP: u32 = 1 << 15;

    // Byte 2 (report byte 10)
    pub const RIGHT_GRIP: u32 = 1 << 16;
    pub const LEFT_PAD_CLICK: u32 = 1 << 17;
    pub const RIGHT_PAD_CLICK: u32 = 1 << 18;
    pub const LEFT_PAD_TOUCH: u32 = 1 << 19;
    pub const RIGHT_PAD_TOUCH: u32 = 1 << 20;
    pub const STICK_CLICK: u32 = 1 << 22;
    pub const LPAD_AND_JOY: u32 = 1 << 23;

    /// Construct from the raw 3 button bytes `[b0, b1, b2]` in a Valve HID packet.
    pub const fn from_raw_bytes(b0: u8, b1: u8, b2: u8) -> Self {
        Self((b0 as u32) | ((b1 as u32) << 8) | ((b2 as u32) << 16))
    }

    /// Raw 24-bit integer value.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether all bits in `mask` are set.
    pub const fn contains(self, mask: u32) -> bool {
        (self.0 & mask) == mask
    }

    /// Return a copy with `mask` bits set or cleared.
    pub const fn with(self, mask: u32, pressed: bool) -> Self {
        if pressed {
            Self(self.0 | mask)
        } else {
            Self(self.0 & !mask)
        }
    }

    /// Whether the physical analog stick click is held (distinguished from
    /// left-pad click via the raw hardware bit).
    pub const fn stick_clicked(self) -> bool {
        self.contains(Self::STICK_CLICK)
    }

    /// Whether a finger is currently touching the left touchpad.
    pub const fn left_pad_touched(self) -> bool {
        self.contains(Self::LEFT_PAD_TOUCH)
    }

    /// Whether a finger is currently touching the right touchpad.
    pub const fn right_pad_touched(self) -> bool {
        self.contains(Self::RIGHT_PAD_TOUCH)
    }
}

/// Scaled 6-DoF IMU sample plus optional orientation quaternion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ImuReading {
    /// Linear acceleration in standard gravity (`g`): `[X, Y, Z]`.
    pub accel_g: [f32; 3],
    /// Angular velocity in degrees per second (`deg/s`): `[pitch, roll, yaw]`.
    pub gyro_dps: [f32; 3],
    /// Raw orientation quaternion `[w, x, y, z]` reported by the firmware.
    pub quat: [i16; 4],
    /// Whether this reading contains non-zero active IMU samples.
    pub valid: bool,
}

impl ImuReading {
    /// Scale raw 16-bit signed MPU-6500 accelerometer and gyroscope registers.
    pub fn from_raw(accel: [i16; 3], gyro: [i16; 3], quat: [i16; 4]) -> Self {
        let valid = accel != [0, 0, 0] || gyro != [0, 0, 0] || quat != [0, 0, 0, 0];
        Self {
            accel_g: [
                f32::from(accel[0]) / ACCEL_COUNTS_PER_G,
                f32::from(accel[1]) / ACCEL_COUNTS_PER_G,
                f32::from(accel[2]) / ACCEL_COUNTS_PER_G,
            ],
            gyro_dps: [
                f32::from(gyro[0]) / GYRO_COUNTS_PER_DPS,
                f32::from(gyro[1]) / GYRO_COUNTS_PER_DPS,
                f32::from(gyro[2]) / GYRO_COUNTS_PER_DPS,
            ],
            quat,
            valid,
        }
    }
}

/// Normalized snapshot of all Steam Controller inputs and telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SteamControllerState {
    /// Sequence number from wired/dongle packets (monotonically wrapping).
    pub packet_seq: u32,
    /// Digital buttons and capacitive touch flags.
    pub buttons: Buttons,
    /// Left analog trigger (`0..=255`).
    pub left_trigger: u8,
    /// Right analog trigger (`0..=255`).
    pub right_trigger: u8,
    /// Physical analog thumbstick `(x, y)` in `-32768..=32767` (`+y` is up).
    pub stick: (i16, i16),
    /// Left capacitive touchpad `(x, y)` in `-32768..=32767` (`+y` is up).
    pub left_pad: (i16, i16),
    /// Right capacitive touchpad `(x, y)` in `-32768..=32767` (`+y` is up).
    pub right_pad: (i16, i16),
    /// Latest 6-DoF IMU reading.
    pub imu: ImuReading,
    /// Battery voltage in millivolts (wireless/BLE reports), if reported.
    pub battery_mv: Option<u16>,
    /// Derived battery percentage (`0..=100`), if reported.
    pub battery_percent: Option<u8>,
    /// Whether the wireless controller link is currently connected.
    pub connected: bool,
}

impl Default for SteamControllerState {
    fn default() -> Self {
        Self {
            packet_seq: 0,
            buttons: Buttons::default(),
            left_trigger: 0,
            right_trigger: 0,
            stick: (0, 0),
            left_pad: (0, 0),
            right_pad: (0, 0),
            imu: ImuReading::default(),
            battery_mv: None,
            battery_percent: None,
            connected: true,
        }
    }
}
