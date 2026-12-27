// SPDX-License-Identifier: GPL-3.0-or-later
//! BLTE container decoder and verifier (`N` raw, `Z` zlib, `F` nested frame,
//! and `E` encrypted chunks with optional public key ring).

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::key::Key;
use crate::reader::Reader;
use crate::salsa20;
use crate::{Error, Result};

const MAGIC: &[u8; 4] = b"BLTE";
const WHAT: &str = "BLTE";
const MAX_NESTING: u32 = 4;

/// Optional public key ring for decrypting `E` (Salsa20) BLTE chunks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyRing {
    keys: BTreeMap<u64, [u8; 16]>,
}

impl KeyRing {
    /// Creates an empty key ring.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses a Battle.net key ring file (`key-<16-hex> = <32-hex>` lines).
    pub fn parse(text: &str) -> Self {
        let mut ring = Self::new();
        ring.add_text(text);
        ring
    }

    /// Adds keys from `key-<name> = <key>` lines, returning how many were parsed.
    pub fn add_text(&mut self, text: &str) -> usize {
        let mut added = 0;
        for line in text.lines() {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let Some(name) = name.trim().strip_prefix("key-") else {
                continue;
            };
            let Ok(name) = u64::from_str_radix(name, 16) else {
                continue;
            };
            let Ok(value) = hex::decode(value.trim()) else {
                continue;
            };
            let Ok(value) = <[u8; 16]>::try_from(value) else {
                continue;
            };
            self.keys.insert(name, value);
            added += 1;
        }
        added
    }

    /// Inserts a single 16-byte key under its 64-bit key name.
    pub fn insert(&mut self, name: u64, key: [u8; 16]) {
        self.keys.insert(name, key);
    }

    /// Number of keys currently loaded.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub(crate) fn find(&self, name: [u8; 8]) -> Option<[u8; 16]> {
        self.keys
            .get(&u64::from_le_bytes(name))
            .or_else(|| self.keys.get(&u64::from_be_bytes(name)))
            .copied()
    }
}

/// One entry in a BLTE chunk table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkInfo {
    /// Zero-based chunk index (used in IV derivation for encrypted chunks).
    pub index: u32,
    /// Size of the stored chunk, including its mode byte.
    pub encoded_size: u32,
    /// Declared decoded size in bytes.
    pub decoded_size: u32,
    /// MD5 of the stored chunk bytes (mode byte included).
    pub checksum: Key,
    /// MD5 of the decoded chunk bytes (table format `0x10` only).
    pub decoded_checksum: Option<Key>,
}

/// Parsed BLTE container header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Header length in bytes (`0` for the headerless single-chunk form).
    pub header_size: u32,
    /// `None` for the headerless form.
    pub chunks: Option<Vec<ChunkInfo>>,
}

impl Header {
    /// Sum of declared decoded sizes when a chunk table is present.
    pub fn decoded_size(&self) -> Option<u64> {
        self.chunks
            .as_ref()
            .map(|chunks| chunks.iter().map(|c| u64::from(c.decoded_size)).sum())
    }
}

/// Parses and validates a BLTE header, checking that the chunk table exactly
/// tiles the remainder of `data`.
pub fn parse_header(data: &[u8]) -> Result<Header> {
    let (header, encoded_total) = parse_table(data)?;
    let body = (data.len() as u64).saturating_sub(u64::from(header.header_size));
    if header.chunks.is_some() && encoded_total != body {
        return Err(Error::format(
            WHAT,
            format!("chunk table declares {encoded_total} bytes of chunks, object has {body}"),
        ));
    }
    Ok(header)
}

/// Reads the declared header size from the first 8 bytes of a BLTE container.
pub fn header_size(start: &[u8]) -> Result<u32> {
    let mut reader = Reader::new(start, WHAT);
    if reader.take(4)? != MAGIC {
        return Err(Error::format(WHAT, "bad magic"));
    }
    reader.u32()
}

/// Parses the chunk table from a standalone BLTE header buffer.
pub fn chunk_table(header: &[u8]) -> Result<Vec<ChunkInfo>> {
    let (parsed, _) = parse_table(header)?;
    parsed
        .chunks
        .ok_or_else(|| Error::format(WHAT, "no chunk table"))
}

/// Verifies and decodes one chunk from a [`chunk_table`] without decryption keys.
pub fn decode_one(info: &ChunkInfo, encoded: &[u8]) -> Result<Vec<u8>> {
    decode_one_with_keys(info, encoded, &KeyRing::new())
}

/// Verifies and decodes one chunk using `keys` for any `E` encrypted chunks.
pub fn decode_one_with_keys(info: &ChunkInfo, encoded: &[u8], keys: &KeyRing) -> Result<Vec<u8>> {
    info.checksum.verify("BLTE chunk", encoded)?;
    let mut out = Vec::new();
    let size = info.decoded_size;
    decode_chunk(
        encoded,
        Some(size),
        u64::from(size),
        0,
        info.index,
        keys,
        &mut out,
    )?;
    if let Some(expected) = info.decoded_checksum {
        expected.verify("decoded BLTE chunk", &out)?;
    }
    Ok(out)
}

/// Verifies the encoding key and every chunk MD5 of `data` without decompressing.
pub fn verify(data: &[u8], expected: &Key) -> Result<()> {
    verify_encoding_key(data, expected)?;
    let header = parse_header(data)?;
    let mut rest = data
        .get(header.header_size as usize..)
        .ok_or_else(|| Error::format(WHAT, "header size exceeds object length"))?;
    for (index, chunk) in header.chunks.iter().flatten().enumerate() {
        let (encoded, after) = rest
            .split_at_checked(chunk.encoded_size as usize)
            .ok_or_else(|| Error::format(WHAT, format!("truncated chunk {index}")))?;
        chunk
            .checksum
            .verify(format!("BLTE chunk {index}"), encoded)?;
        rest = after;
    }
    Ok(())
}

fn parse_table(data: &[u8]) -> Result<(Header, u64)> {
    let mut reader = Reader::new(data, WHAT);
    if reader.take(4)? != MAGIC {
        return Err(Error::format(WHAT, "bad magic"));
    }
    let header_size = reader.u32()?;
    if header_size == 0 {
        if reader.remaining() == 0 {
            return Err(Error::format(WHAT, "no chunk"));
        }
        return Ok((
            Header {
                header_size,
                chunks: None,
            },
            0,
        ));
    }

    let table_format = reader.u8()?;
    let entry_size: u64 = match table_format {
        0x0F => 24,
        0x10 => 40,
        other => {
            return Err(Error::unsupported(
                "BLTE chunk table format",
                format!("0x{other:02x}"),
            ));
        }
    };
    let count = reader.be::<3>()?;
    if count == 0 {
        return Err(Error::format(WHAT, "chunk table is empty"));
    }
    let expected_header = 12 + count * entry_size;
    if expected_header != u64::from(header_size) {
        return Err(Error::format(
            WHAT,
            format!("header size {header_size} does not match {count} chunk entries"),
        ));
    }
    if u64::from(header_size) > data.len() as u64 {
        return Err(Error::format(WHAT, "truncated chunk table"));
    }

    let mut chunks = Vec::with_capacity(count as usize);
    let mut encoded_total: u64 = 0;
    for _ in 0..count {
        let encoded_size = reader.u32()?;
        let decoded_size = reader.u32()?;
        let checksum = reader.key()?;
        let decoded_checksum = if table_format == 0x10 {
            Some(reader.key()?)
        } else {
            None
        };
        if encoded_size == 0 {
            return Err(Error::format(WHAT, "chunk without a mode byte"));
        }
        encoded_total = encoded_total
            .checked_add(u64::from(encoded_size))
            .ok_or_else(|| Error::format(WHAT, "chunk sizes overflow"))?;
        chunks.push(ChunkInfo {
            index: chunks.len() as u32,
            encoded_size,
            decoded_size,
            checksum,
            decoded_checksum,
        });
    }

    Ok((
        Header {
            header_size,
            chunks: Some(chunks),
        },
        encoded_total,
    ))
}

/// Computes the encoding key of a BLTE object (MD5 of its header, or of the
/// entire object when headerless).
pub fn encoding_key(data: &[u8]) -> Result<Key> {
    let header = parse_header(data)?;
    match header.header_size {
        0 => Ok(Key::md5(data)),
        size => {
            let slice = data
                .get(..size as usize)
                .ok_or_else(|| Error::format(WHAT, "header size exceeds object length"))?;
            Ok(Key::md5(slice))
        }
    }
}

/// Fails with [`Error::Integrity`] unless `data` has encoding key `expected`.
pub fn verify_encoding_key(data: &[u8], expected: &Key) -> Result<()> {
    let actual = encoding_key(data)?;
    if actual == *expected {
        Ok(())
    } else {
        Err(Error::Integrity {
            what: "BLTE header".to_owned(),
            expected: expected.to_hex(),
            actual: actual.to_hex(),
        })
    }
}

fn is_framed(data: &[u8]) -> bool {
    data.starts_with(MAGIC)
}

/// Computes the stored key for either a framed BLTE object or a bare chunk.
pub fn stored_key(data: &[u8]) -> Result<Key> {
    if !is_framed(data) {
        return Ok(Key::md5(data));
    }
    match header_size(data)? as usize {
        0 => Ok(Key::md5(data)),
        size => data
            .get(..size)
            .map(Key::md5)
            .ok_or_else(|| Error::format(WHAT, "header longer than the object")),
    }
}

/// Fails with [`Error::Integrity`] unless `data` has [`stored_key`] equal to `expected`.
pub fn verify_stored(data: &[u8], expected: &Key) -> Result<()> {
    let actual = stored_key(data)?;
    if actual == *expected {
        Ok(())
    } else {
        Err(Error::Integrity {
            what: "object".to_owned(),
            expected: expected.to_hex(),
            actual: actual.to_hex(),
        })
    }
}

/// Decodes a BLTE container, verifying every chunk checksum and enforcing `limit`.
pub fn decode(data: &[u8], limit: u64) -> Result<Vec<u8>> {
    decode_with_keys(data, limit, &KeyRing::new())
}

/// Decodes a BLTE container using `keys` for any `E` encrypted chunks.
pub fn decode_with_keys(data: &[u8], limit: u64, keys: &KeyRing) -> Result<Vec<u8>> {
    decode_nested(data, limit, 0, keys)
}

/// Decodes either a framed BLTE container or a bare frameless chunk.
pub fn decode_frameless(data: &[u8], limit: u64, keys: &KeyRing) -> Result<Vec<u8>> {
    if is_framed(data) {
        return decode_with_keys(data, limit, keys);
    }
    if let Some((b'E', payload)) = data.split_first() {
        let plain = decrypt(payload, 0, keys)?;
        if plain.len() as u64 > limit {
            return Err(oversize(None, limit));
        }
        return Ok(plain);
    }
    let mut out = Vec::new();
    decode_chunk(data, None, limit, 0, 0, keys, &mut out)?;
    Ok(out)
}

fn decode_nested(data: &[u8], limit: u64, depth: u32, keys: &KeyRing) -> Result<Vec<u8>> {
    let header = parse_header(data)?;
    let start = header.header_size as usize;
    let Some(chunks) = header.chunks else {
        let payload = data
            .get(8..)
            .ok_or_else(|| Error::format(WHAT, "truncated headerless object"))?;
        let mut out = Vec::new();
        decode_chunk(payload, None, limit, depth, 0, keys, &mut out)?;
        return Ok(out);
    };

    let total: u64 = chunks.iter().map(|c| u64::from(c.decoded_size)).sum();
    if total > limit {
        return Err(Error::TooLarge {
            what: "decoded BLTE object",
            size: total,
            limit,
        });
    }
    let mut out = Vec::with_capacity(total.min(64 << 20) as usize);
    let mut offset = start;
    for (index, chunk) in chunks.iter().enumerate() {
        let end = offset
            .checked_add(chunk.encoded_size as usize)
            .ok_or_else(|| Error::format(WHAT, "chunk offset overflow"))?;
        let encoded = data
            .get(offset..end)
            .ok_or_else(|| Error::format(WHAT, format!("truncated chunk {index}")))?;
        offset = end;
        chunk
            .checksum
            .verify(format!("BLTE chunk {index}"), encoded)?;
        let before = out.len();
        decode_chunk(
            encoded,
            Some(chunk.decoded_size),
            limit,
            depth,
            index as u32,
            keys,
            &mut out,
        )?;
        if let Some(expected) = chunk.decoded_checksum {
            let decoded_slice = out
                .get(before..)
                .ok_or_else(|| Error::format(WHAT, "decoded slice out of range"))?;
            expected.verify(format!("decoded BLTE chunk {index}"), decoded_slice)?;
        }
    }
    Ok(out)
}

fn decode_chunk(
    chunk: &[u8],
    declared: Option<u32>,
    limit: u64,
    depth: u32,
    index: u32,
    keys: &KeyRing,
    out: &mut Vec<u8>,
) -> Result<()> {
    let (&mode, payload) = chunk
        .split_first()
        .ok_or_else(|| Error::format(WHAT, "empty chunk"))?;
    let room = limit.saturating_sub(out.len() as u64);
    let bound = declared.map_or(room, |size| u64::from(size).min(room));
    if let Some(size) = declared.filter(|&size| u64::from(size) > room) {
        return Err(Error::TooLarge {
            what: "decoded BLTE object",
            size: (out.len() as u64).saturating_add(u64::from(size)),
            limit,
        });
    }

    let before = out.len();
    match mode {
        b'N' => {
            if payload.len() as u64 > bound {
                return Err(oversize(declared, limit));
            }
            out.extend_from_slice(payload);
        }
        b'Z' => {
            let mut decoder = ZlibDecoder::new(payload).take(bound.saturating_add(1));
            decoder
                .read_to_end(out)
                .map_err(|error| Error::format(WHAT, format!("zlib chunk: {error}")))?;
            if (out.len().saturating_sub(before)) as u64 > bound {
                return Err(oversize(declared, limit));
            }
        }
        b'F' => {
            if depth >= MAX_NESTING {
                return Err(Error::format(WHAT, "nested BLTE too deep"));
            }
            let inner = decode_nested(payload, bound, depth + 1, keys)?;
            out.extend_from_slice(&inner);
        }
        b'E' => {
            if depth >= MAX_NESTING {
                return Err(Error::format(WHAT, "nested BLTE too deep"));
            }
            let inner = decrypt(payload, index, keys)?;
            if !inner.first().is_some_and(|m| b"NZF4".contains(m)) {
                return Err(Error::format(
                    WHAT,
                    "encrypted chunk did not decrypt to a chunk",
                ));
            }
            decode_chunk(&inner, declared, limit, depth + 1, index, keys, out)?;
        }
        b'4' => return Err(Error::unsupported("BLTE chunk mode", "'4' (LZ4)")),
        other => {
            return Err(Error::format(
                WHAT,
                format!("unknown chunk mode 0x{other:02x}"),
            ));
        }
    }

    if let Some(size) = declared {
        let produced = out.len().saturating_sub(before);
        if produced as u64 != u64::from(size) {
            return Err(Error::format(
                WHAT,
                format!("chunk decoded to {produced} bytes, table declares {size}"),
            ));
        }
    }
    Ok(())
}

fn oversize(declared: Option<u32>, limit: u64) -> Error {
    match declared {
        Some(size) => Error::format(
            WHAT,
            format!("chunk decodes past its declared {size} bytes"),
        ),
        None => Error::TooLarge {
            what: "decoded BLTE object",
            size: limit.saturating_add(1),
            limit,
        },
    }
}

fn decrypt(payload: &[u8], index: u32, keys: &KeyRing) -> Result<Vec<u8>> {
    let mut reader = Reader::new(payload, "encrypted BLTE chunk");
    let name_len = usize::from(reader.u8()?);
    let name = reader.take(name_len)?;
    let iv_len = usize::from(reader.u8()?);
    let iv = reader.take(iv_len)?;
    let cipher = reader.u8()?;
    let rest = reader.rest();

    let (Ok(name_bytes), b'S', true) = (<[u8; 8]>::try_from(name), cipher, iv.len() <= 8) else {
        return Err(encrypted_error(name, cipher));
    };
    let Some(key) = keys.find(name_bytes) else {
        return Err(encrypted_error(name, cipher));
    };

    let mut nonce = [0u8; 8];
    if let Some(dst) = nonce.get_mut(..iv.len()) {
        dst.copy_from_slice(iv);
    }
    for (shift, byte) in nonce.iter_mut().take(4).enumerate() {
        *byte ^= (index >> (shift * 8)) as u8;
    }
    let mut inner = rest.to_vec();
    salsa20::apply(&key, &nonce, &mut inner);
    Ok(inner)
}

fn encrypted_error(name: &[u8], cipher: u8) -> Error {
    let cipher_name = match cipher {
        b'S' => "Salsa20".to_owned(),
        b'A' => "ARC4".to_owned(),
        other => format!("type 0x{other:02x}"),
    };
    let key_name = match <[u8; 8]>::try_from(name) {
        Ok(bytes) => format!("{:016X}", u64::from_le_bytes(bytes)),
        Err(_) => hex::encode_upper(name),
    };
    Error::Encrypted {
        key_name,
        cipher: cipher_name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{blte_chunk, blte_container, blte_encode, blte_zlib};

    const LIMIT: u64 = 1 << 20;

    fn sample() -> Vec<u8> {
        blte_container(&[
            (blte_chunk(b'N', b"hello, "), 7),
            (
                blte_chunk(b'Z', &blte_zlib(b"compressed world").unwrap()),
                16,
            ),
        ])
    }

    #[test]
    fn decodes_raw_zlib_headerless_and_nested() {
        let data = sample();
        assert_eq!(decode(&data, LIMIT).unwrap(), b"hello, compressed world");
        let header = parse_header(&data).unwrap();
        assert_eq!(header.header_size, 60);
        assert_eq!(header.decoded_size(), Some(23));

        // Headerless single chunk.
        let mut headerless = b"BLTE\0\0\0\0".to_vec();
        headerless.extend(blte_chunk(b'Z', &blte_zlib(b"single").unwrap()));
        assert_eq!(decode(&headerless, LIMIT).unwrap(), b"single");
        assert_eq!(encoding_key(&headerless).unwrap(), Key::md5(&headerless));

        // Nested frame ('F').
        let nested = blte_container(&[(blte_chunk(b'F', &data), 23)]);
        assert_eq!(decode(&nested, LIMIT).unwrap(), b"hello, compressed world");
    }

    #[test]
    fn rejects_corrupted_chunk_and_header_md5() {
        let data = sample();
        let ekey = Key::md5(&data[..60]);
        verify(&data, &ekey).unwrap();
        assert!(matches!(
            verify(&data, &Key::md5(&data)),
            Err(Error::Integrity { .. })
        ));

        let mut corrupted = data.clone();
        let last = corrupted.len() - 1;
        corrupted[last] ^= 1;
        assert!(matches!(
            decode(&corrupted, LIMIT),
            Err(Error::Integrity { .. })
        ));
        assert!(matches!(
            verify(&corrupted, &ekey),
            Err(Error::Integrity { .. })
        ));
    }

    #[test]
    fn rejects_encrypted_without_key_and_decrypts_with_keyring() {
        let key_id: u64 = 0xFA50_5078_126A_CB3E;
        let key_bytes = [0x42u8; 16];
        let iv = [1u8, 2, 3, 4];
        let mut inner = blte_chunk(b'N', b"secret payload");
        let nonce = [1u8, 2, 3, 4, 0, 0, 0, 0];
        salsa20::apply(&key_bytes, &nonce, &mut inner);

        let mut payload = vec![8];
        payload.extend_from_slice(&key_id.to_le_bytes());
        payload.push(4);
        payload.extend_from_slice(&iv);
        payload.push(b'S');
        payload.extend_from_slice(&inner);

        let container = blte_container(&[(blte_chunk(b'E', &payload), 14)]);
        match decode(&container, LIMIT).unwrap_err() {
            Error::Encrypted { key_name, cipher } => {
                assert_eq!(key_name, "FA505078126ACB3E");
                assert_eq!(cipher, "Salsa20");
            }
            other => panic!("unexpected error: {other}"),
        }

        let ring_text = format!("key-{key_id:016x} = {}\n", hex::encode(key_bytes));
        let ring = KeyRing::parse(&ring_text);
        assert_eq!(ring.len(), 1);
        assert_eq!(
            decode_with_keys(&container, LIMIT, &ring).unwrap(),
            b"secret payload"
        );
    }

    #[test]
    fn bounds_zlib_bombs_nesting_and_truncation() {
        let bomb = blte_zlib(&vec![0u8; 4 << 20]).unwrap();
        let bounded = blte_container(&[(blte_chunk(b'Z', &bomb), 16)]);
        assert!(matches!(decode(&bounded, LIMIT), Err(Error::Format { .. })));

        let mut data = sample();
        for len in 0..data.len() {
            assert!(decode(&data[..len], LIMIT).is_err());
        }
        for _ in 0..=MAX_NESTING {
            data = blte_container(&[(blte_chunk(b'F', &data), 23)]);
        }
        assert!(decode(&data, LIMIT).is_err());

        let plain: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        assert_eq!(decode(&blte_encode(&plain), LIMIT).unwrap(), plain);
    }
}
