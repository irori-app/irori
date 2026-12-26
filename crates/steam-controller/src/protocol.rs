//! Wired USB (`0x1102`) and 2.4 GHz wireless dongle (`0x1142`) Valve Steam
//! Controller 64-byte HID input decoder and 65-byte feature-report encoders.
//!
//! All slice accesses are bounds-checked (`.get(...)`) so arbitrary or
//! truncated reports never panic.

use crate::state::{Buttons, ImuReading, SteamControllerState, battery_percent_from_mv};

/// Standard USB HID input report size for wired and wireless Steam Controllers.
pub const INPUT_REPORT_LEN: usize = 64;

/// Standard USB HID feature report buffer size (`1` report ID byte + `64` bytes).
pub const FEATURE_REPORT_LEN: usize = 65;

/// Input packet type: full controller state + optional 6-DoF IMU payload.
pub const PTID_STATE_DATA: u8 = 0x01;
/// Input packet type: wireless receiver hotplug connect/disconnect notification.
pub const PTID_HOTPLUG: u8 = 0x03;
/// Input packet type: wireless idle heartbeat carrying battery voltage.
pub const PTID_IDLE: u8 = 0x04;

/// Feature command: clear hardware lizard-mode digital keyboard/mouse mappings.
pub const ID_CLEAR_DIGITAL_MAPPINGS: u8 = 0x81;
/// Feature command: restore hardware lizard-mode default digital mappings.
pub const ID_SET_DEFAULT_DIGITAL_MAPPINGS: u8 = 0x85;
/// Feature command: write `(setting_id: u8, value: u16 LE)` register pairs.
pub const ID_SET_SETTINGS_VALUES: u8 = 0x87;
/// Feature command: trigger a voice-coil haptic pulse on left or right trackpad.
pub const ID_TRIGGER_HAPTIC_PULSE: u8 = 0x8f;
/// Feature command: query current wireless receiver connection state.
pub const ID_DONGLE_GET_WIRELESS_STATE: u8 = 0xb4;
/// Feature command: play a built-in haptic speaker chime (off by default).
pub const ID_PLAY_AUDIO: u8 = 0xb6;

/// Setting register: left trackpad lizard/raw mode (`0x03` disables lizard).
pub const SETTING_LEFT_TRACKPAD_MODE: u8 = 0x07;
/// Setting register: right trackpad lizard/raw mode (`0x00` lizard mouse, `0x03` raw).
pub const SETTING_RIGHT_TRACKPAD_MODE: u8 = 0x08;
/// Setting register: firmware mouse smoothing (`0x00` off, `0x01` on).
pub const SETTING_SMOOTH_ABSOLUTE_MOUSE: u8 = 0x18;
/// Setting register: IMU streaming bitmask (`ImuFlags`).
pub const SETTING_IMU_MODE: u8 = 0x30;
/// Setting register: left-pad hardware click haptic (`0x00` off, `0x01` on).
pub const SETTING_LPAD_HAPTIC: u8 = 0x34;

/// Trackpad firmware mode value disabling hardware lizard mouse/scroll emulation.
pub const TRACKPAD_MODE_RAW: u16 = 0x0003;
/// Trackpad firmware mode value enabling hardware lizard mouse emulation.
pub const TRACKPAD_MODE_LIZARD_MOUSE: u16 = 0x0000;

/// Bitmask controlling which 6-DoF IMU sensors the Steam Controller firmware streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImuFlags(u16);

impl ImuFlags {
    pub const OFF: Self = Self(0x0000);
    pub const QUAT: Self = Self(0x0004);
    pub const ACCEL: Self = Self(0x0008);
    pub const GYRO: Self = Self(0x0010);
    pub const ACCEL_AND_GYRO: Self = Self(0x0018);
    pub const FULL_6DOF_QUAT: Self = Self(0x001c);

    pub const fn raw(self) -> u16 {
        self.0
    }
}

/// Which haptic voice-coil actuator to pulse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HapticPad {
    Right = 0,
    Left = 1,
}

/// Parameters for a single Steam Controller haptic pulse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HapticPulse {
    pub pad: HapticPad,
    /// Pulse high duration in microseconds (clamped safely to hardware range).
    pub duration_us: u16,
    /// Interval between repeated pulses in microseconds.
    pub interval_us: u16,
    /// Number of pulse cycles.
    pub count: u16,
}

impl HapticPulse {
    /// Crisp subtle trackball/scroll detent tick.
    pub const fn tick(pad: HapticPad) -> Self {
        Self {
            pad,
            duration_us: 120,
            interval_us: 0,
            count: 1,
        }
    }

    /// Medium confirmation pulse (mode switch or test button).
    pub const fn confirm(pad: HapticPad) -> Self {
        Self {
            pad,
            duration_us: 320,
            interval_us: 800,
            count: 2,
        }
    }
}

/// Decoded result of one 64-byte wired or wireless dongle input report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputPacket {
    /// Updated controller input snapshot.
    State(SteamControllerState),
    /// Wireless dongle link notification (`true` = connected, `false` = disconnected).
    Hotplug { connected: bool },
    /// Wireless idle heartbeat carrying battery voltage and derived percentage.
    Idle {
        battery_mv: u16,
        battery_percent: u8,
    },
    /// Unknown or non-actionable firmware packet type.
    Ignored(u8),
}

fn read_u16_le(buf: &[u8], offset: usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_i16_le(buf: &[u8], offset: usize) -> Option<i16> {
    let bytes: [u8; 2] = buf.get(offset..offset + 2)?.try_into().ok()?;
    Some(i16::from_le_bytes(bytes))
}

fn read_u32_le(buf: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// Decode a 64-byte wired or wireless dongle Steam Controller HID input report
/// into an [`InputPacket`], preserving untouched fields from `prev` (such as
/// interleaved stick vs. left-touchpad coordinates and cached battery telemetry).
pub fn decode_input_report(raw: &[u8], prev: &SteamControllerState) -> Option<InputPacket> {
    // Some OS HID transports prepend report ID `0x00`; normalize to 64-byte payload.
    let data = if raw.len() == FEATURE_REPORT_LEN && raw.first() == Some(&0x00) {
        raw.get(1..)?
    } else {
        raw
    };
    if data.len() < 8 {
        return None;
    }
    if *data.first()? != 0x01 {
        return None;
    }
    let ptid = *data.get(2)?;
    match ptid {
        PTID_STATE_DATA => decode_state_packet(data, prev),
        PTID_HOTPLUG => {
            let status = *data.get(4)?;
            let connected = status == 0x02;
            Some(InputPacket::Hotplug { connected })
        }
        PTID_IDLE => {
            let mv = read_u16_le(data, 12)?;
            Some(InputPacket::Idle {
                battery_mv: mv,
                battery_percent: battery_percent_from_mv(mv),
            })
        }
        other => Some(InputPacket::Ignored(other)),
    }
}

fn decode_state_packet(data: &[u8], prev: &SteamControllerState) -> Option<InputPacket> {
    if data.len() < 48 {
        return None;
    }
    let seq = read_u32_le(data, 4)?;
    let b0 = *data.get(8)?;
    let b1 = *data.get(9)?;
    let b2 = *data.get(10)?;
    let buttons = Buttons::from_raw_bytes(b0, b1, b2);
    let left_trigger = *data.get(11)?;
    let right_trigger = *data.get(12)?;

    let left_x = read_i16_le(data, 16)?;
    let left_y = read_i16_le(data, 18)?;
    let right_x = read_i16_le(data, 20)?;
    let right_y = read_i16_le(data, 22)?;

    // Valve multiplexes the analog stick and left touchpad onto bytes 16..20.
    // When `LEFT_PAD_TOUCH` is set, bytes 16..20 hold left touchpad coordinates
    // and we preserve the last known stick position; otherwise they hold the
    // analog stick and we zero the left touchpad unless `LPAD_AND_JOY` signals
    // interleaved dual reporting.
    let (stick, left_pad) = if buttons.left_pad_touched() {
        let stick = if buttons.contains(Buttons::LPAD_AND_JOY) {
            prev.stick
        } else {
            (0, 0)
        };
        (stick, (left_x, left_y))
    } else {
        let lpad = if buttons.contains(Buttons::LPAD_AND_JOY) {
            prev.left_pad
        } else {
            (0, 0)
        };
        ((left_x, left_y), lpad)
    };

    let right_pad = if buttons.right_pad_touched() {
        (right_x, right_y)
    } else {
        (0, 0)
    };

    let accel = [
        read_i16_le(data, 28)?,
        read_i16_le(data, 30)?,
        read_i16_le(data, 32)?,
    ];
    let gyro = [
        read_i16_le(data, 34)?,
        read_i16_le(data, 36)?,
        read_i16_le(data, 38)?,
    ];
    let quat = [
        read_i16_le(data, 40)?,
        read_i16_le(data, 42)?,
        read_i16_le(data, 44)?,
        read_i16_le(data, 46)?,
    ];
    let imu = ImuReading::from_raw(accel, gyro, quat);

    Some(InputPacket::State(SteamControllerState {
        packet_seq: seq,
        buttons,
        left_trigger,
        right_trigger,
        stick,
        left_pad,
        right_pad,
        imu,
        battery_mv: prev.battery_mv,
        battery_percent: prev.battery_percent,
        connected: true,
    }))
}

fn feature_report(cmd: u8, payload: &[u8]) -> [u8; FEATURE_REPORT_LEN] {
    let mut buf = [0u8; FEATURE_REPORT_LEN];
    buf[0] = 0x00; // HID report ID
    buf[1] = cmd;
    let clamped = payload.len().min(FEATURE_REPORT_LEN - 3);
    buf[2] = clamped as u8;
    if let (Some(dst), Some(src)) = (buf.get_mut(3..3 + clamped), payload.get(..clamped)) {
        dst.copy_from_slice(src);
    }
    buf
}

/// Encode `ID_CLEAR_DIGITAL_MAPPINGS (0x81)` to silence hardware lizard keyboard/mouse clicks.
pub fn encode_clear_digital_mappings() -> [u8; FEATURE_REPORT_LEN] {
    feature_report(ID_CLEAR_DIGITAL_MAPPINGS, &[])
}

/// Encode `ID_SET_DEFAULT_DIGITAL_MAPPINGS (0x85)` to restore hardware lizard mode bindings.
pub fn encode_set_default_digital_mappings() -> [u8; FEATURE_REPORT_LEN] {
    feature_report(ID_SET_DEFAULT_DIGITAL_MAPPINGS, &[])
}

/// Encode `ID_DONGLE_GET_WIRELESS_STATE (0xb4)` to ask the dongle for current connect status.
pub fn encode_dongle_wireless_state_query() -> [u8; FEATURE_REPORT_LEN] {
    feature_report(ID_DONGLE_GET_WIRELESS_STATE, &[])
}

/// Encode `ID_SET_SETTINGS_VALUES (0x87)` with up to 20 `(register, u16)` pairs.
pub fn encode_settings_values(pairs: &[(u8, u16)]) -> [u8; FEATURE_REPORT_LEN] {
    let mut payload = [0u8; FEATURE_REPORT_LEN - 3];
    let mut offset = 0usize;
    for &(reg, val) in pairs {
        if offset + 3 > payload.len() {
            break;
        }
        let [lo, hi] = val.to_le_bytes();
        payload[offset] = reg;
        payload[offset + 1] = lo;
        payload[offset + 2] = hi;
        offset += 3;
    }
    feature_report(ID_SET_SETTINGS_VALUES, &payload[..offset])
}

/// Encode a settings feature report configuring the Steam Controller 6-DoF IMU mode.
pub fn encode_imu_mode(flags: ImuFlags) -> [u8; FEATURE_REPORT_LEN] {
    encode_settings_values(&[(SETTING_IMU_MODE, flags.raw())])
}

/// Encode `ID_TRIGGER_HAPTIC_PULSE (0x8f)` for one left or right trackpad voice-coil pulse.
pub fn encode_haptic_pulse(pulse: HapticPulse) -> [u8; FEATURE_REPORT_LEN] {
    let [d_lo, d_hi] = pulse.duration_us.to_le_bytes();
    let [i_lo, i_hi] = pulse.interval_us.to_le_bytes();
    let [c_lo, c_hi] = pulse.count.to_le_bytes();
    feature_report(
        ID_TRIGGER_HAPTIC_PULSE,
        &[pulse.pad as u8, d_lo, d_hi, i_lo, i_hi, c_lo, c_hi],
    )
}

/// Encode `ID_PLAY_AUDIO (0xb6)` for an optional Steam Controller chime.
pub fn encode_play_audio(sound_id: u8) -> [u8; FEATURE_REPORT_LEN] {
    feature_report(ID_PLAY_AUDIO, &[sound_id, 0, 0, 0])
}

/// Feature report batch that switches a Steam Controller out of hardware lizard
/// mode into raw Irori control (with configurable IMU streaming).
pub fn encode_lizard_disable_batch(imu: ImuFlags) -> [[u8; FEATURE_REPORT_LEN]; 2] {
    [
        encode_clear_digital_mappings(),
        encode_settings_values(&[
            (SETTING_LEFT_TRACKPAD_MODE, TRACKPAD_MODE_RAW),
            (SETTING_RIGHT_TRACKPAD_MODE, TRACKPAD_MODE_RAW),
            (SETTING_SMOOTH_ABSOLUTE_MOUSE, 0),
            (SETTING_LPAD_HAPTIC, 0),
            (SETTING_IMU_MODE, imu.raw()),
        ]),
    ]
}

/// Feature report batch that cleanly restores hardware lizard mode (desktop
/// mouse + click + scroll + IMU off) when exiting a game, switching to a
/// browser, or shutting down Irori.
pub fn encode_lizard_enable_batch() -> [[u8; FEATURE_REPORT_LEN]; 2] {
    [
        encode_set_default_digital_mappings(),
        encode_settings_values(&[
            (SETTING_LEFT_TRACKPAD_MODE, TRACKPAD_MODE_LIZARD_MOUSE),
            (SETTING_RIGHT_TRACKPAD_MODE, TRACKPAD_MODE_LIZARD_MOUSE),
            (SETTING_SMOOTH_ABSOLUTE_MOUSE, 1),
            (SETTING_LPAD_HAPTIC, 1),
            (SETTING_IMU_MODE, ImuFlags::OFF.raw()),
        ]),
    ]
}
