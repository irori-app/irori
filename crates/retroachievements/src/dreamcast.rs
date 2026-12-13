//! Pure-Rust rcheevos-compatible Sega Dreamcast hasher (`Method::Dreamcast`,
//! console `id = 40`) for `.gdi` track sheets and GD-ROM `.chd` track 3
//! (and plain ISO/CUE tracks).
//!
//! Follows rcheevos' Dreamcast algorithm:
//! 1. Read `IP.BIN` (sector 0 of the high-density data track, track 3 on GD-ROM)
//!    and verify the `"SEGA SEGAKATANA "` signature.
//! 2. Hash the 256-byte `IP.BIN` metadata header (`0x00..0x100`).
//! 3. Read the boot executable filename at `IP.BIN[0x60..0x70]` (defaulting to
//!    `1ST_READ.BIN`), locate it in the ISO 9660 filesystem (handling GD-ROM
//!    disc-absolute LBA offsets such as 45000 or 45150), and hash its contents.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use md5::{Digest as _, Md5};

use crate::disc::{SECTOR, SectorSource, Track, extension};

const DC_MAGIC: &[u8; 16] = b"SEGA SEGAKATANA ";
const IP_HASH_LEN: usize = 256;
const MAX_BOOT_BYTES: usize = 64 * 1024 * 1024;
const GDROM_BASE_CANDIDATES: [u32; 3] = [45000, 45150, 0];

#[derive(Debug, Clone)]
struct GdiTrack {
    number: u32,
    start_lba: u32,
    track_type: u32,
    sector_size: u32,
    file: PathBuf,
}

struct GdiTrackSource {
    file: File,
    stride: u64,
    data_offset: u64,
}

impl SectorSource for GdiTrackSource {
    fn sector(&mut self, lba: u32) -> Result<[u8; SECTOR]> {
        let pos = u64::from(lba)
            .checked_mul(self.stride)
            .and_then(|v| v.checked_add(self.data_offset))
            .context("Dreamcast GDI sector offset overflow")?;
        self.file.seek(SeekFrom::Start(pos))?;
        let mut buf = [0u8; SECTOR];
        self.file
            .read_exact(&mut buf)
            .with_context(|| format!("reading Dreamcast GDI sector {lba}"))?;
        Ok(buf)
    }
}

/// Compute the RetroAchievements MD5 digest for a Dreamcast `.gdi` or disc image.
pub(crate) fn hash_dreamcast(path: &Path) -> Result<Vec<u8>> {
    if extension(path) == "gdi" {
        let gdi_track = select_gdi_data_track(path)?;
        let (stride, data_offset) = match gdi_track.sector_size {
            2352 => (2352u64, 16u64),
            2048 => (2048u64, 0u64),
            other => bail!("unsupported Dreamcast GDI sector size {other}"),
        };
        let file = File::open(&gdi_track.file)
            .with_context(|| format!("could not open {}", gdi_track.file.display()))?;
        let mut track = Track::from_source(Box::new(GdiTrackSource {
            file,
            stride,
            data_offset,
        }));
        return hash_track_with_base(&mut track, Some(gdi_track.start_lba));
    }
    let mut track = Track::open(path)?;
    hash_track(&mut track)
}

/// Compute the Dreamcast RetroAchievements MD5 digest from an already opened
/// [`Track`] (such as a GD-ROM `.chd` whose data track 3 is selected).
pub(crate) fn hash_track(track: &mut Track) -> Result<Vec<u8>> {
    hash_track_with_base(track, None)
}

fn hash_track_with_base(track: &mut Track, known_base_lba: Option<u32>) -> Result<Vec<u8>> {
    let ip_sector = track.sector(0)?;
    if ip_sector.get(..16) != Some(DC_MAGIC.as_slice()) {
        bail!("the disc is not a Dreamcast image (missing SEGA SEGAKATANA header)");
    }
    let ip_meta = ip_sector
        .get(..IP_HASH_LEN)
        .context("Dreamcast IP.BIN sector truncated")?;
    let boot_name = ip_sector
        .get(0x60..0x70)
        .map(|b| {
            String::from_utf8_lossy(b)
                .trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace())
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "1ST_READ.BIN".to_string());

    let pvd = track.sector(16)?;
    if pvd.get(1..6) != Some(b"CD001".as_slice()) {
        bail!("Dreamcast data track has no ISO 9660 volume descriptor");
    }
    let root_rec = pvd
        .get(156..190)
        .context("Dreamcast PVD root record truncated")?;
    let root_lba = le32(root_rec, 2)?;
    let root_size = le32(root_rec, 10)?;

    let base_lba = detect_base_lba(track, root_lba, known_base_lba)?;
    let rel_root_lba = root_lba
        .checked_sub(base_lba)
        .context("Dreamcast root directory LBA precedes track start")?;

    let (file_lba, file_size) = find_file_in_root(track, rel_root_lba, root_size, &boot_name)?
        .with_context(|| format!("Dreamcast disc has no {boot_name}"))?;
    let file_size = file_size as usize;
    if file_size == 0 || file_size > MAX_BOOT_BYTES {
        bail!("Dreamcast boot binary {boot_name} size ({file_size}) out of bounds");
    }
    let rel_file_lba = file_lba
        .checked_sub(base_lba)
        .context("Dreamcast boot binary LBA precedes track start")?;

    let mut h = Md5::new();
    h.update(ip_meta);
    let mut remaining = file_size;
    let mut cur_lba = rel_file_lba;
    while remaining > 0 {
        let sec = track.sector(cur_lba)?;
        let take = remaining.min(SECTOR);
        if let Some(chunk) = sec.get(..take) {
            h.update(chunk);
        }
        remaining -= take;
        cur_lba = cur_lba
            .checked_add(1)
            .context("Dreamcast boot binary LBA overflow")?;
    }
    Ok(h.finalize().to_vec())
}

fn detect_base_lba(track: &mut Track, root_lba: u32, known_base: Option<u32>) -> Result<u32> {
    if let Some(base) = known_base {
        if root_lba >= base && is_iso_root_dir(track, root_lba - base, root_lba) {
            return Ok(base);
        }
        if base != 0 && is_iso_root_dir(track, root_lba, root_lba) {
            return Ok(0);
        }
        if root_lba >= base {
            return Ok(base);
        }
        return Ok(0);
    }
    for base in GDROM_BASE_CANDIDATES {
        if let Some(rel) = root_lba.checked_sub(base)
            && is_iso_root_dir(track, rel, root_lba)
        {
            return Ok(base);
        }
    }
    Ok(if root_lba >= 45000 { 45000 } else { 0 })
}

/// Check whether `track.sector(rel_lba)` starts with a valid ISO 9660 `.` entry
/// pointing back to `expected_abs_lba`.
fn is_iso_root_dir(track: &mut Track, rel_lba: u32, expected_abs_lba: u32) -> bool {
    let Ok(sec) = track.sector(rel_lba) else {
        return false;
    };
    let len = sec[0] as usize;
    if !(34..=SECTOR).contains(&len) {
        return false;
    }
    let name_len = sec[32] as usize;
    let lba = le32(&sec, 2).unwrap_or(0);
    name_len == 1 && sec.get(33) == Some(&0) && lba == expected_abs_lba
}

fn find_file_in_root(
    track: &mut Track,
    rel_root_lba: u32,
    root_size: u32,
    target: &str,
) -> Result<Option<(u32, u32)>> {
    let sectors = (root_size as usize).div_ceil(SECTOR).clamp(1, 64);
    for n in 0..sectors as u32 {
        let sec = track.sector(rel_root_lba + n)?;
        let mut at = 0usize;
        while at < SECTOR {
            let Some(&len_byte) = sec.get(at) else {
                break;
            };
            let len = len_byte as usize;
            if len == 0 || len < 34 || at + len > SECTOR {
                break;
            }
            let Some(rec) = sec.get(at..at + len) else {
                break;
            };
            let name_len = rec.get(32).copied().unwrap_or(0) as usize;
            if 33 + name_len <= len
                && let Some(raw_name) = rec.get(33..33 + name_len)
            {
                let entry = String::from_utf8_lossy(raw_name);
                let entry = entry.split(';').next().unwrap_or_default();
                let entry = entry.strip_suffix('.').unwrap_or(entry);
                let is_dir = (rec.get(25).copied().unwrap_or(0) & 2) != 0;
                if !is_dir && entry.eq_ignore_ascii_case(target) {
                    return Ok(Some((le32(rec, 2)?, le32(rec, 10)?)));
                }
            }
            at += len;
        }
    }
    Ok(None)
}

fn select_gdi_data_track(gdi_path: &Path) -> Result<GdiTrack> {
    let text = std::fs::read_to_string(gdi_path)
        .with_context(|| format!("could not read {}", gdi_path.display()))?;
    let dir = gdi_path.parent().unwrap_or(Path::new(""));
    let mut tracks = Vec::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || (idx == 0 && line.chars().all(|c| c.is_ascii_digit())) {
            continue;
        }
        if let Some(track) = parse_gdi_line(line, dir) {
            tracks.push(track);
        }
    }
    // GD-ROM high-density data track is track 3 (type 4); fallback to last data track.
    tracks
        .iter()
        .find(|t| t.number >= 3 && t.track_type == 4)
        .or_else(|| tracks.iter().rev().find(|t| t.track_type == 4))
        .cloned()
        .context("GDI sheet contains no Dreamcast data track")
}

fn parse_gdi_line(line: &str, dir: &Path) -> Option<GdiTrack> {
    let mut parts = line.split_whitespace();
    let number: u32 = parts.next()?.parse().ok()?;
    let start_lba: u32 = parts.next()?.parse().ok()?;
    let track_type: u32 = parts.next()?.parse().ok()?;
    let sector_size: u32 = parts.next()?.parse().ok()?;

    // Re-parse the filename token after the 4 numeric fields so quoted spaces work.
    let rest = skip_n_tokens(line, 4)?;
    let filename = if let Some(after_quote) = rest.strip_prefix('"') {
        let end = after_quote.find('"')?;
        after_quote.get(..end)?
    } else {
        rest.split_whitespace().next()?
    };
    if filename.is_empty() {
        return None;
    }
    Some(GdiTrack {
        number,
        start_lba,
        track_type,
        sector_size,
        file: dir.join(filename),
    })
}

fn skip_n_tokens(s: &str, count: usize) -> Option<&str> {
    let mut rest = s.trim_start();
    for _ in 0..count {
        let ws = rest.find(char::is_whitespace)?;
        rest = rest.get(ws..)?.trim_start();
    }
    Some(rest)
}

fn le32(buf: &[u8], at: usize) -> Result<u32> {
    let slice = buf
        .get(at..at + 4)
        .with_context(|| format!("short Dreamcast record at offset {at}"))?;
    let bytes: [u8; 4] = slice.try_into().context("4-byte u32 slice")?;
    Ok(u32::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::{Method, hash_disc, hash_file};

    fn iso_record(name: &str, lba: u32, size: u32, is_dir: bool) -> Vec<u8> {
        let mut r = vec![0u8; 33 + name.len() + (name.len() + 1) % 2];
        r[0] = r.len() as u8;
        r[2..6].copy_from_slice(&lba.to_le_bytes());
        r[10..14].copy_from_slice(&size.to_le_bytes());
        r[25] = if is_dir { 2 } else { 0 };
        r[32] = name.len() as u8;
        r[33..33 + name.len()].copy_from_slice(name.as_bytes());
        r
    }

    fn build_gdrom_track3(base_lba: u32, boot_name: &str, boot_data: &[u8]) -> (Vec<u8>, String) {
        let mut sectors = vec![[0u8; SECTOR]; 22];
        // Sector 0: IP.BIN
        sectors[0][..16].copy_from_slice(DC_MAGIC);
        sectors[0][0x10..0x20].copy_from_slice(b"SEGA ENTERPRISES");
        sectors[0][0x60..0x60 + boot_name.len()].copy_from_slice(boot_name.as_bytes());

        // Sector 16: ISO 9660 PVD with disc-absolute LBAs (base_lba + rel)
        let root_abs = base_lba + 18;
        let file_abs = base_lba + 19;
        sectors[16][0] = 1;
        sectors[16][1..6].copy_from_slice(b"CD001");
        let root = iso_record("\0", root_abs, SECTOR as u32, true);
        sectors[16][156..156 + 34].copy_from_slice(&root[..34]);

        // Sector 18: root directory with `.` self-entry and boot file entry
        let mut at = 0usize;
        for rec in [
            iso_record("\0", root_abs, SECTOR as u32, true),
            iso_record(
                &format!("{boot_name};1"),
                file_abs,
                boot_data.len() as u32,
                false,
            ),
        ] {
            sectors[18][at..at + rec.len()].copy_from_slice(&rec);
            at += rec.len();
        }

        // Sector 19+: boot binary
        for (i, chunk) in boot_data.chunks(SECTOR).enumerate() {
            sectors[19 + i][..chunk.len()].copy_from_slice(chunk);
        }

        let mut expected = Md5::new();
        expected.update(&sectors[0][..IP_HASH_LEN]);
        expected.update(boot_data);
        let hex: String = expected
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        (sectors.concat(), hex)
    }

    fn raw_mode1(cooked: &[u8]) -> Vec<u8> {
        cooked
            .chunks(SECTOR)
            .flat_map(|chunk| {
                let mut raw = vec![0u8; 2352];
                raw[15] = 1;
                raw[16..16 + chunk.len()].copy_from_slice(chunk);
                raw
            })
            .collect()
    }

    struct MemTrack(Vec<[u8; SECTOR]>);
    impl SectorSource for MemTrack {
        fn sector(&mut self, lba: u32) -> Result<[u8; SECTOR]> {
            self.0
                .get(lba as usize)
                .copied()
                .context("sector out of range")
        }
    }

    #[test]
    fn hashes_dreamcast_gdi_and_chd_track3_with_gdrom_lba_offset() {
        let dir = tempfile::tempdir().unwrap();
        let boot = vec![0x42u8; 3000];
        let (track3_cooked, want) = build_gdrom_track3(45000, "1ST_READ.BIN", &boot);

        // .gdi with raw 2352-byte track03.bin and quoted filename
        let track3_path = dir.path().join("track 03.bin");
        std::fs::write(&track3_path, raw_mode1(&track3_cooked)).unwrap();
        let gdi_path = dir.path().join("sonic.gdi");
        std::fs::write(
            &gdi_path,
            "3\n1 0 4 2352 track01.bin 0\n2 450 0 2352 track02.raw 0\n3 45000 4 2352 \"track 03.bin\" 0\n",
        )
        .unwrap();
        assert_eq!(hash_file(Method::Dreamcast, &gdi_path).unwrap(), want);

        // Simulated CHD track 3 (no base_lba passed; auto-detects 45000 from `.` record)
        let sectors: Vec<[u8; SECTOR]> = track3_cooked
            .chunks(SECTOR)
            .map(|c| {
                let mut s = [0u8; SECTOR];
                s[..c.len()].copy_from_slice(c);
                s
            })
            .collect();
        let mut track = Track::from_source(Box::new(MemTrack(sectors)));
        assert_eq!(hash_disc(Method::Dreamcast, &mut track).unwrap(), want);
    }
}
