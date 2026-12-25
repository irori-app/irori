// SPDX-License-Identifier: GPL-3.0-or-later
//! Clean-room MPQ v0/v1 archive reader and v0 file injector.
//!
//! Supports reading stored and zlib-compressed files (single-unit and
//! multi-sector) from Blizzard's classic MPQ archives and appending or
//! replacing uncompressed files in MPQ v0 archives.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

use crate::classic::io_at::{read_exact_at, write_all_at};

const MAGIC: &[u8; 4] = b"MPQ\x1a";
const HEADER: usize = 32;
/// Alignment stride at which an MPQ header may appear.
const STEP: u64 = 512;
const EXISTS: u32 = 0x8000_0000;
const SINGLE: u32 = 0x0100_0000;
const PACKED: u32 = 0x0000_0200;
/// Supported block flags (unencrypted stored or zlib-packed files).
const KNOWN: u32 = EXISTS | SINGLE | PACKED;
const ZLIB: u8 = 2;
/// Hash table slot never occupied.
const FREE: u32 = 0xffff_ffff;
/// Hash table slot previously occupied and deleted.
const DELETED: u32 = 0xffff_fffe;
/// Upper bound on hash/block table entries for classic Diablo II archives.
const MOST: u32 = 1 << 20;
const CHUNK: usize = 1 << 20;

const HASHES: &str = "(hash table)";
const BLOCKS: &str = "(block table)";

type Entry = [u32; 4];

fn broken(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("broken archive: {what}"),
    )
}

/// Standard MPQ cryptographic lookup table (5 x 256 entries).
const fn build_table() -> [u32; 0x500] {
    let mut table = [0; 0x500];
    let mut seed = 0x0010_0001u32;
    let mut at = 0;
    while at < 0x100 {
        let mut kind = 0;
        while kind < 5 {
            seed = (seed * 125 + 3) % 0x2a_aaab;
            let high = (seed & 0xffff) << 16;
            seed = (seed * 125 + 3) % 0x2a_aaab;
            table[kind * 0x100 + at] = high | (seed & 0xffff);
            kind += 1;
        }
        at += 1;
    }
    table
}

static NUMBERS: [u32; 0x500] = build_table();

#[derive(Clone, Copy)]
enum Kind {
    Slot = 0,
    First = 1,
    Second = 2,
    Key = 3,
}

fn hash(name: &str, kind: Kind) -> u32 {
    let (mut one, mut two) = (0x7fed_7fedu32, 0xeeee_eeeeu32);
    for byte in name.bytes().map(|b| b.to_ascii_uppercase()) {
        let number = NUMBERS[kind as usize * 0x100 + usize::from(byte)];
        one = number ^ one.wrapping_add(two);
        two = u32::from(byte)
            .wrapping_add(one)
            .wrapping_add(two)
            .wrapping_add(two << 5)
            .wrapping_add(3);
    }
    one
}

/// Encrypt or decrypt MPQ table words in-place.
fn cipher(words: &mut [u32], mut key: u32, encrypt: bool) {
    let mut seed = 0xeeee_eeeeu32;
    for word in words {
        seed = seed.wrapping_add(NUMBERS[0x400 + (key & 0xff) as usize]);
        let next = *word ^ key.wrapping_add(seed);
        let plain = if encrypt { *word } else { next };
        *word = next;
        key = ((!key << 21).wrapping_add(0x1111_1111)) | (key >> 11);
        seed = plain
            .wrapping_add(seed)
            .wrapping_add(seed << 5)
            .wrapping_add(3);
    }
}

/// An opened MPQ archive.
pub struct Archive {
    file: File,
    start: u64,
    version: u16,
    size: u64,
    sector: usize,
    hashes: Vec<Entry>,
    blocks: Vec<Entry>,
    tables: u64,
}

impl Archive {
    /// Open an MPQ archive read-only.
    pub fn open(path: &Path) -> io::Result<Archive> {
        Archive::read(File::open(path)?)
    }

    /// Open an MPQ v0 archive read-write so files can be added or replaced.
    pub fn open_to_add(path: &Path) -> io::Result<Archive> {
        Archive::read(OpenOptions::new().read(true).write(true).open(path)?)
    }

    fn read(file: File) -> io::Result<Archive> {
        let length = file.metadata()?.len();
        let (start, header) = find_header(&file, length)?;
        let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|b| header[at + b]));
        let (version, shift) = (word(12) as u16, word(12) >> 16);
        if version > 1 || shift > 12 {
            return Err(broken("unknown version"));
        }
        if version == 1 {
            let mut large = [0; 12];
            read_exact_at(&file, &mut large, start + HEADER as u64)?;
            if large != [0; 12] {
                return Err(broken("too large"));
            }
        }
        let hashes = read_table(&file, start, word(16), word(24), HASHES)?;
        let blocks = read_table(&file, start, word(20), word(28), BLOCKS)?;
        if !hashes.len().is_power_of_two() {
            return Err(broken("odd table"));
        }
        Ok(Archive {
            start,
            version,
            size: word(8).into(),
            sector: 512usize << shift,
            hashes,
            blocks,
            tables: word(16).min(word(20)).into(),
            file,
        })
    }

    fn slots(&self, name: &str) -> impl Iterator<Item = usize> + use<> {
        let mask = self.hashes.len().saturating_sub(1);
        let first = hash(name, Kind::Slot) as usize;
        (0..=mask).map(move |step| (first.wrapping_add(step)) & mask)
    }

    fn find(&self, name: &str) -> Option<usize> {
        let wanted = [hash(name, Kind::First), hash(name, Kind::Second)];
        self.slots(name)
            .take_while(|slot| self.hashes[*slot][3] != FREE)
            .find(|slot| self.hashes[*slot][..2] == wanted && self.hashes[*slot][3] != DELETED)
    }

    /// Return the entries listed in `(listfile)`.
    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut list = Vec::new();
        self.copy("(listfile)", &mut list)?;
        let text = String::from_utf8_lossy(&list);
        Ok(text
            .split(['\r', '\n', ';'])
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Extract `name` from the archive into `out`, returning the number of bytes written.
    pub fn copy(&self, name: &str, out: &mut impl Write) -> io::Result<u64> {
        let slot = self.find(name).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, format!("{name} is not in archive"))
        })?;
        let block = self
            .blocks
            .get(self.hashes[slot][3] as usize)
            .ok_or_else(|| broken("no block"))?;
        let [offset, packed, raw_size, flags] = *block;
        if flags & EXISTS == 0 || flags & !KNOWN != 0 {
            return Err(broken("unsupported file flags"));
        }
        let from = self
            .start
            .checked_add(u64::from(offset))
            .ok_or_else(|| broken("offset overflow"))?;
        let size = usize::try_from(raw_size).map_err(|_| broken("file size overflow"))?;
        if flags & PACKED == 0 {
            return self.copy_stored(from, size, out);
        }
        if u64::from(packed) > self.size {
            return Err(broken("packed size exceeds archive"));
        }
        let mut content = vec![0; usize::try_from(packed).map_err(|_| broken("packed overflow"))?];
        read_exact_at(&self.file, &mut content, from)?;
        if flags & SINGLE != 0 {
            unpack(&content, size, out)?;
            return Ok(u64::from(raw_size));
        }
        unpack_sectors(&content, size, self.sector, out)?;
        Ok(u64::from(raw_size))
    }

    fn copy_stored(&self, from: u64, size: usize, out: &mut impl Write) -> io::Result<u64> {
        let mut buffer = vec![0; CHUNK.min(size)];
        for at in (0..size).step_by(CHUNK) {
            let len = CHUNK.min(size - at);
            let part = buffer
                .get_mut(..len)
                .ok_or_else(|| broken("buffer slice"))?;
            let pos = from
                .checked_add(at as u64)
                .ok_or_else(|| broken("offset overflow"))?;
            read_exact_at(&self.file, part, pos)?;
            out.write_all(part)?;
        }
        Ok(size as u64)
    }

    /// Append or replace uncompressed files in an MPQ v0 archive and rewrite tables.
    pub fn add<'a>(
        &mut self,
        files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) -> io::Result<()> {
        if self.version != 0 {
            return Err(broken("cannot add to non-v0 archive"));
        }
        let last = self
            .blocks
            .iter()
            .filter(|block| block[3] & EXISTS != 0)
            .map(|block| u64::from(block[0]).saturating_add(u64::from(block[1])))
            .max()
            .unwrap_or(0);
        let mut end = if last <= self.tables {
            self.tables
        } else {
            self.size
        };
        for (name, content) in files {
            end = self.append_one(end, name, content)?;
        }
        self.flush_tables(end)
    }

    fn append_one(&mut self, end: u64, name: &str, content: &[u8]) -> io::Result<u64> {
        let write_pos = self
            .start
            .checked_add(end)
            .ok_or_else(|| broken("offset overflow"))?;
        write_all_at(&self.file, content, write_pos)?;
        let size = u32::try_from(content.len()).map_err(|_| broken("file too large"))?;
        let offset = u32::try_from(end).map_err(|_| broken("archive too large"))?;
        let block = [offset, size, size, EXISTS];
        let next_end = end
            .checked_add(u64::from(size))
            .ok_or_else(|| broken("archive size overflow"))?;
        if let Some(slot) = self.find(name) {
            let index = self.hashes[slot][3] as usize;
            let target = self
                .blocks
                .get_mut(index)
                .ok_or_else(|| broken("no block"))?;
            *target = block;
            return Ok(next_end);
        }
        let free = self
            .slots(name)
            .find(|slot| self.hashes[*slot][3] >= DELETED)
            .ok_or_else(|| broken("no room for another file"))?;
        let block_index =
            u32::try_from(self.blocks.len()).map_err(|_| broken("too many blocks"))?;
        self.hashes[free] = [
            hash(name, Kind::First),
            hash(name, Kind::Second),
            0,
            block_index,
        ];
        self.blocks.push(block);
        Ok(next_end)
    }

    fn flush_tables(&mut self, mut end: u64) -> io::Result<()> {
        let mut header = [0; HEADER];
        read_exact_at(&self.file, &mut header, self.start)?;
        self.tables = end;
        for (table, name, at) in [(&self.hashes, HASHES, 16usize), (&self.blocks, BLOCKS, 20)] {
            let mut words: Vec<u32> = table.iter().flatten().copied().collect();
            cipher(&mut words, hash(name, Kind::Key), true);
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let pos = self
                .start
                .checked_add(end)
                .ok_or_else(|| broken("table offset overflow"))?;
            write_all_at(&self.file, &bytes, pos)?;
            let table_offset = u32::try_from(end).map_err(|_| broken("table too far"))?;
            let table_len = u32::try_from(table.len()).map_err(|_| broken("table too large"))?;
            header[at..at + 4].copy_from_slice(&table_offset.to_le_bytes());
            header[at + 8..at + 12].copy_from_slice(&table_len.to_le_bytes());
            end = end
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| broken("archive size overflow"))?;
        }
        let final_size = u32::try_from(end).map_err(|_| broken("archive too large"))?;
        header[8..12].copy_from_slice(&final_size.to_le_bytes());
        self.size = end;
        write_all_at(&self.file, &header, self.start)?;
        let total_len = self
            .start
            .checked_add(end)
            .ok_or_else(|| broken("file length overflow"))?;
        self.file.set_len(total_len)?;
        self.file.sync_data()
    }
}

/// Read a single file named `name` from the MPQ archive at `path`.
pub fn file_in_archive(path: &Path, name: &str) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    Archive::open(path)?.copy(name, &mut out)?;
    Ok(out)
}

fn find_header(file: &File, length: u64) -> io::Result<(u64, [u8; HEADER])> {
    let mut header = [0; HEADER];
    let mut start = 0u64;
    loop {
        if start > CHUNK as u64 || start.saturating_add(HEADER as u64) > length {
            return Err(broken("no header"));
        }
        read_exact_at(file, &mut header, start)?;
        if header.starts_with(MAGIC) {
            return Ok((start, header));
        }
        start = start.saturating_add(STEP);
    }
}

fn read_table(
    file: &File,
    start: u64,
    offset: u32,
    count: u32,
    name: &str,
) -> io::Result<Vec<Entry>> {
    if count > MOST {
        return Err(broken("too many files"));
    }
    let byte_len = usize::try_from(count)
        .ok()
        .and_then(|c| c.checked_mul(16))
        .ok_or_else(|| broken("table size overflow"))?;
    let mut bytes = vec![0; byte_len];
    let pos = start
        .checked_add(u64::from(offset))
        .ok_or_else(|| broken("table offset overflow"))?;
    read_exact_at(file, &mut bytes, pos)?;
    let mut words: Vec<u32> = bytes
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
        .collect();
    cipher(&mut words, hash(name, Kind::Key), false);
    Ok(words
        .chunks_exact(4)
        .map(|it| [it[0], it[1], it[2], it[3]])
        .collect())
}

fn unpack_sectors(
    content: &[u8],
    size: usize,
    sector: usize,
    out: &mut impl Write,
) -> io::Result<()> {
    let place = |index: usize| -> io::Result<usize> {
        let start = index
            .checked_mul(4)
            .ok_or_else(|| broken("sector table overflow"))?;
        let end = start
            .checked_add(4)
            .ok_or_else(|| broken("sector table overflow"))?;
        let bytes = content
            .get(start..end)
            .ok_or_else(|| broken("short sector table"))?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize)
    };
    for (index, at) in (0..size).step_by(sector).enumerate() {
        let from = place(index)?;
        let to = place(index + 1)?;
        let part = content
            .get(from..to)
            .ok_or_else(|| broken("short sector data"))?;
        unpack(part, sector.min(size - at), out)?;
    }
    Ok(())
}

/// Unpack a stored or zlib-compressed sector into `out`.
fn unpack(content: &[u8], size: usize, out: &mut impl Write) -> io::Result<()> {
    if content.len() >= size {
        let slice = content.get(..size).ok_or_else(|| broken("stored slice"))?;
        return out.write_all(slice);
    }
    let Some((&ZLIB, packed)) = content.split_first() else {
        return Err(broken("unsupported compression codec"));
    };
    let mut plain = Vec::with_capacity(size.min(CHUNK));
    flate2::read::ZlibDecoder::new(packed)
        .take((size as u64).saturating_add(1))
        .read_to_end(&mut plain)?;
    if plain.len() != size {
        return Err(broken("decompressed size mismatch"));
    }
    out.write_all(&plain)
}

/// Build a synthetic MPQ v0 archive for offline tests.
#[cfg(any(test, feature = "fixtures"))]
pub fn create_test_archive(path: &Path, files: &[(&str, &[u8])]) -> io::Result<()> {
    let table_slots = files.len().saturating_add(2).next_power_of_two().max(8);
    let mut header = Vec::with_capacity(HEADER);
    header.extend_from_slice(MAGIC);
    for word in [32u32, 32, 3 << 16, 32, 32, 0, 0] {
        header.extend_from_slice(&word.to_le_bytes());
    }
    std::fs::write(path, header)?;
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    let mut archive = Archive {
        file,
        start: 0,
        version: 0,
        size: 32,
        sector: 4096,
        hashes: vec![[FREE; 4]; table_slots],
        blocks: Vec::new(),
        tables: 32,
    };
    let names: String = files
        .iter()
        .map(|(name, _)| format!("{name}\r\n"))
        .collect();
    archive.add(
        files
            .iter()
            .copied()
            .chain([("(listfile)", names.as_bytes())]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(archive: &Archive, name: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        archive.copy(name, &mut out).ok().map(|_| out)
    }

    #[test]
    fn matches_standard_mpq_hashes() {
        assert_eq!(hash(HASHES, Kind::Key), 0xc3af_3770);
        assert_eq!(hash(BLOCKS, Kind::Key), 0xec83_b3a3);
        assert_eq!(hash("arr\\units.dat", Kind::Slot), 0xf4e6_c69d);
    }

    #[test]
    fn adds_and_replaces_files_case_insensitively() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.mpq");
        create_test_archive(&path, &[("Common\\a.mpq", b"first"), ("b", b"")]).expect("make");

        let mut archive = Archive::open_to_add(&path).expect("open_to_add");
        assert_eq!(archive.names().expect("names"), ["Common\\a.mpq", "b"]);
        archive
            .add([
                ("c", &b"third"[..]),
                ("COMMON\\A.MPQ", b"longer than before"),
            ])
            .expect("add");

        for archive in [archive, Archive::open(&path).expect("reopen")] {
            assert_eq!(
                get(&archive, "common\\a.mpq").expect("a"),
                b"longer than before"
            );
            assert_eq!(get(&archive, "b").expect("b"), b"");
            assert_eq!(get(&archive, "c").expect("c"), b"third");
            assert_eq!(get(&archive, "d"), None);
        }

        let mut full = Archive::open_to_add(&path).expect("open full");
        let more: Vec<String> = (0..5).map(|n| format!("more {n}")).collect();
        assert!(
            full.add(more.iter().map(|name| (name.as_str(), &b"x"[..])))
                .is_err()
        );
    }

    #[test]
    fn unpacks_single_unit_and_multi_sector_zlib_files() {
        let content = b"again and again and again and again and again".repeat(200);
        let pack = |part: &[u8]| {
            let mut packer =
                flate2::write::ZlibEncoder::new(vec![ZLIB], flate2::Compression::best());
            packer.write_all(part).expect("pack write");
            packer.finish().expect("pack finish")
        };
        let sectors: Vec<Vec<u8>> = content.chunks(4096).map(pack).collect();
        let mut at = 4 * (sectors.len() as u32 + 1);
        let mut parted = at.to_le_bytes().to_vec();
        for sector in &sectors {
            at += sector.len() as u32;
            parted.extend(at.to_le_bytes());
        }
        parted.extend(sectors.concat());

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.mpq");
        create_test_archive(&path, &[("single", &pack(&content)), ("parted", &parted)])
            .expect("make");

        let mut archive = Archive::open(&path).expect("open");
        for (block, flags) in [(0, PACKED | SINGLE), (1, PACKED)] {
            archive.blocks[block][2] = content.len() as u32;
            archive.blocks[block][3] |= flags;
        }
        assert_eq!(get(&archive, "single").expect("single"), content);
        assert_eq!(get(&archive, "parted").expect("parted"), content);

        archive.blocks[0][2] += 1;
        assert_eq!(get(&archive, "single"), None);
        archive.blocks[1][3] |= 0x0001_0000;
        assert_eq!(get(&archive, "parted"), None, "encrypted flag rejected");
    }

    #[test]
    fn rejects_truncated_archives() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.mpq");
        create_test_archive(&path, &[("a", b"content")]).expect("make");
        let whole = std::fs::read(&path).expect("read");
        for end in 0..whole.len() {
            std::fs::write(&path, &whole[..end]).expect("write truncated");
            assert!(Archive::open(&path).is_err());
        }
    }

    #[test]
    fn rejects_huge_declared_raw_size_without_oom() {
        let mut packer = flate2::write::ZlibEncoder::new(vec![ZLIB], flate2::Compression::fast());
        packer.write_all(b"tiny").expect("write");
        let packed = packer.finish().expect("finish");

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("huge.mpq");
        create_test_archive(&path, &[("bomb", &packed)]).expect("make");
        let mut archive = Archive::open(&path).expect("open");
        archive.blocks[0][2] = u32::MAX;
        archive.blocks[0][3] |= PACKED | SINGLE;
        assert!(get(&archive, "bomb").is_none());
    }
}
