// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Irori patch: pure Sony PlayStation HID protocol codec for Windows.
//!
//! `Windows.Gaming.Input` (`RawGameController`) stops reporting input for
//! DualSense and DualShock 4 controllers once Steam, SDL, or a game switches
//! them into extended Bluetooth HID report mode (`0x31` / `0x11`), and suffers
//! from focus and enumeration gaps in Win32 desktop processes.
//!
//! This module implements stateless decoding for:
//! - DualShock 4 (`054C:05C4`, `054C:09CC`, `054C:0BA0`): USB `0x01`,
//!   Bluetooth simple `0x01`, and Bluetooth extended `0x11` (CRC-32 validated).
//! - DualSense (`054C:0CE6`) and DualSense Edge (`054C:0DF2`): USB `0x01`,
//!   Bluetooth simple `0x01`, and Bluetooth extended `0x31` (CRC-32 validated).
//!
//! Passive dual-mode decoding handles both `0x01` and `0x11`/`0x31` without
//! sending feature reports on connect, so freshly paired Bluetooth controllers
//! stay compatible with WGI/DirectInput games.

use std::time::Instant;

use super::hid_common::{
    decode_hat_dpad, map_bits, HidDeviceInfo, HidInput, HidOutput, HidReportSink, HidSession,
    HidState, PackedPower, ParsedReport, Transport, BTN_BIT_EAST, BTN_BIT_LT, BTN_BIT_LTHUMB,
    BTN_BIT_MODE, BTN_BIT_NORTH, BTN_BIT_RT, BTN_BIT_RTHUMB, BTN_BIT_SELECT, BTN_BIT_SOUTH,
    BTN_BIT_START, BTN_BIT_WEST,
};
use crate::PowerInfo;

pub(crate) const SONY_VENDOR_ID: u16 = 0x054C;
pub(crate) const DUALSHOCK4_V1_PRODUCT_ID: u16 = 0x05C4;
pub(crate) const DUALSHOCK4_V2_PRODUCT_ID: u16 = 0x09CC;
pub(crate) const DUALSHOCK4_DONGLE_PRODUCT_ID: u16 = 0x0BA0;
pub(crate) const DUALSENSE_PRODUCT_ID: u16 = 0x0CE6;
pub(crate) const DUALSENSE_EDGE_PRODUCT_ID: u16 = 0x0DF2;

/// Whether a HID top-level collection represents a PlayStation gamepad
/// (skipping USB audio/microphone and vendor-only interfaces).
pub(crate) fn is_gamepad_collection(usage_page: u16, usage: u16, input_report_len: u16) -> bool {
    usage_page == HID_USAGE_PAGE_GENERIC_DESKTOP
        && usage == HID_USAGE_GAMEPAD
        && input_report_len >= BT_SIMPLE_REPORT_MIN_LEN as u16
}

const HID_USAGE_PAGE_GENERIC_DESKTOP: u16 = 0x01;
const HID_USAGE_GAMEPAD: u16 = 0x05;

const PS_INPUT_CRC32_SEED: u8 = 0xA1;
const PS_OUTPUT_CRC32_SEED: u8 = 0xA2;

const DS4_REPORT_ID_USB: u8 = 0x01;
const DS4_REPORT_ID_BT_SIMPLE: u8 = 0x01;
const DS4_REPORT_ID_BT_FULL: u8 = 0x11;
const DS4_OUTPUT_REPORT_USB: u8 = 0x05;
const DS4_OUTPUT_REPORT_BT: u8 = 0x11;
const DS4_OUTPUT_HWCTL_HID: u8 = 0x80;
const DS4_OUTPUT_HWCTL_CRC32: u8 = 0x40;
const DS4_OUTPUT_VALID_FLAG0_MOTOR: u8 = 0x01;
const DS4_OUTPUT_USB_MIN_LEN: usize = 32;
const DS4_OUTPUT_BT_LEN: usize = 78;

const DS5_REPORT_ID_USB: u8 = 0x01;
const DS5_REPORT_ID_BT_SIMPLE: u8 = 0x01;
const DS5_REPORT_ID_BT_FULL: u8 = 0x31;
const DS5_OUTPUT_REPORT_USB: u8 = 0x02;
const DS5_OUTPUT_REPORT_BT: u8 = 0x31;
const DS5_OUTPUT_TAG: u8 = 0x10;
const DS5_OUTPUT_VALID_FLAG0_COMPATIBLE_VIBRATION: u8 = 0x01;
const DS5_OUTPUT_VALID_FLAG0_HAPTICS_SELECT: u8 = 0x02;
const DS5_OUTPUT_USB_MIN_LEN: usize = 48;
const DS5_OUTPUT_BT_LEN: usize = 78;

const BT_FULL_REPORT_LEN: usize = 78;
const USB_REPORT_MIN_LEN: usize = 64;
const BT_SIMPLE_REPORT_MIN_LEN: usize = 10;

/// Supported Sony PlayStation controller families handled over native Win32 HID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayStationModel {
    DualShock4,
    DualSense,
}

/// Identify a supported PlayStation controller from its USB/BT VID and PID.
pub(crate) fn identify_model(vendor_id: u16, product_id: u16) -> Option<PlayStationModel> {
    if vendor_id != SONY_VENDOR_ID {
        return None;
    }
    match product_id {
        DUALSHOCK4_V1_PRODUCT_ID | DUALSHOCK4_V2_PRODUCT_ID | DUALSHOCK4_DONGLE_PRODUCT_ID => {
            Some(PlayStationModel::DualShock4)
        }
        DUALSENSE_PRODUCT_ID | DUALSENSE_EDGE_PRODUCT_ID => Some(PlayStationModel::DualSense),
        _ => None,
    }
}

/// Whether `(vendor_id, product_id)` is managed by the native PlayStation HID
/// reader rather than WGI `RawGameController`.
pub(crate) fn is_playstation_vid_pid(vendor_id: u16, product_id: u16) -> bool {
    identify_model(vendor_id, product_id).is_some()
}

/// Fallback product name when `HidD_GetProductString` is unavailable.
pub(crate) fn default_name(product_id: u16) -> &'static str {
    match product_id {
        DUALSENSE_EDGE_PRODUCT_ID => "DualSense Edge Wireless Controller",
        DUALSENSE_PRODUCT_ID => "DualSense Wireless Controller",
        DUALSHOCK4_V1_PRODUCT_ID | DUALSHOCK4_V2_PRODUCT_ID | DUALSHOCK4_DONGLE_PRODUCT_ID => {
            "DualShock 4 Wireless Controller"
        }
        _ => "PlayStation Wireless Controller",
    }
}

/// Classify USB vs Bluetooth transport from `HIDP_CAPS.InputReportByteLength`
/// and the lowercased Win32 HID device interface path.
pub(crate) fn classify_transport(
    product_id: u16,
    input_report_len: u16,
    path_lower: &str,
) -> Transport {
    // Sony's DualShock 4 USB wireless adaptor always speaks the 64-byte USB HID protocol.
    if product_id == DUALSHOCK4_DONGLE_PRODUCT_ID {
        return Transport::Usb;
    }
    if input_report_len >= BT_FULL_REPORT_LEN as u16
        || path_lower.contains("bth")
        || path_lower.contains("{00001124-0000-1000-8000-00805f9b34fb}")
    {
        Transport::Bluetooth
    } else {
        Transport::Usb
    }
}

/// Parse one raw HID input report for `model` and `transport`.
///
/// Returns `None` for unrecognized report IDs, truncated buffers, or Bluetooth
/// extended reports (`0x11` / `0x31`) whose CRC-32 check fails.
pub(crate) fn parse_input_report(
    model: PlayStationModel,
    transport: Transport,
    buf: &[u8],
) -> Option<ParsedReport> {
    let report_id = *buf.first()?;
    match (model, transport, report_id) {
        (PlayStationModel::DualShock4, Transport::Usb, DS4_REPORT_ID_USB) => {
            if buf.len() < BT_SIMPLE_REPORT_MIN_LEN {
                return None;
            }
            let payload = buf.get(1..)?;
            let state = parse_ds4_or_simple_controls(payload)?;
            let power = payload
                .get(29)
                .map(|&status0| decode_ds4_battery(status0, Transport::Usb));
            Some(ParsedReport { state, power })
        }
        (PlayStationModel::DualShock4, Transport::Bluetooth, DS4_REPORT_ID_BT_SIMPLE) => {
            if buf.len() < BT_SIMPLE_REPORT_MIN_LEN {
                return None;
            }
            let state = parse_ds4_or_simple_controls(buf.get(1..)?)?;
            Some(ParsedReport { state, power: None })
        }
        (PlayStationModel::DualShock4, Transport::Bluetooth, DS4_REPORT_ID_BT_FULL) => {
            if buf.len() < BT_FULL_REPORT_LEN || !verify_bt_input_crc32(&buf[..BT_FULL_REPORT_LEN])
            {
                return None;
            }
            let payload = buf.get(3..)?;
            let state = parse_ds4_or_simple_controls(payload)?;
            let power = payload
                .get(29)
                .map(|&status0| decode_ds4_battery(status0, Transport::Bluetooth));
            Some(ParsedReport { state, power })
        }
        (PlayStationModel::DualSense, Transport::Usb, DS5_REPORT_ID_USB) => {
            if buf.len() < USB_REPORT_MIN_LEN {
                return None;
            }
            let payload = buf.get(1..)?;
            let state = parse_dualsense_common_controls(payload)?;
            let power = payload
                .get(52)
                .map(|&status0| decode_dualsense_battery(status0, Transport::Usb));
            Some(ParsedReport { state, power })
        }
        (PlayStationModel::DualSense, Transport::Bluetooth, DS5_REPORT_ID_BT_SIMPLE) => {
            if buf.len() < BT_SIMPLE_REPORT_MIN_LEN {
                return None;
            }
            let state = parse_ds4_or_simple_controls(buf.get(1..)?)?;
            Some(ParsedReport { state, power: None })
        }
        (PlayStationModel::DualSense, Transport::Bluetooth, DS5_REPORT_ID_BT_FULL) => {
            if buf.len() < BT_FULL_REPORT_LEN || !verify_bt_input_crc32(&buf[..BT_FULL_REPORT_LEN])
            {
                return None;
            }
            let payload = buf.get(2..)?;
            let state = parse_dualsense_common_controls(payload)?;
            let power = payload
                .get(52)
                .map(|&status0| decode_dualsense_battery(status0, Transport::Bluetooth));
            Some(ParsedReport { state, power })
        }
        _ => None,
    }
}

/// Shared 9-byte layout used by DS4 common (`USB 0x01`, `BT 0x01`, `BT 0x11`)
/// and DualSense Bluetooth simple (`PS5SimpleStatePacket_t`, `BT 0x01`):
/// `[LX, LY, RX, RY, btn0, btn1, btn2, L2, R2]`.
fn parse_ds4_or_simple_controls(p: &[u8]) -> Option<HidState> {
    if p.len() < 9 {
        return None;
    }
    Some(HidState {
        left_x: stick_to_i32(p[0]),
        left_y: stick_to_i32(p[1]),
        right_x: stick_to_i32(p[2]),
        right_y: stick_to_i32(p[3]),
        left_trigger: trigger_to_i32(p[7]),
        right_trigger: trigger_to_i32(p[8]),
        buttons: decode_buttons(p[4], p[5], p[6]),
    })
}

/// Shared 10-byte prefix of `dualsense_input_report` (`USB 0x01` at `&buf[1..]`,
/// `BT 0x31` at `&buf[2..]`):
/// `[LX, LY, RX, RY, L2, R2, seq, btn0, btn1, btn2]`.
fn parse_dualsense_common_controls(p: &[u8]) -> Option<HidState> {
    if p.len() < 10 {
        return None;
    }
    Some(HidState {
        left_x: stick_to_i32(p[0]),
        left_y: stick_to_i32(p[1]),
        right_x: stick_to_i32(p[2]),
        right_y: stick_to_i32(p[3]),
        left_trigger: trigger_to_i32(p[4]),
        right_trigger: trigger_to_i32(p[5]),
        buttons: decode_buttons(p[7], p[8], p[9]),
    })
}

fn decode_buttons(btn0: u8, btn1: u8, btn2: u8) -> u16 {
    const BTN0: &[(u8, u16)] = &[
        (0x10, BTN_BIT_WEST),
        (0x20, BTN_BIT_SOUTH),
        (0x40, BTN_BIT_EAST),
        (0x80, BTN_BIT_NORTH),
    ];
    // Digital L2 (`0x04`) and R2 (`0x08`) travel over analog `AXIS_LT2`/`AXIS_RT2`.
    const BTN1: &[(u8, u16)] = &[
        (0x01, BTN_BIT_LT),
        (0x02, BTN_BIT_RT),
        (0x10, BTN_BIT_SELECT),
        (0x20, BTN_BIT_START),
        (0x40, BTN_BIT_LTHUMB),
        (0x80, BTN_BIT_RTHUMB),
    ];
    decode_hat_dpad(btn0 & 0x0F)
        | map_bits(btn0, BTN0)
        | map_bits(btn1, BTN1)
        | if btn2 & 0x01 != 0 { BTN_BIT_MODE } else { 0 }
}

/// Decode DualShock 4 `status[0]` (`hid-playstation.c`).
fn decode_ds4_battery(status0: u8, transport: Transport) -> PowerInfo {
    let cable = (status0 & 0x10) != 0;
    let level = status0 & 0x0F;
    if cable {
        if level < 10 {
            PowerInfo::Charging((level * 10 + 5).min(100))
        } else if level <= 11 {
            PowerInfo::Charged
        } else if transport == Transport::Usb {
            PowerInfo::Wired
        } else {
            PowerInfo::Unknown
        }
    } else if level < 10 {
        PowerInfo::Discharging((level * 10 + 5).min(100))
    } else {
        PowerInfo::Discharging(100)
    }
}

/// Decode DualSense `status[0]` (`hid-playstation.c`).
fn decode_dualsense_battery(status0: u8, transport: Transport) -> PowerInfo {
    let level = status0 & 0x0F;
    let pct = (level.min(10) * 10 + 5).min(100);
    match (status0 >> 4) & 0x0F {
        0x0 => PowerInfo::Discharging(pct),
        0x1 => PowerInfo::Charging(pct),
        0x2 => PowerInfo::Charged,
        _ if transport == Transport::Usb => PowerInfo::Wired,
        _ => PowerInfo::Unknown,
    }
}

/// Convert a PlayStation `u8` stick coordinate (`0..=255`, `128` neutral) to
/// `i32` (`-i32::MAX..=i32::MAX`) with exact zero at `128`.
///
/// Both X (`0` left, `255` right) and Y (`0` up, `255` down) map directly into
/// `windows_wgi`'s `IS_Y_AXIS_REVERSED = true` convention.
pub(crate) fn stick_to_i32(raw: u8) -> i32 {
    if raw == 128 {
        return 0;
    }
    let centered = i64::from(raw) - 128;
    let scale = if centered < 0 { 128 } else { 127 };
    ((centered * i64::from(i32::MAX)) / scale) as i32
}

/// Convert a PlayStation `u8` analog trigger (`0..=255`) to `0..=i32::MAX`,
/// matching `WgiGamepad`'s `AXIS_LT2`/`AXIS_RT2` range.
pub(crate) fn trigger_to_i32(raw: u8) -> i32 {
    ((u64::from(raw) * i32::MAX as u64) / 255) as i32
}

/// IEEE 802.3 CRC-32 over `[seed]` followed by `data`.
pub(crate) fn ps_crc32(seed: u8, data: &[u8]) -> u32 {
    let mut crc = !0u32;
    crc = crc32_step(crc, seed);
    for &b in data {
        crc = crc32_step(crc, b);
    }
    !crc
}

#[inline]
fn crc32_step(mut crc: u32, byte: u8) -> u32 {
    crc ^= u32::from(byte);
    for _ in 0..8 {
        let mask = (crc & 1).wrapping_neg();
        crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
    }
    crc
}

fn verify_bt_input_crc32(report: &[u8]) -> bool {
    if report.len() < 4 {
        return false;
    }
    let body_len = report.len() - 4;
    let expected = u32::from_le_bytes([
        report[body_len],
        report[body_len + 1],
        report[body_len + 2],
        report[body_len + 3],
    ]);
    ps_crc32(PS_INPUT_CRC32_SEED, &report[..body_len]) == expected
}

/// Encode a USB or Bluetooth rumble output report for `model` and `transport`.
///
/// `output_report_len` should come from `HIDP_CAPS.OutputReportByteLength` so
/// Windows `WriteFile` receives the exact report size expected by `hidclass`.
pub(crate) fn encode_rumble_report(
    model: PlayStationModel,
    transport: Transport,
    strong: u16,
    weak: u16,
    bt_seq: u8,
    output_report_len: usize,
) -> Vec<u8> {
    let strong_u8 = (strong >> 8) as u8;
    let weak_u8 = (weak >> 8) as u8;
    match (model, transport) {
        (PlayStationModel::DualShock4, Transport::Usb) => {
            let len = output_report_len.max(DS4_OUTPUT_USB_MIN_LEN);
            let mut buf = vec![0u8; len];
            buf[0] = DS4_OUTPUT_REPORT_USB;
            buf[1] = DS4_OUTPUT_VALID_FLAG0_MOTOR;
            buf[4] = weak_u8;
            buf[5] = strong_u8;
            buf
        }
        (PlayStationModel::DualShock4, Transport::Bluetooth) => {
            let len = output_report_len.max(DS4_OUTPUT_BT_LEN);
            let mut buf = vec![0u8; len];
            buf[0] = DS4_OUTPUT_REPORT_BT;
            buf[1] = DS4_OUTPUT_HWCTL_HID | DS4_OUTPUT_HWCTL_CRC32;
            buf[3] = DS4_OUTPUT_VALID_FLAG0_MOTOR;
            buf[6] = weak_u8;
            buf[7] = strong_u8;
            let crc = ps_crc32(PS_OUTPUT_CRC32_SEED, &buf[..DS4_OUTPUT_BT_LEN - 4]);
            buf[DS4_OUTPUT_BT_LEN - 4..DS4_OUTPUT_BT_LEN].copy_from_slice(&crc.to_le_bytes());
            buf
        }
        (PlayStationModel::DualSense, Transport::Usb) => {
            let len = output_report_len.max(DS5_OUTPUT_USB_MIN_LEN);
            let mut buf = vec![0u8; len];
            buf[0] = DS5_OUTPUT_REPORT_USB;
            buf[1] =
                DS5_OUTPUT_VALID_FLAG0_COMPATIBLE_VIBRATION | DS5_OUTPUT_VALID_FLAG0_HAPTICS_SELECT;
            buf[3] = weak_u8;
            buf[4] = strong_u8;
            buf
        }
        (PlayStationModel::DualSense, Transport::Bluetooth) => {
            let len = output_report_len.max(DS5_OUTPUT_BT_LEN);
            let mut buf = vec![0u8; len];
            buf[0] = DS5_OUTPUT_REPORT_BT;
            buf[1] = (bt_seq & 0x0F) << 4;
            buf[2] = DS5_OUTPUT_TAG;
            buf[3] =
                DS5_OUTPUT_VALID_FLAG0_COMPATIBLE_VIBRATION | DS5_OUTPUT_VALID_FLAG0_HAPTICS_SELECT;
            buf[5] = weak_u8;
            buf[6] = strong_u8;
            let crc = ps_crc32(PS_OUTPUT_CRC32_SEED, &buf[..DS5_OUTPUT_BT_LEN - 4]);
            buf[DS5_OUTPUT_BT_LEN - 4..DS5_OUTPUT_BT_LEN].copy_from_slice(&crc.to_le_bytes());
            buf
        }
    }
}

struct PlayStationInput {
    model: PlayStationModel,
    transport: Transport,
}

impl HidInput for PlayStationInput {
    fn on_packet(&mut self, packet: &[u8], _now: Instant) -> Option<ParsedReport> {
        parse_input_report(self.model, self.transport, packet)
    }
}

#[derive(Debug)]
struct PlayStationOutput {
    model: PlayStationModel,
    transport: Transport,
    output_report_len: usize,
    pkt_seq: u8,
}

impl HidOutput for PlayStationOutput {
    fn write_rumble(&mut self, sink: &mut dyn HidReportSink, strong: u16, weak: u16) -> bool {
        let seq = self.pkt_seq & 0x0F;
        self.pkt_seq = (self.pkt_seq + 1) & 0x0F;
        let report = encode_rumble_report(
            self.model,
            self.transport,
            strong,
            weak,
            seq,
            self.output_report_len,
        );
        sink.write_report(&report).is_ok()
    }
}

/// Open a PlayStation protocol session if `info` matches a supported gamepad collection.
pub(crate) fn open_session(info: HidDeviceInfo, path_lower: &str) -> Option<HidSession> {
    let model = identify_model(info.vendor_id, info.product_id)?;
    if !is_gamepad_collection(info.usage_page, info.usage, info.input_report_len) {
        return None;
    }
    let transport = classify_transport(info.product_id, info.input_report_len, path_lower);
    let initial_power = if transport == Transport::Usb {
        PackedPower::encode(PowerInfo::Wired)
    } else {
        PackedPower::UNKNOWN
    };
    Some(HidSession {
        default_name: default_name(info.product_id),
        initial_power,
        needs_write_for_init: false,
        supports_rumble: true,
        input: Box::new(PlayStationInput { model, transport }),
        output: Box::new(PlayStationOutput {
            model,
            transport,
            output_report_len: usize::from(info.output_report_len),
            pkt_seq: 0,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::super::hid_common::{
        BTN_BIT_DPAD_DOWN, BTN_BIT_DPAD_LEFT, BTN_BIT_DPAD_RIGHT, BTN_BIT_DPAD_UP,
    };
    use super::*;

    fn sign_bt_input(report: &mut [u8; 78]) {
        let crc = ps_crc32(PS_INPUT_CRC32_SEED, &report[..74]);
        report[74..78].copy_from_slice(&crc.to_le_bytes());
    }

    #[test]
    fn identifies_supported_sony_models() {
        assert_eq!(
            identify_model(SONY_VENDOR_ID, DUALSENSE_PRODUCT_ID),
            Some(PlayStationModel::DualSense)
        );
        assert_eq!(
            identify_model(SONY_VENDOR_ID, DUALSENSE_EDGE_PRODUCT_ID),
            Some(PlayStationModel::DualSense)
        );
        assert_eq!(
            identify_model(SONY_VENDOR_ID, DUALSHOCK4_V1_PRODUCT_ID),
            Some(PlayStationModel::DualShock4)
        );
        assert_eq!(
            identify_model(SONY_VENDOR_ID, DUALSHOCK4_V2_PRODUCT_ID),
            Some(PlayStationModel::DualShock4)
        );
        assert_eq!(
            identify_model(SONY_VENDOR_ID, DUALSHOCK4_DONGLE_PRODUCT_ID),
            Some(PlayStationModel::DualShock4)
        );
        assert_eq!(identify_model(0x045E, 0x02EA), None);
        assert_eq!(identify_model(SONY_VENDOR_ID, 0x0268), None);
        assert!(is_playstation_vid_pid(SONY_VENDOR_ID, DUALSENSE_PRODUCT_ID));
        assert!(is_playstation_vid_pid(
            SONY_VENDOR_ID,
            DUALSHOCK4_V2_PRODUCT_ID
        ));
        assert!(!is_playstation_vid_pid(0x045E, 0x02EA));
        assert!(default_name(DUALSENSE_PRODUCT_ID).contains("DualSense"));
        assert!(default_name(DUALSENSE_EDGE_PRODUCT_ID).contains("Edge"));
        assert!(default_name(DUALSHOCK4_V2_PRODUCT_ID).contains("DualShock 4"));
        assert!(is_gamepad_collection(0x01, 0x05, 64));
        assert!(is_gamepad_collection(0x01, 0x05, 78));
        assert!(!is_gamepad_collection(0x0C, 0x01, 64));
        assert!(!is_gamepad_collection(0x01, 0x05, 8));
    }

    #[test]
    fn classifies_usb_vs_bluetooth_transport() {
        assert_eq!(
            classify_transport(
                DUALSENSE_PRODUCT_ID,
                64,
                r"\\?\hid#vid_054c&pid_0ce6&mi_03#7&1234"
            ),
            Transport::Usb
        );
        assert_eq!(
            classify_transport(
                DUALSENSE_PRODUCT_ID,
                78,
                r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#8&abcd"
            ),
            Transport::Bluetooth
        );
        assert_eq!(
            classify_transport(
                DUALSHOCK4_DONGLE_PRODUCT_ID,
                64,
                r"\\?\hid#vid_054c&pid_0ba0&mi_03#7&1234"
            ),
            Transport::Usb
        );
    }

    #[test]
    fn parses_dualsense_usb_report_0x01() {
        let mut buf = [0u8; 64];
        buf[0] = 0x01;
        buf[1] = 0x00; // LX full left
        buf[2] = 0x00; // LY full up
        buf[3] = 0xFF; // RX full right
        buf[4] = 0xFF; // RY full down
        buf[5] = 0x80; // L2 half
        buf[6] = 0xFF; // R2 full
        buf[8] = 0x01 | 0x20 | 0x80; // DPad NE + Cross + Triangle
        buf[9] = 0x01 | 0x20 | 0x40; // L1 + Options + L3
        buf[10] = 0x01; // PS / Guide
        buf[53] = 0x10 | 0x07; // Charging, level 7 -> 75%

        let parsed = parse_input_report(PlayStationModel::DualSense, Transport::Usb, &buf)
            .expect("valid USB DualSense report");
        assert_eq!(parsed.state.left_x, -i32::MAX);
        assert_eq!(parsed.state.left_y, -i32::MAX);
        assert_eq!(parsed.state.right_x, i32::MAX);
        assert_eq!(parsed.state.right_y, i32::MAX);
        assert_eq!(parsed.state.left_trigger, trigger_to_i32(0x80));
        assert_eq!(parsed.state.right_trigger, i32::MAX);
        assert_eq!(
            parsed.state.buttons,
            BTN_BIT_DPAD_UP
                | BTN_BIT_DPAD_RIGHT
                | BTN_BIT_SOUTH
                | BTN_BIT_NORTH
                | BTN_BIT_LT
                | BTN_BIT_START
                | BTN_BIT_LTHUMB
                | BTN_BIT_MODE
        );
        assert_eq!(parsed.power, Some(PowerInfo::Charging(75)));
    }

    #[test]
    fn parses_dualsense_bt_simple_report_0x01() {
        let mut buf = [0u8; 78];
        buf[0] = 0x01;
        buf[1] = 0x80;
        buf[2] = 0x80;
        buf[3] = 0x80;
        buf[4] = 0x80;
        buf[5] = 0x04 | 0x40; // DPad Down + Circle
        buf[6] = 0x10; // Create / Select
        buf[7] = 0x01; // PS / Guide
        buf[8] = 0xC0; // L2
        buf[9] = 0x40; // R2

        let parsed = parse_input_report(PlayStationModel::DualSense, Transport::Bluetooth, &buf)
            .expect("valid BT simple DualSense report");
        assert_eq!(parsed.state.left_trigger, trigger_to_i32(0xC0));
        assert_eq!(parsed.state.right_trigger, trigger_to_i32(0x40));
        assert_eq!(
            parsed.state.buttons,
            BTN_BIT_DPAD_DOWN | BTN_BIT_EAST | BTN_BIT_SELECT | BTN_BIT_MODE
        );
        assert_eq!(parsed.power, None);
    }

    #[test]
    fn parses_dualsense_bt_extended_report_0x31_and_rejects_bad_crc() {
        let mut buf = [0u8; 78];
        buf[0] = 0x31;
        buf[1] = 0x02;
        buf[2] = 0x20; // LX
        buf[3] = 0xE0; // LY
        buf[4] = 0x80;
        buf[5] = 0x80;
        buf[6] = 0xFF; // L2
        buf[7] = 0x10; // R2
        buf[9] = 0x06 | 0x10; // DPad Left + Square
        buf[10] = 0x02 | 0x80; // R1 + R3
        buf[11] = 0x01; // PS / Guide
        buf[54] = 0x05; // Discharging (0x0 << 4), level 5 -> 55%
        sign_bt_input(&mut buf);

        let parsed = parse_input_report(PlayStationModel::DualSense, Transport::Bluetooth, &buf)
            .expect("valid BT 0x31 DualSense report");
        assert_eq!(parsed.state.left_x, stick_to_i32(0x20));
        assert_eq!(parsed.state.left_y, stick_to_i32(0xE0));
        assert_eq!(parsed.state.left_trigger, i32::MAX);
        assert_eq!(parsed.state.right_trigger, trigger_to_i32(0x10));
        assert_eq!(
            parsed.state.buttons,
            BTN_BIT_DPAD_LEFT | BTN_BIT_WEST | BTN_BIT_RT | BTN_BIT_RTHUMB | BTN_BIT_MODE
        );
        assert_eq!(parsed.power, Some(PowerInfo::Discharging(55)));

        // Flip one payload bit: CRC check must reject the corrupted packet.
        buf[9] ^= 0x10;
        assert!(
            parse_input_report(PlayStationModel::DualSense, Transport::Bluetooth, &buf).is_none()
        );
    }

    #[test]
    fn parses_dualshock4_usb_bt_simple_and_bt_extended_0x11() {
        // USB 0x01
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        usb[1] = 0x80;
        usb[2] = 0x80;
        usb[3] = 0x80;
        usb[4] = 0x80;
        usb[5] = 0x08 | 0x20; // Neutral DPad + Cross
        usb[6] = 0x20; // Options
        usb[7] = 0x01; // PS
        usb[8] = 0xAA; // L2
        usb[9] = 0x55; // R2
        usb[30] = 0x10 | 0x0A; // Cable connected + level 10 -> Charged

        let parsed_usb = parse_input_report(PlayStationModel::DualShock4, Transport::Usb, &usb)
            .expect("valid DS4 USB report");
        assert_eq!(
            parsed_usb.state.buttons,
            BTN_BIT_SOUTH | BTN_BIT_START | BTN_BIT_MODE
        );
        assert_eq!(parsed_usb.state.left_trigger, trigger_to_i32(0xAA));
        assert_eq!(parsed_usb.state.right_trigger, trigger_to_i32(0x55));
        assert_eq!(parsed_usb.power, Some(PowerInfo::Charged));

        // BT simple 0x01
        let mut bt_simple = [0u8; 78];
        bt_simple[..10].copy_from_slice(&usb[..10]);
        let parsed_simple = parse_input_report(
            PlayStationModel::DualShock4,
            Transport::Bluetooth,
            &bt_simple,
        )
        .expect("valid DS4 BT simple report");
        assert_eq!(parsed_simple.state, parsed_usb.state);
        assert_eq!(parsed_simple.power, None);

        // BT extended 0x11
        let mut bt_full = [0u8; 78];
        bt_full[0] = 0x11;
        bt_full[1] = 0xC0;
        bt_full[2] = 0x00;
        bt_full[3] = 0x40; // LX
        bt_full[4] = 0xC0; // LY
        bt_full[5] = 0x80;
        bt_full[6] = 0x80;
        bt_full[7] = 0x07 | 0x80; // DPad NW + Triangle
        bt_full[8] = 0x10; // Share
        bt_full[9] = 0x01; // PS
        bt_full[10] = 0xFF; // L2
        bt_full[11] = 0x00; // R2
        bt_full[32] = 0x03; // Unplugged, level 3 -> Discharging(35)
        sign_bt_input(&mut bt_full);

        let parsed_full =
            parse_input_report(PlayStationModel::DualShock4, Transport::Bluetooth, &bt_full)
                .expect("valid DS4 BT 0x11 report");
        assert_eq!(parsed_full.state.left_x, stick_to_i32(0x40));
        assert_eq!(parsed_full.state.left_y, stick_to_i32(0xC0));
        assert_eq!(
            parsed_full.state.buttons,
            BTN_BIT_DPAD_UP | BTN_BIT_DPAD_LEFT | BTN_BIT_NORTH | BTN_BIT_SELECT | BTN_BIT_MODE
        );
        assert_eq!(parsed_full.power, Some(PowerInfo::Discharging(35)));

        bt_full[7] ^= 0x80;
        assert!(
            parse_input_report(PlayStationModel::DualShock4, Transport::Bluetooth, &bt_full)
                .is_none()
        );
    }

    #[test]
    fn normalizes_sticks_and_triggers() {
        assert_eq!(stick_to_i32(128), 0);
        assert_eq!(stick_to_i32(0), -i32::MAX);
        assert_eq!(stick_to_i32(255), i32::MAX);
        assert_eq!(trigger_to_i32(0), 0);
        assert_eq!(trigger_to_i32(255), i32::MAX);
    }

    #[test]
    fn encodes_usb_and_bt_rumble_reports_with_valid_crc() {
        let ds5_usb = encode_rumble_report(
            PlayStationModel::DualSense,
            Transport::Usb,
            0x8000,
            0x4000,
            0,
            48,
        );
        assert_eq!(ds5_usb.len(), 48);
        assert_eq!(ds5_usb[0], 0x02);
        assert_eq!(ds5_usb[1], 0x03);
        assert_eq!(ds5_usb[3], 0x40);
        assert_eq!(ds5_usb[4], 0x80);

        let ds5_bt = encode_rumble_report(
            PlayStationModel::DualSense,
            Transport::Bluetooth,
            0xFF00,
            0x2200,
            5,
            78,
        );
        assert_eq!(ds5_bt.len(), 78);
        assert_eq!(ds5_bt[0], 0x31);
        assert_eq!(ds5_bt[1], 0x50);
        assert_eq!(ds5_bt[2], 0x10);
        assert_eq!(ds5_bt[3], 0x03);
        assert_eq!(ds5_bt[5], 0x22);
        assert_eq!(ds5_bt[6], 0xFF);
        let expected_ds5 = ps_crc32(PS_OUTPUT_CRC32_SEED, &ds5_bt[..74]);
        assert_eq!(&ds5_bt[74..78], &expected_ds5.to_le_bytes());

        let ds4_usb = encode_rumble_report(
            PlayStationModel::DualShock4,
            Transport::Usb,
            0xCC00,
            0x1100,
            0,
            32,
        );
        assert_eq!(ds4_usb.len(), 32);
        assert_eq!(ds4_usb[0], 0x05);
        assert_eq!(ds4_usb[1], 0x01);
        assert_eq!(ds4_usb[4], 0x11);
        assert_eq!(ds4_usb[5], 0xCC);

        let ds4_bt = encode_rumble_report(
            PlayStationModel::DualShock4,
            Transport::Bluetooth,
            0xAA00,
            0x3300,
            0,
            78,
        );
        assert_eq!(ds4_bt.len(), 78);
        assert_eq!(ds4_bt[0], 0x11);
        assert_eq!(ds4_bt[1], 0xC0);
        assert_eq!(ds4_bt[3], 0x01);
        assert_eq!(ds4_bt[6], 0x33);
        assert_eq!(ds4_bt[7], 0xAA);
        let expected_ds4 = ps_crc32(PS_OUTPUT_CRC32_SEED, &ds4_bt[..74]);
        assert_eq!(&ds4_bt[74..78], &expected_ds4.to_le_bytes());
    }

    #[test]
    fn opens_session_and_routes_input_and_rumble() {
        struct MockSink(Vec<Vec<u8>>);
        impl HidReportSink for MockSink {
            fn write_report(
                &mut self,
                report: &[u8],
            ) -> Result<(), super::super::hid_common::HidWriteError> {
                self.0.push(report.to_vec());
                Ok(())
            }
        }
        let info = HidDeviceInfo {
            vendor_id: SONY_VENDOR_ID,
            product_id: DUALSENSE_PRODUCT_ID,
            usage_page: HID_USAGE_PAGE_GENERIC_DESKTOP,
            usage: HID_USAGE_GAMEPAD,
            input_report_len: 64,
            output_report_len: 48,
        };
        let mut session = open_session(info, r"\\?\hid#vid_054c&pid_0ce6").expect("ps session");
        assert!(!session.needs_write_for_init);
        assert_eq!(PackedPower::decode(session.initial_power), PowerInfo::Wired);
        assert_eq!(session.input.next_deadline(), None);
        let mut report = [0u8; 64];
        report[0] = 0x01;
        report[1..5].fill(0x80);
        assert!(session.input.on_packet(&report, Instant::now()).is_some());
        let mut sink = MockSink(Vec::new());
        assert!(session.output.write_rumble(&mut sink, 0x8000, 0x4000));
        assert_eq!(sink.0.len(), 1);
        assert_eq!(sink.0[0].len(), 48);
        assert_eq!(sink.0[0][0], DS5_OUTPUT_REPORT_USB);
    }
}
