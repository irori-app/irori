//! The hash RetroAchievements identifies a game file by: an MD5 over what
//! rcheevos (the library its emulators share) reads for the game's system.
//! Supports uncompressed ROMs, `.zip`/`.7z` cartridge archives, GameCube
//! `.iso`/`.gcm`/`.rvz`, Dreamcast `.gdi`/`.chd`, `.cso`/`.pbp` compressed
//! discs, and decrypted Nintendo 3DS NCCH images.
//!
//! Hashing is blocking file I/O: callers run it off the async runtime.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use md5::{Digest as _, Md5};

use crate::archive_rom;
use crate::cso_pbp;
use crate::disc::extension;
pub use crate::disc::{SECTOR, SectorSource, Track};
use crate::dreamcast;
use crate::gamecube;
use crate::n3ds;

/// Largest cartridge read whole; anything bigger is not a cartridge.
pub(crate) const MAX_CART: u64 = 64 * 1024 * 1024;
/// Largest Nintendo DS/DSi code read (rcheevos' own limit).
pub(crate) const MAX_NDS_CODE: u64 = 16 * 1024 * 1024;
/// Bytes of a Nintendo DS icon.
pub(crate) const NDS_ICON: usize = 0xA00;
/// Largest 3DO or Neo Geo CD executable hashed from a disc.
const MAX_DISC_EXEC: usize = 64 * 1024 * 1024;

/// How a system's games are hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// The whole file.
    Whole,
    /// Without the 16-byte iNES or FDS header.
    Nes,
    /// Without a 512-byte copier header.
    Snes,
    /// In big-endian (`.z64`) byte order.
    N64,
    /// Without the 64-byte `LYNX` header.
    Lynx,
    /// Without the 128-byte `ATARI7800` header.
    Atari7800,
    /// Without a 512-byte header.
    PcEngine,
    /// The header, ARM9 and ARM7 code and the icon.
    NintendoDs,
    /// Nintendo DSi: DS hash plus DSi ARM9i and ARM7i code.
    Dsi,
    /// Nintendo 3DS decrypted NCCH header, ExHeader, and ExeFS `.code`.
    Nintendo3ds,
    /// GameCube boot header, apploader, and `main.dol` segments (`.iso`/`.gcm`/`.rvz`).
    GameCube,
    /// Dreamcast `IP.BIN` header and boot executable (`1ST_READ.BIN`).
    Dreamcast,
    /// The boot program's name and contents (from `SYSTEM.CNF`).
    PlayStation,
    /// The boot program's name and contents (`BOOT2` in `SYSTEM.CNF`).
    PlayStation2,
    /// `PARAM.SFO` and `EBOOT.BIN`.
    Psp,
    /// The first 512 bytes of the data track.
    SegaCd,
    /// 3DO Opera volume header (132 bytes) and `LaunchMe` executable.
    ThreeDo,
    /// Neo Geo CD `.PRG` files listed in `IPL.TXT`.
    NeoGeoCd,
    /// The file name without its extension (MAME's set name).
    Arcade,
}

impl Method {
    /// Whether this hash method reads sectors from a disc image (`Track`).
    pub fn is_disc(self) -> bool {
        matches!(
            self,
            Self::PlayStation
                | Self::PlayStation2
                | Self::Psp
                | Self::SegaCd
                | Self::Dreamcast
                | Self::ThreeDo
                | Self::NeoGeoCd
        )
    }
}

/// Compute the RetroAchievements hash of an already opened disc [`Track`]
/// (used for compressed containers such as CHD).
pub fn hash_disc(method: Method, track: &mut Track) -> Result<String> {
    let digest = match method {
        Method::PlayStation => playstation_track(track, "BOOT", "cdrom:", Some("PSX.EXE"))?,
        Method::PlayStation2 => playstation_track(track, "BOOT2", "cdrom0:", None)?,
        Method::Psp => psp_track(track)?,
        Method::SegaCd => sega_cd_track(track)?,
        Method::Dreamcast => dreamcast::hash_track(track)?,
        Method::ThreeDo => three_do_track(track)?,
        Method::NeoGeoCd => neogeo_cd_track(track)?,
        _ => bail!("this system is not hashed as a disc image"),
    };
    Ok(hex(&digest))
}

/// The RetroAchievements hash (lower-case hex MD5) of a game file.
pub fn hash_file(method: Method, path: &Path) -> Result<String> {
    let ext = extension(path);
    if archive_rom::supports_archive(method) && archive_rom::is_archive_ext(&ext) {
        let digest = archive_rom::hash_archive(method, path)?;
        return Ok(hex(&digest));
    }
    let digest = match method {
        Method::Whole => whole(path, 0)?,
        Method::Nes => {
            let head = head::<4>(path)?;
            let skip = if head == *b"NES\x1a" || head == *b"FDS\x1a" {
                16
            } else {
                0
            };
            whole(path, skip)?
        }
        Method::Snes => {
            let skip = if size(path)? % 8192 == 512 { 512 } else { 0 };
            whole(path, skip)?
        }
        Method::PcEngine => {
            let skip = if size(path)? % 1024 == 512 { 512 } else { 0 };
            whole(path, skip)?
        }
        Method::Lynx => {
            let skip = if head::<5>(path)? == *b"LYNX\0" {
                64
            } else {
                0
            };
            whole(path, skip)?
        }
        Method::Atari7800 => {
            let head = head::<10>(path)?;
            let skip = if head.get(1..10) == Some(b"ATARI7800".as_slice()) {
                128
            } else {
                0
            };
            whole(path, skip)?
        }
        Method::N64 => n64(path)?,
        Method::NintendoDs => nds(path)?,
        Method::Dsi => dsi(path)?,
        Method::Nintendo3ds => n3ds::hash_3ds(path)?,
        Method::GameCube => gamecube::hash_gamecube(path)?,
        Method::Dreamcast => dreamcast::hash_dreamcast(path)?,
        Method::PlayStation => playstation(path, "BOOT", "cdrom:", Some("PSX.EXE"))?,
        Method::PlayStation2 => playstation(path, "BOOT2", "cdrom0:", None)?,
        Method::Psp => psp(path)?,
        Method::SegaCd => sega_cd(path)?,
        Method::ThreeDo => three_do(path)?,
        Method::NeoGeoCd => neogeo_cd(path)?,
        Method::Arcade => {
            let stem = path
                .file_stem()
                .context("the game file has no name")?
                .to_string_lossy()
                .to_string();
            let mut h = Md5::new();
            h.update(stem.as_bytes());
            h.finalize().to_vec()
        }
    };
    Ok(hex(&digest))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn open(path: &Path) -> Result<File> {
    File::open(path).with_context(|| format!("could not open {}", path.display()))
}

fn size(path: &Path) -> Result<u64> {
    Ok(std::fs::metadata(path)
        .with_context(|| format!("could not read {}", path.display()))?
        .len())
}

fn head<const N: usize>(path: &Path) -> Result<[u8; N]> {
    let mut buf = [0u8; N];
    let mut f = open(path)?;
    let mut got = 0;
    while got < N {
        let Some(dst) = buf.get_mut(got..) else {
            break;
        };
        let n = f.read(dst)?;
        if n == 0 {
            break;
        }
        got += n;
    }
    Ok(buf)
}

/// MD5 of a cartridge from byte `skip` on.
fn whole(path: &Path, skip: u64) -> Result<Vec<u8>> {
    let len = size(path)?;
    if len > MAX_CART {
        bail!("{} is too large for a cartridge", path.display());
    }
    let mut f = BufReader::new(open(path)?);
    f.seek(SeekFrom::Start(skip))?;
    let mut h = Md5::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            h.update(chunk);
        }
    }
    Ok(h.finalize().to_vec())
}

/// N64 images come in three byte orders; rcheevos hashes the big-endian one.
fn n64(path: &Path) -> Result<Vec<u8>> {
    if size(path)? > MAX_CART {
        bail!("{} is too large for a cartridge", path.display());
    }
    let mut f = open(path)?;
    archive_rom::stream_n64(&mut f)
}

fn nds(path: &Path) -> Result<Vec<u8>> {
    let mut f = open(path)?;
    hash_nds_reader(&mut f)
}

fn dsi(path: &Path) -> Result<Vec<u8>> {
    let mut f = open(path)?;
    hash_dsi_reader(&mut f)
}

pub(crate) fn hash_nds_reader<R: Read + Seek>(f: &mut R) -> Result<Vec<u8>> {
    hash_nds_or_dsi(f, false)
}

pub(crate) fn hash_dsi_reader<R: Read + Seek>(f: &mut R) -> Result<Vec<u8>> {
    hash_nds_or_dsi(f, true)
}

fn hash_nds_or_dsi<R: Read + Seek>(f: &mut R, include_dsi: bool) -> Result<Vec<u8>> {
    let mut header = [0u8; 0x200];
    f.seek(SeekFrom::Start(0))?;
    f.read_exact(&mut header)
        .context("the file is too short for a Nintendo DS game")?;
    let mut base = 0u64;
    // SuperCard images carry a 512-byte loader before the game.
    if header.get(..4) == Some([0x2e, 0, 0, 0xea].as_slice())
        && header.get(0xb0..0xb4) == Some([0x44, 0x46, 0x96, 0].as_slice())
    {
        base = 0x200;
        f.seek(SeekFrom::Start(base))?;
        f.read_exact(&mut header)?;
    }
    let word = |at: usize| -> Result<u64> {
        let bytes: [u8; 4] = header
            .get(at..at + 4)
            .context("short Nintendo DS header")?
            .try_into()
            .context("4-byte u32")?;
        Ok(u64::from(u32::from_le_bytes(bytes)))
    };
    let (arm9_at, arm9_len) = (word(0x20)?, word(0x2c)?);
    let (arm7_at, arm7_len) = (word(0x30)?, word(0x3c)?);
    let icon_at = word(0x68)?;
    if arm9_len.saturating_add(arm7_len) > MAX_NDS_CODE {
        bail!("the Nintendo DS game's code is larger than expected");
    }
    let mut h = Md5::new();
    if let Some(head_slice) = header.get(..0x160) {
        h.update(head_slice);
    }
    let mut part = |h: &mut Md5, at: u64, len: usize| -> Result<()> {
        let mut buf = vec![0u8; len];
        f.seek(SeekFrom::Start(base.saturating_add(at)))?;
        f.read_exact(&mut buf)
            .context("the Nintendo DS game is cut off")?;
        h.update(&buf);
        Ok(())
    };
    part(&mut h, arm9_at, arm9_len as usize)?;
    part(&mut h, arm7_at, arm7_len as usize)?;
    if icon_at > 0 {
        part(&mut h, icon_at, NDS_ICON)?;
    } else {
        h.update([0u8; NDS_ICON]);
    }

    // DSi-enhanced / DSi-exclusive titles carry unitcode bit 1 (0x02) at 0x12.
    if include_dsi && (header[0x12] & 0x02) != 0 {
        let (arm9i_at, arm9i_len) = (word(0x1c0)?, word(0x1cc)?);
        let (arm7i_at, arm7i_len) = (word(0x1d0)?, word(0x1dc)?);
        if arm9i_len.saturating_add(arm7i_len) > MAX_NDS_CODE {
            bail!("the Nintendo DSi game's code is larger than expected");
        }
        if arm9i_len > 0 {
            part(&mut h, arm9i_at, arm9i_len as usize)?;
        }
        if arm7i_len > 0 {
            part(&mut h, arm7i_at, arm7i_len as usize)?;
        }
    }
    Ok(h.finalize().to_vec())
}

/// The boot program named on `key`'s line of `SYSTEM.CNF`, without the
/// device prefix and version suffix (`SLUS_123.45`).
pub(crate) fn boot_program(cnf: &str, key: &str, device: &str) -> Option<String> {
    cnf.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(key)?;
        // "BOOT" must not match "BOOT2".
        let rest = rest.trim_start();
        let rest = rest.strip_prefix('=')?.trim_start();
        let rest = if rest
            .get(..device.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(device))
        {
            rest.get(device.len()..).unwrap_or(rest)
        } else {
            rest
        };
        let rest = rest.trim_start_matches(['\\', '/']);
        let name: String = rest
            .chars()
            .take_while(|c| *c != ';' && !c.is_whitespace())
            .collect();
        (!name.is_empty()).then_some(name)
    })
}

fn playstation(path: &Path, key: &str, device: &str, fallback: Option<&str>) -> Result<Vec<u8>> {
    let mut track = if key == "BOOT" && extension(path) == "pbp" {
        cso_pbp::open_pbp_ps1(path)?
    } else {
        open_disc(path)?
    };
    playstation_track(&mut track, key, device, fallback)
}

fn playstation_track(
    track: &mut Track,
    key: &str,
    device: &str,
    fallback: Option<&str>,
) -> Result<Vec<u8>> {
    let program = match track.find("SYSTEM.CNF")? {
        Some((lba, len)) => {
            let cnf = track.read(lba, (len as usize).min(2048))?;
            boot_program(&String::from_utf8_lossy(&cnf), key, device)
                .context("the disc's SYSTEM.CNF names no program")?
        }
        None => fallback.context("the disc has no SYSTEM.CNF")?.to_string(),
    };
    let (lba, mut len) = track
        .find(&program)?
        .with_context(|| format!("the disc has no {program}"))?;
    if key == "BOOT" {
        // A PlayStation program's header gives its real size.
        let first = track.sector(lba)?;
        if first.get(..8) == Some(b"PS-X EXE".as_slice()) {
            let exe_len = first
                .get(28..32)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes)
                .context("short PS-X EXE header")?;
            len = exe_len.saturating_add(2048);
        }
    }
    let mut h = Md5::new();
    h.update(program.as_bytes());
    h.update(track.read(lba, len as usize)?);
    Ok(h.finalize().to_vec())
}

fn psp(path: &Path) -> Result<Vec<u8>> {
    if extension(path) == "pbp" {
        return cso_pbp::hash_psp_pbp(path);
    }
    let mut track = open_disc(path)?;
    psp_track(&mut track)
}

fn psp_track(track: &mut Track) -> Result<Vec<u8>> {
    let mut h = Md5::new();
    for file in ["PSP_GAME\\PARAM.SFO", "PSP_GAME\\SYSDIR\\EBOOT.BIN"] {
        let (lba, len) = track
            .find(file)?
            .with_context(|| format!("the disc has no {file}"))?;
        h.update(track.read(lba, len as usize)?);
    }
    Ok(h.finalize().to_vec())
}

fn sega_cd(path: &Path) -> Result<Vec<u8>> {
    let mut track = open_disc(path)?;
    sega_cd_track(&mut track)
}

fn sega_cd_track(track: &mut Track) -> Result<Vec<u8>> {
    let first = track.sector(0)?;
    if first.get(..16) != Some(b"SEGADISCSYSTEM  ".as_slice())
        && first.get(..16) != Some(b"SEGA SEGASATURN ".as_slice())
    {
        bail!("the disc is not a Sega CD or Saturn game");
    }
    let head512 = first.get(..512).context("short Sega disc sector")?;
    Ok(Md5::digest(head512).to_vec())
}

fn three_do(path: &Path) -> Result<Vec<u8>> {
    let mut track = open_disc(path)?;
    three_do_track(&mut track)
}

/// rcheevos 3DO hash: 132-byte Opera volume header + `LaunchMe` executable.
fn three_do_track(track: &mut Track) -> Result<Vec<u8>> {
    let sec0 = track.sector(0)?;
    if sec0.get(..7) != Some(&[0x01, 0x5a, 0x5a, 0x5a, 0x5a, 0x5a, 0x01]) {
        bail!("the disc is not a 3DO Opera filesystem image");
    }
    let vol_header = sec0.get(..132).context("3DO volume header truncated")?;
    let root_block_count = be32(&sec0, 92)?.clamp(1, 64);
    let root_lba = be32(&sec0, 100)?;

    let mut launch_me: Option<(u32, u32)> = None;
    let mut block_lba = root_lba;
    for _ in 0..root_block_count {
        let dir = track.sector(block_lba)?;
        let next_rel = be32(&dir, 0)? as i32;
        let first_free = (be32(&dir, 12)? as usize).min(SECTOR);
        let mut at = (be32(&dir, 16)? as usize).min(first_free);
        while at + 72 <= first_free {
            let byte_count = be32(&dir, at + 16)?;
            let name_slice = dir.get(at + 32..at + 64).context("3DO entry name")?;
            let end = name_slice.iter().position(|&b| b == 0).unwrap_or(32);
            let name = String::from_utf8_lossy(name_slice.get(..end).unwrap_or_default());
            let last_copy = be32(&dir, at + 64)?;
            let copies = last_copy.saturating_add(1) as usize;
            let entry_len = 68usize.saturating_add(copies.saturating_mul(4));
            if at + entry_len > first_free {
                break;
            }
            if name.eq_ignore_ascii_case("LaunchMe") {
                let first_block = be32(&dir, at + 68)?;
                launch_me = Some((first_block, byte_count));
                break;
            }
            at += entry_len;
        }
        if launch_me.is_some() || next_rel < 0 {
            break;
        }
        block_lba = root_lba.saturating_add(next_rel as u32);
    }

    let (exec_lba, exec_size) = launch_me.context("3DO disc has no LaunchMe executable")?;
    let exec_size = exec_size as usize;
    if exec_size == 0 || exec_size > MAX_DISC_EXEC {
        bail!("3DO LaunchMe size ({exec_size}) out of bounds");
    }
    let mut h = Md5::new();
    h.update(vol_header);
    h.update(track.read(exec_lba, exec_size)?);
    Ok(h.finalize().to_vec())
}

fn neogeo_cd(path: &Path) -> Result<Vec<u8>> {
    let mut track = open_disc(path)?;
    neogeo_cd_track(&mut track)
}

/// rcheevos Neo Geo CD hash: every `.PRG` file referenced in `IPL.TXT`, in order.
fn neogeo_cd_track(track: &mut Track) -> Result<Vec<u8>> {
    let (ipl_lba, ipl_len) = track
        .find("IPL.TXT")?
        .context("Neo Geo CD disc has no IPL.TXT")?;
    let ipl_bytes = track.read(ipl_lba, (ipl_len as usize).min(64 * 1024))?;
    let ipl_text = String::from_utf8_lossy(&ipl_bytes);
    let mut h = Md5::new();
    let mut hashed_any = false;
    let mut total_bytes = 0usize;

    for raw_line in ipl_text.lines() {
        let line = raw_line.trim().trim_end_matches('\u{1a}');
        if line.is_empty() {
            continue;
        }
        let filename = line.split(',').next().unwrap_or_default().trim();
        let is_prg = filename
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("prg"));
        if !is_prg {
            continue;
        }
        let (lba, len) = track
            .find(filename)?
            .with_context(|| format!("Neo Geo CD disc is missing {filename} named in IPL.TXT"))?;
        let len = len as usize;
        total_bytes = total_bytes.saturating_add(len);
        if total_bytes > MAX_DISC_EXEC {
            bail!("Neo Geo CD PRG files exceed size limit");
        }
        h.update(track.read(lba, len)?);
        hashed_any = true;
    }

    if !hashed_any {
        bail!("Neo Geo CD IPL.TXT listed no .PRG files");
    }
    Ok(h.finalize().to_vec())
}

fn be32(buf: &[u8], at: usize) -> Result<u32> {
    let bytes: [u8; 4] = buf
        .get(at..at + 4)
        .with_context(|| format!("short disc record at offset {at}"))?
        .try_into()
        .context("4-byte u32")?;
    Ok(u32::from_be_bytes(bytes))
}

fn open_disc(path: &Path) -> Result<Track> {
    match extension(path).as_str() {
        "cso" => cso_pbp::open_cso(path),
        "chd" | "pbp" | "ecm" => {
            bail!("Irori can't read compressed disc images for RetroAchievements")
        }
        _ => Track::open(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::tests::{iso, raw_mode2};

    fn md5_hex(data: &[u8]) -> String {
        hex(&Md5::digest(data))
    }

    fn write(dir: &Path, name: &str, data: &[u8]) -> std::path::PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, data).unwrap();
        p
    }

    #[test]
    fn strips_cartridge_headers() {
        let dir = tempfile::tempdir().unwrap();
        let rom = vec![7u8; 4096];

        let mut nes = b"NES\x1a".to_vec();
        nes.resize(16, 0);
        nes.extend(&rom);
        let p = write(dir.path(), "a.nes", &nes);
        assert_eq!(hash_file(Method::Nes, &p).unwrap(), md5_hex(&rom));
        let p = write(dir.path(), "b.nes", &rom);
        assert_eq!(hash_file(Method::Nes, &p).unwrap(), md5_hex(&rom));

        let snes_rom = vec![3u8; 8192];
        let mut snes = vec![0u8; 512];
        snes.extend(&snes_rom);
        let p = write(dir.path(), "a.smc", &snes);
        assert_eq!(hash_file(Method::Snes, &p).unwrap(), md5_hex(&snes_rom));

        let mut lynx = b"LYNX\0".to_vec();
        lynx.resize(64, 0);
        lynx.extend(&rom);
        let p = write(dir.path(), "a.lnx", &lynx);
        assert_eq!(hash_file(Method::Lynx, &p).unwrap(), md5_hex(&rom));

        let mut a78 = vec![1u8];
        a78.extend(b"ATARI7800");
        a78.resize(128, 0);
        a78.extend(&rom);
        let p = write(dir.path(), "a.a78", &a78);
        assert_eq!(hash_file(Method::Atari7800, &p).unwrap(), md5_hex(&rom));

        let p = write(dir.path(), "a.gb", &rom);
        assert_eq!(hash_file(Method::Whole, &p).unwrap(), md5_hex(&rom));
    }

    #[test]
    fn normalises_n64_byte_order() {
        let dir = tempfile::tempdir().unwrap();
        let z64: Vec<u8> = [0x80, 0x37, 0x12, 0x40, 1, 2, 3, 4].repeat(8);
        let v64: Vec<u8> = z64.chunks(2).flat_map(|w| [w[1], w[0]]).collect();
        let n64: Vec<u8> = z64
            .chunks(4)
            .flat_map(|w| [w[3], w[2], w[1], w[0]])
            .collect();
        let want = md5_hex(&z64);
        for (name, data) in [("a.z64", &z64), ("a.v64", &v64), ("a.n64", &n64)] {
            let p = write(dir.path(), name, data);
            assert_eq!(hash_file(Method::N64, &p).unwrap(), want, "{name}");
        }
    }

    #[test]
    fn hashes_nintendo_ds_and_dsi_code() {
        let dir = tempfile::tempdir().unwrap();
        let mut rom = vec![0u8; 0x6000];
        let put = |rom: &mut Vec<u8>, at: usize, v: u32| {
            rom[at..at + 4].copy_from_slice(&v.to_le_bytes())
        };
        rom[0x12] = 0x02; // DSi enhanced
        put(&mut rom, 0x20, 0x1000);
        put(&mut rom, 0x2c, 0x100);
        put(&mut rom, 0x30, 0x2000);
        put(&mut rom, 0x3c, 0x80);
        put(&mut rom, 0x68, 0x3000);
        put(&mut rom, 0x1c0, 0x4000);
        put(&mut rom, 0x1cc, 0x100);
        put(&mut rom, 0x1d0, 0x5000);
        put(&mut rom, 0x1dc, 0x60);
        rom[0x1000..0x1100].fill(9);
        rom[0x2000..0x2080].fill(8);
        rom[0x3000..0x3000 + NDS_ICON].fill(5);
        rom[0x4000..0x4100].fill(4);
        rom[0x5000..0x5060].fill(3);

        let mut want_nds = Md5::new();
        want_nds.update(&rom[..0x160]);
        want_nds.update(&rom[0x1000..0x1100]);
        want_nds.update(&rom[0x2000..0x2080]);
        want_nds.update(&rom[0x3000..0x3000 + NDS_ICON]);
        let p = write(dir.path(), "a.nds", &rom);
        assert_eq!(
            hash_file(Method::NintendoDs, &p).unwrap(),
            hex(&want_nds.finalize())
        );

        let mut want_dsi = Md5::new();
        want_dsi.update(&rom[..0x160]);
        want_dsi.update(&rom[0x1000..0x1100]);
        want_dsi.update(&rom[0x2000..0x2080]);
        want_dsi.update(&rom[0x3000..0x3000 + NDS_ICON]);
        want_dsi.update(&rom[0x4000..0x4100]);
        want_dsi.update(&rom[0x5000..0x5060]);
        assert_eq!(
            hash_file(Method::Dsi, &p).unwrap(),
            hex(&want_dsi.finalize())
        );
    }

    #[test]
    fn hashes_3do_and_neogeo_cd_discs() {
        let dir = tempfile::tempdir().unwrap();

        // 3DO Opera filesystem: sector 0 volume header, sector 2 root dir, sector 3 LaunchMe
        let mut sectors = vec![[0u8; SECTOR]; 4];
        sectors[0][..7].copy_from_slice(&[0x01, 0x5a, 0x5a, 0x5a, 0x5a, 0x5a, 0x01]);
        sectors[0][92..96].copy_from_slice(&1u32.to_be_bytes()); // root_block_count
        sectors[0][100..104].copy_from_slice(&2u32.to_be_bytes()); // root_lba
        // Root directory in sector 2: header (20 bytes) + 1 entry (72 bytes)
        sectors[2][0..4].copy_from_slice(&(-1i32 as u32).to_be_bytes()); // next_block = -1
        sectors[2][12..16].copy_from_slice(&(20u32 + 72).to_be_bytes()); // first_free
        sectors[2][16..20].copy_from_slice(&20u32.to_be_bytes()); // first_entry
        let launch_data = vec![0xD0u8; 300];
        sectors[2][20 + 16..20 + 20].copy_from_slice(&(launch_data.len() as u32).to_be_bytes());
        sectors[2][20 + 32..20 + 40].copy_from_slice(b"LaunchMe");
        sectors[2][20 + 64..20 + 68].copy_from_slice(&0u32.to_be_bytes()); // last_copy_index = 0
        sectors[2][20 + 68..20 + 72].copy_from_slice(&3u32.to_be_bytes()); // block 3
        sectors[3][..launch_data.len()].copy_from_slice(&launch_data);
        let p3do = write(dir.path(), "gex.iso", &sectors.concat());
        let mut want_3do = Md5::new();
        want_3do.update(&sectors[0][..132]);
        want_3do.update(&launch_data);
        assert_eq!(
            hash_file(Method::ThreeDo, &p3do).unwrap(),
            hex(&want_3do.finalize())
        );

        // Neo Geo CD ISO with IPL.TXT naming two PRG files and one SPR file
        let ng_iso = iso(&[
            (
                "IPL.TXT",
                b"GAME1.PRG,0,0\r\nTITLE.SPR,0,0\r\nGAME2.PRG,0,10000\r\n",
            ),
            ("GAME1.PRG", b"prg-one"),
            ("TITLE.SPR", b"sprite-ignored"),
            ("GAME2.PRG", b"prg-two"),
        ]);
        let png = write(dir.path(), "mslug.iso", &ng_iso);
        let mut want_ng = Md5::new();
        want_ng.update(b"prg-one");
        want_ng.update(b"prg-two");
        assert_eq!(
            hash_file(Method::NeoGeoCd, &png).unwrap(),
            hex(&want_ng.finalize())
        );
    }

    #[test]
    fn reads_boot_lines() {
        let cnf = "BOOT = cdrom:\\SLUS_007.70;1\r\nTCB = 4\r\n";
        assert_eq!(
            boot_program(cnf, "BOOT", "cdrom:").as_deref(),
            Some("SLUS_007.70")
        );
        let cnf = "BOOT2 = cdrom0:\\SLES_123.45;1\nVER = 1.00\n";
        assert_eq!(
            boot_program(cnf, "BOOT2", "cdrom0:").as_deref(),
            Some("SLES_123.45")
        );
        assert_eq!(boot_program(cnf, "BOOT", "cdrom:"), None);
        let cnf = "BOOT=cdrom:\\GAME\\MAIN.EXE;1";
        assert_eq!(
            boot_program(cnf, "BOOT", "cdrom:").as_deref(),
            Some("GAME\\MAIN.EXE")
        );
    }

    #[test]
    fn hashes_playstation_discs() {
        let dir = tempfile::tempdir().unwrap();
        // A program whose header says it is 100 bytes past the header.
        let mut exe = b"PS-X EXE".to_vec();
        exe.resize(2048 + 4000, 0xaa);
        exe[28..32].copy_from_slice(&100u32.to_le_bytes());
        let image = iso(&[
            ("SYSTEM.CNF", b"BOOT = cdrom:\\SLUS_000.01;1\n"),
            ("SLUS_000.01", &exe),
        ]);
        let mut want = Md5::new();
        want.update(b"SLUS_000.01");
        want.update(&exe[..2148]);
        let want = hex(&want.finalize());
        let iso_path = write(dir.path(), "g.iso", &image);
        assert_eq!(hash_file(Method::PlayStation, &iso_path).unwrap(), want);
        let bin = write(dir.path(), "g.bin", &raw_mode2(&image));
        assert_eq!(hash_file(Method::PlayStation, &bin).unwrap(), want);
        let chd = write(dir.path(), "g.chd", b"MComprHD");
        assert!(hash_file(Method::PlayStation, &chd).is_err());
    }

    #[test]
    fn hashes_psp_discs() {
        let dir = tempfile::tempdir().unwrap();
        let image = iso(&[
            ("PSP_GAME/PARAM.SFO", b"\0PSF sfo"),
            ("PSP_GAME/EBOOT.BIN", b"wrong folder"),
        ]);
        let p = write(dir.path(), "g.iso", &image);
        // EBOOT.BIN lives in SYSDIR; one folder level is all the test image has.
        assert!(hash_file(Method::Psp, &p).is_err());
    }

    #[test]
    fn hashes_arcade_set_names() {
        let p = Path::new("/roms/arcade/sf2.zip");
        assert_eq!(hash_file(Method::Arcade, p).unwrap(), md5_hex(b"sf2"));
    }

    #[test]
    fn stream_nds_and_dsi_match_seekable_for_out_of_order_and_overlap() {
        let dir = tempfile::tempdir().unwrap();
        let mut rom = vec![0u8; 0x3000];
        let put = |r: &mut [u8], at: usize, v: u32| r[at..at + 4].copy_from_slice(&v.to_le_bytes());
        rom[0x12] = 0x02; // DSi enhanced
        // Icon before ARM7 before ARM9 (overlapping ARM7 tail), plus ARM9i/ARM7i.
        put(&mut rom, 0x20, 0x1080);
        put(&mut rom, 0x2c, 0x100);
        put(&mut rom, 0x30, 0x1000);
        put(&mut rom, 0x3c, 0x100);
        put(&mut rom, 0x68, 0x0400);
        put(&mut rom, 0x1c0, 0x2000);
        put(&mut rom, 0x1cc, 0x80);
        put(&mut rom, 0x1d0, 0x2100);
        put(&mut rom, 0x1dc, 0x40);
        rom[0x0400..0x0E00].fill(0x33);
        rom[0x1000..0x1180].fill(0x77);
        rom[0x2000..0x2140].fill(0x55);
        let p = write(dir.path(), "overlap.nds", &rom);
        for (method, dsi) in [(Method::NintendoDs, false), (Method::Dsi, true)] {
            let want = hash_file(method, &p).unwrap();
            let mut cur = std::io::Cursor::new(&rom);
            let got = hex(&archive_rom::stream_nds_or_dsi(&mut cur, dsi).unwrap());
            assert_eq!(got, want);
        }
    }
}
