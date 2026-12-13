//! Pure-Rust rcheevos-compatible GameCube disc hasher (`Method::GameCube`,
//! console `id = 16`) for plain `.iso`/`.gcm` images and Dolphin `.rvz`/`.wia`
//! containers (`zstd` and uncompressed chunks, including RVZ LFG-packed runs).
//!
//! Follows rcheevos' content-based GameCube digest:
//! 1. Verify GameCube magic `0xC2339F3D` at `0x1C`.
//! 2. Hash `0x0000..0x2460` (`boot.bin` + `bi2.bin` + 32-byte apploader header)
//!    plus the apploader code and trailer (`apploader_size + trailer_size`).
//! 3. Read the `main.dol` header (`0x100` bytes at `be32(0x0420)`), hash it,
//!    then hash each non-empty text (7) and data (11) DOL segment in order.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use flate2::read::ZlibDecoder;
use md5::{Digest as _, Md5};

const GC_MAGIC: [u8; 4] = [0xC2, 0x33, 0x9F, 0x3D];
const BOOT_AND_APPLOADER_HDR_LEN: usize = 0x2460;
const DOL_HEADER_LEN: usize = 0x100;
const MAX_APPLOADER_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DOL_BYTES: u64 = 64 * 1024 * 1024;

const WIA_MAGIC: &[u8; 4] = b"WIA\x01";
const RVZ_MAGIC: &[u8; 4] = b"RVZ\x01";
const WIA_FILE_HEAD_LEN: usize = 72;
const WIA_DISC_MIN_LEN: usize = 0xD4;
const MAX_CHUNK_SIZE: u32 = 4 * 1024 * 1024;
const MAX_COMPRESSED_TABLE_BYTES: u32 = 32 * 1024 * 1024;
const MAX_RAW_DATA_ENTRIES: u32 = 4096;
const MAX_GROUPS: u32 = 2_000_000;
const MAX_CACHED_CHUNKS: usize = 4;

trait DiscReader {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()>;
}

struct PlainDisc {
    file: File,
    len: u64,
}

impl PlainDisc {
    fn open(path: &Path) -> Result<Self> {
        let file =
            File::open(path).with_context(|| format!("could not open {}", path.display()))?;
        let len = file
            .metadata()
            .with_context(|| format!("could not inspect {}", path.display()))?
            .len();
        Ok(Self { file, len })
    }
}

impl DiscReader for PlainDisc {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        if offset.saturating_add(buf.len() as u64) > self.len {
            bail!("GameCube disc read out of bounds at 0x{offset:x}");
        }
        self.file.seek(SeekFrom::Start(offset))?;
        self.file
            .read_exact(buf)
            .with_context(|| format!("reading GameCube disc at 0x{offset:x}"))
    }
}

#[derive(Debug, Clone, Copy)]
struct RawDataEntry {
    disc_offset: u64,
    disc_size: u64,
    group_index: u32,
    n_groups: u32,
}

#[derive(Debug, Clone, Copy)]
struct GroupEntry {
    data_offset: u64,
    stored_size: u32,
    is_compressed: bool,
    rvz_packed_size: u32,
}

struct RvzDisc {
    file: File,
    file_len: u64,
    iso_size: u64,
    compression: u32,
    chunk_size: u32,
    raw_data: Vec<RawDataEntry>,
    groups: Vec<GroupEntry>,
    cache: HashMap<u32, Vec<u8>>,
}

impl RvzDisc {
    fn open(path: &Path) -> Result<Self> {
        let mut file =
            File::open(path).with_context(|| format!("could not open {}", path.display()))?;
        let file_len = file
            .metadata()
            .with_context(|| format!("could not inspect {}", path.display()))?
            .len();
        if file_len < (WIA_FILE_HEAD_LEN + WIA_DISC_MIN_LEN) as u64 {
            bail!("RVZ/WIA file is too short");
        }
        let mut head = [0u8; WIA_FILE_HEAD_LEN];
        file.read_exact(&mut head)?;
        let is_rvz = match head.get(..4) {
            Some(m) if m == RVZ_MAGIC => true,
            Some(m) if m == WIA_MAGIC => false,
            _ => bail!("not an RVZ or WIA image"),
        };
        let disc_struct_size = be32(&head, 0x0C)? as usize;
        if !(WIA_DISC_MIN_LEN..=4096).contains(&disc_struct_size) {
            bail!("invalid RVZ/WIA disc header size {disc_struct_size}");
        }
        let iso_size = be64(&head, 0x24)?;

        let mut disc = vec![0u8; disc_struct_size];
        file.read_exact(&mut disc)?;
        let disc_type = be32(&disc, 0x00)?;
        if disc_type != 1 {
            bail!("RVZ/WIA image is not a GameCube disc (type {disc_type})");
        }
        let compression = be32(&disc, 0x04)?;
        if !matches!(compression, 0 | 5) {
            bail!("unsupported RVZ/WIA compression method {compression}");
        }
        let chunk_size = be32(&disc, 0x0C)?;
        if chunk_size == 0 || chunk_size > MAX_CHUNK_SIZE {
            bail!("invalid RVZ/WIA chunk size {chunk_size}");
        }

        let n_raw_data = be32(&disc, 0xB4)?;
        let raw_data_off = be64(&disc, 0xB8)?;
        let raw_data_size = be32(&disc, 0xC0)?;
        let n_groups = be32(&disc, 0xC4)?;
        let group_off = be64(&disc, 0xC8)?;
        let group_size = be32(&disc, 0xD0)?;

        if n_raw_data == 0 || n_raw_data > MAX_RAW_DATA_ENTRIES {
            bail!("RVZ/WIA raw_data entry count {n_raw_data} out of bounds");
        }
        if n_groups == 0 || n_groups > MAX_GROUPS {
            bail!("RVZ/WIA group count {n_groups} out of bounds");
        }

        let raw_table_bytes = read_zlib_table(
            &mut file,
            file_len,
            raw_data_off,
            raw_data_size,
            (n_raw_data as usize) * 24,
        )
        .context("reading RVZ/WIA raw_data table")?;
        let mut raw_data = Vec::with_capacity(n_raw_data as usize);
        for i in 0..n_raw_data as usize {
            let at = i * 24;
            raw_data.push(RawDataEntry {
                disc_offset: be64(&raw_table_bytes, at)?,
                disc_size: be64(&raw_table_bytes, at + 8)?,
                group_index: be32(&raw_table_bytes, at + 16)?,
                n_groups: be32(&raw_table_bytes, at + 20)?,
            });
        }

        let group_stride = if is_rvz { 12 } else { 8 };
        let group_table_bytes = read_zlib_table(
            &mut file,
            file_len,
            group_off,
            group_size,
            (n_groups as usize) * group_stride,
        )
        .context("reading RVZ/WIA group table")?;
        let mut groups = Vec::with_capacity(n_groups as usize);
        for i in 0..n_groups as usize {
            let at = i * group_stride;
            let data_off_words = be32(&group_table_bytes, at)?;
            let raw_size = be32(&group_table_bytes, at + 4)?;
            let (stored_size, is_compressed, rvz_packed_size) = if is_rvz {
                let packed = be32(&group_table_bytes, at + 8)?;
                (
                    raw_size & 0x7FFF_FFFF,
                    (raw_size & 0x8000_0000) != 0,
                    packed,
                )
            } else {
                (raw_size, compression != 0, 0)
            };
            groups.push(GroupEntry {
                data_offset: u64::from(data_off_words) << 2,
                stored_size,
                is_compressed,
                rvz_packed_size,
            });
        }

        Ok(Self {
            file,
            file_len,
            iso_size,
            compression,
            chunk_size,
            raw_data,
            groups,
            cache: HashMap::new(),
        })
    }

    fn decode_group(&mut self, group_idx: u32, expected_len: usize) -> Result<&[u8]> {
        if self.cache.contains_key(&group_idx) {
            return self
                .cache
                .get(&group_idx)
                .map(Vec::as_slice)
                .context("cached RVZ group missing");
        }
        let g = *self
            .groups
            .get(group_idx as usize)
            .context("RVZ/WIA group index out of range")?;
        let decoded = if g.stored_size == 0 {
            vec![0u8; expected_len]
        } else {
            let stored = g.stored_size as usize;
            if stored > (MAX_CHUNK_SIZE as usize) * 2 {
                bail!("RVZ/WIA group {group_idx} stored size {stored} exceeds limit");
            }
            if g.data_offset.saturating_add(stored as u64) > self.file_len {
                bail!("RVZ/WIA group {group_idx} lies past end of file");
            }
            let mut raw = vec![0u8; stored];
            self.file.seek(SeekFrom::Start(g.data_offset))?;
            self.file.read_exact(&mut raw)?;

            let target_decompressed = if g.rvz_packed_size > 0 {
                g.rvz_packed_size as usize
            } else {
                expected_len
            };
            let uncompressed = if g.is_compressed && self.compression == 5 {
                let mut dec = zstd::stream::read::Decoder::new(raw.as_slice())
                    .context("initializing zstd decoder for RVZ chunk")?;
                let mut out = Vec::with_capacity(target_decompressed.min(MAX_CHUNK_SIZE as usize));
                let mut tmp = [0u8; 16 * 1024];
                loop {
                    let n = dec.read(&mut tmp).context("decompressing RVZ zstd chunk")?;
                    if n == 0 {
                        break;
                    }
                    if out.len().saturating_add(n) > (MAX_CHUNK_SIZE as usize) * 2 {
                        bail!("RVZ zstd chunk exceeded maximum decompressed size");
                    }
                    if let Some(chunk) = tmp.get(..n) {
                        out.extend_from_slice(chunk);
                    }
                }
                out
            } else {
                raw
            };

            let mut chunk = if g.rvz_packed_size > 0 {
                rvz_unpack(&uncompressed, expected_len)?
            } else {
                uncompressed
            };
            if chunk.len() < expected_len {
                chunk.resize(expected_len, 0);
            }
            chunk
        };

        if self.cache.len() >= MAX_CACHED_CHUNKS {
            self.cache.clear();
        }
        self.cache.insert(group_idx, decoded);
        self.cache
            .get(&group_idx)
            .map(Vec::as_slice)
            .context("inserted RVZ group missing")
    }
}

impl DiscReader for RvzDisc {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        if self.iso_size > 0 && offset.saturating_add(buf.len() as u64) > self.iso_size {
            bail!("RVZ/WIA read out of disc bounds at 0x{offset:x}");
        }
        let mut cursor = offset;
        let mut written = 0usize;
        let chunk_size = u64::from(self.chunk_size);

        while written < buf.len() {
            let remaining = buf.len() - written;
            let raw_entry = self
                .raw_data
                .iter()
                .find(|r| cursor >= r.disc_offset && cursor < r.disc_offset + r.disc_size)
                .copied();
            let Some(entry) = raw_entry else {
                // Gap outside raw_data regions reads as zeroes.
                let next_start = self
                    .raw_data
                    .iter()
                    .filter(|r| r.disc_offset > cursor)
                    .map(|r| r.disc_offset)
                    .min()
                    .unwrap_or(u64::MAX);
                let fill = (next_start.saturating_sub(cursor) as usize).min(remaining);
                if let Some(dst) = buf.get_mut(written..written + fill) {
                    dst.fill(0);
                }
                cursor = cursor.saturating_add(fill as u64);
                written += fill;
                continue;
            };

            let rel = cursor - entry.disc_offset;
            let rel_group = (rel / chunk_size) as u32;
            if rel_group >= entry.n_groups {
                bail!("RVZ/WIA raw_data group index out of bounds");
            }
            let in_group = (rel % chunk_size) as usize;
            let group_disc_start = u64::from(rel_group) * chunk_size;
            let expected_len = entry
                .disc_size
                .saturating_sub(group_disc_start)
                .min(chunk_size) as usize;
            let group_idx = entry
                .group_index
                .checked_add(rel_group)
                .context("RVZ/WIA group index overflow")?;
            let decoded = self.decode_group(group_idx, expected_len)?;
            let avail = expected_len.saturating_sub(in_group);
            if avail == 0 {
                bail!("RVZ/WIA zero-length chunk progress at 0x{cursor:x}");
            }
            let take = avail.min(remaining);
            let src = decoded
                .get(in_group..in_group + take)
                .context("RVZ/WIA chunk slice out of range")?;
            let dst = buf
                .get_mut(written..written + take)
                .context("RVZ/WIA output buffer slice out of range")?;
            dst.copy_from_slice(src);
            cursor = cursor.saturating_add(take as u64);
            written += take;
        }
        Ok(())
    }
}

fn read_zlib_table(
    file: &mut File,
    file_len: u64,
    offset: u64,
    compressed_size: u32,
    expected_len: usize,
) -> Result<Vec<u8>> {
    if compressed_size > MAX_COMPRESSED_TABLE_BYTES {
        bail!("RVZ/WIA metadata table size {compressed_size} exceeds limit");
    }
    if offset.saturating_add(u64::from(compressed_size)) > file_len {
        bail!("RVZ/WIA metadata table lies past end of file");
    }
    let mut comp = vec![0u8; compressed_size as usize];
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut comp)?;
    let mut dec = ZlibDecoder::new(comp.as_slice());
    let mut out = vec![0u8; expected_len];
    dec.read_exact(&mut out)
        .context("decompressing RVZ/WIA zlib metadata table")?;
    Ok(out)
}

/// Unpack an RVZ LFG-packed chunk (`rvz_packed_size != 0`): literal runs have
/// bit 31 clear (`size`), while junk runs have bit 31 set (`0x80000000 | size`)
/// followed by 17 big-endian seed words for Dolphin's Lagged Fibonacci Generator.
fn rvz_unpack(packed: &[u8], expected_len: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(expected_len);
    let mut at = 0usize;
    while out.len() < expected_len && at < packed.len() {
        let word = be32(packed, at)?;
        at += 4;
        let is_junk = (word & 0x8000_0000) != 0;
        let run_len = (word & 0x7FFF_FFFF) as usize;
        if out.len().saturating_add(run_len) > expected_len.saturating_add(MAX_CHUNK_SIZE as usize)
        {
            bail!("RVZ packed run exceeds chunk bounds");
        }
        if is_junk {
            let seed_bytes = packed.get(at..at + 68).context("RVZ LFG seed truncated")?;
            at += 68;
            let mut seed = [0u32; 17];
            for (i, slot) in seed.iter_mut().enumerate() {
                *slot = be32(seed_bytes, i * 4)?;
            }
            let mut lfg = DolphinLfg::from_seed(seed);
            let need = run_len.min(expected_len.saturating_sub(out.len()));
            lfg.emit_bytes(&mut out, need);
        } else {
            let data = packed
                .get(at..at + run_len)
                .context("RVZ packed literal run truncated")?;
            at += run_len;
            let need = run_len.min(expected_len.saturating_sub(out.len()));
            if let Some(slice) = data.get(..need) {
                out.extend_from_slice(slice);
            }
        }
    }
    Ok(out)
}

struct DolphinLfg {
    buf: [u32; 521],
    pos_bytes: usize,
}

impl DolphinLfg {
    fn from_seed(seed: [u32; 17]) -> Self {
        let mut buf = [0u32; 521];
        for (i, &w) in seed.iter().enumerate() {
            buf[i] = w;
        }
        for i in 17..521 {
            buf[i] = (buf[i - 17] << 23) ^ (buf[i - 16] >> 9) ^ buf[i - 1];
        }
        for w in &mut buf {
            *w = ((*w & 0xFF00_0000) >> 24)
                | ((*w & 0x00FF_0000) >> 8)
                | ((*w & 0x0000_FF00) << 8)
                | ((*w & 0x0000_00FF) << 24);
        }
        let mut lfg = Self { buf, pos_bytes: 0 };
        for _ in 0..4 {
            lfg.forward();
        }
        lfg
    }

    fn forward(&mut self) {
        for i in 0..32 {
            self.buf[i] ^= self.buf[i + 521 - 32];
        }
        for i in 32..521 {
            self.buf[i] ^= self.buf[i - 32];
        }
    }

    fn emit_bytes(&mut self, out: &mut Vec<u8>, mut count: usize) {
        while count > 0 {
            let word_idx = self.pos_bytes / 4;
            let byte_idx = self.pos_bytes % 4;
            let bytes = self.buf[word_idx].to_le_bytes();
            let take = (4 - byte_idx).min(count);
            if let Some(slice) = bytes.get(byte_idx..byte_idx + take) {
                out.extend_from_slice(slice);
            }
            self.pos_bytes += take;
            count -= take;
            if self.pos_bytes >= 521 * 4 {
                self.forward();
                self.pos_bytes = 0;
            }
        }
    }
}

/// Compute the RetroAchievements MD5 digest of a GameCube `.iso`, `.gcm`,
/// `.rvz`, or `.wia` image.
pub(crate) fn hash_gamecube(path: &Path) -> Result<Vec<u8>> {
    let mut magic = [0u8; 4];
    {
        let mut f =
            File::open(path).with_context(|| format!("could not open {}", path.display()))?;
        f.read_exact(&mut magic)
            .context("file is too short for a GameCube image")?;
    }
    if &magic == RVZ_MAGIC || &magic == WIA_MAGIC {
        let mut rvz = RvzDisc::open(path)?;
        hash_disc_reader(&mut rvz)
    } else {
        let mut plain = PlainDisc::open(path)?;
        hash_disc_reader(&mut plain)
    }
}

fn hash_disc_reader(disc: &mut dyn DiscReader) -> Result<Vec<u8>> {
    let mut boot = vec![0u8; BOOT_AND_APPLOADER_HDR_LEN];
    disc.read_at(0, &mut boot)?;
    if boot.get(0x1C..0x20) != Some(GC_MAGIC.as_slice()) {
        bail!("the disc is not a GameCube image (missing 0xC2339F3D magic)");
    }

    let dol_offset = u64::from(be32(&boot, 0x0420)?);
    if dol_offset == 0 {
        bail!("GameCube disc header names no main.dol offset");
    }
    let apploader_size = u64::from(be32(&boot, 0x2454)?);
    let trailer_size = u64::from(be32(&boot, 0x2458)?);
    let apploader_total = apploader_size
        .checked_add(trailer_size)
        .context("GameCube apploader size overflow")?;
    if apploader_total > MAX_APPLOADER_BYTES {
        bail!("GameCube apploader size {apploader_total} exceeds limit");
    }

    let mut h = Md5::new();
    h.update(&boot);
    hash_range(
        disc,
        &mut h,
        BOOT_AND_APPLOADER_HDR_LEN as u64,
        apploader_total,
    )?;

    let mut dol_hdr = [0u8; DOL_HEADER_LEN];
    disc.read_at(dol_offset, &mut dol_hdr)?;
    h.update(dol_hdr);

    let mut total_dol = 0u64;
    for i in 0..18 {
        let sec_offset = u64::from(be32(&dol_hdr, i * 4)?);
        let sec_size = u64::from(be32(&dol_hdr, 0x90 + i * 4)?);
        if sec_size == 0 {
            continue;
        }
        total_dol = total_dol.saturating_add(sec_size);
        if total_dol > MAX_DOL_BYTES {
            bail!("GameCube main.dol exceeds maximum size ({MAX_DOL_BYTES} bytes)");
        }
        let abs_offset = dol_offset
            .checked_add(sec_offset)
            .context("GameCube DOL section offset overflow")?;
        hash_range(disc, &mut h, abs_offset, sec_size)?;
    }

    Ok(h.finalize().to_vec())
}

fn hash_range(disc: &mut dyn DiscReader, h: &mut Md5, mut offset: u64, mut len: u64) -> Result<()> {
    let mut buf = vec![0u8; 64 * 1024];
    while len > 0 {
        let want = (len as usize).min(buf.len());
        let Some(dst) = buf.get_mut(..want) else {
            break;
        };
        disc.read_at(offset, dst)?;
        h.update(&*dst);
        offset = offset.saturating_add(want as u64);
        len -= want as u64;
    }
    Ok(())
}

fn be32(buf: &[u8], at: usize) -> Result<u32> {
    let slice = buf
        .get(at..at + 4)
        .with_context(|| format!("short GameCube header at offset {at}"))?;
    let bytes: [u8; 4] = slice.try_into().context("4-byte u32 slice")?;
    Ok(u32::from_be_bytes(bytes))
}

fn be64(buf: &[u8], at: usize) -> Result<u64> {
    let slice = buf
        .get(at..at + 8)
        .with_context(|| format!("short GameCube header at offset {at}"))?;
    let bytes: [u8; 8] = slice.try_into().context("8-byte u64 slice")?;
    Ok(u64::from_be_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::*;
    use crate::hash::{Method, hash_file};

    fn build_gc_iso() -> (Vec<u8>, String) {
        let dol_offset = 0x1_0000usize;
        let mut iso = vec![0u8; 0x2_0000];
        iso[..6].copy_from_slice(b"GALE01");
        iso[0x1C..0x20].copy_from_slice(&GC_MAGIC);
        iso[0x0420..0x0424].copy_from_slice(&(dol_offset as u32).to_be_bytes());
        // Apploader header at 0x2440: size=0x400, trailer=0x80
        iso[0x2454..0x2458].copy_from_slice(&0x400u32.to_be_bytes());
        iso[0x2458..0x245C].copy_from_slice(&0x80u32.to_be_bytes());
        iso[0x2460..0x2460 + 0x480].fill(0x33);

        // DOL header at dol_offset: text0 at +0x100 len 0x500, data0 at +0x800 len 0x300
        iso[dol_offset..dol_offset + 4].copy_from_slice(&0x100u32.to_be_bytes());
        iso[dol_offset + 7 * 4..dol_offset + 8 * 4].copy_from_slice(&0x800u32.to_be_bytes());
        iso[dol_offset + 0x90..dol_offset + 0x94].copy_from_slice(&0x500u32.to_be_bytes());
        iso[dol_offset + 0x90 + 7 * 4..dol_offset + 0x90 + 8 * 4]
            .copy_from_slice(&0x300u32.to_be_bytes());
        iso[dol_offset + 0x100..dol_offset + 0x600].fill(0x77);
        iso[dol_offset + 0x800..dol_offset + 0xB00].fill(0x99);

        let mut expected = Md5::new();
        expected.update(&iso[..0x2460 + 0x480]);
        expected.update(&iso[dol_offset..dol_offset + 0x100]);
        expected.update(&iso[dol_offset + 0x100..dol_offset + 0x600]);
        expected.update(&iso[dol_offset + 0x800..dol_offset + 0xB00]);
        let hex: String = expected
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        (iso, hex)
    }

    fn zlib_compress(data: &[u8]) -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn build_gc_rvz(iso: &[u8], chunk_size: usize) -> Vec<u8> {
        let chunks: Vec<&[u8]> = iso.chunks(chunk_size).collect();
        let n_groups = chunks.len() as u32;
        let disc_len = 0xDCusize;
        let mut out = vec![0u8; WIA_FILE_HEAD_LEN + disc_len];

        let mut group_table = Vec::with_capacity(chunks.len() * 12);
        for (idx, chunk) in chunks.iter().enumerate() {
            // Align each group to 4 bytes (required by data_off << 2).
            while !out.len().is_multiple_of(4) {
                out.push(0);
            }
            let off_words = (out.len() / 4) as u32;
            let (raw_size, packed_size) = if chunk.iter().all(|&b| b == 0) {
                (0u32, 0u32)
            } else if idx == 1 {
                // Exercise RVZ LFG-packed literal run + zstd compression.
                let mut packed = Vec::with_capacity(4 + chunk.len());
                packed.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
                packed.extend_from_slice(chunk);
                let comp = zstd::stream::encode_all(packed.as_slice(), 1).unwrap();
                out.extend_from_slice(&comp);
                ((comp.len() as u32) | 0x8000_0000, packed.len() as u32)
            } else {
                let comp = zstd::stream::encode_all(*chunk, 1).unwrap();
                out.extend_from_slice(&comp);
                ((comp.len() as u32) | 0x8000_0000, 0u32)
            };
            group_table.extend_from_slice(&off_words.to_be_bytes());
            group_table.extend_from_slice(&raw_size.to_be_bytes());
            group_table.extend_from_slice(&packed_size.to_be_bytes());
        }

        let mut raw_data_table = Vec::with_capacity(24);
        raw_data_table.extend_from_slice(&0u64.to_be_bytes());
        raw_data_table.extend_from_slice(&(iso.len() as u64).to_be_bytes());
        raw_data_table.extend_from_slice(&0u32.to_be_bytes());
        raw_data_table.extend_from_slice(&n_groups.to_be_bytes());

        let raw_data_comp = zlib_compress(&raw_data_table);
        let group_comp = zlib_compress(&group_table);
        let raw_data_off = out.len() as u64;
        out.extend_from_slice(&raw_data_comp);
        let group_off = out.len() as u64;
        out.extend_from_slice(&group_comp);

        // Fill wia_file_head_t
        out[0..4].copy_from_slice(RVZ_MAGIC);
        out[4..8].copy_from_slice(&0x0100_0000u32.to_be_bytes());
        out[8..12].copy_from_slice(&0x0003_0000u32.to_be_bytes());
        out[0x0C..0x10].copy_from_slice(&(disc_len as u32).to_be_bytes());
        out[0x24..0x2C].copy_from_slice(&(iso.len() as u64).to_be_bytes());
        let file_len = out.len() as u64;
        out[0x2C..0x34].copy_from_slice(&file_len.to_be_bytes());

        // Fill wia_disc_t at 0x48
        let d = WIA_FILE_HEAD_LEN;
        out[d..d + 4].copy_from_slice(&1u32.to_be_bytes()); // GameCube
        out[d + 4..d + 8].copy_from_slice(&5u32.to_be_bytes()); // Zstd
        out[d + 0x0C..d + 0x10].copy_from_slice(&(chunk_size as u32).to_be_bytes());
        out[d + 0x10..d + 0x90].copy_from_slice(&iso[..0x80]);
        out[d + 0xB4..d + 0xB8].copy_from_slice(&1u32.to_be_bytes());
        out[d + 0xB8..d + 0xC0].copy_from_slice(&raw_data_off.to_be_bytes());
        out[d + 0xC0..d + 0xC4].copy_from_slice(&(raw_data_comp.len() as u32).to_be_bytes());
        out[d + 0xC4..d + 0xC8].copy_from_slice(&n_groups.to_be_bytes());
        out[d + 0xC8..d + 0xD0].copy_from_slice(&group_off.to_be_bytes());
        out[d + 0xD0..d + 0xD4].copy_from_slice(&(group_comp.len() as u32).to_be_bytes());
        out
    }

    #[test]
    fn hashes_gamecube_iso_and_rvz_identically() {
        let dir = tempfile::tempdir().unwrap();
        let (iso, want) = build_gc_iso();
        let iso_path = dir.path().join("melee.iso");
        std::fs::write(&iso_path, &iso).unwrap();
        assert_eq!(hash_file(Method::GameCube, &iso_path).unwrap(), want);

        let rvz = build_gc_rvz(&iso, 0x8000);
        let rvz_path = dir.path().join("melee.rvz");
        std::fs::write(&rvz_path, &rvz).unwrap();
        assert_eq!(hash_file(Method::GameCube, &rvz_path).unwrap(), want);
    }

    #[test]
    fn rejects_non_gamecube_disc_magic() {
        let dir = tempfile::tempdir().unwrap();
        let mut wii = vec![0u8; 0x3000];
        wii[0x18..0x1C].copy_from_slice(&[0x5D, 0x1C, 0x9E, 0xA3]);
        let path = dir.path().join("wii.iso");
        std::fs::write(&path, &wii).unwrap();
        assert!(hash_file(Method::GameCube, &path).is_err());
    }

    #[test]
    fn rejects_oversized_rvz_metadata_table_before_allocating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crafted.rvz");
        let mut f = File::create(&path).unwrap();
        f.write_all(&[0u8; 64]).unwrap();
        let mut f = File::open(&path).unwrap();
        let err =
            read_zlib_table(&mut f, u64::MAX, 0, MAX_COMPRESSED_TABLE_BYTES + 1, 24).unwrap_err();
        assert!(format!("{err:#}").contains("exceeds limit"));
    }
}
