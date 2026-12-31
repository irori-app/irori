// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Irori patch: pure Nintendo Switch-protocol (`VID 0x057E`) HID codec for Windows.
//!
//! Handles `0x3F`/`0x30`/`0x21` reports, SPI stick calibration, zero-alloc LRA
//! output framing, and the non-blocking USB init state machine ([`init::UsbInitMachine`]).

mod init;
mod session;

pub(crate) use session::open_session;

use super::hid_common::{
    decode_hat_dpad, map_bits, HidState, ParsedReport, Transport, BTN_BIT_DPAD_DOWN,
    BTN_BIT_DPAD_LEFT, BTN_BIT_DPAD_RIGHT, BTN_BIT_DPAD_UP, BTN_BIT_EAST, BTN_BIT_LT,
    BTN_BIT_LTHUMB, BTN_BIT_MODE, BTN_BIT_NORTH, BTN_BIT_RT, BTN_BIT_RTHUMB, BTN_BIT_SELECT,
    BTN_BIT_SOUTH, BTN_BIT_START, BTN_BIT_WEST,
};
use crate::PowerInfo;

const NINTENDO_VENDOR_ID: u16 = 0x057E;
const JOYCON_LEFT_PID: u16 = 0x2006;
const JOYCON_RIGHT_PID: u16 = 0x2007;
const SWITCH_PRO_PID: u16 = 0x2009;
const CHARGING_GRIP_PID: u16 = 0x200E;
const NSO_SNES_PID: u16 = 0x2017;
const NSO_N64_PID: u16 = 0x2019;
const NSO_GENESIS_PID: u16 = 0x201E;

const REPORT_OUT_SUBCMD: u8 = 0x01;
const REPORT_OUT_RUMBLE: u8 = 0x10;
const REPORT_OUT_USB_CMD: u8 = 0x80;
const REPORT_IN_SUBCMD_REPLY: u8 = 0x21;
const REPORT_IN_FULL: u8 = 0x30;
const REPORT_IN_SIMPLE: u8 = 0x3F;
const REPORT_IN_USB_REPLY: u8 = 0x81;

const USB_CMD_HANDSHAKE: u8 = 0x02;
const USB_CMD_FORCE_USB: u8 = 0x04;
const USB_CMD_CLEAR_USB: u8 = 0x05;
const SUBCMD_DEVICE_INFO: u8 = 0x02;
const SUBCMD_SET_INPUT_MODE: u8 = 0x03;
const SUBCMD_SPI_READ: u8 = 0x10;
const SUBCMD_PLAYER_LED: u8 = 0x30;
const SUBCMD_ENABLE_VIBRATION: u8 = 0x48;

const SPI_USER_CAL_ADDR: u32 = 0x8010;
const SPI_FACTORY_CAL_ADDR: u32 = 0x603D;
const MIN_INPUT_LEN: usize = 12;
const RAW_JITTER_HYSTERESIS: u16 = 4;
const SIMPLE_JITTER_HYSTERESIS: u16 = RAW_JITTER_HYSTERESIS << 4;

/// 101-step logarithmic amplitude lookup table matching Linux `hid-nintendo`.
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

/// Supported Nintendo Switch-protocol controller models handled over Win32 HID.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NintendoModel {
    SwitchPro = 0,
    JoyConLeft = 1,
    JoyConRight = 2,
    NsoSnes = 3,
    NsoN64 = 4,
    NsoGenesis = 5,
}

impl NintendoModel {
    const fn to_u8(self) -> u8 {
        self as u8
    }

    const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::SwitchPro),
            1 => Some(Self::JoyConLeft),
            2 => Some(Self::JoyConRight),
            3 => Some(Self::NsoSnes),
            4 => Some(Self::NsoN64),
            5 => Some(Self::NsoGenesis),
            _ => None,
        }
    }

    /// Whether this controller model has physical rumble actuators.
    const fn supports_rumble(self) -> bool {
        !matches!(self, Self::NsoSnes | Self::NsoGenesis)
    }
}

/// Map `(vendor_id, product_id)` to a supported model (`0x200E` Grip defaults to `SwitchPro` until refined); returns `None` if unsupported.
fn identify_model(vendor_id: u16, product_id: u16) -> Option<NintendoModel> {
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

/// Outcome of checking a `0x02` DeviceInfo `dev_type` against a product ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModelRefinement {
    Matched(NintendoModel),
    Unchanged,
    UnrecognizedDevType,
}

/// Refine an initial model from a `0x02` DeviceInfo `dev_type` (`0x200E` Grip slots,
/// BT `0x2017` SNES/Genesis aliases; pins `0x2019` to N64).
fn refine_model_from_device_info(pid: u16, dev_type: u8) -> ModelRefinement {
    match (pid, dev_type) {
        (NSO_N64_PID, _) => ModelRefinement::Matched(NintendoModel::NsoN64),
        (CHARGING_GRIP_PID, 0x01) => ModelRefinement::Matched(NintendoModel::JoyConLeft),
        (CHARGING_GRIP_PID, 0x02) => ModelRefinement::Matched(NintendoModel::JoyConRight),
        (CHARGING_GRIP_PID, 0x03) => ModelRefinement::Matched(NintendoModel::SwitchPro),
        (CHARGING_GRIP_PID, _) => ModelRefinement::UnrecognizedDevType,
        (NSO_SNES_PID, 0x0B) => ModelRefinement::Matched(NintendoModel::NsoSnes),
        (NSO_SNES_PID, 0x0D) => ModelRefinement::Matched(NintendoModel::NsoGenesis),
        (NSO_SNES_PID, _) => ModelRefinement::UnrecognizedDevType,
        _ => ModelRefinement::Unchanged,
    }
}

/// Fallback product name when `HidD_GetProductString` is unavailable.
fn default_name(product_id: u16) -> &'static str {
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
fn is_gamepad_collection(usage_page: u16, usage: u16, input_report_len: u16) -> bool {
    usage_page == 0x01 && matches!(usage, 0x04 | 0x05) && input_report_len >= MIN_INPUT_LEN as u16
}

/// Classify USB vs Bluetooth from `InputReportByteLength` and a lowercased Win32 HID interface path.
fn classify_transport(input_report_len: u16, path_lower: &str) -> Transport {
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
struct StickCalibration {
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
    fn both_user_loaded(&self) -> bool {
        self.user_loaded[0] && self.user_loaded[1]
    }

    /// Parse a `0x21` `SUBCMD_SPI_READ` reply (`0x8010` user / `0x603D` factory) into `self`,
    /// rejecting invalid entries and keeping user over factory.
    fn apply_spi_reply(&mut self, buf: &[u8]) -> SpiCalParseResult {
        match classify_subcmd_reply(buf, SUBCMD_SPI_READ) {
            SubcmdReply::Other => return SpiCalParseResult::NotSpiReply,
            SubcmdReply::Nack => return SpiCalParseResult::Nack,
            SubcmdReply::Ack => {}
        }
        if buf.len() < 20 {
            return SpiCalParseResult::Malformed;
        }
        let addr = u32::from_le_bytes([buf[15], buf[16], buf[17], buf[18]]);
        let Some(data) = buf.get(20..20 + usize::from(buf[19])) else {
            return SpiCalParseResult::Malformed;
        };
        if addr == SPI_USER_CAL_ADDR && data.len() >= 22 {
            self.apply_user_block(data)
        } else if addr == SPI_FACTORY_CAL_ADDR && data.len() >= 18 {
            self.apply_factory_block(data)
        } else {
            SpiCalParseResult::Malformed
        }
    }

    fn apply_user_block(&mut self, data: &[u8]) -> SpiCalParseResult {
        // `[0xB2, 0xA1]` is Nintendo's user-calibration presence magic.
        let slot = |off: usize| {
            (data[off] == 0xB2 && data[off + 1] == 0xA1).then(|| &data[off + 2..off + 11])
        };
        let slices = [slot(0), slot(11)];
        if slices[0].is_none() && slices[1].is_none() {
            return SpiCalParseResult::UserAbsent;
        }
        self.apply_stick_slices(slices, true)
    }

    fn apply_factory_block(&mut self, data: &[u8]) -> SpiCalParseResult {
        let slices = [
            (!self.user_loaded[0]).then(|| &data[0..9]),
            (!self.user_loaded[1]).then(|| &data[9..18]),
        ];
        self.apply_stick_slices(slices, false)
    }

    fn apply_stick_slices(
        &mut self,
        slices: [Option<&[u8]>; 2],
        is_user: bool,
    ) -> SpiCalParseResult {
        let mut loaded = [false; 2];
        let mut any_rejected = false;
        for (i, slot) in slices.into_iter().enumerate() {
            let Some(bytes) = slot else { continue };
            if let Some(pair) = unpack_stick_cal(bytes, i == 0) {
                self.full[i] = pair;
                self.user_loaded[i] |= is_user;
                loaded[i] = true;
            } else {
                any_rejected = true;
            }
        }
        if !loaded[0] && !loaded[1] && any_rejected {
            SpiCalParseResult::Malformed
        } else {
            SpiCalParseResult::Loaded {
                left: loaded[0],
                right: loaded[1],
                any_rejected,
            }
        }
    }
}

/// Suppresses resting noise on 60-120 Hz `0x30` (12-bit) and `0x3F` (16-bit) streams without a deadzone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RawStickFilter {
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
    // Switch SPI stores left stick as (max, center, min) and right stick as (center, min, max).
    let ((cx, cy), (mnx, mny), (mxx, mxy)) = if is_left { (b, c, a) } else { (a, b, c) };
    Some([
        AxisCal::from_12bit(cx, mnx, mxx)?,
        AxisCal::from_12bit(cy, mny, mxy)?,
    ])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubcmdReply {
    Other,
    Nack,
    Ack,
}

fn classify_subcmd_reply(buf: &[u8], subcmd: u8) -> SubcmdReply {
    if buf.len() < 15 || buf[0] != REPORT_IN_SUBCMD_REPLY || buf[14] != subcmd {
        SubcmdReply::Other
    } else if buf[13] & 0x80 == 0 {
        SubcmdReply::Nack
    } else {
        SubcmdReply::Ack
    }
}

/// Extract `dev_type` from a `0x21` `SUBCMD_DEVICE_INFO` ACK, or `None` if invalid or `< 18` bytes.
fn parse_device_info_reply(buf: &[u8]) -> Option<u8> {
    if classify_subcmd_reply(buf, SUBCMD_DEVICE_INFO) != SubcmdReply::Ack {
        return None;
    }
    buf.get(17).copied()
}

/// Outcome of attempting to decode a `0x21` `SUBCMD_SPI_READ` calibration reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpiCalParseResult {
    NotSpiReply,
    Nack,
    UserAbsent,
    Loaded {
        left: bool,
        right: bool,
        any_rejected: bool,
    },
    Malformed,
}

/// N64 (`0x2019`) requires zero-amplitude neutral to avoid startup buzz.
fn neutral_side(model: NintendoModel) -> [u8; 4] {
    if model == NintendoModel::NsoN64 {
        [0x00, 0x00, 0x01, 0x40]
    } else {
        [0x00, 0x01, 0x40, 0x40]
    }
}

/// Encode one LRA side using fixed 320 Hz HF (`0x00` + byte 1 bit 0 `0x01`) and 160 Hz LF (`0x40`) carriers
/// matching `neutral_side` and Linux `hid-nintendo`, indexed via [`RUMBLE_THRESHOLDS`].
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
    [0x00, hf_amp | 0x01, 0x40 | lf_hi, (0x40 + lf_i / 2) as u8]
}

fn fill_pair(dst: &mut [u8], side: [u8; 4]) {
    dst[2..6].copy_from_slice(&side);
    dst[6..10].copy_from_slice(&side);
}

/// Write a zero-padded `0x80` USB command into `dst`; returns `false` (leaving `dst` untouched) if `dst.len() < 2`.
fn encode_usb_proprietary_into(dst: &mut [u8], cmd: u8) -> bool {
    if dst.len() < 2 {
        return false;
    }
    dst.fill(0);
    dst[0] = REPORT_OUT_USB_CMD;
    dst[1] = cmd;
    true
}

/// Write a zero-padded `0x01` subcommand with neutral rumble and `pkt_seq & 0x0F` into `dst`; returns `false` (untouched) if `dst.len() < 11 + args.len()`.
fn encode_subcommand_into(
    dst: &mut [u8],
    model: NintendoModel,
    subcmd: u8,
    args: &[u8],
    pkt_seq: u8,
) -> bool {
    let end = 11 + args.len();
    if dst.len() < end {
        return false;
    }
    dst.fill(0);
    dst[0] = REPORT_OUT_SUBCMD;
    dst[1] = pkt_seq & 0x0F;
    fill_pair(dst, neutral_side(model));
    dst[10] = subcmd;
    dst[11..end].copy_from_slice(args);
    true
}

/// Write a zero-padded `0x10` LRA rumble report (`pkt_seq & 0x0F`; `(0, 0)` = neutral) into `dst`; returns `false` (untouched) if `dst.len() < 10`.
fn encode_rumble_into(
    dst: &mut [u8],
    model: NintendoModel,
    strong: u16,
    weak: u16,
    pkt_seq: u8,
) -> bool {
    if dst.len() < 10 {
        return false;
    }
    dst.fill(0);
    dst[0] = REPORT_OUT_RUMBLE;
    dst[1] = pkt_seq & 0x0F;
    fill_pair(dst, encode_rumble_side(model, strong, weak));
    true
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
fn parse_input_report(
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

/// Map an 8-way POV hat (`0` = Up clockwise to `7` = Up-Left) to full-scale Joy-Con stick axes.
fn hat_to_joycon_stick(hat: u8) -> (i32, i32) {
    let m = i32::MAX;
    match hat {
        0 => (0, -m),
        1 => (m, -m),
        2 => (m, 0),
        3 => (m, m),
        4 => (0, m),
        5 => (-m, m),
        6 => (-m, 0),
        7 => (-m, -m),
        _ => (0, 0),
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
            (state.left_x, state.left_y) = hat_to_joycon_stick(hat);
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
