// SPDX-License-Identifier: GPL-3.0-or-later
//! Low-level CASC `Data/data` archive header, `.idx` index format, and free-space allocator.

use std::collections::{BTreeMap, BTreeSet};

use crate::blte;
use crate::jenkins;
use crate::{Error, Key, Result};

/// The 9-byte truncated encoding key stored in CASC `.idx` files.
pub type ShortKey = [u8; SHORT];

pub(crate) const SHORT: usize = 9;
pub(crate) const BUCKETS: usize = 16;
/// Short key (9) + big-endian position (5) + little-endian size (4).
pub(crate) const ENTRY: usize = 18;
/// Object header preceding every BLTE payload in `data.NNN`.
pub(crate) const HEADER: usize = 30;
/// Every data file begins with one 30-byte prefix header per bucket.
pub(crate) const PREFIX: u32 = (BUCKETS * HEADER) as u32;
/// Maximum size of one `data.NNN` archive (1 GiB, 30-bit offset).
pub(crate) const ARCHIVE_SIZE: u32 = 1 << 30;
/// Maximum number of `data.NNN` archives (`data.000`..=`data.1022`).
pub(crate) const ARCHIVES: u16 = 1023;

pub(crate) const INDEX_VERSION: u16 = 7;
pub(crate) const INDEX_HEADER: usize = 16;
pub(crate) const INDEX_ENTRIES: usize = 40;
pub(crate) const INDEX_ROOM: usize = 0x7800;
pub(crate) const INDEX_PAGE: usize = 0x1000;
pub(crate) const INDEX_STEP: usize = 0x10000;

pub(crate) const HEADER_SEED: u32 = 0x3D6B_E971;
const POSITION_MASKS: [u32; 16] = [
    0x0493_96B8,
    0x72A8_2A9B,
    0xEE62_6CCA,
    0x9917_754F,
    0x15DE_40B1,
    0xF5A8_A9B6,
    0x421E_AC7E,
    0xA9D5_5C9A,
    0x317F_D40C,
    0x04FA_F80D,
    0x3D6B_E971,
    0x5293_3CFD,
    0x27F6_4B7D,
    0xC6F5_C11B,
    0xD575_7E3A,
    0x6C38_8745,
];

pub(crate) type Entry = [u8; ENTRY];

/// A contiguous byte range inside a `data.NNN` archive file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Extent {
    pub archive: u16,
    pub offset: u32,
    pub size: u32,
}

impl Extent {
    pub fn end(self) -> u64 {
        u64::from(self.offset) + u64::from(self.size)
    }
}

/// Returns the 9-byte CASC short key for `key`.
pub fn short_key(key: &Key) -> ShortKey {
    let mut out = [0u8; SHORT];
    if let Some(src) = key.0.get(..SHORT) {
        out.copy_from_slice(src);
    }
    out
}

pub(crate) fn bucket_of(key: &ShortKey) -> usize {
    let folded = key.iter().fold(0u8, |all, &byte| all ^ byte);
    usize::from((folded & 0xF) ^ (folded >> 4))
}

pub(crate) fn is_prefix(at: Extent) -> bool {
    at.offset < PREFIX
}

pub(crate) fn encode_entry(key: &ShortKey, at: Extent) -> Entry {
    let position = (u64::from(at.archive) << 30) | u64::from(at.offset);
    let pos_bytes = position.to_be_bytes();
    let size_bytes = at.size.to_le_bytes();
    let mut out = [0u8; ENTRY];
    out[0..SHORT].copy_from_slice(key);
    out[SHORT..14].copy_from_slice(&pos_bytes[3..8]);
    out[14..18].copy_from_slice(&size_bytes);
    out
}

pub(crate) fn key_of(entry: &Entry) -> ShortKey {
    let mut key = [0u8; SHORT];
    key.copy_from_slice(&entry[0..SHORT]);
    key
}

pub(crate) fn extent_of(entry: &Entry) -> Extent {
    let mut position = [0u8; 8];
    position[3..8].copy_from_slice(&entry[SHORT..14]);
    let pos = u64::from_be_bytes(position);
    Extent {
        archive: (pos >> 30) as u16,
        offset: (pos & u64::from(ARCHIVE_SIZE - 1)) as u32,
        size: u32::from_le_bytes([entry[14], entry[15], entry[16], entry[17]]),
    }
}

pub(crate) fn prefix_key(id: &[u8; 13], archive: u16, bucket: usize) -> Key {
    let mut key = [0u8; 16];
    let number = archive.to_le_bytes();
    key[1] = number[0];
    key[2] = number[1];
    key[3..16].copy_from_slice(id);
    for low in 0..16u8 {
        key[0] = low;
        if (bucket_of(&short_key(&Key(key))) + 1) % BUCKETS == bucket {
            break;
        }
    }
    Key(key)
}

pub(crate) fn object_header(key: &Key, at: Extent, flags: u16) -> [u8; HEADER] {
    let mut header = [0u8; HEADER];
    for (to, from) in header.iter_mut().zip(key.0.iter().rev()) {
        *to = *from;
    }
    header[16..20].copy_from_slice(&at.size.to_le_bytes());
    header[20..22].copy_from_slice(&flags.to_le_bytes());
    let first = jenkins::hash(&header[0..22], HEADER_SEED);
    header[22..26].copy_from_slice(&first.to_le_bytes());
    let second = position_checksum(&header, at);
    header[26..30].copy_from_slice(&second);
    header
}

fn position_checksum(header: &[u8; HEADER], at: Extent) -> [u8; 4] {
    let position = (u32::from(at.archive) << 30) | at.offset;
    let end = position.wrapping_add(HEADER as u32);
    let mask = (POSITION_MASKS[(end & 0xF) as usize] ^ end).to_le_bytes();
    let start = (position & 3) as usize;
    let mut folded = [0u8; 4];
    for (index, &byte) in header[0..26].iter().enumerate() {
        folded[(start + index) & 3] ^= byte;
    }
    std::array::from_fn(|index| {
        let slot = (start + 26 + index) & 3;
        folded[slot] ^ mask[slot]
    })
}

pub(crate) fn check_header(header: &[u8; HEADER], key: &ShortKey, at: Extent) -> Option<Key> {
    let mut full = [0u8; 16];
    for (to, from) in full.iter_mut().zip(header[0..16].iter().rev()) {
        *to = *from;
    }
    let first = jenkins::hash(&header[0..22], HEADER_SEED).to_le_bytes();
    let intact = full[0..SHORT] == key[..]
        && header[16..20] == at.size.to_le_bytes()
        && header[22..26] == first
        && header[26..30] == position_checksum(header, at);
    intact.then_some(Key(full))
}

pub(crate) fn check_object(blte_bytes: &[u8], key: &ShortKey) -> Result<()> {
    let actual = blte::encoding_key(blte_bytes)?;
    if short_key(&actual) != *key {
        return Err(Error::Integrity {
            what: "object in the local storage".to_owned(),
            expected: hex::encode(key),
            actual: actual.to_hex(),
        });
    }
    let header = blte::parse_header(blte_bytes)?;
    let mut rest = blte_bytes
        .get(header.header_size as usize..)
        .ok_or_else(|| Error::format("BLTE", "header exceeds stored object"))?;
    for (index, chunk) in header.chunks.iter().flatten().enumerate() {
        let (bytes, next) = rest
            .split_at_checked(chunk.encoded_size as usize)
            .ok_or_else(|| Error::format("BLTE", format!("truncated chunk {index}")))?;
        chunk
            .checksum
            .verify(format!("BLTE chunk {index}"), bytes)?;
        rest = next;
    }
    Ok(())
}

pub(crate) fn index_size(end: usize) -> usize {
    (end.next_multiple_of(INDEX_PAGE) + INDEX_ROOM).next_multiple_of(INDEX_STEP)
}

pub(crate) fn index_bytes(bucket: usize, entries: &[Entry]) -> Vec<u8> {
    let end = INDEX_ENTRIES + entries.len() * ENTRY;
    let mut out = vec![0u8; index_size(end)];
    out[0..4].copy_from_slice(&(INDEX_HEADER as u32).to_le_bytes());
    out[8..10].copy_from_slice(&INDEX_VERSION.to_le_bytes());
    out[10] = bucket as u8;
    out[12..16].copy_from_slice(&[4, 5, SHORT as u8, 30]);
    let capacity = u64::from(ARCHIVES) * u64::from(ARCHIVE_SIZE);
    out[16..24].copy_from_slice(&capacity.to_le_bytes());
    let guard = jenkins::hash(&out[8..8 + INDEX_HEADER], 0);
    out[4..8].copy_from_slice(&guard.to_le_bytes());

    out[32..36].copy_from_slice(&((entries.len() * ENTRY) as u32).to_le_bytes());
    out[36..40].copy_from_slice(&entries_hash(entries).to_le_bytes());
    if let Some(dst_block) = out.get_mut(INDEX_ENTRIES..end) {
        for (to, from) in dst_block.chunks_exact_mut(ENTRY).zip(entries) {
            to.copy_from_slice(from);
        }
    }
    out
}

fn entries_hash(entries: &[Entry]) -> u32 {
    entries
        .iter()
        .fold((0u32, 0u32), |(a, b), entry| jenkins::hash2(entry, a, b))
        .0
}

fn read_le_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

pub(crate) fn parse_index(
    bytes: &[u8],
    bucket: usize,
) -> std::result::Result<Vec<Entry>, &'static str> {
    if bytes.len() < INDEX_ENTRIES {
        return Err("it is too short");
    }
    let header = bytes
        .get(8..8 + INDEX_HEADER)
        .ok_or("its header is damaged")?;
    if read_le_u32(bytes, 0) != Some(INDEX_HEADER as u32)
        || read_le_u32(bytes, 4) != Some(jenkins::hash(header, 0))
    {
        return Err("its header is damaged");
    }
    let version = u16::from_le_bytes([header[0], header[1]]);
    if version != INDEX_VERSION || header.get(4..8) != Some(&[4, 5, SHORT as u8, 30][..]) {
        return Err("it has another format");
    }
    if usize::from(header[2]) != bucket {
        return Err("it belongs to another bucket");
    }
    let size = read_le_u32(bytes, 32).ok_or("it is cut off")? as usize;
    let block = bytes
        .get(INDEX_ENTRIES..)
        .and_then(|rest| rest.get(..size))
        .ok_or("it is cut off")?;
    let (entries, rest) = block.as_chunks::<ENTRY>();
    if !rest.is_empty() || read_le_u32(bytes, 36) != Some(entries_hash(entries)) {
        return Err("its entries are damaged");
    }
    if !entries.is_sorted_by(|a, b| a[0..SHORT] <= b[0..SHORT]) {
        return Err("its entries are not in order");
    }
    Ok(entries
        .chunk_by(|a, b| a[0..SHORT] == b[0..SHORT])
        .filter(|same| same.len() == 1)
        .flatten()
        .copied()
        .collect())
}

pub(crate) fn archive_name(name: &str) -> Option<u16> {
    let archive: u16 = name.strip_prefix("data.")?.parse().ok()?;
    (archive < ARCHIVES && name == format!("data.{archive:03}")).then_some(archive)
}

pub(crate) fn index_name(name: &str) -> Option<(usize, u32)> {
    let digits = name.strip_suffix(".idx")?;
    if digits.len() != 10 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bucket = usize::from_str_radix(digits.get(..2)?, 16).ok()?;
    let version = u32::from_str_radix(digits.get(2..)?, 16).ok()?;
    (bucket < BUCKETS).then_some((bucket, version))
}

/// Free-extent allocator over `data.NNN` archives.
#[derive(Default)]
pub(crate) struct Space {
    pub(crate) by_place: BTreeMap<(u16, u32), u32>,
    by_size: BTreeSet<(u32, u16, u32)>,
}

impl Space {
    pub fn add(&mut self, mut free: Extent) {
        if free.size == 0 {
            return;
        }
        let place = (free.archive, free.offset);
        if let Some((&(archive, offset), &size)) = self.by_place.range(..place).next_back()
            && archive == free.archive
            && offset + size == free.offset
        {
            self.remove(Extent {
                archive,
                offset,
                size,
            });
            free = Extent {
                archive,
                offset,
                size: size + free.size,
            };
        }
        let after = (free.archive, free.offset + free.size);
        if let Some(&size) = self.by_place.get(&after) {
            self.remove(Extent {
                archive: after.0,
                offset: after.1,
                size,
            });
            free.size += size;
        }
        self.by_place.insert((free.archive, free.offset), free.size);
        self.by_size.insert((free.size, free.archive, free.offset));
    }

    fn remove(&mut self, free: Extent) {
        self.by_place.remove(&(free.archive, free.offset));
        self.by_size.remove(&(free.size, free.archive, free.offset));
    }

    pub fn take(&mut self, size: u32) -> Option<Extent> {
        let &(found, archive, offset) = self.by_size.range((size, 0, 0)..).next()?;
        self.remove(Extent {
            archive,
            offset,
            size: found,
        });
        self.add(Extent {
            archive,
            offset: offset + size,
            size: found - size,
        });
        Some(Extent {
            archive,
            offset,
            size,
        })
    }

    pub fn take_at(&mut self, at: Extent) -> bool {
        let Some((&(archive, offset), &size)) =
            self.by_place.range(..=(at.archive, at.offset)).next_back()
        else {
            return false;
        };
        let free = Extent {
            archive,
            offset,
            size,
        };
        if at.size == 0 || archive != at.archive || at.end() > free.end() {
            return false;
        }
        self.remove(free);
        let after = at.offset + at.size;
        self.add(Extent {
            archive,
            offset,
            size: at.offset - offset,
        });
        self.add(Extent {
            archive,
            offset: after,
            size: offset + size - after,
        });
        true
    }

    pub fn forget(&mut self, archive: u16) {
        let place = (archive, 0)..(archive + 1, 0);
        let pieces: Vec<_> = self
            .by_place
            .range(place)
            .map(|(&at, &size)| (at, size))
            .collect();
        for ((arch, offset), size) in pieces {
            self.remove(Extent {
                archive: arch,
                offset,
                size,
            });
        }
    }
}
