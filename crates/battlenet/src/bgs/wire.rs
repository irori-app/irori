// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal protobuf and RPC frame codec for Battle.net's `v1.rpc.battle.net`
//! login handshake and game-token exchange.

use crate::error::{Error, Result};

// Service hashes (FNV-1a of BGS protobuf service names) and method IDs.
pub(crate) const fn service_hash(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut hash: u32 = 0x811C_9DC5;
    let mut idx = 0;
    while idx < bytes.len() {
        hash = (hash ^ bytes[idx] as u32).wrapping_mul(0x0100_0193);
        idx += 1;
    }
    hash
}

pub(crate) const CONNECTION: u32 = 0x6544_6991;
pub(crate) const CONNECT: u32 = 1;
pub(crate) const ECHO: u32 = 3;
pub(crate) const FORCE_DISCONNECT: u32 = 4;

pub(crate) const AUTHENTICATION: u32 = 0x0DEC_FC01;
pub(crate) const LOGON: u32 = 1;
pub(crate) const VERIFY_WEB_CREDENTIALS: u32 = 7;
pub(crate) const GENERATE_WEB_CREDENTIALS: u32 = 8;

/// `bnet.protocol.authentication.v2.client.AuthenticationService`, required by
/// newer titles (such as Warcraft I/II Remastered) when v1 refuses.
pub(crate) const AUTHENTICATION_2: u32 = 0xC02F_8216;
pub(crate) const GENERATE_AUTH_TOKEN: u32 = 3;

pub(crate) const AUTHENTICATION_LISTENER: u32 = 0x7124_0E35;
pub(crate) const ON_LOGON_COMPLETE: u32 = 5;

pub(crate) const CHALLENGE_LISTENER: u32 = 0xBBDA_171F;
pub(crate) const ON_EXTERNAL_CHALLENGE: u32 = 3;

pub(crate) const FRIENDS_SERVICE: u32 =
    service_hash("bnet.protocol.friends.v2.client.FriendsService");
pub(crate) const GET_FRIENDS: u32 = 5;

pub(crate) const PRESENCE_SERVICE: u32 = service_hash("bnet.protocol.presence.PresenceService");
pub(crate) const BATCH_SUBSCRIBE: u32 = 8;
pub(crate) const BATCH_UNSUBSCRIBE: u32 = 9;

pub(crate) const PRESENCE_LISTENER: u32 =
    service_hash("bnet.protocol.presence.v1.PresenceListener");
pub(crate) const ON_SUBSCRIBE: u32 = 1;
pub(crate) const ON_STATE_CHANGED: u32 = 2;

/// `ERROR_TOKEN_NOT_FOUND` on `OnLogonComplete`: the server no longer accepts the token.
pub(crate) const TOKEN_NOT_FOUND: u64 = 49;

/// Service ID reserved for RPC response frames.
pub(crate) const RESPONSE_SERVICE: u64 = 0xFE;

pub(crate) const LOGON_COMPLETE: Incoming = Incoming::Call {
    service: AUTHENTICATION_LISTENER,
    method: ON_LOGON_COMPLETE,
};

pub(crate) const CHALLENGE: Incoming = Incoming::Call {
    service: CHALLENGE_LISTENER,
    method: ON_EXTERNAL_CHALLENGE,
};

/// Decoded wire value of a single protobuf field. Intentionally not `Debug`
/// because fields carry login tokens.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldValue<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

/// Decoded header classification of a BGS RPC frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Incoming {
    /// Reply to a client request identified by `token`, carrying RPC `status`.
    Answer { token: u64, status: u64 },
    /// Server-initiated RPC call (listener notification, `ECHO`, or `FORCE_DISCONNECT`).
    Call { service: u32, method: u32 },
}

pub(crate) fn encode_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

pub(crate) fn encode_number(out: &mut Vec<u8>, field: u32, value: u64) {
    encode_varint(out, u64::from(field) << 3);
    encode_varint(out, value);
}

pub(crate) fn encode_fixed32(out: &mut Vec<u8>, field: u32, value: u32) {
    encode_varint(out, (u64::from(field) << 3) | 5);
    out.extend_from_slice(&value.to_le_bytes());
}

pub(crate) fn encode_fixed64(out: &mut Vec<u8>, field: u32, value: u64) {
    encode_varint(out, (u64::from(field) << 3) | 1);
    out.extend_from_slice(&value.to_le_bytes());
}

pub(crate) fn encode_bytes(out: &mut Vec<u8>, field: u32, value: &[u8]) {
    encode_varint(out, (u64::from(field) << 3) | 2);
    encode_varint(out, value.len() as u64);
    out.extend_from_slice(value);
}

fn take_varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *data.split_off_first()?;
        value |= u64::from(byte & 0x7F) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

pub(crate) fn decode_fields(mut data: &[u8]) -> Option<Vec<(u64, FieldValue<'_>)>> {
    let mut found = Vec::new();
    while !data.is_empty() {
        let tag = take_varint(&mut data)?;
        let value = match tag & 7 {
            0 => FieldValue::Number(take_varint(&mut data)?),
            1 => {
                let raw: [u8; 8] = data.split_off(..8)?.try_into().ok()?;
                FieldValue::Number(u64::from_le_bytes(raw))
            }
            2 => {
                let length = usize::try_from(take_varint(&mut data)?).ok()?;
                FieldValue::Bytes(data.split_off(..length)?)
            }
            5 => {
                let raw: [u8; 4] = data.split_off(..4)?.try_into().ok()?;
                FieldValue::Number(u64::from(u32::from_le_bytes(raw)))
            }
            _ => return None,
        };
        found.push((tag >> 3, value));
    }
    Some(found)
}

pub(crate) fn number_in(message: &[u8], field: u64) -> Option<u64> {
    decode_fields(message)?
        .into_iter()
        .find_map(|(id, value)| match value {
            FieldValue::Number(number) if id == field => Some(number),
            _ => None,
        })
}

pub(crate) fn bytes_in(message: &[u8], field: u64) -> Option<&[u8]> {
    decode_fields(message)?
        .into_iter()
        .find_map(|(id, value)| match value {
            FieldValue::Bytes(bytes) if id == field => Some(bytes),
            _ => None,
        })
}

pub(crate) fn all_bytes_in(message: &[u8], field: u64) -> Vec<&[u8]> {
    decode_fields(message)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, value)| match value {
            FieldValue::Bytes(bytes) if id == field => Some(bytes),
            _ => None,
        })
        .collect()
}

pub(crate) fn string_in(message: &[u8], field: u64) -> Option<&str> {
    bytes_in(message, field).and_then(|bytes| std::str::from_utf8(bytes).ok())
}

/// Const big-endian FourCC encoder for ASCII program byte slices (up to 4 bytes).
pub(crate) const fn fourcc_bytes(code: &[u8]) -> u32 {
    let mut value = 0u32;
    let mut idx = 0;
    while idx < code.len() {
        value = (value << 8) | code[idx] as u32;
        idx += 1;
    }
    value
}

/// Convert a big-endian FourCC `u32` back into its ASCII program code (e.g. `"WoW"`).
pub(crate) fn program_code(program: u32) -> String {
    program
        .to_be_bytes()
        .into_iter()
        .filter(|&byte| byte != 0)
        .map(char::from)
        .collect()
}

/// BGS entity identifier (`high` encodes kind and optional FourCC program; `low` is the ID).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct EntityId {
    pub(crate) high: u64,
    pub(crate) low: u64,
}

impl EntityId {
    pub(crate) const ACCOUNT_HIGH: u64 = 0x0100_0000_0000_0000;
    pub(crate) const ACCOUNT_KIND: u64 = 0x01;
    pub(crate) const GAME_ACCOUNT_KIND: u64 = 0x02;

    pub(crate) const fn account(account_id: u64) -> Self {
        Self {
            high: Self::ACCOUNT_HIGH,
            low: account_id,
        }
    }

    pub(crate) const fn kind(self) -> u64 {
        self.high >> 56
    }

    pub(crate) fn encode(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(18);
        encode_fixed64(&mut out, 1, self.high);
        encode_fixed64(&mut out, 2, self.low);
        out
    }

    pub(crate) fn decode(message: &[u8]) -> Option<Self> {
        Some(Self {
            high: number_in(message, 1)?,
            low: number_in(message, 2)?,
        })
    }
}

/// Convert a 1..=4 byte ASCII FourCC program code (e.g. `"WoW"`, `"WTCG"`, `"Fen"`)
/// into its big-endian `u32` representation used by BGS RPCs.
pub(crate) fn fourcc(program: &str) -> Result<u32> {
    if program.is_empty() || program.len() > 4 || !program.is_ascii() {
        return Err(Error::format(
            "BGS program code",
            format!("`{program}` must be 1..=4 ASCII characters"),
        ));
    }
    Ok(program
        .bytes()
        .fold(0u32, |code, byte| (code << 8) | u32::from(byte)))
}

/// Encode a BGS RPC call frame: `u16_be(header_len) || header || body`.
pub(crate) fn encode_frame(service: u32, method: u32, token: u32, body: &[u8]) -> Result<Vec<u8>> {
    let mut header = Vec::with_capacity(32);
    encode_number(&mut header, 1, 0);
    encode_number(&mut header, 2, u64::from(method));
    encode_number(&mut header, 3, u64::from(token));
    encode_number(&mut header, 5, body.len() as u64);
    encode_fixed32(&mut header, 11, service);
    let header_len = u16::try_from(header.len())
        .map_err(|_| Error::login_server("RPC header exceeded u16 limit"))?;
    let mut out = Vec::with_capacity(2 + header.len() + body.len());
    out.extend_from_slice(&header_len.to_be_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(body);
    Ok(out)
}

/// Encode a BGS RPC response frame replying to `token` with `status` and `body`.
pub(crate) fn encode_answer_frame(token: u32, status: u64, body: &[u8]) -> Result<Vec<u8>> {
    let mut header = Vec::with_capacity(32);
    encode_number(&mut header, 1, RESPONSE_SERVICE);
    encode_number(&mut header, 3, u64::from(token));
    encode_number(&mut header, 5, body.len() as u64);
    if status != 0 {
        encode_number(&mut header, 6, status);
    }
    let header_len = u16::try_from(header.len())
        .map_err(|_| Error::login_server("RPC answer header exceeded u16 limit"))?;
    let mut out = Vec::with_capacity(2 + header.len() + body.len());
    out.extend_from_slice(&header_len.to_be_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(body);
    Ok(out)
}

/// Decode a BGS RPC frame into `(classification, token, body)`.
pub(crate) fn decode_frame(data: &[u8]) -> Option<(Incoming, u32, &[u8])> {
    let (length, rest) = data.split_first_chunk::<2>()?;
    let header_len = usize::from(u16::from_be_bytes(*length));
    if header_len == 0 {
        return None;
    }
    let (header, body) = rest.split_at_checked(header_len)?;
    let fields = decode_fields(header)?;
    let field = |id| {
        fields
            .iter()
            .find_map(|(k, v)| match v {
                FieldValue::Number(n) if *k == id => Some(*n),
                _ => None,
            })
            .unwrap_or(0)
    };
    let incoming = if field(1) == RESPONSE_SERVICE {
        Incoming::Answer {
            token: field(3),
            status: field(6),
        }
    } else {
        Incoming::Call {
            service: field(11) as u32,
            method: field(2) as u32,
        }
    };
    Some((incoming, field(3) as u32, body))
}

/// Build the response body for a server-initiated `CONNECTION::ECHO` request.
pub(crate) fn echo_answer(request: &[u8]) -> Vec<u8> {
    let mut answer = Vec::new();
    for (field, value) in decode_fields(request).unwrap_or_default() {
        match (field, value) {
            (1, FieldValue::Number(time)) => encode_fixed64(&mut answer, 1, time),
            (3, FieldValue::Bytes(payload)) => encode_bytes(&mut answer, 2, payload),
            _ => {}
        }
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fourcc_encodes_known_programs_and_rejects_invalid() {
        assert_eq!(fourcc("WoW").unwrap(), 5_730_135);
        assert_eq!(fourcc("W2R").unwrap(), 5_714_514);
        assert_eq!(fourcc("WTCG").unwrap(), u32::from_be_bytes(*b"WTCG"));
        assert_eq!(program_code(fourcc("WoW").unwrap()), "WoW");
        assert_eq!(program_code(fourcc_bytes(b"BSAp")), "BSAp");
        assert_eq!(
            service_hash("bnet.protocol.connection.ConnectionService"),
            CONNECTION
        );
        assert_eq!(
            service_hash("bnet.protocol.authentication.AuthenticationServer"),
            AUTHENTICATION
        );
        let id = EntityId::account(1234);
        assert_eq!(EntityId::decode(&id.encode()), Some(id));
        assert_eq!(id.kind(), EntityId::ACCOUNT_KIND);
        assert!(fourcc("").is_err());
        assert!(fourcc("TOOLONG").is_err());
        assert!(fourcc("W\u{00e9}W").is_err());
    }

    #[test]
    fn fields_round_trip_and_truncated_input_never_panics() {
        let mut msg = Vec::new();
        encode_number(&mut msg, 1, 300);
        encode_bytes(&mut msg, 2, b"payload");
        encode_fixed32(&mut msg, 3, CHALLENGE_LISTENER);
        encode_fixed64(&mut msg, 4, 0x0102_0304_0506_0708);

        assert_eq!(number_in(&msg, 1), Some(300));
        assert_eq!(bytes_in(&msg, 2), Some(b"payload".as_slice()));
        assert_eq!(number_in(&msg, 3), Some(u64::from(CHALLENGE_LISTENER)));
        assert_eq!(number_in(&msg, 4), Some(0x0102_0304_0506_0708));
        assert_eq!(number_in(&msg, 5), None);

        for end in 0..msg.len() {
            let _ = decode_fields(&msg[..end]);
        }
    }

    #[test]
    fn frames_and_echo_answers_round_trip() {
        let call = encode_frame(CHALLENGE_LISTENER, ON_EXTERNAL_CHALLENGE, 3, b"body").unwrap();
        let (incoming, token, body) = decode_frame(&call).unwrap();
        assert_eq!(incoming, CHALLENGE);
        assert_eq!(token, 3);
        assert_eq!(body, b"body");

        let err_reply = encode_answer_frame(7, 28, &[]).unwrap();
        let (incoming, token, body) = decode_frame(&err_reply).unwrap();
        assert_eq!(
            incoming,
            Incoming::Answer {
                token: 7,
                status: 28,
            }
        );
        assert_eq!(token, 7);
        assert!(body.is_empty());
        assert!(decode_frame(&[0]).is_none());
        assert!(decode_frame(&[0, 9, 1]).is_none());
        // Empty header and corrupt protobuf header (unknown wire type 6 / truncated varint)
        // must fail fast rather than decoding as Call { service: 0, method: 0 }.
        assert!(decode_frame(&[0, 0]).is_none());
        assert!(decode_frame(&[0, 1, 0x0E]).is_none());
        assert!(decode_frame(&[0, 2, 0x08, 0x80]).is_none());

        let mut echo_req = Vec::new();
        encode_fixed64(&mut echo_req, 1, 42);
        encode_bytes(&mut echo_req, 3, b"ping");
        let answer = echo_answer(&echo_req);
        assert_eq!(number_in(&answer, 1), Some(42));
        assert_eq!(bytes_in(&answer, 2), Some(b"ping".as_slice()));
    }
}
