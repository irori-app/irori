//! Pure-Rust compressed disc container readers for `.cso` (Compressed ISO,
//! used by PSP and PS2) and `.pbp` (PS1 `PSISOIMG0000`/`PSTITLEIMG0000`
//! EBOOTs and PSP `EBOOT.PBP` packages).
//!
//! Both `.cso` and PS1 `.pbp` implement [`SectorSource`] so the standard
//! ISO 9660 disc hashers (`PlayStation`, `PlayStation2`, `Psp`) read them
//! identically to uncompressed images.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use flate2::read::DeflateDecoder;
use md5::{Digest as _, Md5};

use crate::disc::{SECTOR, SectorSource, Track};

const CSO_MAGIC: &[u8; 4] = b"CISO";
const PBP_MAGIC: &[u8; 4] = b"\0PBP";
const PSISO_MAGIC: &[u8; 12] = b"PSISOIMG0000";
const PSTITLE_MAGIC: &[u8; 16] = b"PSTITLEIMG000000";
const CD_SYNC: [u8; 12] = [
    0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0,
];

/// Max blocks indexed in a CSO file (~4 GiB at 2048-byte blocks).
const MAX_CSO_BLOCKS: u64 = 2_500_000;
/// Max block size supported for CSO (64 KiB).
const MAX_CSO_BLOCK_SIZE: u32 = 64 * 1024;
/// Raw sectors packed into one PS1 PBP compressed block.
const PBP_SECTORS_PER_BLOCK: usize = 16;
const CD_RAW_SECTOR: usize = 2352;
const PBP_RAW_BLOCK_BYTES: usize = PBP_SECTORS_PER_BLOCK * CD_RAW_SECTOR;
/// Max PBP blocks (~700 MiB CD ~ 23,000 blocks; allow up to 32,768).
const MAX_PBP_BLOCKS: usize = 32_768;
/// Max bytes hashed from a PSP `EBOOT.PBP` (`PARAM.SFO` + `DATA.PSP`).
const MAX_PSP_PBP_BYTES: u64 = 64 * 1024 * 1024;

/// A 2048-byte [`SectorSource`] backed by a `.cso` (Compressed ISO v1) file.
pub struct CsoSource {
    file: File,
    block_size: usize,
    align: u8,
    index: Vec<u32>,
    cached_block: Option<(usize, Vec<u8>)>,
}

impl CsoSource {
    /// Open and validate a `.cso` file's header and block index table.
    pub fn open(path: &Path) -> Result<Self> {
        let mut file =
            File::open(path).with_context(|| format!("could not open {}", path.display()))?;
        let file_len = file
            .metadata()
            .with_context(|| format!("could not inspect {}", path.display()))?
            .len();
        let mut hdr = [0u8; 24];
        file.read_exact(&mut hdr).context("CSO header truncated")?;
        if hdr.get(..4) != Some(CSO_MAGIC.as_slice()) {
            bail!("not a CSO image");
        }
        let header_size = le32(&hdr, 4)?.max(24);
        let uncompressed_size = le64(&hdr, 8)?;
        let block_size = le32(&hdr, 16)?;
        let version = hdr[20];
        let align = hdr[21];

        if version > 1 {
            bail!("unsupported CSO version {version}");
        }
        if block_size == 0
            || block_size > MAX_CSO_BLOCK_SIZE
            || !(block_size as usize).is_multiple_of(SECTOR)
        {
            bail!("unsupported CSO block size {block_size}");
        }
        if align > 16 {
            bail!("CSO alignment shift {align} out of range");
        }
        let total_blocks = uncompressed_size.div_ceil(u64::from(block_size));
        if total_blocks == 0 || total_blocks > MAX_CSO_BLOCKS {
            bail!("CSO block count {total_blocks} out of bounds");
        }
        let entries = (total_blocks + 1) as usize;
        let index_bytes = entries.checked_mul(4).context("CSO index size overflow")?;
        if u64::from(header_size).saturating_add(index_bytes as u64) > file_len {
            bail!("CSO index table truncated");
        }
        file.seek(SeekFrom::Start(u64::from(header_size)))?;
        let mut raw_idx = vec![0u8; index_bytes];
        file.read_exact(&mut raw_idx)
            .context("reading CSO index table")?;
        let index = raw_idx
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        Ok(Self {
            file,
            block_size: block_size as usize,
            align,
            index,
            cached_block: None,
        })
    }

    fn read_block(&mut self, block_idx: usize) -> Result<&[u8]> {
        if let Some((cached_idx, _)) = &self.cached_block
            && *cached_idx == block_idx
        {
            return self
                .cached_block
                .as_ref()
                .map(|(_, data)| data.as_slice())
                .context("cached CSO block missing");
        }
        let entry = *self
            .index
            .get(block_idx)
            .context("CSO block index out of range")?;
        let next = *self
            .index
            .get(block_idx + 1)
            .context("CSO next block index out of range")?;
        let uncompressed = (entry & 0x8000_0000) != 0;
        let start = u64::from(entry & 0x7FFF_FFFF) << self.align;
        let end = u64::from(next & 0x7FFF_FFFF) << self.align;
        let out = if uncompressed {
            let mut buf = vec![0u8; self.block_size];
            self.file.seek(SeekFrom::Start(start))?;
            self.file
                .read_exact(&mut buf)
                .with_context(|| format!("reading uncompressed CSO block {block_idx}"))?;
            buf
        } else {
            let slack = if self.align > 0 {
                1u64 << self.align
            } else {
                0
            };
            let comp_len = end.saturating_sub(start).saturating_add(slack);
            if comp_len == 0 || comp_len > (self.block_size as u64) * 2 + 1024 {
                bail!("invalid CSO compressed block length {comp_len}");
            }
            let mut comp = vec![0u8; comp_len as usize];
            self.file.seek(SeekFrom::Start(start))?;
            let mut got = 0usize;
            while got < comp.len() {
                let Some(dst) = comp.get_mut(got..) else {
                    break;
                };
                let n = self.file.read(dst)?;
                if n == 0 {
                    break;
                }
                got += n;
            }
            comp.truncate(got);
            let mut dec = DeflateDecoder::new(comp.as_slice());
            let mut buf = vec![0u8; self.block_size];
            dec.read_exact(&mut buf)
                .with_context(|| format!("decompressing CSO block {block_idx}"))?;
            buf
        };
        self.cached_block = Some((block_idx, out));
        self.cached_block
            .as_ref()
            .map(|(_, data)| data.as_slice())
            .context("inserted CSO block missing")
    }
}

impl SectorSource for CsoSource {
    fn sector(&mut self, lba: u32) -> Result<[u8; SECTOR]> {
        let sectors_per_block = self.block_size / SECTOR;
        let block_idx = (lba as usize) / sectors_per_block;
        let offset = ((lba as usize) % sectors_per_block) * SECTOR;
        let block = self.read_block(block_idx)?;
        let slice = block
            .get(offset..offset + SECTOR)
            .context("CSO sector offset out of range")?;
        let mut out = [0u8; SECTOR];
        out.copy_from_slice(slice);
        Ok(out)
    }
}

/// Open a `.cso` image as a [`Track`].
pub fn open_cso(path: &Path) -> Result<Track> {
    Ok(Track::from_source(Box::new(CsoSource::open(path)?)))
}

#[derive(Debug, Clone, Copy)]
struct PbpBlock {
    offset: u32,
    size: u32,
}

/// A 2048-byte [`SectorSource`] backed by a PlayStation 1 `.pbp` (`PSISOIMG0000`
/// or multi-disc `PSTITLEIMG000000`, reading disc 1).
pub struct PbpPs1Source {
    file: File,
    data_base: u64,
    blocks: Vec<PbpBlock>,
    cached_block: Option<(usize, Vec<u8>)>,
}

impl PbpPs1Source {
    /// Open a PS1 `.pbp` container and parse its compressed sector block table.
    pub fn open(path: &Path) -> Result<Self> {
        let mut file =
            File::open(path).with_context(|| format!("could not open {}", path.display()))?;
        let file_len = file
            .metadata()
            .with_context(|| format!("could not inspect {}", path.display()))?
            .len();
        let offsets = read_pbp_offsets(&mut file, file_len)?;
        let psar_offset = u64::from(offsets[7]);
        if psar_offset == 0 || psar_offset.saturating_add(16) > file_len {
            bail!("PBP has no DATA.PSAR section");
        }
        file.seek(SeekFrom::Start(psar_offset))?;
        let mut magic = [0u8; 16];
        file.read_exact(&mut magic)
            .context("reading PBP PSAR magic")?;

        let iso_base = if magic == *PSTITLE_MAGIC {
            // Multi-disc PS1 PBP: disc table at psar_offset + 0x200 (5 x u32 LE relative offsets).
            let disc_tbl = psar_offset.saturating_add(0x200);
            if disc_tbl.saturating_add(4) > file_len {
                bail!("PBP multi-disc table truncated");
            }
            file.seek(SeekFrom::Start(disc_tbl))?;
            let mut b = [0u8; 4];
            file.read_exact(&mut b)?;
            let disc1_rel = u32::from_le_bytes(b);
            if disc1_rel == 0 {
                bail!("PBP multi-disc table has no disc 1");
            }
            let base = psar_offset.saturating_add(u64::from(disc1_rel));
            if base.saturating_add(12) > file_len {
                bail!("PBP disc 1 offset out of bounds");
            }
            file.seek(SeekFrom::Start(base))?;
            let mut m = [0u8; 12];
            file.read_exact(&mut m)?;
            if m != *PSISO_MAGIC {
                bail!("PBP disc 1 does not start with PSISOIMG0000");
            }
            base
        } else if magic.get(..12) == Some(PSISO_MAGIC.as_slice()) {
            psar_offset
        } else {
            bail!("PBP DATA.PSAR is not a PlayStation 1 disc image");
        };

        let table_start = iso_base.saturating_add(0x4000);
        let data_base = iso_base.saturating_add(0x10_0000);
        if data_base > file_len {
            bail!("PS1 PBP image truncated before disc data");
        }
        let max_entries = ((0x10_0000usize - 0x4000usize) / 32).min(MAX_PBP_BLOCKS);
        file.seek(SeekFrom::Start(table_start))?;
        let mut blocks = Vec::new();
        let mut entry = [0u8; 32];
        for _ in 0..max_entries {
            file.read_exact(&mut entry)
                .context("reading PS1 PBP block index")?;
            let offset = le32(&entry, 0)?;
            let size = le32(&entry, 4)?;
            if size == 0 {
                break;
            }
            if size as usize > PBP_RAW_BLOCK_BYTES {
                bail!("PS1 PBP block size {size} exceeds 16 raw sectors");
            }
            blocks.push(PbpBlock { offset, size });
        }
        if blocks.is_empty() {
            bail!("PS1 PBP contains no disc blocks");
        }
        Ok(Self {
            file,
            data_base,
            blocks,
            cached_block: None,
        })
    }

    fn read_block(&mut self, block_idx: usize) -> Result<&[u8]> {
        if let Some((cached_idx, _)) = &self.cached_block
            && *cached_idx == block_idx
        {
            return self
                .cached_block
                .as_ref()
                .map(|(_, data)| data.as_slice())
                .context("cached PBP block missing");
        }
        let blk = *self
            .blocks
            .get(block_idx)
            .context("PS1 PBP block index out of range")?;
        let start = self.data_base.saturating_add(u64::from(blk.offset));
        let mut raw = vec![0u8; blk.size as usize];
        self.file.seek(SeekFrom::Start(start))?;
        self.file
            .read_exact(&mut raw)
            .with_context(|| format!("reading PS1 PBP block {block_idx}"))?;
        let decoded = if blk.size as usize == PBP_RAW_BLOCK_BYTES {
            raw
        } else {
            let mut dec = DeflateDecoder::new(raw.as_slice());
            let mut out = vec![0u8; PBP_RAW_BLOCK_BYTES];
            let mut filled = 0usize;
            while filled < out.len() {
                let Some(dst) = out.get_mut(filled..) else {
                    break;
                };
                let n = dec
                    .read(dst)
                    .with_context(|| format!("decompressing PS1 PBP block {block_idx}"))?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            out
        };
        self.cached_block = Some((block_idx, decoded));
        self.cached_block
            .as_ref()
            .map(|(_, data)| data.as_slice())
            .context("inserted PBP block missing")
    }
}

impl SectorSource for PbpPs1Source {
    fn sector(&mut self, lba: u32) -> Result<[u8; SECTOR]> {
        let block_idx = (lba as usize) / PBP_SECTORS_PER_BLOCK;
        let sec_in_block = (lba as usize) % PBP_SECTORS_PER_BLOCK;
        let block = self.read_block(block_idx)?;
        let raw_start = sec_in_block * CD_RAW_SECTOR;
        let raw = block
            .get(raw_start..raw_start + CD_RAW_SECTOR)
            .context("PS1 PBP raw sector slice out of range")?;
        let data_offset = if raw.get(..12) == Some(CD_SYNC.as_slice()) {
            match raw.get(15).copied() {
                Some(1) => 16,
                _ => 24,
            }
        } else {
            24
        };
        let user = raw
            .get(data_offset..data_offset + SECTOR)
            .context("PS1 PBP sector user data out of range")?;
        let mut out = [0u8; SECTOR];
        out.copy_from_slice(user);
        Ok(out)
    }
}

/// Open a PlayStation 1 `.pbp` image as a [`Track`].
pub fn open_pbp_ps1(path: &Path) -> Result<Track> {
    Ok(Track::from_source(Box::new(PbpPs1Source::open(path)?)))
}

/// Hash a PSP `EBOOT.PBP` by feeding its `PARAM.SFO` and `DATA.PSP` sections
/// into MD5 (matching rcheevos' PSP hashing of `PARAM.SFO` + `EBOOT.BIN`).
pub fn hash_psp_pbp(path: &Path) -> Result<Vec<u8>> {
    let mut file =
        File::open(path).with_context(|| format!("could not open {}", path.display()))?;
    let file_len = file
        .metadata()
        .with_context(|| format!("could not inspect {}", path.display()))?
        .len();
    let offsets = read_pbp_offsets(&mut file, file_len)?;
    let sfo_start = u64::from(offsets[0]);
    let sfo_end = u64::from(offsets[1]);
    let psp_start = u64::from(offsets[6]);
    let psp_end = u64::from(offsets[7]).min(file_len);
    if sfo_end <= sfo_start || psp_end <= psp_start || sfo_end > file_len || psp_end > file_len {
        bail!("PSP PBP is missing PARAM.SFO or DATA.PSP");
    }
    let sfo_len = sfo_end - sfo_start;
    let psp_len = psp_end - psp_start;
    if sfo_len.saturating_add(psp_len) > MAX_PSP_PBP_BYTES {
        bail!("PSP PBP executable sections exceed size limit");
    }
    let mut h = Md5::new();
    let mut sfo = vec![0u8; sfo_len as usize];
    file.seek(SeekFrom::Start(sfo_start))?;
    file.read_exact(&mut sfo)
        .context("reading PARAM.SFO from PBP")?;
    if sfo.get(..4) != Some(b"\0PSF".as_slice()) {
        bail!("PBP PARAM.SFO has invalid PSF magic");
    }
    h.update(&sfo);

    file.seek(SeekFrom::Start(psp_start))?;
    let mut remaining = psp_len;
    let mut buf = vec![0u8; 64 * 1024];
    while remaining > 0 {
        let want = (remaining as usize).min(buf.len());
        let Some(dst) = buf.get_mut(..want) else {
            break;
        };
        file.read_exact(dst).context("reading DATA.PSP from PBP")?;
        h.update(&*dst);
        remaining -= want as u64;
    }
    Ok(h.finalize().to_vec())
}

fn read_pbp_offsets(file: &mut File, file_len: u64) -> Result<[u32; 8]> {
    if file_len < 40 {
        bail!("PBP header truncated");
    }
    let mut hdr = [0u8; 40];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut hdr)?;
    if hdr.get(..4) != Some(PBP_MAGIC.as_slice()) {
        bail!("not a PBP file");
    }
    let mut offsets = [0u32; 8];
    for (i, slot) in offsets.iter_mut().enumerate() {
        *slot = le32(&hdr, 8 + i * 4)?;
    }
    Ok(offsets)
}

fn le32(buf: &[u8], at: usize) -> Result<u32> {
    let slice = buf
        .get(at..at + 4)
        .with_context(|| format!("short header at offset {at}"))?;
    let bytes: [u8; 4] = slice.try_into().context("4-byte u32 slice")?;
    Ok(u32::from_le_bytes(bytes))
}

fn le64(buf: &[u8], at: usize) -> Result<u64> {
    let slice = buf
        .get(at..at + 8)
        .with_context(|| format!("short header at offset {at}"))?;
    let bytes: [u8; 8] = slice.try_into().context("8-byte u64 slice")?;
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::DeflateEncoder;

    use super::*;
    use crate::disc::tests::{iso, raw_mode2};
    use crate::hash::{Method, hash_file};

    fn build_cso(iso_bytes: &[u8], compress_even: bool) -> Vec<u8> {
        let blocks: Vec<&[u8]> = iso_bytes.chunks(SECTOR).collect();
        let total_blocks = blocks.len();
        let mut out = Vec::new();
        out.extend_from_slice(CSO_MAGIC);
        out.extend_from_slice(&24u32.to_le_bytes());
        out.extend_from_slice(&(iso_bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(&(SECTOR as u32).to_le_bytes());
        out.push(1); // version 1
        out.push(0); // align 0
        out.extend_from_slice(&[0u8; 2]);

        let index_offset = out.len();
        out.resize(index_offset + (total_blocks + 1) * 4, 0);

        let mut offsets = Vec::with_capacity(total_blocks + 1);
        for (i, blk) in blocks.iter().enumerate() {
            let mut padded = [0u8; SECTOR];
            padded[..blk.len()].copy_from_slice(blk);
            let pos = out.len() as u32;
            if compress_even && i % 2 == 0 {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(&padded).unwrap();
                let comp = enc.finish().unwrap();
                offsets.push(pos);
                out.extend_from_slice(&comp);
            } else {
                offsets.push(pos | 0x8000_0000);
                out.extend_from_slice(&padded);
            }
        }
        offsets.push(out.len() as u32);
        for (i, val) in offsets.iter().enumerate() {
            out[index_offset + i * 4..index_offset + (i + 1) * 4]
                .copy_from_slice(&val.to_le_bytes());
        }
        out
    }

    fn build_ps1_pbp(raw_disc: &[u8], compress: bool) -> Vec<u8> {
        let mut pbp = vec![0u8; 40];
        pbp[..4].copy_from_slice(PBP_MAGIC);
        let psar_offset = 40u32;
        pbp[8 + 7 * 4..8 + 8 * 4].copy_from_slice(&psar_offset.to_le_bytes());

        // PSISOIMG0000 block (0x100000 header + compressed data).
        let mut psar = vec![0u8; 0x10_0000];
        psar[..12].copy_from_slice(PSISO_MAGIC);
        let mut data = Vec::new();
        for (idx, chunk) in raw_disc.chunks(PBP_RAW_BLOCK_BYTES).enumerate() {
            let mut full = vec![0u8; PBP_RAW_BLOCK_BYTES];
            full[..chunk.len()].copy_from_slice(chunk);
            let rel_off = data.len() as u32;
            let stored = if compress {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(&full).unwrap();
                enc.finish().unwrap()
            } else {
                full
            };
            let entry_at = 0x4000 + idx * 32;
            psar[entry_at..entry_at + 4].copy_from_slice(&rel_off.to_le_bytes());
            psar[entry_at + 4..entry_at + 8].copy_from_slice(&(stored.len() as u32).to_le_bytes());
            data.extend_from_slice(&stored);
        }
        pbp.extend_from_slice(&psar);
        pbp.extend_from_slice(&data);
        pbp
    }

    #[test]
    fn hashes_ps1_cso_and_pbp_matching_iso() {
        let dir = tempfile::tempdir().unwrap();
        let mut exe = b"PS-X EXE".to_vec();
        exe.resize(2048 + 512, 0xCC);
        exe[28..32].copy_from_slice(&200u32.to_le_bytes());
        let image = iso(&[
            ("SYSTEM.CNF", b"BOOT = cdrom:\\SLUS_123.45;1\n"),
            ("SLUS_123.45", &exe),
        ]);
        let iso_path = dir.path().join("ps1.iso");
        std::fs::write(&iso_path, &image).unwrap();
        let want = hash_file(Method::PlayStation, &iso_path).unwrap();

        let cso_path = dir.path().join("ps1.cso");
        std::fs::write(&cso_path, build_cso(&image, true)).unwrap();
        assert_eq!(hash_file(Method::PlayStation, &cso_path).unwrap(), want);

        let raw = raw_mode2(&image);
        let pbp_comp = dir.path().join("ps1_comp.pbp");
        std::fs::write(&pbp_comp, build_ps1_pbp(&raw, true)).unwrap();
        assert_eq!(hash_file(Method::PlayStation, &pbp_comp).unwrap(), want);

        let pbp_raw = dir.path().join("ps1_raw.pbp");
        std::fs::write(&pbp_raw, build_ps1_pbp(&raw, false)).unwrap();
        assert_eq!(hash_file(Method::PlayStation, &pbp_raw).unwrap(), want);
    }

    #[test]
    fn hashes_psp_pbp_param_sfo_and_data_psp() {
        let dir = tempfile::tempdir().unwrap();
        let sfo = b"\0PSF\x01\x01\x00\x00test-sfo";
        let data_psp = b"~PSPexecutable-payload";
        let mut pbp = vec![0u8; 40];
        pbp[..4].copy_from_slice(PBP_MAGIC);
        let sfo_off = 40u32;
        let psp_off = sfo_off + sfo.len() as u32;
        let psar_off = psp_off + data_psp.len() as u32;
        // offsets[0] = sfo, [1..6] = psp_off, [6] = psp_off, [7] = psar_off
        let offsets = [
            sfo_off, psp_off, psp_off, psp_off, psp_off, psp_off, psp_off, psar_off,
        ];
        for (i, off) in offsets.iter().enumerate() {
            pbp[8 + i * 4..12 + i * 4].copy_from_slice(&off.to_le_bytes());
        }
        pbp.extend_from_slice(sfo);
        pbp.extend_from_slice(data_psp);

        let path = dir.path().join("EBOOT.PBP");
        std::fs::write(&path, &pbp).unwrap();
        let mut expected = Md5::new();
        expected.update(sfo);
        expected.update(data_psp);
        let want: String = expected
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hash_file(Method::Psp, &path).unwrap(), want);
    }
}
