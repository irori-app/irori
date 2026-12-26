//! Local trophy and achievement parsers and directory discovery for console
//! emulators:
//!
//! * [`rpcs3`]: RPCS3 (`TROPCONF.SFM` + binary `TROPUSR.DAT` + `TROP*.PNG`).
//! * [`shadps4`]: shadPS4 (`trophy00.xml` / `TROP.XML` / `NPWR*_00.XML` + local icons).
//! * [`xenia`]: Xenia Canary / Edge (`<TITLE_ID>.gpd` XDBF Xbox 360 profile files).
//!
//! All reads are blocking and run off the async runtime. Every parser enforces
//! strict byte ceilings so corrupt or hostile files fail cleanly.

pub mod rpcs3;
pub mod shadps4;
pub mod xenia;

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::Achievement;

/// Microseconds between `0001-01-01T00:00:00Z` (PS3/PS4 RTC epoch) and
/// `1970-01-01T00:00:00Z` (Unix epoch).
pub(crate) const PS_RTC_TO_UNIX_MICROS: u64 = 62_135_596_800_000_000;

/// Maximum bytes read from a single local trophy XML/SFM/DAT file (16 MiB).
pub(crate) const MAX_TROPHY_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// PlayStation trophy tier and its PSN point weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrophyGrade {
    Bronze,
    Silver,
    Gold,
    Platinum,
}

impl TrophyGrade {
    /// Parse single-letter (`B`/`S`/`G`/`P`) or word (`bronze`/`silver`/`gold`/`platinum`) grades.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "b" | "bronze" => Some(Self::Bronze),
            "s" | "silver" => Some(Self::Silver),
            "g" | "gold" => Some(Self::Gold),
            "p" | "platinum" => Some(Self::Platinum),
            _ => None,
        }
    }

    pub fn points(self) -> u32 {
        match self {
            Self::Bronze => 15,
            Self::Silver => 30,
            Self::Gold => 90,
            Self::Platinum => 300,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bronze => "Bronze",
            Self::Silver => "Silver",
            Self::Gold => "Gold",
            Self::Platinum => "Platinum",
        }
    }
}

/// Discovered local emulator trophy set for one PlayStation game.
#[derive(Debug, Clone, Default)]
pub struct EmulatorTrophySet {
    /// NP communication ID (e.g. `NPWR00123_00`) or title ID (`CUSA00001`).
    pub title_id: String,
    /// Game/trophy set display name from metadata, when present.
    pub title_name: String,
    /// Parsed trophies mapped into [`Achievement`].
    pub achievements: Vec<Achievement>,
    /// Files modified by the emulator when a trophy unlocks (for
    /// `AchievementSignal::Files`).
    pub watch_files: Vec<PathBuf>,
}

/// Host directories where RPCS3, shadPS4, and Xenia keep local trophy and
/// achievement files. Injectable in tests so offline tests never touch `$HOME`.
#[derive(Debug, Clone, Default)]
pub struct EmulatorRoots {
    /// Directories holding `NPWR*` trophy folders (e.g.
    /// `.../rpcs3/dev_hdd0/home/00000001/trophy`).
    pub rpcs3_trophy_dirs: Vec<PathBuf>,
    /// Root shadPS4 user directories (containing `user/game_data/` and/or
    /// `home/*/trophy/`).
    pub shadps4_user_dirs: Vec<PathBuf>,
    /// Xenia `content` directories (containing `<XUID>/FFFE07D1/00010000/<XUID>/*.gpd`).
    pub xenia_content_dirs: Vec<PathBuf>,
}

impl EmulatorRoots {
    /// Standard OS + Flatpak trophy and achievement locations on the current host.
    pub fn current() -> Self {
        let mut rpcs3_roots = Vec::new();
        let mut shadps4_user_dirs = Vec::new();
        let mut xenia_roots = Vec::new();

        if cfg!(windows) {
            if let Some(cfg) = dirs::config_dir() {
                rpcs3_roots.push(cfg.join("rpcs3"));
                shadps4_user_dirs.push(cfg.join("shadPS4"));
            }
            if let Some(docs) = dirs::document_dir() {
                xenia_roots.push(docs.join("Xenia"));
            }
        } else if cfg!(target_os = "macos") {
            if let Some(home) = dirs::home_dir() {
                let app_support = home.join("Library").join("Application Support");
                rpcs3_roots.push(app_support.join("rpcs3"));
                shadps4_user_dirs.push(app_support.join("shadPS4"));
                xenia_roots.push(app_support.join("Xenia"));
                xenia_roots.push(app_support.join("xenia"));
                xenia_roots.push(home.join("Documents").join("Xenia"));
            }
        } else {
            let xdg_config = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| dirs::home_dir().map(|h| h.join(".config")));
            let xdg_data = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| dirs::home_dir().map(|h| h.join(".local").join("share")));
            if let Some(cfg) = xdg_config {
                rpcs3_roots.push(cfg.join("rpcs3"));
                xenia_roots.push(cfg.join("Xenia"));
            }
            if let Some(data) = xdg_data {
                shadps4_user_dirs.push(data.join("shadPS4"));
                xenia_roots.push(data.join("Xenia"));
                xenia_roots.push(data.join("xenia"));
            }
            if let Some(home) = dirs::home_dir() {
                rpcs3_roots.push(home.join(".var/app/net.rpcs3.RPCS3/config/rpcs3"));
                shadps4_user_dirs.push(home.join(".var/app/net.shadps4.shadPS4/data/shadPS4"));
            }
        }

        let mut rpcs3_trophy_dirs = Vec::new();
        for root in rpcs3_roots {
            let home_dir = root.join("dev_hdd0").join("home");
            if let Ok(entries) = std::fs::read_dir(&home_dir) {
                let mut profiles: Vec<PathBuf> = entries
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink()))
                    .map(|e| e.path().join("trophy"))
                    .filter(|p| p.is_dir())
                    .collect();
                profiles.sort();
                rpcs3_trophy_dirs.extend(profiles);
            }
        }

        let mut xenia_content_dirs = Vec::new();
        for root in xenia_roots {
            for content in xenia::content_dirs_for_root(&root, false) {
                if content.is_dir() && !xenia_content_dirs.contains(&content) {
                    xenia_content_dirs.push(content);
                }
            }
        }

        Self {
            rpcs3_trophy_dirs,
            shadps4_user_dirs,
            xenia_content_dirs,
        }
    }
}

/// Discover and parse local trophies/achievements for a PS3 (`rpcs3`), PS4
/// (`shadps4`), or Xbox 360 (`xenia`) game.
pub fn discover_for_game(
    system: &str,
    game_path: &Path,
    title: &str,
    roots: &EmulatorRoots,
) -> Option<EmulatorTrophySet> {
    match system {
        "ps3" => rpcs3::discover(game_path, title, &roots.rpcs3_trophy_dirs),
        "ps4" => shadps4::discover(game_path, title, &roots.shadps4_user_dirs),
        "xbox360" => xenia::discover(game_path, title, &roots.xenia_content_dirs),
        _ => None,
    }
}

/// Files to pass to `AchievementSignal::Files` for live unlock watching while a
/// PS3, PS4, or Xbox 360 emulator session runs.
pub fn watch_files_for_game(
    system: &str,
    game_path: &Path,
    title: &str,
    roots: &EmulatorRoots,
) -> Vec<PathBuf> {
    discover_for_game(system, game_path, title, roots)
        .map(|s| s.watch_files)
        .unwrap_or_default()
}

pub(crate) fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// Convert a PS3/PS4 RTC microsecond timestamp (or plain Unix seconds) into
/// RFC 3339. Returns `None` for zero or out-of-range timestamps.
pub(crate) fn ps_timestamp_to_rfc3339(raw: u64) -> Option<String> {
    if raw == 0 {
        return None;
    }
    let unix_secs = if raw >= PS_RTC_TO_UNIX_MICROS {
        (raw - PS_RTC_TO_UNIX_MICROS) / 1_000_000
    } else if raw < 10_000_000_000 {
        raw
    } else {
        // Unix milliseconds or microseconds fallback.
        if raw > 1_000_000_000_000_000 {
            raw / 1_000_000
        } else {
            raw / 1_000
        }
    };
    if unix_secs == 0 {
        return None;
    }
    irori_core::util::rfc3339_from_unix(i64::try_from(unix_secs).ok()?)
}

/// Case-insensitive alphanumeric normalization for matching trophy set titles to
/// library game titles.
pub(crate) fn normalize_title(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Find a child file matching `name` case-insensitively inside `dir`.
pub(crate) fn find_child_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.is_file() {
        return Some(exact);
    }
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let ok_name = entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(name);
        (ok_name && entry.path().is_file()).then(|| entry.path())
    })
}

/// Find a trophy icon (`TROP{id:03}.PNG`, case-insensitive) inside any of `dirs`.
pub(crate) fn find_trophy_icon(dirs: &[&Path], trophy_id: u32) -> String {
    let name = format!("TROP{trophy_id:03}.PNG");
    for dir in dirs {
        if let Some(path) = find_child_ci(dir, &name) {
            return file_url(&path);
        }
    }
    String::new()
}

/// Read a local trophy file enforcing [`MAX_TROPHY_FILE_BYTES`] before
/// allocating (metadata check plus bounded `Read::take`).
pub(crate) fn read_bounded_file(path: &Path) -> Result<Vec<u8>> {
    read_bounded_file_with_limit(path, MAX_TROPHY_FILE_BYTES)
}

fn read_bounded_file_with_limit(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path).with_context(|| format!("inspecting {}", path.display()))?;
    if meta.len() > limit {
        bail!(
            "{} exceeds maximum trophy file size ({limit} bytes)",
            path.display()
        );
    }
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .with_context(|| format!("reading {}", path.display()))?;
    if buf.len() as u64 > limit {
        bail!(
            "{} exceeds maximum trophy file size ({limit} bytes)",
            path.display()
        );
    }
    Ok(buf)
}

/// Minimal pure-Rust PSF (`PARAM.SFO`) UTF-8 string value reader for extracting
/// `TITLE` or `TITLE_ID` from PS3/PS4 game folders.
pub(crate) fn read_psf_string(path: &Path, want_key: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 256 * 1024 {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    if data.get(..4) != Some(b"\0PSF".as_slice()) || data.len() < 20 {
        return None;
    }
    let key_table = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?) as usize;
    let data_table = u32::from_le_bytes(data.get(12..16)?.try_into().ok()?) as usize;
    let count = u32::from_le_bytes(data.get(16..20)?.try_into().ok()?) as usize;
    if count > 512 {
        return None;
    }
    for i in 0..count {
        let entry = 20 + i * 16;
        let rec = data.get(entry..entry + 16)?;
        let key_off = u16::from_le_bytes(rec.get(0..2)?.try_into().ok()?) as usize;
        let data_fmt = u16::from_le_bytes(rec.get(2..4)?.try_into().ok()?);
        let data_len = u32::from_le_bytes(rec.get(4..8)?.try_into().ok()?) as usize;
        let data_off = u32::from_le_bytes(rec.get(12..16)?.try_into().ok()?) as usize;

        let kstart = key_table.checked_add(key_off)?;
        let kslice = data.get(kstart..)?;
        let kend = kslice.iter().position(|&b| b == 0).unwrap_or(kslice.len());
        let key = std::str::from_utf8(kslice.get(..kend)?).ok()?;
        if key != want_key {
            continue;
        }
        // 0x0204 = UTF-8 null-terminated, 0x0004 = UTF-8 special (not null-terminated).
        if data_fmt != 0x0204 && data_fmt != 0x0004 {
            return None;
        }
        let vstart = data_table.checked_add(data_off)?;
        let vslice = data.get(vstart..vstart.checked_add(data_len)?)?;
        let trimmed = vslice.split(|&b| b == 0).next().unwrap_or_default();
        let text = String::from_utf8_lossy(trimmed).trim().to_string();
        return (!text.is_empty()).then_some(text);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_bounded_file_rejects_files_exceeding_limit() {
        let dir = tempfile::tempdir().unwrap();
        let ok_path = dir.path().join("small.xml");
        std::fs::write(&ok_path, b"hello").unwrap();
        assert_eq!(read_bounded_file_with_limit(&ok_path, 5).unwrap(), b"hello");

        let big_path = dir.path().join("oversized.xml");
        std::fs::write(&big_path, b"123456").unwrap();
        let err = read_bounded_file_with_limit(&big_path, 5).unwrap_err();
        assert!(format!("{err:#}").contains("exceeds maximum trophy file size"));
    }
}
