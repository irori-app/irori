//! Content-based system detection for container and disc formats when the
//! parent folder does not identify a console:
//!
//! - RVZ/WIA headers (`RVZ\x01`/`WIA\x01`, disc type at `0x48`, GameCube/Wii
//!   magic at `0x74`/`0x70`);
//! - `.zip` and `.7z` archives (reads only the file list without extracting,
//!   peeking at most 512 bytes for a single ambiguous `.bin` inside a `.zip`);
//! - `.chd`, `.iso`, `.bin`/`.img`, and `.cue` disc images (Sega CD, Saturn,
//!   Dreamcast, 3DO, CD-i, PC Engine CD, PC-FX, Neo Geo CD, PlayStation 1/2/3, PSP).
//!
//! Blocking I/O; run on the blocking pool.

use std::fs::File;
use std::io::{BufReader, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use crate::chd::{ChdDisc, SECTOR, TrackKind};
use crate::systems::{self, System};

const MAX_ARCHIVE_ENTRIES: usize = 1024;
const MAX_ISO_DIR_BYTES: usize = 256 * 1024;
const MAX_SYSTEM_CNF_BYTES: usize = 2048;
const CD_RAW_SECTOR: u64 = 2352;
const CD_SYNC: [u8; 12] = [
    0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0,
];

/// Identify a GameCube or Wii disc from its RVZ/WIA file header (fits inside
/// the 512-byte header read).
pub fn detect_rvz_wia(header: &[u8]) -> Option<&'static System> {
    if !matches!(header.get(0..4), Some(b"RVZ\x01" | b"WIA\x01")) {
        return None;
    }
    if header.get(0x74..0x78) == Some(&[0xc2, 0x33, 0x9f, 0x3d]) {
        return systems::get("gamecube");
    }
    if header.get(0x70..0x74) == Some(&[0x5d, 0x1c, 0x9e, 0xa3]) {
        return systems::get("wii");
    }
    let disc_type = header
        .get(0x48..0x4c)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_be_bytes)?;
    match disc_type {
        1 => systems::get("gamecube"),
        2 => systems::get("wii"),
        _ => None,
    }
}

/// Identify a `.zip` or `.7z` archive outside a known system folder by looking
/// at its file list without extracting. Returns `Some` only when the archive
/// holds a single ROM file whose system is unambiguous (or disambiguated by a
/// 512-byte header peek inside a `.zip`). Multi-file archives stay `None` so
/// unrelated zips never turn into false-positive arcade games.
pub fn detect_archive(path: &Path, ext: &str) -> Option<&'static System> {
    match ext {
        "zip" => detect_zip(path),
        "7z" => detect_7z(path),
        _ => None,
    }
}

fn is_archive_ignorable(entry_name: &str) -> bool {
    if entry_name.is_empty() || entry_name.ends_with('/') || entry_name.ends_with('\\') {
        return true;
    }
    let lower = entry_name.to_ascii_lowercase();
    if lower.starts_with("__macosx/") || lower.contains("/__macosx/") {
        return true;
    }
    let base = entry_name.rsplit(['/', '\\']).next().unwrap_or(entry_name);
    if base.starts_with('.') {
        return true;
    }
    matches!(
        base.rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .as_deref(),
        Some(
            "txt"
                | "nfo"
                | "md"
                | "diz"
                | "xml"
                | "json"
                | "jpg"
                | "jpeg"
                | "png"
                | "webp"
                | "gif"
                | "pdf"
                | "url"
                | "htm"
                | "html"
        )
    )
}

fn detect_zip(path: &Path) -> Option<&'static System> {
    let file = File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).ok()?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        return None;
    }
    let mut single: Option<(usize, String)> = None;
    for i in 0..zip.len() {
        let name = zip.name_for_index(i)?.ok()?.into_owned();
        if is_archive_ignorable(&name) {
            continue;
        }
        if single.is_some() {
            return None;
        }
        single = Some((i, name));
    }
    let (idx, entry_name) = single?;
    let file_name = entry_name.rsplit(['/', '\\']).next()?;
    let candidates = systems::by_file_name(file_name);
    let inner_ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    let read_inner_header = |zip: &mut zip::ZipArchive<BufReader<File>>| -> Option<Vec<u8>> {
        let mut entry = zip.by_index(idx).ok()?;
        let mut buf = vec![0u8; 512];
        let mut filled = 0usize;
        while filled < buf.len() {
            let n = entry.read(&mut buf[filled..]).ok()?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        buf.truncate(filled);
        Some(buf)
    };

    match candidates.as_slice() {
        [] => None,
        [one] if one.headers.is_empty() || !systems::needs_sniff(&inner_ext) => {
            if !one.not_headers.is_empty()
                && let Some(hdr) = read_inner_header(&mut zip)
                && one.not_headers.iter().any(|r| r.matches(&hdr))
            {
                return None;
            }
            Some(*one)
        }
        _ => {
            let hdr = read_inner_header(&mut zip)?;
            let picked = detect_rvz_wia(&hdr)
                .filter(|s| candidates.contains(s))
                .or_else(|| systems::match_header_candidates(&candidates, &hdr))
                .or_else(|| {
                    (candidates.len() == 1)
                        .then(|| candidates.first().copied())
                        .flatten()
                })?;
            if picked.not_headers.iter().any(|r| r.matches(&hdr)) {
                return None;
            }
            Some(picked)
        }
    }
}

fn detect_7z(path: &Path) -> Option<&'static System> {
    let reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty()).ok()?;
    let files = &reader.archive().files;
    if files.len() > MAX_ARCHIVE_ENTRIES {
        return None;
    }
    let mut single: Option<&str> = None;
    for entry in files {
        if entry.is_directory() || is_archive_ignorable(entry.name()) {
            continue;
        }
        if single.is_some() {
            return None;
        }
        single = Some(entry.name());
    }
    let file_name = single?.rsplit(['/', '\\']).next()?;
    let candidates = systems::by_file_name(file_name);
    let inner_ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match candidates.as_slice() {
        [one] if one.not_headers.is_empty() && !systems::needs_sniff(&inner_ext) => Some(*one),
        _ => None,
    }
}

/// Identify a disc image (`.chd`, `.iso`, `.bin`, `.img`, `.cue`) by reading
/// its metadata, system area, volume descriptor, and ISO 9660 root markers.
pub fn detect_disc(path: &Path, ext: &str) -> Option<&'static System> {
    match ext {
        "chd" => detect_chd(path),
        "cue" => detect_cue(path),
        "iso" | "bin" | "img" => detect_plain_disc(path),
        _ => None,
    }
}

fn detect_chd(path: &Path) -> Option<&'static System> {
    if ChdDisc::is_gdrom_quick(path) {
        return systems::get("dreamcast");
    }
    let mut disc = ChdDisc::open(path).ok()?;
    if disc.is_gdrom() {
        return systems::get("dreamcast");
    }
    let is_dvd = disc.is_dvd();
    let mut source = ChdSectorReader(&mut disc);
    identify_disc(&mut source, is_dvd)
}

fn detect_cue(cue: &Path) -> Option<&'static System> {
    let (track_path, kind) = first_cue_data_track(cue)?;
    let mut reader = FileSectorReader::open_with_kind(&track_path, kind)?;
    identify_disc(&mut reader, false)
}

fn detect_plain_disc(path: &Path) -> Option<&'static System> {
    let mut reader = FileSectorReader::open_auto(path)?;
    identify_disc(&mut reader, false)
}

trait SectorRead {
    fn sector(&mut self, lba: u32) -> Option<[u8; SECTOR]>;

    fn read_bytes(&mut self, lba: u32, size: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(size);
        let mut cur = lba;
        while out.len() < size {
            let sec = self.sector(cur)?;
            let take = (size - out.len()).min(SECTOR);
            out.extend_from_slice(sec.get(..take)?);
            cur = cur.checked_add(1)?;
        }
        Some(out)
    }
}

struct ChdSectorReader<'a>(&'a mut ChdDisc);

impl SectorRead for ChdSectorReader<'_> {
    fn sector(&mut self, lba: u32) -> Option<[u8; SECTOR]> {
        self.0.sector(lba).ok()
    }
}

struct FileSectorReader {
    file: File,
    stride: u64,
    data_offset: u64,
}

impl FileSectorReader {
    fn open_with_kind(path: &Path, kind: TrackKind) -> Option<Self> {
        let file = File::open(path).ok()?;
        let (stride, data_offset) = match kind {
            TrackKind::Cooked => (SECTOR as u64, 0),
            TrackKind::Mode1Raw => (CD_RAW_SECTOR, 16),
            TrackKind::Mode2Raw => (CD_RAW_SECTOR, 24),
            TrackKind::Mode2 => (2336, 8),
        };
        Some(Self {
            file,
            stride,
            data_offset,
        })
    }

    fn open_auto(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        if len < SECTOR as u64 {
            return None;
        }
        // Check if sector 0 or sector 16 carries a raw CD sync pattern.
        for probe_lba in [0u64, 16u64] {
            let at = probe_lba * CD_RAW_SECTOR;
            if at + 16 <= len && file.seek(SeekFrom::Start(at)).is_ok() {
                let mut head = [0u8; 16];
                if file.read_exact(&mut head).is_ok() && head.get(..12) == Some(CD_SYNC.as_slice())
                {
                    let data_offset = match head[15] {
                        1 => 16,
                        2 => 24,
                        _ => continue,
                    };
                    return Some(Self {
                        file,
                        stride: CD_RAW_SECTOR,
                        data_offset,
                    });
                }
            }
        }
        Some(Self {
            file,
            stride: SECTOR as u64,
            data_offset: 0,
        })
    }
}

impl SectorRead for FileSectorReader {
    fn sector(&mut self, lba: u32) -> Option<[u8; SECTOR]> {
        let at = u64::from(lba)
            .checked_mul(self.stride)?
            .checked_add(self.data_offset)?;
        self.file.seek(SeekFrom::Start(at)).ok()?;
        let mut buf = [0u8; SECTOR];
        self.file.read_exact(&mut buf).ok()?;
        Some(buf)
    }
}

fn identify_disc(reader: &mut dyn SectorRead, is_dvd: bool) -> Option<&'static System> {
    if let Some(sec0) = reader.sector(0) {
        if let Some(head16) = sec0.get(..16) {
            if matches!(
                head16,
                b"SEGADISCSYSTEM  "
                    | b"SEGABOOTDISC    "
                    | b"SEGADISC        "
                    | b"SEGADATADISC    "
            ) {
                return systems::get("segacd");
            }
            if head16 == b"SEGA SEGASATURN " {
                return systems::get("saturn");
            }
            if head16 == b"SEGA SEGAKATANA " {
                return systems::get("dreamcast");
            }
        }
        // 3DO Opera filesystem volume header: record type 1, five 0x5A sync bytes, version 1.
        if sec0.get(..7) == Some(&[0x01, 0x5a, 0x5a, 0x5a, 0x5a, 0x5a, 0x01]) {
            return systems::get("3do");
        }
        // NEC PC-FX boot header sits at offset 0 of data track sector 0.
        if !is_dvd && sec0.get(..15) == Some(b"PC-FX:Hu_CD-ROM".as_slice()) {
            return systems::get("pcfx");
        }
    }

    // PC Engine CD / TurboGrafx-CD IPL marker sits in sector 1 at offset 0x20.
    if !is_dvd
        && let Some(sec1) = reader.sector(1)
        && sec1.get(0x20..0x37) == Some(b"PC Engine CD-ROM SYSTEM")
    {
        return systems::get("pcecd").or_else(|| systems::get("pce"));
    }

    let pvd = reader.sector(16)?;
    // Philips CD-i uses `CD-I ` as its volume descriptor signature.
    if pvd[0] == 1 && pvd.get(1..6) == Some(b"CD-I ".as_slice()) {
        return systems::get("cdi");
    }
    if pvd[0] != 1 || pvd.get(1..6) != Some(b"CD001".as_slice()) {
        return None;
    }

    let root_rec = pvd.get(156..190)?;
    let root_lba = u32::from_le_bytes(root_rec.get(2..6)?.try_into().ok()?);
    let root_size = u32::from_le_bytes(root_rec.get(10..14)?.try_into().ok()?);
    let entries = read_iso_dir(reader, root_lba, root_size)?;

    if entries
        .iter()
        .any(|(n, _, _)| n.eq_ignore_ascii_case("PS3_DISC.SFB"))
    {
        return systems::get("ps3");
    }
    if entries
        .iter()
        .any(|(n, _, _)| n.eq_ignore_ascii_case("UMD_DATA.BIN"))
    {
        return systems::get("psp");
    }
    if !is_dvd
        && entries
            .iter()
            .any(|(n, _, _)| n.eq_ignore_ascii_case("IPL.TXT"))
    {
        return systems::get("neogeocd");
    }
    if let Some((_, lba, size)) = entries
        .iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case("SYSTEM.CNF"))
    {
        let read_len = (*size as usize).min(MAX_SYSTEM_CNF_BYTES);
        if let Some(bytes) = reader.read_bytes(*lba, read_len) {
            let text = String::from_utf8_lossy(&bytes);
            if has_cnf_key(&text, "BOOT2") {
                return systems::get("ps2");
            }
            if has_cnf_key(&text, "BOOT") {
                return systems::get("psx");
            }
        }
    }
    if entries
        .iter()
        .any(|(n, _, _)| n.eq_ignore_ascii_case("PSX.EXE"))
    {
        return systems::get("psx");
    }
    let sys_id = pvd
        .get(8..40)
        .map(|b| String::from_utf8_lossy(b).trim().to_ascii_uppercase());
    if sys_id.as_deref() == Some("PLAYSTATION") {
        return if is_dvd {
            systems::get("ps2")
        } else {
            systems::get("psx")
        };
    }

    None
}

fn has_cnf_key(text: &str, key: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix(key) else {
            return false;
        };
        rest.trim_start().starts_with('=')
    })
}

fn read_iso_dir(
    reader: &mut dyn SectorRead,
    lba: u32,
    size: u32,
) -> Option<Vec<(String, u32, u32)>> {
    let dir_size = usize::try_from(size)
        .ok()
        .filter(|&s| s > 0 && s <= MAX_ISO_DIR_BYTES)?;
    let bytes = reader.read_bytes(lba, dir_size)?;
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let len = usize::from(*bytes.get(i)?);
        if len == 0 {
            i = (i / SECTOR + 1) * SECTOR;
            continue;
        }
        if len < 34 || i + len > bytes.len() {
            break;
        }
        let rec = bytes.get(i..i + len)?;
        let extent = u32::from_le_bytes(rec.get(2..6)?.try_into().ok()?);
        let entry_size = u32::from_le_bytes(rec.get(10..14)?.try_into().ok()?);
        let name_len = usize::from(*rec.get(32)?);
        if 33 + name_len <= len {
            let raw = rec.get(33..33 + name_len)?;
            let name = String::from_utf8_lossy(raw);
            let name = name.split(';').next().unwrap_or_default();
            let name = if name.len() > 1 {
                name.trim_end_matches('.')
            } else {
                name
            };
            if !matches!(name, "\0" | "\u{1}") {
                out.push((name.to_string(), extent, entry_size));
            }
        }
        i += len;
    }
    Some(out)
}

fn first_cue_data_track(cue: &Path) -> Option<(PathBuf, TrackKind)> {
    let text = std::fs::read_to_string(cue).ok()?;
    let dir = cue.parent().unwrap_or(Path::new(""));
    let mut current_file: Option<PathBuf> = None;
    for line in text.lines().map(str::trim) {
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("FILE ") {
            let rest = line.get(5..)?;
            let name = match rest.strip_prefix('"') {
                Some(r) => r.split('"').next().unwrap_or_default(),
                None => rest.rsplit_once(' ').map_or(rest, |(n, _)| n),
            };
            if !name.is_empty() {
                current_file = Some(dir.join(name));
            }
        } else if upper.starts_with("TRACK ") {
            let kind = if upper.contains("MODE1/2352") {
                TrackKind::Mode1Raw
            } else if upper.contains("MODE2/2352") {
                TrackKind::Mode2Raw
            } else if upper.contains("MODE1/2048") {
                TrackKind::Cooked
            } else if upper.contains("MODE2/2336") {
                TrackKind::Mode2
            } else {
                continue;
            };
            return Some((current_file.clone()?, kind));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemSectors(Vec<[u8; SECTOR]>);

    impl SectorRead for MemSectors {
        fn sector(&mut self, lba: u32) -> Option<[u8; SECTOR]> {
            self.0.get(lba as usize).copied()
        }
    }

    #[test]
    fn detects_pcfx_from_sector_zero_header() {
        let mut sec0 = [0u8; SECTOR];
        sec0[..15].copy_from_slice(b"PC-FX:Hu_CD-ROM");
        let mut reader = MemSectors(vec![sec0]);
        assert_eq!(
            identify_disc(&mut reader, false).map(|s| s.id.as_str()),
            Some("pcfx")
        );
        assert_eq!(identify_disc(&mut reader, true), None);

        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("Battle Heat (Japan).bin");
        let cue = dir.path().join("Battle Heat (Japan).cue");
        std::fs::write(&bin, sec0).unwrap();
        std::fs::write(
            &cue,
            "FILE \"Battle Heat (Japan).bin\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n",
        )
        .unwrap();
        assert_eq!(
            detect_disc(&cue, "cue").map(|s| s.id.as_str()),
            Some("pcfx")
        );
        assert_eq!(
            detect_disc(&bin, "bin").map(|s| s.id.as_str()),
            Some("pcfx")
        );
    }
}
