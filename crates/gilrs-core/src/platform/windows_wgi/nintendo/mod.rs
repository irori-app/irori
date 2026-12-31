// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Irori patch: pure Nintendo Switch-protocol (`VID 0x057E`) HID codec for Windows.
//!
//! Handles `0x3F`/`0x30`/`0x21` reports, SPI stick calibration, zero-alloc LRA
//! output framing, and the non-blocking USB init state machine ([`UsbInitMachine`]).

mod session;

pub(crate) use session::open_session;

use std::time::{Duration, Instant};

use super::hid_common::{
    decode_hat_dpad, map_bits, HidState, ParsedReport, Transport, BTN_BIT_DPAD_DOWN,
    BTN_BIT_DPAD_LEFT, BTN_BIT_DPAD_RIGHT, BTN_BIT_DPAD_UP, BTN_BIT_EAST, BTN_BIT_LT,
    BTN_BIT_LTHUMB, BTN_BIT_MODE, BTN_BIT_NORTH, BTN_BIT_RT, BTN_BIT_RTHUMB, BTN_BIT_SELECT,
    BTN_BIT_SOUTH, BTN_BIT_START, BTN_BIT_WEST,
};
use crate::PowerInfo;

pub(crate) const NINTENDO_VENDOR_ID: u16 = 0x057E;
pub(crate) const JOYCON_LEFT_PID: u16 = 0x2006;
pub(crate) const JOYCON_RIGHT_PID: u16 = 0x2007;
pub(crate) const SWITCH_PRO_PID: u16 = 0x2009;
pub(crate) const CHARGING_GRIP_PID: u16 = 0x200E;
pub(crate) const NSO_SNES_PID: u16 = 0x2017;
pub(crate) const NSO_N64_PID: u16 = 0x2019;
pub(crate) const NSO_GENESIS_PID: u16 = 0x201E;

pub(crate) const REPORT_OUT_SUBCMD: u8 = 0x01;
pub(crate) const REPORT_OUT_RUMBLE: u8 = 0x10;
pub(crate) const REPORT_OUT_USB_CMD: u8 = 0x80;
pub(crate) const REPORT_IN_SUBCMD_REPLY: u8 = 0x21;
pub(crate) const REPORT_IN_FULL: u8 = 0x30;
pub(crate) const REPORT_IN_SIMPLE: u8 = 0x3F;
pub(crate) const REPORT_IN_USB_REPLY: u8 = 0x81;

pub(crate) const USB_CMD_HANDSHAKE: u8 = 0x02;
pub(crate) const USB_CMD_FORCE_USB: u8 = 0x04;
pub(crate) const USB_CMD_CLEAR_USB: u8 = 0x05;
pub(crate) const SUBCMD_DEVICE_INFO: u8 = 0x02;
pub(crate) const SUBCMD_SET_INPUT_MODE: u8 = 0x03;
pub(crate) const SUBCMD_SPI_READ: u8 = 0x10;
pub(crate) const SUBCMD_PLAYER_LED: u8 = 0x30;
pub(crate) const SUBCMD_ENABLE_VIBRATION: u8 = 0x48;

const SPI_USER_CAL_ADDR: u32 = 0x8010;
const SPI_FACTORY_CAL_ADDR: u32 = 0x603D;
const MIN_INPUT_LEN: usize = 12;
const RAW_JITTER_HYSTERESIS: u16 = 4;
const SIMPLE_JITTER_HYSTERESIS: u16 = RAW_JITTER_HYSTERESIS << 4;
const PEEK_TIMEOUT: Duration = Duration::from_millis(80);
const ACK_TIMEOUT: Duration = Duration::from_millis(150);
const PACE_DELAY: Duration = Duration::from_millis(20);
const FORCE_USB_DELAY: Duration = Duration::from_millis(25);

#[rustfmt::skip]
const RUMBLE_THRESHOLDS: [u16; 101] = [
    0, 514, 775, 921, 1096, 1303, 1550, 1843, 2192, 2606, 3100, 3686, 4383, 5213, 6199,
    7372, 7698, 8039, 8395, 8767, 9155, 9560, 9984, 10426, 10887, 11369, 11873, 12398, 12947,
    13520, 14119, 14744, 15067, 15397, 15734, 16079, 16431, 16790, 17158, 17534, 17918, 18310,
    18711, 19121, 19540, 19967, 20405, 20851, 21308, 21775, 22251, 22739, 23236, 23745, 24265,
    24797, 25340, 25894, 26462, 27041, 27633, 28238, 28856, 29488, 30134, 30794, 31468, 32157,
    32861, 33581, 34316, 35068, 35836, 36620, 37422, 38242, 39079, 39935, 40809, 41703, 42616,
    43549, 44503, 45477, 46473, 47491, 48531, 49593, 50679, 51789, 52923, 54082, 55266, 56476,
    57713, 58977, 60268, 61588, 62936, 64315, 65535,
];

const FULL_PRO_B0: &[(u8, u16)] = &[
    (0x01, BTN_BIT_WEST),
    (0x02, BTN_BIT_NORTH),
    (0x04, BTN_BIT_SOUTH),
    (0x08, BTN_BIT_EAST),
    (0x40, BTN_BIT_RT),
];
const FULL_PRO_B1: &[(u8, u16)] = &[
    (0x01, BTN_BIT_SELECT),
    (0x02, BTN_BIT_START),
    (0x04, BTN_BIT_RTHUMB),
    (0x08, BTN_BIT_LTHUMB),
    (0x10, BTN_BIT_MODE),
];
const FULL_PRO_B2: &[(u8, u16)] = &[
    (0x01, BTN_BIT_DPAD_DOWN),
    (0x02, BTN_BIT_DPAD_UP),
    (0x04, BTN_BIT_DPAD_RIGHT),
    (0x08, BTN_BIT_DPAD_LEFT),
    (0x40, BTN_BIT_LT),
];
const FULL_JCL_B1: &[(u8, u16)] = &[
    (0x01, BTN_BIT_START),
    (0x08, BTN_BIT_LTHUMB),
    (0x20, BTN_BIT_MODE),
];
const FULL_JCL_B2: &[(u8, u16)] = &[
    (0x08, BTN_BIT_SOUTH),
    (0x01, BTN_BIT_EAST),
    (0x02, BTN_BIT_WEST),
    (0x04, BTN_BIT_NORTH),
    (0x20, BTN_BIT_LT),
    (0x10, BTN_BIT_RT),
];
const FULL_JCR_B0: &[(u8, u16)] = &[
    (0x08, BTN_BIT_SOUTH),
    (0x02, BTN_BIT_EAST),
    (0x04, BTN_BIT_WEST),
    (0x01, BTN_BIT_NORTH),
    (0x20, BTN_BIT_LT),
    (0x10, BTN_BIT_RT),
];
const FULL_JCR_B1: &[(u8, u16)] = &[
    (0x02, BTN_BIT_START),
    (0x04, BTN_BIT_LTHUMB),
    (0x10, BTN_BIT_MODE),
];
const SIMPLE_FACE: &[(u8, u16)] = &[
    (0x01, BTN_BIT_SOUTH),
    (0x02, BTN_BIT_EAST),
    (0x04, BTN_BIT_WEST),
    (0x08, BTN_BIT_NORTH),
    (0x10, BTN_BIT_LT),
    (0x20, BTN_BIT_RT),
];
const SIMPLE_PRO_B1: &[(u8, u16)] = &[
    (0x01, BTN_BIT_SELECT),
    (0x02, BTN_BIT_START),
    (0x04, BTN_BIT_LTHUMB),
    (0x08, BTN_BIT_RTHUMB),
    (0x10, BTN_BIT_MODE),
];
const SIMPLE_JCL_B1: &[(u8, u16)] = &[
    (0x01, BTN_BIT_START),
    (0x04, BTN_BIT_LTHUMB),
    (0x20, BTN_BIT_MODE),
];
const SIMPLE_JCR_B1: &[(u8, u16)] = &[
    (0x02, BTN_BIT_START),
    (0x08, BTN_BIT_LTHUMB),
    (0x10, BTN_BIT_MODE),
];

/// `(subcmd_id, args, max_retries)` sequence issued after USB handshake and `0x80 0x04`.
const INIT_SUBCMDS: &[(u8, &[u8], u8)] = &[
    (SUBCMD_DEVICE_INFO, &[], 1),
    (SUBCMD_SPI_READ, &[0x10, 0x80, 0x00, 0x00, 0x18], 1),
    (SUBCMD_SPI_READ, &[0x3D, 0x60, 0x00, 0x00, 0x12], 1),
    (SUBCMD_ENABLE_VIBRATION, &[0x01], 1),
    (SUBCMD_SET_INPUT_MODE, &[REPORT_IN_FULL], 1),
    (SUBCMD_PLAYER_LED, &[0x01], 0),
];

/// Supported Nintendo Switch-protocol controller models handled over Win32 HID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NintendoModel {
    SwitchPro,
    JoyConLeft,
    JoyConRight,
    NsoSnes,
    NsoN64,
    NsoGenesis,
}

impl NintendoModel {
    fn to_u8(self) -> u8 {
        match self {
            Self::SwitchPro => 0,
            Self::JoyConLeft => 1,
            Self::JoyConRight => 2,
            Self::NsoSnes => 3,
            Self::NsoN64 => 4,
            Self::NsoGenesis => 5,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::JoyConLeft,
            2 => Self::JoyConRight,
            3 => Self::NsoSnes,
            4 => Self::NsoN64,
            5 => Self::NsoGenesis,
            _ => Self::SwitchPro,
        }
    }
}

/// Map `(vendor_id, product_id)` to a supported model (`0x200E` Grip defaults to `SwitchPro` until refined); returns `None` if unsupported.
pub(crate) fn identify_model(vendor_id: u16, product_id: u16) -> Option<NintendoModel> {
    if vendor_id != NINTENDO_VENDOR_ID {
        return None;
    }
    Some(match product_id {
        SWITCH_PRO_PID | CHARGING_GRIP_PID => NintendoModel::SwitchPro,
        JOYCON_LEFT_PID => NintendoModel::JoyConLeft,
        JOYCON_RIGHT_PID => NintendoModel::JoyConRight,
        NSO_SNES_PID => NintendoModel::NsoSnes,
        NSO_N64_PID => NintendoModel::NsoN64,
        NSO_GENESIS_PID => NintendoModel::NsoGenesis,
        _ => return None,
    })
}

/// Whether `(vendor_id, product_id)` is handled by the native Nintendo HID reader instead of WGI.
pub(crate) fn is_nintendo_vid_pid(vendor_id: u16, product_id: u16) -> bool {
    identify_model(vendor_id, product_id).is_some()
}

/// Refine an initial model from a `0x02` DeviceInfo `dev_type` (`0x200E` Grip slots, BT `0x2017` SNES/Genesis aliases; pins `0x2019` to N64); returns `current` if unrecognized.
pub(crate) fn refine_model_from_device_info(
    pid: u16,
    current: NintendoModel,
    dev_type: u8,
) -> NintendoModel {
    match (pid, dev_type) {
        (NSO_N64_PID, _) => NintendoModel::NsoN64,
        (CHARGING_GRIP_PID, 0x01) => NintendoModel::JoyConLeft,
        (CHARGING_GRIP_PID, 0x02) => NintendoModel::JoyConRight,
        (CHARGING_GRIP_PID, 0x03) => NintendoModel::SwitchPro,
        (NSO_SNES_PID, 0x0B) => NintendoModel::NsoSnes,
        (NSO_SNES_PID, 0x0D) => NintendoModel::NsoGenesis,
        _ => current,
    }
}

/// Fallback product name when `HidD_GetProductString` is unavailable.
pub(crate) fn default_name(product_id: u16) -> &'static str {
    match product_id {
        SWITCH_PRO_PID => "Nintendo Switch Pro Controller",
        JOYCON_LEFT_PID => "Nintendo Switch Joy-Con (L)",
        JOYCON_RIGHT_PID => "Nintendo Switch Joy-Con (R)",
        CHARGING_GRIP_PID => "Nintendo Switch Charging Grip",
        NSO_SNES_PID => "Nintendo SNES Controller",
        NSO_N64_PID => "Nintendo N64 Controller",
        NSO_GENESIS_PID => "Nintendo Genesis Controller",
        _ => "Nintendo Controller",
    }
}

/// Whether a HID collection is a Nintendo joystick/gamepad (`0x01`/`0x04` or `0x05`) with `input_report_len >= 12`.
pub(crate) fn is_gamepad_collection(usage_page: u16, usage: u16, input_report_len: u16) -> bool {
    usage_page == 0x01 && matches!(usage, 0x04 | 0x05) && input_report_len >= MIN_INPUT_LEN as u16
}

/// Classify USB vs Bluetooth from `InputReportByteLength` and a lowercased Win32 HID interface path.
pub(crate) fn classify_transport(input_report_len: u16, path_lower: &str) -> Transport {
    if input_report_len > 64
        || path_lower.contains("bth")
        || path_lower.contains("{00001124-0000-1000-8000-00805f9b34fb}")
    {
        Transport::Bluetooth
    } else {
        Transport::Usb
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AxisCal {
    center: i32,
    min_extent: i32,
    max_extent: i32,
}

impl AxisCal {
    // Start at 70% of nominal/SPI throw so sticks reach full scale; normalize() expands if exceeded.
    const DEFAULT_12BIT: Self = Self {
        center: 2048,
        min_extent: -1003,
        max_extent: 1003,
    };
    const DEFAULT_SIMPLE: Self = Self {
        center: 0x8000,
        min_extent: -16384,
        max_extent: 16384,
    };

    fn from_12bit(center: u16, min_below: u16, max_above: u16) -> Option<Self> {
        let bad = |v: u16| v == 0 || v == 0xFFF;
        if bad(center)
            || bad(min_below)
            || bad(max_above)
            || center < min_below
            || center.saturating_add(max_above) > 0xFFF
        {
            return None;
        }
        Some(Self {
            center: i32::from(center),
            min_extent: -((i32::from(min_below) * 7) / 10).max(1),
            max_extent: ((i32::from(max_above) * 7) / 10).max(1),
        })
    }

    fn normalize(&mut self, raw: i32) -> i32 {
        let delta = raw - self.center;
        if delta == 0 {
            return 0;
        }
        let extent = if delta > 0 {
            self.max_extent = self.max_extent.max(delta);
            self.max_extent
        } else {
            self.min_extent = self.min_extent.min(delta);
            -self.min_extent
        };
        ((i64::from(delta) * i64::from(i32::MAX)) / i64::from(extent))
            .clamp(-i64::from(i32::MAX), i64::from(i32::MAX)) as i32
    }
}

/// Dual-stick calibration for both `0x30` (12-bit) and `0x3F` (16-bit) modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StickCalibration {
    full: [[AxisCal; 2]; 2],
    simple: [[AxisCal; 2]; 2],
    user_loaded: [bool; 2],
}

impl Default for StickCalibration {
    fn default() -> Self {
        Self {
            full: [[AxisCal::DEFAULT_12BIT; 2]; 2],
            simple: [[AxisCal::DEFAULT_SIMPLE; 2]; 2],
            user_loaded: [false; 2],
        }
    }
}

impl StickCalibration {
    /// Whether valid user SPI calibration is loaded for both sticks (allows skipping factory SPI read).
    pub(crate) fn both_user_loaded(&self) -> bool {
        self.user_loaded[0] && self.user_loaded[1]
    }
}

/// Suppresses resting noise on 60-120 Hz `0x30` (12-bit) and `0x3F` (16-bit) streams without a deadzone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RawStickFilter {
    full: [Option<u16>; 4],
    simple: [Option<u16>; 4],
}

impl RawStickFilter {
    fn filter_slot(slots: &mut [Option<u16>; 4], idx: usize, raw: u16, threshold: u16) -> u16 {
        let Some(slot) = slots.get_mut(idx) else {
            return raw;
        };
        if let Some(prev) = *slot {
            if raw.abs_diff(prev) < threshold {
                return prev;
            }
        }
        *slot = Some(raw);
        raw
    }

    fn filter_full(&mut self, idx: usize, raw: u16) -> u16 {
        Self::filter_slot(&mut self.full, idx, raw, RAW_JITTER_HYSTERESIS)
    }

    fn filter_simple(&mut self, idx: usize, raw: u16) -> u16 {
        Self::filter_slot(&mut self.simple, idx, raw, SIMPLE_JITTER_HYSTERESIS)
    }
}

fn unpack_12bit_pair(p: [u8; 3]) -> (u16, u16) {
    let [b0, b1, b2] = p;
    (
        u16::from(b0) | (u16::from(b1 & 0x0F) << 8),
        u16::from(b1 >> 4) | (u16::from(b2) << 4),
    )
}

fn unpack_stick_cal(p: &[u8], is_left: bool) -> Option<[AxisCal; 2]> {
    let Some(&[a0, a1, a2, b0, b1, b2, c0, c1, c2]) = p.get(..9) else {
        return None;
    };
    let (a, b, c) = (
        unpack_12bit_pair([a0, a1, a2]),
        unpack_12bit_pair([b0, b1, b2]),
        unpack_12bit_pair([c0, c1, c2]),
    );
    let ((cx, cy), (mnx, mny), (mxx, mxy)) = if is_left { (b, c, a) } else { (a, b, c) };
    Some([
        AxisCal::from_12bit(cx, mnx, mxx)?,
        AxisCal::from_12bit(cy, mny, mxy)?,
    ])
}

fn is_subcmd_ack(buf: &[u8], subcmd: u8) -> bool {
    buf.len() >= 15 && buf[0] == REPORT_IN_SUBCMD_REPLY && buf[13] & 0x80 != 0 && buf[14] == subcmd
}

/// Extract `dev_type` from a `0x21` `SUBCMD_DEVICE_INFO` ACK, or `None` if invalid or `< 18` bytes.
pub(crate) fn parse_device_info_reply(buf: &[u8]) -> Option<u8> {
    if !is_subcmd_ack(buf, SUBCMD_DEVICE_INFO) {
        return None;
    }
    buf.get(17).copied()
}

/// Parse a `0x21` `SUBCMD_SPI_READ` ACK (`0x8010` user / `0x603D` factory) into `cal`, rejecting invalid entries and keeping user over factory; returns `true` if updated.
pub(crate) fn parse_spi_calibration_reply(buf: &[u8], cal: &mut StickCalibration) -> bool {
    if buf.len() < 20 || !is_subcmd_ack(buf, SUBCMD_SPI_READ) {
        return false;
    }
    let addr = u32::from_le_bytes([buf[15], buf[16], buf[17], buf[18]]);
    let Some(data) = buf.get(20..20 + usize::from(buf[19])) else {
        return false;
    };
    let mut updated = false;
    if addr == SPI_USER_CAL_ADDR && data.len() >= 22 {
        for (i, off) in [(0, 0), (1, 11)] {
            if data[off] == 0xB2 && data[off + 1] == 0xA1 {
                if let Some(pair) = unpack_stick_cal(&data[off + 2..off + 11], i == 0) {
                    cal.full[i] = pair;
                    cal.user_loaded[i] = true;
                    updated = true;
                }
            }
        }
    } else if addr == SPI_FACTORY_CAL_ADDR && data.len() >= 18 {
        for i in 0..2 {
            if !cal.user_loaded[i] {
                if let Some(pair) = unpack_stick_cal(&data[i * 9..i * 9 + 9], i == 0) {
                    cal.full[i] = pair;
                    updated = true;
                }
            }
        }
    }
    updated
}

/// N64 (`0x2019`) requires zero-amplitude neutral to avoid startup buzz.
fn neutral_side(model: NintendoModel) -> [u8; 4] {
    if model == NintendoModel::NsoN64 {
        [0x00, 0x00, 0x01, 0x40]
    } else {
        [0x00, 0x01, 0x40, 0x40]
    }
}

fn encode_rumble_side(model: NintendoModel, strong: u16, weak: u16) -> [u8; 4] {
    if strong == 0 && weak == 0 {
        return neutral_side(model);
    }
    let idx = |amp: u16| {
        RUMBLE_THRESHOLDS
            .iter()
            .position(|&t| amp <= t)
            .unwrap_or(100)
    };
    let hf_amp = (idx(weak) * 2) as u8;
    let lf_i = idx(strong);
    let lf_hi = if lf_i % 2 == 0 { 0x00 } else { 0x80 };
    [0x74, hf_amp, 0x3D | lf_hi, (0x40 + lf_i / 2) as u8]
}

fn fill_pair(dst: &mut [u8], side: [u8; 4]) {
    dst[2..6].copy_from_slice(&side);
    dst[6..10].copy_from_slice(&side);
}

/// Write a zero-padded `0x80` USB command into `dst`; returns `dst.len()`, or `0` (leaving `dst` untouched) if `dst.len() < 2`.
pub(crate) fn encode_usb_proprietary_into(dst: &mut [u8], cmd: u8) -> usize {
    if dst.len() < 2 {
        return 0;
    }
    dst.fill(0);
    dst[0] = REPORT_OUT_USB_CMD;
    dst[1] = cmd;
    dst.len()
}

/// Write a zero-padded `0x01` subcommand with neutral rumble and `pkt_seq & 0x0F` into `dst`; returns `dst.len()`, or `0` (untouched) if `dst.len() < 11 + args.len()`.
pub(crate) fn encode_subcommand_into(
    dst: &mut [u8],
    model: NintendoModel,
    subcmd: u8,
    args: &[u8],
    pkt_seq: u8,
) -> usize {
    let end = 11 + args.len();
    if dst.len() < end {
        return 0;
    }
    dst.fill(0);
    dst[0] = REPORT_OUT_SUBCMD;
    dst[1] = pkt_seq & 0x0F;
    fill_pair(dst, neutral_side(model));
    dst[10] = subcmd;
    dst[11..end].copy_from_slice(args);
    dst.len()
}

/// Write a zero-padded `0x10` LRA rumble report (`pkt_seq & 0x0F`; `(0, 0)` = neutral) into `dst`; returns `dst.len()`, or `0` (untouched) if `dst.len() < 10`.
pub(crate) fn encode_rumble_into(
    dst: &mut [u8],
    model: NintendoModel,
    strong: u16,
    weak: u16,
    pkt_seq: u8,
) -> usize {
    if dst.len() < 10 {
        return 0;
    }
    dst.fill(0);
    dst[0] = REPORT_OUT_RUMBLE;
    dst[1] = pkt_seq & 0x0F;
    fill_pair(dst, encode_rumble_side(model, strong, weak));
    dst.len()
}

/// Outbound command emitted by [`UsbInitMachine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UsbInitAction {
    UsbCmd(u8),
    Subcmd { subcmd: u8, args: &'static [u8] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InitPhase {
    Peek,
    Handshake,
    ForceUsb,
    Subcmd(usize),
    Done,
}

/// Non-blocking peek-then-ACK-paced USB init state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UsbInitMachine {
    phase: InitPhase,
    sent: bool,
    retries: u8,
    deadline: Instant,
    vibration_enabled: bool,
}

impl UsbInitMachine {
    /// Start a USB init sequence beginning with the 80 ms passive peek window.
    pub(crate) fn new_usb(now: Instant) -> Self {
        Self {
            phase: InitPhase::Peek,
            sent: false,
            retries: 0,
            deadline: now + PEEK_TIMEOUT,
            vibration_enabled: false,
        }
    }

    /// Create an already-completed no-op machine (`next_deadline()` is `None`), used for Bluetooth.
    pub(crate) fn new_passive() -> Self {
        Self {
            phase: InitPhase::Done,
            sent: false,
            retries: 0,
            deadline: Instant::now(),
            vibration_enabled: false,
        }
    }

    /// Whether `SUBCMD_ENABLE_VIBRATION` has been ACKed during init.
    pub(crate) fn vibration_enabled(&self) -> bool {
        self.vibration_enabled
    }

    /// Next instant [`Self::poll_due`] must be called, or `None` once init completes or gives up.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        (self.phase != InitPhase::Done).then_some(self.deadline)
    }

    /// Advance timer-driven transitions at `now` and return the next command to send (skipping factory SPI when `both_user_cal` is `true`).
    pub(crate) fn poll_due(&mut self, now: Instant, both_user_cal: bool) -> Option<UsbInitAction> {
        match self.phase {
            InitPhase::Peek if now >= self.deadline => {
                self.set(InitPhase::Handshake, true, 0, now + ACK_TIMEOUT);
                Some(UsbInitAction::UsbCmd(USB_CMD_HANDSHAKE))
            }
            InitPhase::Handshake if self.sent && now >= self.deadline => {
                if self.retries < 1 {
                    self.set(InitPhase::Handshake, true, 1, now + ACK_TIMEOUT);
                    Some(UsbInitAction::UsbCmd(USB_CMD_HANDSHAKE))
                } else {
                    self.phase = InitPhase::Done;
                    None
                }
            }
            InitPhase::ForceUsb if !self.sent => {
                self.set(InitPhase::ForceUsb, true, 0, now + FORCE_USB_DELAY);
                Some(UsbInitAction::UsbCmd(USB_CMD_FORCE_USB))
            }
            InitPhase::ForceUsb if now >= self.deadline => self.send_subcmd(0, 0, now),
            InitPhase::Subcmd(idx) if !self.sent && now >= self.deadline => {
                let target = if idx == 2 && both_user_cal { 3 } else { idx };
                self.send_subcmd(target, 0, now)
            }
            InitPhase::Subcmd(idx) if self.sent && now >= self.deadline => {
                if INIT_SUBCMDS.get(idx).is_some_and(|s| self.retries < s.2) {
                    self.send_subcmd(idx, self.retries + 1, now)
                } else {
                    self.advance_subcmd(idx, now);
                    None
                }
            }
            _ => None,
        }
    }

    /// Feed an inbound packet at `now` to abort init on `0x30` during peek or advance on matching ACKs.
    pub(crate) fn on_packet(&mut self, buf: &[u8], now: Instant) {
        let Some(&id) = buf.first() else { return };
        match self.phase {
            InitPhase::Peek if id == REPORT_IN_FULL => self.phase = InitPhase::Done,
            InitPhase::Handshake
                if self.sent
                    && id == REPORT_IN_USB_REPLY
                    && buf.get(1) == Some(&USB_CMD_HANDSHAKE) =>
            {
                self.set(InitPhase::ForceUsb, false, 0, now);
            }
            InitPhase::Subcmd(idx) if self.sent => {
                let Some(&(subcmd, args, _)) = INIT_SUBCMDS.get(idx) else {
                    return;
                };
                if !is_subcmd_ack(buf, subcmd) {
                    return;
                }
                if subcmd == SUBCMD_SPI_READ && buf.get(15..19) != args.get(0..4) {
                    return;
                }
                if subcmd == SUBCMD_ENABLE_VIBRATION {
                    self.vibration_enabled = true;
                }
                self.advance_subcmd(idx, now);
            }
            _ => {}
        }
    }

    fn set(&mut self, phase: InitPhase, sent: bool, retries: u8, deadline: Instant) {
        self.phase = phase;
        self.sent = sent;
        self.retries = retries;
        self.deadline = deadline;
    }

    fn send_subcmd(&mut self, idx: usize, retries: u8, now: Instant) -> Option<UsbInitAction> {
        let &(subcmd, args, _) = INIT_SUBCMDS.get(idx)?;
        self.set(InitPhase::Subcmd(idx), true, retries, now + ACK_TIMEOUT);
        Some(UsbInitAction::Subcmd { subcmd, args })
    }

    fn advance_subcmd(&mut self, idx: usize, now: Instant) {
        let next = if idx + 1 < INIT_SUBCMDS.len() {
            InitPhase::Subcmd(idx + 1)
        } else {
            InitPhase::Done
        };
        self.set(next, false, 0, now + PACE_DELAY);
    }
}

fn decode_battery(bat_con: u8, transport: Transport) -> PowerInfo {
    let charging = bat_con & 0x10 != 0;
    let usb_powered = bat_con & 0x01 != 0;
    let level = (bat_con & 0xE0) >> 4;
    let pct = ((u16::from(level.min(8)) * 100) / 8) as u8;
    if level >= 8 && (charging || transport == Transport::Usb || usb_powered) {
        PowerInfo::Charged
    } else if charging {
        PowerInfo::Charging(pct)
    } else if (transport == Transport::Usb || usb_powered) && level == 0 {
        PowerInfo::Wired
    } else {
        PowerInfo::Discharging(pct)
    }
}

/// Parse one `0x30`/`0x21` (`power: Some`) or `0x3F` (`power: None`) report, updating `cal` and `jitter`; returns `None` if `< 12` bytes or unrecognized.
pub(crate) fn parse_input_report(
    model: NintendoModel,
    transport: Transport,
    buf: &[u8],
    cal: &mut StickCalibration,
    jitter: &mut RawStickFilter,
) -> Option<ParsedReport> {
    if buf.len() < MIN_INPUT_LEN {
        return None;
    }
    match buf[0] {
        REPORT_IN_FULL | REPORT_IN_SUBCMD_REPLY => {
            Some(parse_full(model, transport, buf, cal, jitter))
        }
        REPORT_IN_SIMPLE => Some(parse_simple(model, buf, cal, jitter)),
        _ => None,
    }
}

fn parse_full(
    model: NintendoModel,
    transport: Transport,
    buf: &[u8],
    cal: &mut StickCalibration,
    jitter: &mut RawStickFilter,
) -> ParsedReport {
    let (b0, b1, b2) = (buf[3], buf[4], buf[5]);
    let mut state = HidState::NEUTRAL;
    let mut read_stick = |stick: usize, off: usize| {
        let Some(&[x0, x1, x2]) = buf.get(off..off + 3) else {
            return (0, 0);
        };
        let (rx, ry) = unpack_12bit_pair([x0, x1, x2]);
        let base = stick * 2;
        (
            cal.full[stick][0].normalize(i32::from(jitter.filter_full(base, rx))),
            cal.full[stick][1].normalize(i32::from(jitter.filter_full(base + 1, ry))),
        )
    };
    match model {
        NintendoModel::JoyConLeft => {
            state.buttons = map_bits(b1, FULL_JCL_B1) | map_bits(b2, FULL_JCL_B2);
            let (nx, ny) = read_stick(0, 6);
            (state.left_x, state.left_y) = (-ny, -nx); // Rotate 90 deg CCW for horizontal play.
        }
        NintendoModel::JoyConRight => {
            state.buttons = map_bits(b0, FULL_JCR_B0) | map_bits(b1, FULL_JCR_B1);
            let (nx, ny) = read_stick(1, 9);
            (state.left_x, state.left_y) = (ny, nx); // Rotate 90 deg CW for horizontal play.
        }
        NintendoModel::SwitchPro
        | NintendoModel::NsoSnes
        | NintendoModel::NsoN64
        | NintendoModel::NsoGenesis => {
            state.buttons =
                map_bits(b0, FULL_PRO_B0) | map_bits(b1, FULL_PRO_B1) | map_bits(b2, FULL_PRO_B2);
            state.right_trigger = if b0 & 0x80 != 0 { i32::MAX } else { 0 };
            state.left_trigger = if b2 & 0x80 != 0 { i32::MAX } else { 0 };
            if matches!(model, NintendoModel::SwitchPro | NintendoModel::NsoN64) {
                let (nx, ny) = read_stick(0, 6);
                // 0x30 raw 12-bit Y is up-positive; negate for IS_Y_AXIS_REVERSED = true.
                (state.left_x, state.left_y) = (nx, -ny);
            }
            if model == NintendoModel::SwitchPro {
                let (nx, ny) = read_stick(1, 9);
                (state.right_x, state.right_y) = (nx, -ny);
            }
        }
    }
    ParsedReport {
        state,
        power: Some(decode_battery(buf[2], transport)),
    }
}

fn parse_simple(
    model: NintendoModel,
    buf: &[u8],
    cal: &mut StickCalibration,
    jitter: &mut RawStickFilter,
) -> ParsedReport {
    let (b0, b1, hat) = (buf[1], buf[2], buf[3]);
    let mut state = HidState::NEUTRAL;
    match model {
        NintendoModel::JoyConLeft | NintendoModel::JoyConRight => {
            let b1_tbl = if model == NintendoModel::JoyConLeft {
                SIMPLE_JCL_B1
            } else {
                SIMPLE_JCR_B1
            };
            state.buttons = map_bits(b0, SIMPLE_FACE) | map_bits(b1, b1_tbl);
            let m = i32::MAX;
            (state.left_x, state.left_y) = match hat {
                0 => (0, -m),
                1 => (m, -m),
                2 => (m, 0),
                3 => (m, m),
                4 => (0, m),
                5 => (-m, m),
                6 => (-m, 0),
                7 => (-m, -m),
                _ => (0, 0),
            };
        }
        NintendoModel::SwitchPro
        | NintendoModel::NsoSnes
        | NintendoModel::NsoN64
        | NintendoModel::NsoGenesis => {
            state.buttons =
                map_bits(b0, SIMPLE_FACE) | map_bits(b1, SIMPLE_PRO_B1) | decode_hat_dpad(hat);
            state.left_trigger = if b0 & 0x40 != 0 { i32::MAX } else { 0 };
            // Windows 0x3F maps ZR to b0 bit 7 on some firmware/adapters and b1 bit 7 on others.
            state.right_trigger = if (b0 | b1) & 0x80 != 0 { i32::MAX } else { 0 };
            let mut axis = |stick: usize, idx: usize, off: usize| {
                let raw = u16::from_le_bytes([buf[off], buf[off + 1]]);
                cal.simple[stick][idx]
                    .normalize(i32::from(jitter.filter_simple(stick * 2 + idx, raw)))
            };
            if matches!(model, NintendoModel::SwitchPro | NintendoModel::NsoN64) {
                state.left_x = axis(0, 0, 4);
                state.left_y = axis(0, 1, 6); // 0x3F Y is already up-negative.
            }
            if model == NintendoModel::SwitchPro {
                state.right_x = axis(1, 0, 8);
                state.right_y = axis(1, 1, 10);
            }
        }
    }
    ParsedReport { state, power: None }
}

#[cfg(test)]
mod tests;
