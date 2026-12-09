//! CHD v5 hunk map decoding (uncompressed, compressed Huffman+RLE, and CRC-16).

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};

use anyhow::{Context as _, Result, bail};

const MAX_MAP_BYTES: usize = 16 * 1024 * 1024;

pub(super) const COMP_TYPE_0: u8 = 0;
pub(super) const COMP_TYPE_3: u8 = 3;
pub(super) const COMP_NONE: u8 = 4;
pub(super) const COMP_SELF: u8 = 5;
pub(super) const COMP_PARENT: u8 = 6;
const COMP_RLE_SMALL: u8 = 7;
const COMP_RLE_LARGE: u8 = 8;
const COMP_SELF_0: u8 = 9;
const COMP_SELF_1: u8 = 10;
const COMP_PARENT_SELF: u8 = 11;
const COMP_PARENT_0: u8 = 12;
const COMP_PARENT_1: u8 = 13;

#[derive(Debug, Clone, Copy)]
pub(super) struct MapEntry {
    pub compression: u8,
    pub length: u32,
    pub offset: u64,
}

pub(super) fn read_v5_uncompressed_map(
    file: &mut File,
    file_len: u64,
    map_offset: u64,
    total_hunks: u32,
    hunk_bytes: u32,
) -> Result<Vec<MapEntry>> {
    let bytes_len = (total_hunks as usize)
        .checked_mul(4)
        .filter(|&n| n <= MAX_MAP_BYTES)
        .context("CHD uncompressed map too large")?;
    if map_offset.saturating_add(bytes_len as u64) > file_len {
        bail!("CHD uncompressed map truncated");
    }
    file.seek(SeekFrom::Start(map_offset))?;
    let mut raw = vec![0u8; bytes_len];
    file.read_exact(&mut raw)?;

    let mut out = Vec::with_capacity(total_hunks as usize);
    for i in 0..total_hunks as usize {
        let block = be_u32(&raw, i * 4)?;
        if block == 0 {
            out.push(MapEntry {
                compression: COMP_NONE,
                length: 0,
                offset: 0,
            });
        } else {
            out.push(MapEntry {
                compression: COMP_NONE,
                length: hunk_bytes,
                offset: u64::from(block) * u64::from(hunk_bytes),
            });
        }
    }
    Ok(out)
}

pub(super) fn read_v5_compressed_map(
    file: &mut File,
    file_len: u64,
    map_offset: u64,
    total_hunks: u32,
    hunk_bytes: u32,
    unit_bytes: u32,
) -> Result<Vec<MapEntry>> {
    if map_offset.saturating_add(16) > file_len {
        bail!("CHD v5 map header truncated");
    }
    file.seek(SeekFrom::Start(map_offset))?;
    let mut hdr = [0u8; 16];
    file.read_exact(&mut hdr)?;
    let map_bytes = be_u32(&hdr, 0)? as usize;
    let first_offs = be_u48(&hdr, 4)?;
    let map_crc = be_u16(&hdr, 10)?;
    let length_bits = hdr[12];
    let self_bits = hdr[13];
    let parent_bits = hdr[14];

    if length_bits > 32 || self_bits > 32 || parent_bits > 32 {
        bail!("invalid CHD v5 map bit widths");
    }
    if map_bytes == 0
        || map_bytes > MAX_MAP_BYTES
        || map_offset.saturating_add(16 + map_bytes as u64) > file_len
    {
        bail!("CHD v5 map size out of bounds");
    }

    let mut blob = vec![0u8; map_bytes];
    file.read_exact(&mut blob)?;
    let mut bits = BitReader::new(&blob);
    let huff = HuffmanDecoder::import_tree_rle(&mut bits, 16, 8)?;

    let mut comp_types = vec![0u8; total_hunks as usize];
    let mut rep_count = 0usize;
    let mut last_comp = 0u8;
    for slot in &mut comp_types {
        if rep_count > 0 {
            *slot = last_comp;
            rep_count -= 1;
        } else {
            let val = huff.decode(&mut bits)?;
            if val == COMP_RLE_SMALL {
                *slot = last_comp;
                rep_count = 2 + usize::from(huff.decode(&mut bits)?);
            } else if val == COMP_RLE_LARGE {
                *slot = last_comp;
                let hi = usize::from(huff.decode(&mut bits)?);
                let lo = usize::from(huff.decode(&mut bits)?);
                rep_count = 2 + 16 + (hi << 4) + lo;
            } else {
                last_comp = val;
                *slot = val;
            }
        }
    }

    let mut out = Vec::with_capacity(total_hunks as usize);
    let mut crc = 0xffffu16;
    let mut cur_offset = first_offs;
    let mut last_self = 0u64;
    let mut last_parent = 0u64;
    let units_per_hunk = u64::from(hunk_bytes / unit_bytes);

    for (hunk_num, &raw_comp) in comp_types.iter().enumerate() {
        let mut comp = raw_comp;
        let mut offset = cur_offset;
        let mut length = 0u32;
        let mut hunk_crc = 0u16;

        match comp {
            COMP_TYPE_0..=COMP_TYPE_3 => {
                length = bits.read(length_bits)?;
                cur_offset = cur_offset
                    .checked_add(u64::from(length))
                    .context("CHD map offset overflow")?;
                hunk_crc = bits.read(16)? as u16;
            }
            COMP_NONE => {
                length = hunk_bytes;
                cur_offset = cur_offset
                    .checked_add(u64::from(length))
                    .context("CHD map offset overflow")?;
                hunk_crc = bits.read(16)? as u16;
            }
            COMP_SELF => {
                offset = u64::from(bits.read(self_bits)?);
                last_self = offset;
            }
            COMP_PARENT => {
                offset = u64::from(bits.read(parent_bits)?);
                last_parent = offset;
            }
            COMP_SELF_0 => {
                comp = COMP_SELF;
                offset = last_self;
            }
            COMP_SELF_1 => {
                comp = COMP_SELF;
                last_self = last_self.saturating_add(1);
                offset = last_self;
            }
            COMP_PARENT_SELF => {
                comp = COMP_PARENT;
                last_parent = (hunk_num as u64).saturating_mul(units_per_hunk);
                offset = last_parent;
            }
            COMP_PARENT_0 => {
                comp = COMP_PARENT;
                offset = last_parent;
            }
            COMP_PARENT_1 => {
                comp = COMP_PARENT;
                last_parent = last_parent.saturating_add(units_per_hunk);
                offset = last_parent;
            }
            other => bail!("invalid CHD v5 map entry type {other}"),
        }

        let mut raw_entry = [0u8; 12];
        raw_entry[0] = comp;
        raw_entry[1] = ((length >> 16) & 0xff) as u8;
        raw_entry[2] = ((length >> 8) & 0xff) as u8;
        raw_entry[3] = (length & 0xff) as u8;
        raw_entry[4] = ((offset >> 40) & 0xff) as u8;
        raw_entry[5] = ((offset >> 32) & 0xff) as u8;
        raw_entry[6] = ((offset >> 24) & 0xff) as u8;
        raw_entry[7] = ((offset >> 16) & 0xff) as u8;
        raw_entry[8] = ((offset >> 8) & 0xff) as u8;
        raw_entry[9] = (offset & 0xff) as u8;
        raw_entry[10] = ((hunk_crc >> 8) & 0xff) as u8;
        raw_entry[11] = (hunk_crc & 0xff) as u8;
        crc = crc16_ccitt_update(crc, &raw_entry);

        out.push(MapEntry {
            compression: comp,
            length,
            offset,
        });
    }

    if crc != map_crc {
        bail!("CHD v5 map CRC mismatch");
    }
    Ok(out)
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    buf: u64,
    bits: u32,
    overflowed: bool,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            buf: 0,
            bits: 0,
            overflowed: false,
        }
    }

    fn refill(&mut self) {
        while self.bits <= 56 {
            if let Some(&b) = self.data.get(self.byte_pos) {
                self.byte_pos += 1;
                self.buf |= u64::from(b) << (56 - self.bits);
                self.bits += 8;
            } else {
                break;
            }
        }
    }

    fn peek(&mut self, n: u8) -> u32 {
        if n == 0 {
            return 0;
        }
        self.refill();
        (self.buf >> (64 - u32::from(n))) as u32
    }

    fn consume(&mut self, n: u8) {
        let n = u32::from(n);
        if n > self.bits {
            self.overflowed = true;
            self.buf = 0;
            self.bits = 0;
        } else {
            self.buf = self.buf.checked_shl(n).unwrap_or(0);
            self.bits -= n;
        }
    }

    fn read(&mut self, n: u8) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        if n > 32 {
            bail!("bitstream read width {n} > 32");
        }
        let val = self.peek(n);
        self.consume(n);
        if self.overflowed {
            bail!("CHD bitstream overflow");
        }
        Ok(val)
    }
}

struct HuffmanDecoder {
    max_bits: u8,
    lookup: Vec<(u8, u8)>,
}

impl HuffmanDecoder {
    fn import_tree_rle(bits: &mut BitReader<'_>, num_codes: usize, max_bits: u8) -> Result<Self> {
        let num_bits = if max_bits >= 16 {
            5
        } else if max_bits >= 8 {
            4
        } else {
            3
        };
        let mut lengths = vec![0u8; num_codes];
        let mut cur = 0usize;
        while cur < num_codes {
            let node_bits = bits.read(num_bits)? as u8;
            if node_bits != 1 {
                if let Some(slot) = lengths.get_mut(cur) {
                    *slot = node_bits;
                }
                cur += 1;
            } else {
                let next_bits = bits.read(num_bits)? as u8;
                if next_bits == 1 {
                    if let Some(slot) = lengths.get_mut(cur) {
                        *slot = 1;
                    }
                    cur += 1;
                } else {
                    let rep = bits.read(num_bits)? as usize + 3;
                    let slice = lengths
                        .get_mut(cur..cur + rep)
                        .context("CHD Huffman RLE overflows symbol table")?;
                    slice.fill(next_bits);
                    cur += rep;
                }
            }
        }
        Self::from_lengths(&lengths, max_bits)
    }

    fn from_lengths(lengths: &[u8], max_bits: u8) -> Result<Self> {
        let mut hist = [0u32; 33];
        let mut active = 0usize;
        for &len in lengths {
            if len > max_bits {
                bail!("CHD Huffman code length {len} exceeds {max_bits}");
            }
            if len > 0 {
                hist[len as usize] += 1;
                active += 1;
            }
        }
        let mut start = [0u32; 33];
        let mut cur_start = 0u32;
        for bits_len in (1..=max_bits as usize).rev() {
            let next = cur_start
                .checked_add(hist[bits_len])
                .context("CHD Huffman histogram overflow")?;
            if (next & 1) != 0 && !(active == 1 && next == 1) {
                bail!("invalid CHD Huffman tree");
            }
            start[bits_len] = cur_start;
            cur_start = next >> 1;
        }
        if active > 0 && cur_start != 1 && !(active == 1 && cur_start == 0) {
            bail!("incomplete CHD Huffman tree");
        }

        let table_len = 1usize << usize::from(max_bits);
        let mut lookup = vec![(0u8, 0u8); table_len];
        for (sym, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let code = start[len as usize];
            start[len as usize] += 1;
            let shift = usize::from(max_bits - len);
            let base = (code as usize) << shift;
            let count = 1usize << shift;
            let slice = lookup
                .get_mut(base..base + count)
                .context("CHD Huffman lookup out of bounds")?;
            slice.fill((sym as u8, len));
        }

        Ok(Self { max_bits, lookup })
    }

    fn decode(&self, bits: &mut BitReader<'_>) -> Result<u8> {
        let peek = bits.peek(self.max_bits) as usize;
        let (sym, len) = self
            .lookup
            .get(peek)
            .copied()
            .context("CHD Huffman lookup miss")?;
        if len == 0 {
            bail!("CHD Huffman encountered zero-length symbol");
        }
        bits.consume(len);
        if bits.overflowed {
            bail!("CHD Huffman bitstream overflow");
        }
        Ok(sym)
    }
}

pub(super) fn crc16_ccitt_update(mut crc: u16, bytes: &[u8]) -> u16 {
    for &b in bytes {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

pub(super) fn be_u16(buf: &[u8], at: usize) -> Result<u16> {
    let slice = buf.get(at..at + 2).context("short u16 read")?;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}

pub(super) fn be_u32(buf: &[u8], at: usize) -> Result<u32> {
    let slice = buf.get(at..at + 4).context("short u32 read")?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(super) fn be_u48(buf: &[u8], at: usize) -> Result<u64> {
    let slice = buf.get(at..at + 6).context("short u48 read")?;
    Ok(u64::from_be_bytes([
        0, 0, slice[0], slice[1], slice[2], slice[3], slice[4], slice[5],
    ]))
}

pub(super) fn be_u64(buf: &[u8], at: usize) -> Result<u64> {
    let slice = buf.get(at..at + 8).context("short u64 read")?;
    Ok(u64::from_be_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}
