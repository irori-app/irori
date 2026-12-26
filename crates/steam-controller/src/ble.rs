//! Bluetooth Low Energy (`0x28de:0x1106`) Steam Controller input report parser.
//!
//! Over BLE GATT, the Steam Controller sends compact 20-byte (or variable
//! length) HID reports with report ID `0x03` and a 16-bit bitmask header
//! indicating which input chunks (buttons, triggers, thumbstick, left pad,
//! right pad, accel, gyro, quaternion, battery) are present in that packet.

use crate::ids::BLE_REPORT_ID;
use crate::state::{Buttons, ImuReading, SteamControllerState, battery_percent_from_mv};

/// Chunk presence flags carried in the BLE 16-bit header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BleChunkHeader(u16);

impl BleChunkHeader {
    pub const BUTTONS: u16 = 0x0010;
    pub const TRIGGERS: u16 = 0x0020;
    pub const THUMBSTICK: u16 = 0x0040;
    pub const LEFT_PAD: u16 = 0x0080;
    pub const RIGHT_PAD: u16 = 0x0100;
    pub const IMU_ACCEL: u16 = 0x0200;
    pub const IMU_GYRO: u16 = 0x0400;
    pub const IMU_QUAT: u16 = 0x0800;
    pub const BATTERY: u16 = 0x1000;

    pub const fn from_raw(raw: u16) -> Self {
        Self(raw)
    }

    pub const fn has(self, flag: u16) -> bool {
        (self.0 & flag) != 0
    }

    pub const fn raw(self) -> u16 {
        self.0
    }
}

fn take_u16_le(buf: &[u8], cursor: &mut usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(*cursor..*cursor + 2)?.try_into().ok()?;
    *cursor += 2;
    Some(u16::from_le_bytes(bytes))
}

fn take_i16_le(buf: &[u8], cursor: &mut usize) -> Option<i16> {
    let bytes: [u8; 2] = buf.get(*cursor..*cursor + 2)?.try_into().ok()?;
    *cursor += 2;
    Some(i16::from_le_bytes(bytes))
}

/// Decode a BLE Steam Controller input packet into an updated
/// [`SteamControllerState`], preserving fields omitted from this chunk.
///
/// Accepts packets both with and without the leading HID report ID byte `0x03`.
/// Returns `None` if the header is missing or a declared chunk is truncated.
pub fn decode_ble_report(
    raw: &[u8],
    prev: &SteamControllerState,
) -> Option<(BleChunkHeader, SteamControllerState)> {
    let data = if raw.first() == Some(&BLE_REPORT_ID) {
        raw.get(1..)?
    } else {
        raw
    };
    if data.len() < 2 {
        return None;
    }
    let mut cursor = 0usize;
    let header = BleChunkHeader::from_raw(take_u16_le(data, &mut cursor)?);
    let mut next = *prev;
    next.packet_seq = prev.packet_seq.wrapping_add(1);
    next.connected = true;

    let mut raw_accel = [0i16; 3];
    let mut raw_gyro = [0i16; 3];
    let mut raw_quat = prev.imu.quat;
    let mut imu_updated = false;

    if header.has(BleChunkHeader::BUTTONS) {
        let b = data.get(cursor..cursor + 3)?;
        cursor += 3;
        next.buttons = Buttons::from_raw_bytes(b[0], b[1], b[2]);
        if !next.buttons.left_pad_touched() {
            next.left_pad = (0, 0);
        }
        if !next.buttons.right_pad_touched() {
            next.right_pad = (0, 0);
        }
    }

    if header.has(BleChunkHeader::TRIGGERS) {
        let tr = data.get(cursor..cursor + 2)?;
        cursor += 2;
        next.left_trigger = tr[0];
        next.right_trigger = tr[1];
    }

    if header.has(BleChunkHeader::THUMBSTICK) {
        let sx = take_i16_le(data, &mut cursor)?;
        let sy = take_i16_le(data, &mut cursor)?;
        next.stick = (sx, sy);
    }

    if header.has(BleChunkHeader::LEFT_PAD) {
        let lx = take_i16_le(data, &mut cursor)?;
        let ly = take_i16_le(data, &mut cursor)?;
        next.left_pad = (lx, ly);
    }

    if header.has(BleChunkHeader::RIGHT_PAD) {
        let rx = take_i16_le(data, &mut cursor)?;
        let ry = take_i16_le(data, &mut cursor)?;
        next.right_pad = (rx, ry);
    }

    if header.has(BleChunkHeader::IMU_ACCEL) {
        raw_accel = [
            take_i16_le(data, &mut cursor)?,
            take_i16_le(data, &mut cursor)?,
            take_i16_le(data, &mut cursor)?,
        ];
        imu_updated = true;
    }

    if header.has(BleChunkHeader::IMU_GYRO) {
        raw_gyro = [
            take_i16_le(data, &mut cursor)?,
            take_i16_le(data, &mut cursor)?,
            take_i16_le(data, &mut cursor)?,
        ];
        imu_updated = true;
    }

    if header.has(BleChunkHeader::IMU_QUAT) {
        raw_quat = [
            take_i16_le(data, &mut cursor)?,
            take_i16_le(data, &mut cursor)?,
            take_i16_le(data, &mut cursor)?,
            take_i16_le(data, &mut cursor)?,
        ];
        imu_updated = true;
    }

    if imu_updated {
        let fresh = ImuReading::from_raw(raw_accel, raw_gyro, raw_quat);
        next.imu = ImuReading {
            accel_g: if header.has(BleChunkHeader::IMU_ACCEL) {
                fresh.accel_g
            } else {
                prev.imu.accel_g
            },
            gyro_dps: if header.has(BleChunkHeader::IMU_GYRO) {
                fresh.gyro_dps
            } else {
                prev.imu.gyro_dps
            },
            quat: raw_quat,
            valid: true,
        };
    }

    if header.has(BleChunkHeader::BATTERY) {
        let mv = take_u16_le(data, &mut cursor)?;
        next.battery_mv = Some(mv);
        next.battery_percent = Some(battery_percent_from_mv(mv));
    }

    Some((header, next))
}
