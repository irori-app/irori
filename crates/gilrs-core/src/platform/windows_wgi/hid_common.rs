// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Irori patch: shared protocol traits, pure types, and diffing helpers for
//! the Windows native HID backend (`hid.rs`, `gamepad.rs`, `playstation.rs`, `nintendo/`).

use std::fmt::Debug;
use std::time::Instant;

use crate::PowerInfo;

/// Physical transport inferred from HID report length and device interface path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transport {
    Usb,
    Bluetooth,
}

/// Compact atomic-storable encoding of [`PowerInfo`] for lock-free sharing
/// between the HID reader thread and `Gamepad::power_info()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PackedPower(u8);

impl PackedPower {
    pub(crate) const UNKNOWN: u8 = 0x00;
    const WIRED: u8 = 0x01;
    const CHARGED: u8 = 0x02;
    const DISCHARGING_BASE: u8 = 0x10;
    const CHARGING_BASE: u8 = 0x80;

    /// Encode `info` into one byte, clamping battery percentages to `0..=100`.
    pub(crate) fn encode(info: PowerInfo) -> u8 {
        match info {
            PowerInfo::Unknown => Self::UNKNOWN,
            PowerInfo::Wired => Self::WIRED,
            PowerInfo::Charged => Self::CHARGED,
            PowerInfo::Discharging(p) => Self::DISCHARGING_BASE + p.min(100),
            PowerInfo::Charging(p) => Self::CHARGING_BASE + p.min(100),
        }
    }

    /// Decode a packed byte into [`PowerInfo`]; unrecognized values return [`PowerInfo::Unknown`].
    pub(crate) fn decode(raw: u8) -> PowerInfo {
        match raw {
            Self::WIRED => PowerInfo::Wired,
            Self::CHARGED => PowerInfo::Charged,
            v if (Self::DISCHARGING_BASE..=Self::DISCHARGING_BASE + 100).contains(&v) => {
                PowerInfo::Discharging(v - Self::DISCHARGING_BASE)
            }
            v if (Self::CHARGING_BASE..=Self::CHARGING_BASE + 100).contains(&v) => {
                PowerInfo::Charging(v - Self::CHARGING_BASE)
            }
            _ => PowerInfo::Unknown,
        }
    }
}

// Bitmask flags for the 15 controls matching `windows_wgi::native_ev_codes::BUTTONS`.
pub(crate) const BTN_BIT_WEST: u16 = 1 << 0;
pub(crate) const BTN_BIT_SOUTH: u16 = 1 << 1;
pub(crate) const BTN_BIT_EAST: u16 = 1 << 2;
pub(crate) const BTN_BIT_NORTH: u16 = 1 << 3;
pub(crate) const BTN_BIT_LT: u16 = 1 << 4;
pub(crate) const BTN_BIT_RT: u16 = 1 << 5;
pub(crate) const BTN_BIT_SELECT: u16 = 1 << 6;
pub(crate) const BTN_BIT_START: u16 = 1 << 7;
pub(crate) const BTN_BIT_MODE: u16 = 1 << 8;
pub(crate) const BTN_BIT_LTHUMB: u16 = 1 << 9;
pub(crate) const BTN_BIT_RTHUMB: u16 = 1 << 10;
pub(crate) const BTN_BIT_DPAD_UP: u16 = 1 << 11;
pub(crate) const BTN_BIT_DPAD_RIGHT: u16 = 1 << 12;
pub(crate) const BTN_BIT_DPAD_DOWN: u16 = 1 << 13;
pub(crate) const BTN_BIT_DPAD_LEFT: u16 = 1 << 14;

/// Decoded controller snapshot in `windows_wgi` scale (`-i32::MAX..=i32::MAX`
/// for sticks with Y down-positive, `0..=i32::MAX` for triggers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct HidState {
    pub(crate) left_x: i32,
    pub(crate) left_y: i32,
    pub(crate) right_x: i32,
    pub(crate) right_y: i32,
    pub(crate) left_trigger: i32,
    pub(crate) right_trigger: i32,
    pub(crate) buttons: u16,
}

impl HidState {
    pub(crate) const NEUTRAL: Self = Self {
        left_x: 0,
        left_y: 0,
        right_x: 0,
        right_y: 0,
        left_trigger: 0,
        right_trigger: 0,
        buttons: 0,
    };
}

/// Decoded HID input report: normalized control state plus optional battery info.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParsedReport {
    pub(crate) state: HidState,
    pub(crate) power: Option<PowerInfo>,
}

/// Identifying and descriptor-cap metadata for one enumerated HID collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HidDeviceInfo {
    pub(crate) vendor_id: u16,
    pub(crate) product_id: u16,
    pub(crate) usage_page: u16,
    pub(crate) usage: u16,
    pub(crate) input_report_len: u16,
    pub(crate) output_report_len: u16,
}

/// Typed failure returned by [`HidReportSink::write_report`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HidWriteError {
    Disconnected,
    TimedOut,
    ShortWrite,
    Io,
}

/// Transport-independent sink for outbound HID output reports.
pub(crate) trait HidReportSink {
    /// Write one raw output report, returning an error class on failure.
    fn write_report(&mut self, report: &[u8]) -> Result<(), HidWriteError>;
}

/// Vendor-specific outbound rumble and disconnect teardown handler.
pub(crate) trait HidOutput: Send + Debug {
    /// Encode and send a rumble update through `sink`; returns `true` on success or intentional skip.
    fn write_rumble(&mut self, sink: &mut dyn HidReportSink, strong: u16, weak: u16) -> bool;

    /// Best-effort cleanup sent once when disconnecting or shutting down.
    fn teardown(&mut self, _sink: &mut dyn HidReportSink) {}
}

/// Vendor-specific inbound report parser and optional timer-driven init driver.
pub(crate) trait HidInput: Send {
    /// Parse one inbound HID packet at `now`, returning updated state if decoded.
    fn on_packet(&mut self, packet: &[u8], now: Instant) -> Option<ParsedReport>;

    /// Next instant [`Self::poll_init`] should run, or `None` when idle (0% CPU).
    fn next_deadline(&self) -> Option<Instant> {
        None
    }

    /// Execute any due init action at `now` using `sink`.
    fn poll_init(&mut self, _now: Instant, _sink: &mut dyn HidReportSink) {}

    /// Disable pending init timers (e.g., when no write handle could be opened).
    fn disable_init(&mut self) {}
}

/// Protocol session constructed when an enumerated HID collection is supported.
pub(crate) struct HidSession {
    pub(crate) default_name: &'static str,
    pub(crate) initial_power: u8,
    pub(crate) needs_write_for_init: bool,
    pub(crate) supports_rumble: bool,
    pub(crate) input: Box<dyn HidInput>,
    pub(crate) output: Box<dyn HidOutput>,
}

/// Decode an 8-way POV hat (`0` = Up clockwise to `7` = Up-Left) into D-pad bits; values `>= 8` return `0`.
pub(crate) fn decode_hat_dpad(hat: u8) -> u16 {
    match hat {
        0 => BTN_BIT_DPAD_UP,
        1 => BTN_BIT_DPAD_UP | BTN_BIT_DPAD_RIGHT,
        2 => BTN_BIT_DPAD_RIGHT,
        3 => BTN_BIT_DPAD_DOWN | BTN_BIT_DPAD_RIGHT,
        4 => BTN_BIT_DPAD_DOWN,
        5 => BTN_BIT_DPAD_DOWN | BTN_BIT_DPAD_LEFT,
        6 => BTN_BIT_DPAD_LEFT,
        7 => BTN_BIT_DPAD_UP | BTN_BIT_DPAD_LEFT,
        _ => 0,
    }
}

/// Map set bits in `byte` to output bitmask flags via `(in_mask, out_bit)` pairs.
pub(crate) fn map_bits(byte: u8, table: &[(u8, u16)]) -> u16 {
    table.iter().fold(
        0,
        |acc, &(m, bit)| if byte & m != 0 { acc | bit } else { acc },
    )
}

/// Axis identifier emitted by [`diff_state_deltas`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HidAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

/// Pure control delta between two [`HidState`] snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateDelta {
    Axis(HidAxis, i32),
    Button(u16, bool),
}

const ALL_BUTTON_BITS: [u16; 15] = [
    BTN_BIT_WEST,
    BTN_BIT_SOUTH,
    BTN_BIT_EAST,
    BTN_BIT_NORTH,
    BTN_BIT_LT,
    BTN_BIT_RT,
    BTN_BIT_SELECT,
    BTN_BIT_START,
    BTN_BIT_MODE,
    BTN_BIT_LTHUMB,
    BTN_BIT_RTHUMB,
    BTN_BIT_DPAD_UP,
    BTN_BIT_DPAD_RIGHT,
    BTN_BIT_DPAD_DOWN,
    BTN_BIT_DPAD_LEFT,
];

/// Emit only changed axes and button edges between `old` and `new`.
fn diff_state_deltas(old: &HidState, new: &HidState, mut emit: impl FnMut(StateDelta)) {
    let axes = [
        (old.left_x, new.left_x, HidAxis::LeftX),
        (old.left_y, new.left_y, HidAxis::LeftY),
        (old.right_x, new.right_x, HidAxis::RightX),
        (old.right_y, new.right_y, HidAxis::RightY),
        (old.left_trigger, new.left_trigger, HidAxis::LeftTrigger),
        (old.right_trigger, new.right_trigger, HidAxis::RightTrigger),
    ];
    for (prev, cur, axis) in axes {
        if prev != cur {
            emit(StateDelta::Axis(axis, cur));
        }
    }
    let changed = old.buttons ^ new.buttons;
    if changed == 0 {
        return;
    }
    for bit in ALL_BUTTON_BITS {
        if changed & bit != 0 {
            emit(StateDelta::Button(bit, new.buttons & bit != 0));
        }
    }
}

/// Emit `gilrs_core::EventType` diffs between `old` and `new` using
/// `windows_wgi::native_ev_codes`.
#[cfg(target_os = "windows")]
pub(crate) fn diff_state(old: &HidState, new: &HidState, mut emit: impl FnMut(crate::EventType)) {
    use super::native_ev_codes as nec;
    use crate::EventType;

    diff_state_deltas(old, new, |delta| match delta {
        StateDelta::Axis(axis, value) => {
            let code = match axis {
                HidAxis::LeftX => nec::AXIS_LSTICKX,
                HidAxis::LeftY => nec::AXIS_LSTICKY,
                HidAxis::RightX => nec::AXIS_RSTICKX,
                HidAxis::RightY => nec::AXIS_RSTICKY,
                HidAxis::LeftTrigger => nec::AXIS_LT2,
                HidAxis::RightTrigger => nec::AXIS_RT2,
            };
            emit(EventType::AxisValueChanged(value, crate::EvCode(code)));
        }
        StateDelta::Button(bit, pressed) => {
            let code = match bit {
                BTN_BIT_WEST => nec::BTN_WEST,
                BTN_BIT_SOUTH => nec::BTN_SOUTH,
                BTN_BIT_EAST => nec::BTN_EAST,
                BTN_BIT_NORTH => nec::BTN_NORTH,
                BTN_BIT_LT => nec::BTN_LT,
                BTN_BIT_RT => nec::BTN_RT,
                BTN_BIT_SELECT => nec::BTN_SELECT,
                BTN_BIT_START => nec::BTN_START,
                BTN_BIT_MODE => nec::BTN_MODE,
                BTN_BIT_LTHUMB => nec::BTN_LTHUMB,
                BTN_BIT_RTHUMB => nec::BTN_RTHUMB,
                BTN_BIT_DPAD_UP => nec::BTN_DPAD_UP,
                BTN_BIT_DPAD_RIGHT => nec::BTN_DPAD_RIGHT,
                BTN_BIT_DPAD_DOWN => nec::BTN_DPAD_DOWN,
                BTN_BIT_DPAD_LEFT => nec::BTN_DPAD_LEFT,
                _ => return,
            };
            let ev = if pressed {
                EventType::ButtonPressed(crate::EvCode(code))
            } else {
                EventType::ButtonReleased(crate::EvCode(code))
            };
            emit(ev);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_power_maps_bits_and_diffs_state() {
        assert_eq!(
            PackedPower::decode(PackedPower::UNKNOWN),
            PowerInfo::Unknown
        );
        for info in [
            PowerInfo::Unknown,
            PowerInfo::Wired,
            PowerInfo::Charged,
            PowerInfo::Discharging(0),
            PowerInfo::Discharging(45),
            PowerInfo::Discharging(100),
            PowerInfo::Charging(15),
            PowerInfo::Charging(100),
        ] {
            assert_eq!(PackedPower::decode(PackedPower::encode(info)), info);
        }
        assert_eq!(
            PackedPower::decode(PackedPower::encode(PowerInfo::Discharging(150))),
            PowerInfo::Discharging(100)
        );
        assert_eq!(
            PackedPower::decode(PackedPower::encode(PowerInfo::Charging(255))),
            PowerInfo::Charging(100)
        );
        for invalid in [0x03u8, 0x0F, 0x75, 0xE5, 0xFF] {
            assert_eq!(PackedPower::decode(invalid), PowerInfo::Unknown);
        }
        for (hat, expected) in [
            (0u8, BTN_BIT_DPAD_UP),
            (1, BTN_BIT_DPAD_UP | BTN_BIT_DPAD_RIGHT),
            (2, BTN_BIT_DPAD_RIGHT),
            (3, BTN_BIT_DPAD_DOWN | BTN_BIT_DPAD_RIGHT),
            (4, BTN_BIT_DPAD_DOWN),
            (5, BTN_BIT_DPAD_DOWN | BTN_BIT_DPAD_LEFT),
            (6, BTN_BIT_DPAD_LEFT),
            (7, BTN_BIT_DPAD_UP | BTN_BIT_DPAD_LEFT),
            (8, 0),
        ] {
            assert_eq!(decode_hat_dpad(hat), expected, "hat={hat}");
        }
        assert_eq!(
            map_bits(
                0x05,
                &[
                    (0x01, BTN_BIT_SOUTH),
                    (0x02, BTN_BIT_EAST),
                    (0x04, BTN_BIT_WEST)
                ]
            ),
            BTN_BIT_SOUTH | BTN_BIT_WEST
        );

        let mut deltas = Vec::new();
        diff_state_deltas(&HidState::NEUTRAL, &HidState::NEUTRAL, |d| deltas.push(d));
        assert!(deltas.is_empty());

        let pressed = HidState {
            left_x: -100,
            left_y: -i32::MAX,
            right_x: 200,
            right_y: 300,
            left_trigger: i32::MAX,
            right_trigger: 500,
            buttons: BTN_BIT_SOUTH | BTN_BIT_MODE | BTN_BIT_DPAD_UP,
        };
        diff_state_deltas(&HidState::NEUTRAL, &pressed, |d| deltas.push(d));
        assert_eq!(
            deltas,
            vec![
                StateDelta::Axis(HidAxis::LeftX, -100),
                StateDelta::Axis(HidAxis::LeftY, -i32::MAX),
                StateDelta::Axis(HidAxis::RightX, 200),
                StateDelta::Axis(HidAxis::RightY, 300),
                StateDelta::Axis(HidAxis::LeftTrigger, i32::MAX),
                StateDelta::Axis(HidAxis::RightTrigger, 500),
                StateDelta::Button(BTN_BIT_SOUTH, true),
                StateDelta::Button(BTN_BIT_MODE, true),
                StateDelta::Button(BTN_BIT_DPAD_UP, true),
            ]
        );
        // Simultaneous press and release in one frame.
        let swapped = HidState {
            buttons: BTN_BIT_EAST,
            ..pressed
        };
        deltas.clear();
        diff_state_deltas(&pressed, &swapped, |d| deltas.push(d));
        assert_eq!(
            deltas,
            vec![
                StateDelta::Button(BTN_BIT_SOUTH, false),
                StateDelta::Button(BTN_BIT_EAST, true),
                StateDelta::Button(BTN_BIT_MODE, false),
                StateDelta::Button(BTN_BIT_DPAD_UP, false),
            ]
        );
        deltas.clear();
        diff_state_deltas(&pressed, &HidState::NEUTRAL, |d| deltas.push(d));
        assert_eq!(
            deltas,
            vec![
                StateDelta::Axis(HidAxis::LeftX, 0),
                StateDelta::Axis(HidAxis::LeftY, 0),
                StateDelta::Axis(HidAxis::RightX, 0),
                StateDelta::Axis(HidAxis::RightY, 0),
                StateDelta::Axis(HidAxis::LeftTrigger, 0),
                StateDelta::Axis(HidAxis::RightTrigger, 0),
                StateDelta::Button(BTN_BIT_SOUTH, false),
                StateDelta::Button(BTN_BIT_MODE, false),
                StateDelta::Button(BTN_BIT_DPAD_UP, false),
            ]
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn diff_state_maps_all_axes_and_buttons() {
        use super::super::native_ev_codes as nec;
        use crate::{EvCode, EventType};

        let all_bits = BTN_BIT_WEST
            | BTN_BIT_SOUTH
            | BTN_BIT_EAST
            | BTN_BIT_NORTH
            | BTN_BIT_LT
            | BTN_BIT_RT
            | BTN_BIT_SELECT
            | BTN_BIT_START
            | BTN_BIT_MODE
            | BTN_BIT_LTHUMB
            | BTN_BIT_RTHUMB
            | BTN_BIT_DPAD_UP
            | BTN_BIT_DPAD_RIGHT
            | BTN_BIT_DPAD_DOWN
            | BTN_BIT_DPAD_LEFT;
        let full = HidState {
            left_x: 1,
            left_y: 2,
            right_x: 3,
            right_y: 4,
            left_trigger: 5,
            right_trigger: 6,
            buttons: all_bits,
        };
        let mut events = Vec::new();
        diff_state(&HidState::NEUTRAL, &full, |e| events.push(e));
        let expected = vec![
            EventType::AxisValueChanged(1, EvCode(nec::AXIS_LSTICKX)),
            EventType::AxisValueChanged(2, EvCode(nec::AXIS_LSTICKY)),
            EventType::AxisValueChanged(3, EvCode(nec::AXIS_RSTICKX)),
            EventType::AxisValueChanged(4, EvCode(nec::AXIS_RSTICKY)),
            EventType::AxisValueChanged(5, EvCode(nec::AXIS_LT2)),
            EventType::AxisValueChanged(6, EvCode(nec::AXIS_RT2)),
            EventType::ButtonPressed(EvCode(nec::BTN_WEST)),
            EventType::ButtonPressed(EvCode(nec::BTN_SOUTH)),
            EventType::ButtonPressed(EvCode(nec::BTN_EAST)),
            EventType::ButtonPressed(EvCode(nec::BTN_NORTH)),
            EventType::ButtonPressed(EvCode(nec::BTN_LT)),
            EventType::ButtonPressed(EvCode(nec::BTN_RT)),
            EventType::ButtonPressed(EvCode(nec::BTN_SELECT)),
            EventType::ButtonPressed(EvCode(nec::BTN_START)),
            EventType::ButtonPressed(EvCode(nec::BTN_MODE)),
            EventType::ButtonPressed(EvCode(nec::BTN_LTHUMB)),
            EventType::ButtonPressed(EvCode(nec::BTN_RTHUMB)),
            EventType::ButtonPressed(EvCode(nec::BTN_DPAD_UP)),
            EventType::ButtonPressed(EvCode(nec::BTN_DPAD_RIGHT)),
            EventType::ButtonPressed(EvCode(nec::BTN_DPAD_DOWN)),
            EventType::ButtonPressed(EvCode(nec::BTN_DPAD_LEFT)),
        ];
        assert_eq!(events, expected);

        events.clear();
        diff_state(&full, &HidState::NEUTRAL, |e| events.push(e));
        let expected_released = vec![
            EventType::AxisValueChanged(0, EvCode(nec::AXIS_LSTICKX)),
            EventType::AxisValueChanged(0, EvCode(nec::AXIS_LSTICKY)),
            EventType::AxisValueChanged(0, EvCode(nec::AXIS_RSTICKX)),
            EventType::AxisValueChanged(0, EvCode(nec::AXIS_RSTICKY)),
            EventType::AxisValueChanged(0, EvCode(nec::AXIS_LT2)),
            EventType::AxisValueChanged(0, EvCode(nec::AXIS_RT2)),
            EventType::ButtonReleased(EvCode(nec::BTN_WEST)),
            EventType::ButtonReleased(EvCode(nec::BTN_SOUTH)),
            EventType::ButtonReleased(EvCode(nec::BTN_EAST)),
            EventType::ButtonReleased(EvCode(nec::BTN_NORTH)),
            EventType::ButtonReleased(EvCode(nec::BTN_LT)),
            EventType::ButtonReleased(EvCode(nec::BTN_RT)),
            EventType::ButtonReleased(EvCode(nec::BTN_SELECT)),
            EventType::ButtonReleased(EvCode(nec::BTN_START)),
            EventType::ButtonReleased(EvCode(nec::BTN_MODE)),
            EventType::ButtonReleased(EvCode(nec::BTN_LTHUMB)),
            EventType::ButtonReleased(EvCode(nec::BTN_RTHUMB)),
            EventType::ButtonReleased(EvCode(nec::BTN_DPAD_UP)),
            EventType::ButtonReleased(EvCode(nec::BTN_DPAD_RIGHT)),
            EventType::ButtonReleased(EvCode(nec::BTN_DPAD_DOWN)),
            EventType::ButtonReleased(EvCode(nec::BTN_DPAD_LEFT)),
        ];
        assert_eq!(events, expected_released);
    }
}
