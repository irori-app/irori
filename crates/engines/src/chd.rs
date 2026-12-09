//! Minimal read-only CHD (Compressed Hunks of Data) v5 reader for disc
//! identification and RetroAchievements hashing.
//!
//! Parses the 124-byte CHD v5 header, metadata chain (`CHT2`, `CHTR`, `CHGD`,
//! `DVD `), and v5 hunk map (uncompressed or Huffman+RLE compressed), then
//! decompresses only the requested hunks on demand (`zlib`, `lzma`, `zstd`,
//! `cdzl`, `cdlz`, `cdzs`, uncompressed, and self-references). Audio-only
//! FLAC (`cdfl`) hunks are skipped because track metadata directs reads to
//! the first data track.
//!
//! Every length, offset, and allocation is bounded so truncated or hostile
//! files fail cleanly without panicking or exhausting memory. Blocking.

#[cfg(any(test, feature = "test-support"))]
pub mod builder;
mod codecs;
mod map;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result, bail};

use map::{COMP_NONE, COMP_PARENT, COMP_SELF, COMP_TYPE_0, COMP_TYPE_3, MapEntry};

/// Standard user-data sector size on CD-ROM and DVD images.
pub const SECTOR: usize = 2048;

pub(crate) const CHD_MAGIC: &[u8; 8] = b"MComprHD";
pub(crate) const V5_HEADER_LEN: u32 = 124;
pub(crate) const CD_RAW_SECTOR: usize = 2352;
pub(crate) const CD_FRAME_SIZE: usize = 2448;
const CD_TRACK_PADDING: u32 = 4;

const MAX_HUNK_BYTES: u32 = 1024 * 1024;
const MAX_HUNKS: u32 = 500_000;
const MAX_META_ENTRIES: usize = 256;
const MAX_META_BYTES: usize = 64 * 1024;
const MAX_CACHED_HUNKS: usize = 8;

/// Sector layout of the data track inside a CHD image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    /// 2048-byte cooked sectors (DVD / `MODE1` / `MODE2_FORM1`).
    Cooked,
    /// 2352-byte raw CD Mode 1 sectors (user data at offset 16).
    Mode1Raw,
    /// 2352-byte raw CD Mode 2 sectors (user data at offset 24).
    Mode2Raw,
    /// 2336-byte headerless Mode 2 sectors (user data at offset 8).
    Mode2,
}

impl TrackKind {
    pub(crate) fn data_offset(self) -> usize {
        match self {
            Self::Cooked => 0,
            Self::Mode1Raw => 16,
            Self::Mode2Raw => 24,
            Self::Mode2 => 8,
        }
    }
}

/// One CD/GD-ROM track parsed from CHD `CHT2`/`CHTR`/`CHGD` metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInfo {
    pub number: u32,
    pub is_audio: bool,
    pub kind: TrackKind,
    /// First CHD frame holding INDEX 01 (LBA 0 of this track).
    pub data_start_frame: u32,
    pub frames: u32,
}

/// An opened CHD v5 disc image ready for random-access sector reads.
pub struct ChdDisc {
    file: File,
    compressors: [[u8; 4]; 4],
    hunk_bytes: u32,
    unit_bytes: u32,
    map: Vec<MapEntry>,
    tracks: Vec<TrackInfo>,
    is_gdrom: bool,
    is_dvd: bool,
    data_start_frame: u32,
    data_kind: TrackKind,
    hunk_cache: HashMap<u32, Vec<u8>>,
}

impl ChdDisc {
    /// Open a CHD v5 file and parse its header, metadata, and hunk map.
    pub fn open(path: &Path) -> Result<Self> {
        let mut file =
            File::open(path).with_context(|| format!("opening CHD {}", path.display()))?;
        let file_len = file
            .metadata()
            .with_context(|| format!("reading metadata of {}", path.display()))?
            .len();

        let mut hdr = [0u8; V5_HEADER_LEN as usize];
        file.read_exact(&mut hdr).context("CHD header truncated")?;
        if hdr.get(..8) != Some(CHD_MAGIC.as_slice()) {
            bail!("not a CHD file");
        }
        let header_len = map::be_u32(&hdr, 8)?;
        let version = map::be_u32(&hdr, 12)?;
        if version != 5 || header_len != V5_HEADER_LEN {
            bail!("unsupported CHD version {version}");
        }

        let mut compressors = [[0u8; 4]; 4];
        for (i, slot) in compressors.iter_mut().enumerate() {
            let at = 16 + i * 4;
            let bytes = hdr.get(at..at + 4).context("CHD compressor slice")?;
            slot.copy_from_slice(bytes);
        }
        let logical_bytes = map::be_u64(&hdr, 32)?;
        let map_offset = map::be_u64(&hdr, 40)?;
        let meta_offset = map::be_u64(&hdr, 48)?;
        let hunk_bytes = map::be_u32(&hdr, 56)?;
        let unit_bytes = map::be_u32(&hdr, 60)?;

        if hunk_bytes == 0
            || hunk_bytes > MAX_HUNK_BYTES
            || unit_bytes == 0
            || !hunk_bytes.is_multiple_of(unit_bytes)
        {
            bail!("invalid CHD hunk/unit geometry ({hunk_bytes}/{unit_bytes})");
        }
        let total_hunks_u64 = logical_bytes.div_ceil(u64::from(hunk_bytes));
        let total_hunks = u32::try_from(total_hunks_u64)
            .ok()
            .filter(|&n| n > 0 && n <= MAX_HUNKS)
            .context("CHD hunk count out of bounds")?;

        let (tracks, is_gdrom, is_dvd) = parse_metadata(&mut file, file_len, meta_offset)?;
        let (data_start_frame, data_kind) = select_data_track(&tracks, is_gdrom, unit_bytes);

        let compressed = compressors[0] != [0; 4];
        let entries = if compressed {
            map::read_v5_compressed_map(
                &mut file,
                file_len,
                map_offset,
                total_hunks,
                hunk_bytes,
                unit_bytes,
            )?
        } else {
            map::read_v5_uncompressed_map(&mut file, file_len, map_offset, total_hunks, hunk_bytes)?
        };

        Ok(Self {
            file,
            compressors,
            hunk_bytes,
            unit_bytes,
            map: entries,
            tracks,
            is_gdrom,
            is_dvd,
            data_start_frame,
            data_kind,
            hunk_cache: HashMap::new(),
        })
    }

    /// Inspect only the CHD v5 header and metadata without decoding the hunk
    /// map. Fast path for recognizing Dreamcast GD-ROM (`CHGD`) images.
    pub fn is_gdrom_quick(path: &Path) -> bool {
        let Ok(mut file) = File::open(path) else {
            return false;
        };
        let Ok(file_len) = file.metadata().map(|m| m.len()) else {
            return false;
        };
        let mut hdr = [0u8; V5_HEADER_LEN as usize];
        if file.read_exact(&mut hdr).is_err() || hdr.get(..8) != Some(CHD_MAGIC.as_slice()) {
            return false;
        }
        let Ok(header_len) = map::be_u32(&hdr, 8) else {
            return false;
        };
        let Ok(version) = map::be_u32(&hdr, 12) else {
            return false;
        };
        if version != 5 || header_len != V5_HEADER_LEN {
            return false;
        }
        let Ok(meta_offset) = map::be_u64(&hdr, 48) else {
            return false;
        };
        parse_metadata(&mut file, file_len, meta_offset).is_ok_and(|(_, gdrom, _)| gdrom)
    }

    /// Whether the CHD metadata carries GD-ROM (`CHGD`) tracks (Dreamcast).
    pub fn is_gdrom(&self) -> bool {
        self.is_gdrom
    }

    /// Whether the CHD metadata declares a DVD image (`DVD `).
    pub fn is_dvd(&self) -> bool {
        self.is_dvd
    }

    /// Parsed track metadata, empty for DVD or raw images.
    pub fn tracks(&self) -> &[TrackInfo] {
        &self.tracks
    }

    /// Read the 2048-byte user data of sector `lba` on the selected data track.
    pub fn sector(&mut self, lba: u32) -> Result<[u8; SECTOR]> {
        let frame = self
            .data_start_frame
            .checked_add(lba)
            .context("CHD sector LBA overflow")?;
        let units_per_hunk = self.hunk_bytes / self.unit_bytes;
        let hunk_num = frame / units_per_hunk;
        let unit_in_hunk = (frame % units_per_hunk) as usize;
        let unit_bytes = self.unit_bytes as usize;
        let data_offset = self.data_kind.data_offset();

        let hunk = self.read_hunk(hunk_num, 0)?;
        let start = unit_in_hunk
            .checked_mul(unit_bytes)
            .and_then(|o| o.checked_add(data_offset))
            .context("CHD unit offset overflow")?;
        let end = start
            .checked_add(SECTOR)
            .context("CHD sector end overflow")?;
        let slice = hunk
            .get(start..end)
            .context("CHD hunk shorter than sector")?;
        let mut out = [0u8; SECTOR];
        out.copy_from_slice(slice);
        Ok(out)
    }

    /// Read `size` bytes starting at sector `lba` of the selected data track.
    pub fn read_bytes(&mut self, lba: u32, size: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(size);
        let mut cur = lba;
        while out.len() < size {
            let sec = self.sector(cur)?;
            let take = (size - out.len()).min(SECTOR);
            if let Some(chunk) = sec.get(..take) {
                out.extend_from_slice(chunk);
            }
            cur = cur.checked_add(1).context("CHD LBA overflow")?;
        }
        Ok(out)
    }

    fn read_hunk(&mut self, hunk_num: u32, depth: usize) -> Result<&[u8]> {
        if depth > 4 {
            bail!("CHD self-reference chain too deep");
        }
        if self.hunk_cache.contains_key(&hunk_num) {
            return self
                .hunk_cache
                .get(&hunk_num)
                .map(Vec::as_slice)
                .context("cached CHD hunk missing");
        }
        let entry = *self
            .map
            .get(hunk_num as usize)
            .context("CHD hunk index out of range")?;

        let decoded = match entry.compression {
            COMP_SELF => {
                let target = u32::try_from(entry.offset).context("CHD self hunk out of range")?;
                if target == hunk_num {
                    bail!("CHD self-referencing hunk loop");
                }
                self.read_hunk(target, depth + 1)?.to_vec()
            }
            COMP_PARENT => bail!("CHD delta/parent images are not supported"),
            COMP_NONE => {
                if entry.length == 0 {
                    vec![0u8; self.hunk_bytes as usize]
                } else {
                    let mut buf = vec![0u8; self.hunk_bytes as usize];
                    self.file.seek(SeekFrom::Start(entry.offset))?;
                    self.file.read_exact(&mut buf)?;
                    buf
                }
            }
            c @ COMP_TYPE_0..=COMP_TYPE_3 => {
                let codec = self
                    .compressors
                    .get(c as usize)
                    .copied()
                    .context("CHD codec index out of range")?;
                let comp_len = usize::try_from(entry.length)
                    .ok()
                    .filter(|&n| n <= MAX_HUNK_BYTES as usize * 2)
                    .context("CHD compressed hunk too large")?;
                let mut src = vec![0u8; comp_len];
                self.file.seek(SeekFrom::Start(entry.offset))?;
                self.file.read_exact(&mut src)?;
                codecs::decompress_hunk(codec, &src, self.hunk_bytes as usize)?
            }
            other => bail!("unsupported CHD map compression type {other}"),
        };

        if self.hunk_cache.len() >= MAX_CACHED_HUNKS {
            self.hunk_cache.clear();
        }
        self.hunk_cache.insert(hunk_num, decoded);
        self.hunk_cache
            .get(&hunk_num)
            .map(Vec::as_slice)
            .context("inserted CHD hunk missing")
    }
}

fn select_data_track(tracks: &[TrackInfo], is_gdrom: bool, unit_bytes: u32) -> (u32, TrackKind) {
    if is_gdrom
        && let Some(t) = tracks
            .iter()
            .find(|t| t.number >= 3 && !t.is_audio)
            .or_else(|| tracks.iter().find(|t| !t.is_audio))
    {
        return (t.data_start_frame, t.kind);
    }
    if let Some(t) = tracks.iter().find(|t| !t.is_audio) {
        return (t.data_start_frame, t.kind);
    }
    if unit_bytes == CD_FRAME_SIZE as u32 {
        (0, TrackKind::Mode1Raw)
    } else {
        (0, TrackKind::Cooked)
    }
}

fn parse_metadata(
    file: &mut File,
    file_len: u64,
    mut offset: u64,
) -> Result<(Vec<TrackInfo>, bool, bool)> {
    let mut tracks = Vec::new();
    let mut is_gdrom = false;
    let mut is_dvd = false;
    let mut chd_frame = 0u32;

    for _ in 0..MAX_META_ENTRIES {
        if offset == 0 {
            break;
        }
        if offset.saturating_add(16) > file_len {
            bail!("CHD metadata offset out of bounds");
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut hdr = [0u8; 16];
        file.read_exact(&mut hdr)?;
        let tag = [hdr[0], hdr[1], hdr[2], hdr[3]];
        let len = ((hdr[5] as usize) << 16) | ((hdr[6] as usize) << 8) | (hdr[7] as usize);
        let next = map::be_u64(&hdr, 8)?;
        if len > MAX_META_BYTES || offset.saturating_add(16 + len as u64) > file_len {
            bail!("CHD metadata length out of bounds");
        }
        if matches!(&tag, b"CHT2" | b"CHTR" | b"CHGD" | b"DVD ") {
            let mut data = vec![0u8; len];
            file.read_exact(&mut data)?;
            if &tag == b"DVD " {
                is_dvd = true;
            } else {
                if &tag == b"CHGD" {
                    is_gdrom = true;
                }
                let text = String::from_utf8_lossy(&data);
                if let Some(track) = parse_track_meta(&text, chd_frame) {
                    let padded = track.frames.div_ceil(CD_TRACK_PADDING) * CD_TRACK_PADDING;
                    chd_frame = chd_frame.saturating_add(padded);
                    tracks.push(track);
                }
            }
        }
        if next == offset {
            break;
        }
        offset = next;
    }

    Ok((tracks, is_gdrom, is_dvd))
}

fn parse_track_meta(text: &str, chd_frame: u32) -> Option<TrackInfo> {
    let text = text.trim_end_matches('\0').trim();
    let mut number = 0u32;
    let mut track_type = "";
    let mut frames = 0u32;
    let mut pregap = 0u32;
    let mut pgtype = "";

    for token in text.split_whitespace() {
        let Some((k, v)) = token.split_once(':') else {
            continue;
        };
        match k {
            "TRACK" => number = v.parse().ok()?,
            "TYPE" => track_type = v,
            "FRAMES" => frames = v.parse().ok()?,
            "PREGAP" => pregap = v.parse().unwrap_or(0),
            "PGTYPE" => pgtype = v,
            _ => {}
        }
    }
    if number == 0 || frames == 0 {
        return None;
    }
    let is_audio = track_type.eq_ignore_ascii_case("AUDIO");
    let kind = match track_type {
        "MODE1_RAW" => TrackKind::Mode1Raw,
        "MODE2_RAW" | "MODE2_FORM_MIX" => TrackKind::Mode2Raw,
        "MODE2" => TrackKind::Mode2,
        _ => TrackKind::Cooked,
    };
    let pregap_in_file = if pgtype.starts_with('V') || pgtype.starts_with('v') {
        0
    } else {
        pregap
    };
    Some(TrackInfo {
        number,
        is_audio,
        kind,
        data_start_frame: chd_frame.saturating_add(pregap_in_file),
        frames,
    })
}
