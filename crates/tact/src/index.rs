// SPDX-License-Identifier: GPL-3.0-or-later
//! CDN archive index (`.index`) parser with binary-search offset lookup.

use std::cmp::Ordering;
use std::fmt;

use crate::key::Key;
use crate::{Error, Result};

const WHAT: &str = "archive index";
const PAGE: usize = 4096;
const FOOTER: usize = 28;
const KEY_LEN: usize = 16;
const HASH_LEN: usize = 8;
const SIZE_LEN: usize = 4;
const GROUP_OFFSET: usize = 6;

/// Location of an encoded BLTE object inside a CDN archive (or loose file).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexEntry {
    /// Encoding key.
    pub key: Key,
    /// Encoded size in bytes.
    pub size: u32,
    /// Byte offset inside the archive (`0` for a loose file index).
    pub offset: u64,
    /// Archive ordinal from the CDN config (present only in archive groups).
    pub archive: Option<u16>,
}

/// Validated CDN archive index supporting O(log N) binary-search lookup.
#[derive(Clone, PartialEq, Eq)]
pub struct ArchiveIndex {
    bytes: Vec<u8>,
    count: usize,
    offset_width: usize,
}

impl ArchiveIndex {
    /// Validates every footer, table, and page checksum in `bytes` against `name`.
    pub fn parse(bytes: Vec<u8>, name: &Key) -> Result<Self> {
        let bad = |detail: &str| Error::format(WHAT, detail);
        let start = bytes
            .len()
            .checked_sub(FOOTER)
            .ok_or_else(|| bad("too short"))?;
        let (body, footer) = bytes
            .split_at_checked(start)
            .ok_or_else(|| bad("too short"))?;
        name.verify(format!("footer of index {name}"), footer)?;

        let footer_fields = footer
            .get(8..20)
            .ok_or_else(|| bad("truncated footer fields"))?;
        let footer_sig = footer
            .get(20..)
            .ok_or_else(|| bad("truncated footer signature"))?;
        if footer_sig != footer_hash(footer_fields) {
            return Err(bad("wrong footer hash"));
        }

        let version = footer.get(8).copied().unwrap_or_default();
        let page_kib = footer.get(11).copied().unwrap_or_default();
        let offset_width = usize::from(footer.get(12).copied().unwrap_or_default());
        let size_width = footer.get(13).copied().unwrap_or_default();
        let key_width = footer.get(14).copied().unwrap_or_default();
        let hash_width = footer.get(15).copied().unwrap_or_default();
        if version != 1
            || (page_kib, size_width, key_width, hash_width)
                != (4, SIZE_LEN as u8, KEY_LEN as u8, HASH_LEN as u8)
            || !matches!(offset_width, 0 | 4 | 5 | GROUP_OFFSET)
        {
            let header_hex = hex::encode(footer.get(8..16).unwrap_or_default());
            return Err(Error::unsupported(WHAT, format!("footer {header_hex}")));
        }

        let count_bytes: [u8; 4] = footer
            .get(16..20)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| bad("truncated record count"))?;
        let count = u32::from_le_bytes(count_bytes) as usize;
        let pages = count.div_ceil(records_in_page(offset_width));
        if (pages as u64).saturating_mul((PAGE + KEY_LEN + HASH_LEN) as u64) != body.len() as u64 {
            return Err(bad("its size does not fit the number of records"));
        }
        let (data, tables) = body
            .split_at_checked(pages * PAGE)
            .ok_or_else(|| bad("truncated index body"))?;
        if footer.get(..HASH_LEN) != Some(&short_hash(tables)[..]) {
            return Err(bad("wrong hash of the tables"));
        }
        let hashes = tables
            .get(pages * KEY_LEN..)
            .ok_or_else(|| bad("truncated page hash table"))?;
        if !data
            .chunks(PAGE)
            .zip(hashes.chunks(HASH_LEN))
            .all(|(page, hash)| short_hash(page) == hash)
        {
            return Err(bad("wrong hash of a page"));
        }

        Ok(Self {
            bytes,
            count,
            offset_width,
        })
    }

    /// Combines individual archive indexes into an archive-group index.
    pub fn group(archives: &[Self]) -> Result<Self> {
        if archives.len() > usize::from(u16::MAX) + 1 {
            return Err(Error::unsupported(
                WHAT,
                "more archives than a group can have",
            ));
        }
        let total = archives.iter().map(|index| index.count).sum();
        let mut records = Vec::with_capacity(total);
        for (number, index) in archives.iter().enumerate() {
            for entry in index.entries() {
                let offset = u32::try_from(entry.offset)
                    .map_err(|_| Error::unsupported(WHAT, "an archive of more than 4 GiB"))?;
                records.push((entry.key, number as u16, entry.size, offset));
            }
        }
        records.sort_unstable();
        records.dedup_by_key(|record| record.0);
        let mapped = records.into_iter().map(|(key, archive, size, offset)| {
            let mut place = [0u8; GROUP_OFFSET];
            let arch_bytes = archive.to_be_bytes();
            let off_bytes = offset.to_be_bytes();
            place[0] = arch_bytes[0];
            place[1] = arch_bytes[1];
            place[2] = off_bytes[0];
            place[3] = off_bytes[1];
            place[4] = off_bytes[2];
            place[5] = off_bytes[3];
            (key, size, place)
        });
        Ok(build_index(mapped))
    }

    /// Returns the index name (MD5 of its 28-byte footer).
    pub fn name(&self) -> Key {
        let start = self.bytes.len().saturating_sub(FOOTER);
        Key::md5(self.bytes.get(start..).unwrap_or_default())
    }

    /// Raw validated `.index` bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Iterates over all entries in ascending key order.
    pub fn entries(&self) -> impl Iterator<Item = IndexEntry> + '_ {
        (0..self.count).filter_map(|number| self.entry(number))
    }

    /// Binary-searches for `key`.
    pub fn find(&self, key: &Key) -> Option<IndexEntry> {
        let (mut low, mut high) = (0, self.count);
        while low < high {
            let middle = low + (high - low) / 2;
            let entry = self.entry(middle)?;
            match entry.key.cmp(key) {
                Ordering::Equal => return Some(entry),
                Ordering::Less => low = middle + 1,
                Ordering::Greater => high = middle,
            }
        }
        None
    }

    fn entry(&self, number: usize) -> Option<IndexEntry> {
        let in_page = records_in_page(self.offset_width);
        let record_len = KEY_LEN + SIZE_LEN + self.offset_width;
        let start = (number / in_page) * PAGE + (number % in_page) * record_len;
        let record = self.bytes.get(start..start + record_len)?;
        let (key_bytes, rest) = record.split_at_checked(KEY_LEN)?;
        let (size_bytes, place) = rest.split_at_checked(SIZE_LEN)?;
        let key_arr: [u8; 16] = key_bytes.try_into().ok()?;
        let (archive, offset_bytes) = if self.offset_width == GROUP_OFFSET {
            let (arch, off) = place.split_at_checked(2)?;
            (Some(be_u64(arch) as u16), off)
        } else {
            (None, place)
        };
        Some(IndexEntry {
            key: Key(key_arr),
            size: be_u64(size_bytes) as u32,
            offset: be_u64(offset_bytes),
            archive,
        })
    }
}

impl fmt::Debug for ArchiveIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ArchiveIndex({}, {} objects)", self.name(), self.count)
    }
}

fn be_u64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0u64, |acc, &b| (acc << 8) | u64::from(b))
}

fn records_in_page(offset_width: usize) -> usize {
    PAGE / (KEY_LEN + SIZE_LEN + offset_width)
}

fn short_hash(bytes: &[u8]) -> [u8; HASH_LEN] {
    let md5 = Key::md5(bytes).0;
    [
        md5[0], md5[1], md5[2], md5[3], md5[4], md5[5], md5[6], md5[7],
    ]
}

fn footer_hash(fields: &[u8]) -> [u8; HASH_LEN] {
    let mut hashed = fields.to_vec();
    hashed.resize(fields.len() + HASH_LEN, 0);
    short_hash(&hashed)
}

pub(crate) fn build_index<const W: usize>(
    records: impl ExactSizeIterator<Item = (Key, u32, [u8; W])>,
) -> ArchiveIndex {
    let count = records.len();
    let in_page = records_in_page(W);
    let pages = count.div_ceil(in_page);
    let mut bytes = Vec::with_capacity(pages * (PAGE + KEY_LEN + HASH_LEN) + FOOTER);
    let (mut keys, mut hashes) = (Vec::new(), Vec::new());

    for (number, (key, size, offset)) in records.enumerate() {
        bytes.extend_from_slice(&key.0);
        bytes.extend_from_slice(&size.to_be_bytes());
        bytes.extend_from_slice(&offset);
        if (number + 1) % in_page == 0 || number + 1 == count {
            let page = (number / in_page) * PAGE;
            bytes.resize(page + PAGE, 0);
            keys.extend_from_slice(&key.0);
            let page_slice = bytes.get(page..).unwrap_or_default();
            hashes.extend_from_slice(&short_hash(page_slice));
        }
    }
    keys.extend(hashes);
    bytes.extend_from_slice(&keys);

    let mut fields = vec![
        1,
        0,
        0,
        4,
        W as u8,
        SIZE_LEN as u8,
        KEY_LEN as u8,
        HASH_LEN as u8,
    ];
    fields.extend_from_slice(&(count as u32).to_le_bytes());
    bytes.extend_from_slice(&short_hash(&keys));
    bytes.extend_from_slice(&fields);
    bytes.extend_from_slice(&footer_hash(&fields));

    ArchiveIndex {
        bytes,
        count,
        offset_width: W,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{archive_index, loose_index};

    fn key(number: u32) -> Key {
        Key::md5(&number.to_be_bytes())
    }

    fn objects() -> Vec<(Key, u32, u32)> {
        (0..400).map(|n| (key(n), n + 1, n * 1000)).collect()
    }

    #[test]
    fn parses_searches_and_groups_indexes() {
        let built = archive_index(&objects());
        let index = ArchiveIndex::parse(built.bytes().to_vec(), &built.name()).unwrap();
        assert_eq!(index.len(), 400);
        let found = index.find(&key(399)).unwrap();
        assert_eq!(
            (found.size, found.offset, found.archive),
            (400, 399_000, None)
        );
        assert!(index.find(&key(400)).is_none());

        let loose = loose_index(&[(key(1), 10), (key(2), 20)]);
        let parsed_loose = ArchiveIndex::parse(loose.bytes().to_vec(), &loose.name()).unwrap();
        assert_eq!(
            parsed_loose.find(&key(2)).map(|e| (e.size, e.offset)),
            Some((20, 0))
        );

        let first = archive_index(&[(key(1), 10, 0), (key(2), 20, 10)]);
        let second = archive_index(&[(key(3), 30, 5), (key(1), 10, 70)]);
        let grouped = ArchiveIndex::group(&[first, second]).unwrap();
        let parsed_group = ArchiveIndex::parse(grouped.bytes().to_vec(), &grouped.name()).unwrap();
        assert_eq!(parsed_group.find(&key(1)).unwrap().archive, Some(0));
        assert_eq!(parsed_group.find(&key(3)).unwrap().archive, Some(1));
    }

    #[test]
    fn rejects_bitflips_anywhere_in_index() {
        let built = archive_index(&objects());
        for pos in (0..built.bytes().len())
            .step_by(97)
            .chain([built.bytes().len() - 1])
        {
            let mut corrupted = built.bytes().to_vec();
            corrupted[pos] ^= 1;
            assert!(
                ArchiveIndex::parse(corrupted, &built.name()).is_err(),
                "corrupted byte {pos} was accepted"
            );
        }
    }
}
