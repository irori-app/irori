//! Pure-Rust Cemuhook DSU v1001 wire protocol (`DSUC`/`DSUS`) and IEEE 802.3 CRC-32.
//!
//! Packet layout (little-endian):
//! - Bytes `0..4`: magic (`b"DSUC"` client -> server, `b"DSUS"` server -> client)
//! - Bytes `4..6`: protocol version (`1001`)
//! - Bytes `6..8`: payload length (bytes after the 16-byte header, including the 4-byte message type)
//! - Bytes `8..12`: IEEE 802.3 CRC-32 computed over the full packet with bytes `8..12` zeroed
//! - Bytes `12..16`: client or server ID
//! - Bytes `16..20`: message type (`0x100000`, `0x100001`, or `0x100002`)

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

pub const CLIENT_MAGIC: &[u8; 4] = b"DSUC";
pub const SERVER_MAGIC: &[u8; 4] = b"DSUS";
pub const PROTOCOL_VERSION: u16 = 1001;
pub const HEADER_LEN: usize = 16;

pub const MSG_TYPE_VERSION: u32 = 0x0010_0000;
pub const MSG_TYPE_PORT_INFO: u32 = 0x0010_0001;
pub const MSG_TYPE_PAD_DATA: u32 = 0x0010_0002;

/// Maximum number of controller slots exposed by DSU (`0..4`).
pub const MAX_SLOTS: usize = 4;

/// Cemuhook DSU idle subscription timeout (clients must renew within 5 seconds).
pub const SUBSCRIPTION_TTL: Duration = Duration::from_secs(5);

/// Compute standard IEEE 802.3 CRC-32 (`0xEDB88320` reflected polynomial).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Controller connection state reported in DSU slot headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum SlotState {
    #[default]
    Disconnected = 0,
    Reserved = 1,
    Connected = 2,
}

/// Motion capability reported by a DSU slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum DeviceModel {
    #[default]
    None = 0,
    PartialGyro = 1,
    FullGyro = 2,
}

/// Physical transport reported by a DSU slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum ConnectionType {
    #[default]
    None = 0,
    Usb = 1,
    Bluetooth = 2,
}

/// Battery indicator byte per DSU specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum BatteryStatus {
    #[default]
    Na = 0x00,
    Dying = 0x01,
    Low = 0x02,
    Medium = 0x03,
    High = 0x04,
    Full = 0x05,
    Charging = 0xEE,
    Charged = 0xEF,
}

/// Metadata describing one DSU controller slot (`0..=3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotInfo {
    pub slot: u8,
    pub state: SlotState,
    pub model: DeviceModel,
    pub connection: ConnectionType,
    pub mac: [u8; 6],
    pub battery: BatteryStatus,
    pub name: String,
}

impl SlotInfo {
    pub fn disconnected(slot: u8) -> Self {
        Self {
            slot,
            state: SlotState::Disconnected,
            model: DeviceModel::None,
            connection: ConnectionType::None,
            mac: [0; 6],
            battery: BatteryStatus::Na,
            name: String::new(),
        }
    }
}

/// Latest 6-DoF motion sensor reading for one controller slot.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ImuSample {
    /// Linear acceleration in standard gravity (`g`): `[X, Y, Z]`.
    pub accel_g: [f32; 3],
    /// Angular velocity in degrees per second (`deg/s`): `[pitch, yaw, roll]`.
    pub gyro_dps: [f32; 3],
    /// Monotonic microsecond timestamp of this sample.
    pub timestamp_us: u64,
}

/// Decoded and CRC-verified DSU client datagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientRequest {
    Version {
        client_id: u32,
    },
    PortInfo {
        client_id: u32,
        slots: Vec<u8>,
    },
    PadData {
        client_id: u32,
        /// `0` = all pads, `1` = specific slot, `2` = specific MAC.
        flags: u8,
        slot: u8,
        mac: [u8; 6],
    },
}

/// Verify magic, length, and CRC-32 of an incoming `DSUC` packet and decode it.
pub fn decode_request(packet: &[u8]) -> Option<ClientRequest> {
    if packet.len() < HEADER_LEN + 4 {
        return None;
    }
    if packet.get(0..4)? != CLIENT_MAGIC {
        return None;
    }
    let payload_len = usize::from(u16::from_le_bytes(packet.get(6..8)?.try_into().ok()?));
    let total_len = HEADER_LEN.checked_add(payload_len)?;
    if payload_len < 4 || packet.len() < total_len {
        return None;
    }
    let expected_crc = u32::from_le_bytes(packet.get(8..12)?.try_into().ok()?);
    let mut scratch = packet.get(..total_len)?.to_vec();
    scratch[8..12].fill(0);
    if crc32(&scratch) != expected_crc {
        return None;
    }
    let client_id = u32::from_le_bytes(packet.get(12..16)?.try_into().ok()?);
    let msg_type = u32::from_le_bytes(packet.get(16..20)?.try_into().ok()?);
    let body = packet.get(20..total_len)?;
    match msg_type {
        MSG_TYPE_VERSION => Some(ClientRequest::Version { client_id }),
        MSG_TYPE_PORT_INFO => {
            if body.len() < 4 {
                return None;
            }
            let raw_count = i32::from_le_bytes(body.get(0..4)?.try_into().ok()?);
            if raw_count < 0 {
                return None;
            }
            let count = (raw_count as usize).min(MAX_SLOTS);
            let slots = body
                .get(4..4 + count)?
                .iter()
                .copied()
                .filter(|&s| usize::from(s) < MAX_SLOTS)
                .collect();
            Some(ClientRequest::PortInfo { client_id, slots })
        }
        MSG_TYPE_PAD_DATA => {
            if body.len() < 8 {
                return None;
            }
            let flags = *body.first()?;
            let slot = *body.get(1)?;
            let mac: [u8; 6] = body.get(2..8)?.try_into().ok()?;
            Some(ClientRequest::PadData {
                client_id,
                flags,
                slot,
                mac,
            })
        }
        _ => None,
    }
}

fn finish_packet(buf: &mut [u8], magic: &[u8; 4], sender_id: u32) {
    let payload_len = (buf.len().saturating_sub(HEADER_LEN)) as u16;
    buf[0..4].copy_from_slice(magic);
    buf[4..6].copy_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    buf[6..8].copy_from_slice(&payload_len.to_le_bytes());
    buf[8..12].fill(0);
    buf[12..16].copy_from_slice(&sender_id.to_le_bytes());
    let sum = crc32(buf);
    buf[8..12].copy_from_slice(&sum.to_le_bytes());
}

fn write_slot_header(dst: &mut [u8], info: &SlotInfo) {
    dst[0] = info.slot;
    dst[1] = info.state as u8;
    dst[2] = info.model as u8;
    dst[3] = info.connection as u8;
    dst[4..10].copy_from_slice(&info.mac);
    dst[10] = info.battery as u8;
}

/// Encode a `0x100000` protocol-version response (`22` bytes).
pub fn encode_version_response(server_id: u32) -> [u8; 22] {
    let mut buf = [0u8; 22];
    buf[16..20].copy_from_slice(&MSG_TYPE_VERSION.to_le_bytes());
    buf[20..22].copy_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    finish_packet(&mut buf, SERVER_MAGIC, server_id);
    buf
}

/// Encode a `0x100001` controller-slot metadata response (`32` bytes).
pub fn encode_port_info_response(server_id: u32, info: &SlotInfo) -> [u8; 32] {
    let mut buf = [0u8; 32];
    buf[16..20].copy_from_slice(&MSG_TYPE_PORT_INFO.to_le_bytes());
    write_slot_header(&mut buf[20..31], info);
    buf[31] = 0;
    finish_packet(&mut buf, SERVER_MAGIC, server_id);
    buf
}

/// Encode a `0x100002` controller + 6-DoF motion data packet (`100` bytes).
pub fn encode_pad_data_response(
    server_id: u32,
    info: &SlotInfo,
    packet_num: u32,
    sample: &ImuSample,
) -> [u8; 100] {
    let mut buf = [0u8; 100];
    buf[16..20].copy_from_slice(&MSG_TYPE_PAD_DATA.to_le_bytes());
    write_slot_header(&mut buf[20..31], info);
    buf[31] = u8::from(info.state == SlotState::Connected);
    buf[32..36].copy_from_slice(&packet_num.to_le_bytes());
    // Neutral stick centers (`128`); buttons and touch stay neutral because DSU
    // here serves 6-DoF motion alongside native gamepad input.
    buf[40..44].fill(128);
    buf[68..76].copy_from_slice(&sample.timestamp_us.to_le_bytes());
    buf[76..80].copy_from_slice(&sample.accel_g[0].to_le_bytes());
    buf[80..84].copy_from_slice(&sample.accel_g[1].to_le_bytes());
    buf[84..88].copy_from_slice(&sample.accel_g[2].to_le_bytes());
    buf[88..92].copy_from_slice(&sample.gyro_dps[0].to_le_bytes());
    buf[92..96].copy_from_slice(&sample.gyro_dps[1].to_le_bytes());
    buf[96..100].copy_from_slice(&sample.gyro_dps[2].to_le_bytes());
    finish_packet(&mut buf, SERVER_MAGIC, server_id);
    buf
}

/// Encode a `DSUC` client request (used by loopback integration tests).
#[cfg(test)]
pub(super) fn encode_client_request(req: &ClientRequest) -> Vec<u8> {
    match req {
        ClientRequest::Version { client_id } => {
            let mut buf = vec![0u8; 20];
            buf[16..20].copy_from_slice(&MSG_TYPE_VERSION.to_le_bytes());
            finish_packet(&mut buf, CLIENT_MAGIC, *client_id);
            buf
        }
        ClientRequest::PortInfo { client_id, slots } => {
            let mut buf = vec![0u8; 24 + slots.len()];
            buf[16..20].copy_from_slice(&MSG_TYPE_PORT_INFO.to_le_bytes());
            buf[20..24].copy_from_slice(&(slots.len() as i32).to_le_bytes());
            buf[24..24 + slots.len()].copy_from_slice(slots);
            finish_packet(&mut buf, CLIENT_MAGIC, *client_id);
            buf
        }
        ClientRequest::PadData {
            client_id,
            flags,
            slot,
            mac,
        } => {
            let mut buf = vec![0u8; 28];
            buf[16..20].copy_from_slice(&MSG_TYPE_PAD_DATA.to_le_bytes());
            buf[20] = *flags;
            buf[21] = *slot;
            buf[22..28].copy_from_slice(mac);
            finish_packet(&mut buf, CLIENT_MAGIC, *client_id);
            buf
        }
    }
}

/// Active DSU client subscription with 5-second renewal window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClientSub {
    all_slots: bool,
    slot_mask: u8,
    mac: Option<[u8; 6]>,
    expires_at: Instant,
}

/// Tracks active UDP subscribers so IMU event devices are opened only while
/// at least one emulator holds an unexpired subscription.
#[derive(Debug, Default)]
pub struct SubscriptionTracker {
    clients: HashMap<SocketAddr, ClientSub>,
}

impl SubscriptionTracker {
    pub fn subscribe(&mut self, addr: SocketAddr, flags: u8, slot: u8, mac: [u8; 6], now: Instant) {
        let expires_at = now + SUBSCRIPTION_TTL;
        let entry = self.clients.entry(addr).or_insert(ClientSub {
            all_slots: false,
            slot_mask: 0,
            mac: None,
            expires_at,
        });
        entry.expires_at = expires_at;
        if flags == 0 {
            entry.all_slots = true;
        }
        if (flags & 0x01) != 0 && usize::from(slot) < MAX_SLOTS {
            entry.slot_mask |= 1 << slot;
        }
        if (flags & 0x02) != 0 {
            entry.mac = Some(mac);
        }
    }

    /// Remove expired subscriptions; returns `true` while at least one client remains.
    pub fn prune_expired(&mut self, now: Instant) -> bool {
        self.clients.retain(|_, sub| sub.expires_at > now);
        !self.clients.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.clients.is_empty()
    }

    /// Earliest expiry instant among active subscriptions (used for `poll` timeout).
    pub fn next_expiry(&self) -> Option<Instant> {
        self.clients.values().map(|sub| sub.expires_at).min()
    }

    /// Subscribers interested in updates for `(slot, mac)`.
    pub fn matching_clients(&self, slot: u8, mac: [u8; 6], now: Instant) -> Vec<SocketAddr> {
        self.clients
            .iter()
            .filter_map(|(&addr, sub)| {
                if sub.expires_at <= now {
                    return None;
                }
                let matches_slot =
                    usize::from(slot) < MAX_SLOTS && (sub.slot_mask & (1 << slot)) != 0;
                let matches_mac = sub.mac == Some(mac);
                (sub.all_slots || matches_slot || matches_mac).then_some(addr)
            })
            .collect()
    }
}
