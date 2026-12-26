//! Pure-Rust Xenia (Canary / Edge) local Xbox 360 achievement parser.
//!
//! Xenia stores per-game Xbox 360 achievements in big-endian XDBF (`.gpd`)
//! profile files under:
//! `<content>/<XUID>/FFFE07D1/00010000/<XUID>/<TITLE_ID>.gpd`
//! alongside the dashboard ledger `FFFE07D1.gpd`.
//!
//! All reads are read-only, blocking, and bounded by [`MAX_TROPHY_FILE_BYTES`].

mod title_id;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context as _, Result, bail};
use irori_core::{Achievement, AchievementSource};

use super::{
    EmulatorTrophySet, MAX_TROPHY_FILE_BYTES, find_child_ci, normalize_title, read_bounded_file,
};

pub use title_id::{content_dir_from_config, content_dirs_for_root, extract_game_title_id};

const XDBF_MAGIC: &[u8; 4] = b"XDBF";
const XDBF_HEADER_LEN: usize = 24;
const XDBF_ENTRY_LEN: usize = 18;
const XDBF_FREE_ENTRY_LEN: usize = 8;
const MAX_XDBF_ENTRIES: usize = 65_536;

const NAMESPACE_ACHIEVEMENT: u16 = 0x0001;
const NAMESPACE_TITLE: u16 = 0x0004;
const NAMESPACE_STRING: u16 = 0x0005;

const SYNC_LIST_ID: u64 = 0x0000_0001_0000_0000;
const SYNC_DATA_ID: u64 = 0x0000_0002_0000_0000;
const TITLE_STRING_ID: u64 = 0x8000;

const ACHIEVEMENT_HEADER_LEN: usize = 0x1C;
const FLAG_SHOW_UNACHIEVED: u32 = 0x0000_0008;
const FLAG_EARNED_ONLINE: u32 = 0x0001_0000;
const FLAG_EARNED: u32 = 0x0002_0000;

const TITLE_PLAYED_HEADER_LEN: usize = 0x28;
const DASHBOARD_TITLE_ID: &str = "FFFE07D1";
const DASHBOARD_GPD_NAME: &str = "FFFE07D1.gpd";
const PROFILE_CONTENT_TYPE_DIR: &str = "00010000";

/// Windows FILETIME ticks (100ns intervals) between `1601-01-01T00:00:00Z` and
/// `1970-01-01T00:00:00Z`.
const FILETIME_UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
const FILETIME_TICKS_PER_SEC: u64 = 10_000_000;

/// One achievement record parsed from a `.gpd` XDBF namespace `0x0001` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpdAchievement {
    pub id: u32,
    pub image_id: u32,
    pub gamerscore: u32,
    pub flags: u32,
    /// Raw Windows FILETIME (100ns ticks since 1601-01-01 UTC), `0` if unset.
    pub unlock_time: u64,
    pub name: String,
    pub unlocked_description: String,
    pub locked_description: String,
}

impl GpdAchievement {
    pub fn is_unlocked(&self) -> bool {
        (self.flags & (FLAG_EARNED | FLAG_EARNED_ONLINE)) != 0
    }

    pub fn is_visible(&self) -> bool {
        (self.flags & FLAG_SHOW_UNACHIEVED) != 0
    }

    pub fn description(&self) -> &str {
        if self.is_unlocked() {
            if !self.unlocked_description.is_empty() {
                &self.unlocked_description
            } else {
                &self.locked_description
            }
        } else if !self.locked_description.is_empty() {
            &self.locked_description
        } else {
            &self.unlocked_description
        }
    }

    pub fn unlocked_at(&self) -> Option<String> {
        self.is_unlocked()
            .then(|| filetime_to_rfc3339(self.unlock_time).unwrap_or_default())
    }
}

/// Parsed contents of an Xbox 360 `.gpd` (XDBF) file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GpdFile {
    /// Game display title from string entry `0x8000`, when present.
    pub title_name: String,
    /// Achievement entries from namespace `0x0001`.
    pub achievements: Vec<GpdAchievement>,
    /// Played title names from `FFFE07D1.gpd` namespace `0x0004`, keyed by
    /// uppercase 8-hex-digit Title ID.
    pub titles: HashMap<String, String>,
}

/// Convert a Windows FILETIME (100ns ticks since `1601-01-01T00:00:00Z`) into
/// RFC 3339 UTC. Returns `None` for zero or pre-Unix-epoch timestamps.
pub fn filetime_to_rfc3339(ticks: u64) -> Option<String> {
    if ticks < FILETIME_UNIX_EPOCH_TICKS {
        return None;
    }
    let unix_secs = (ticks - FILETIME_UNIX_EPOCH_TICKS) / FILETIME_TICKS_PER_SEC;
    if unix_secs == 0 {
        return None;
    }
    irori_core::util::rfc3339_from_unix(i64::try_from(unix_secs).ok()?)
}

/// Parse an Xbox 360 XDBF (`.gpd`) binary buffer.
pub fn parse_gpd(bytes: &[u8]) -> Result<GpdFile> {
    if bytes.len() as u64 > MAX_TROPHY_FILE_BYTES {
        bail!("XDBF file exceeds maximum size");
    }
    if bytes.len() < XDBF_HEADER_LEN {
        bail!("XDBF header truncated");
    }
    if bytes.get(..4) != Some(XDBF_MAGIC.as_slice()) {
        bail!("invalid XDBF magic");
    }

    let entry_table_len = be32(bytes, 8)? as usize;
    let entry_count = be32(bytes, 12)? as usize;
    let free_table_len = be32(bytes, 16)? as usize;
    let free_count = be32(bytes, 20)? as usize;

    if entry_count > entry_table_len {
        bail!("XDBF entry count {entry_count} exceeds table length {entry_table_len}");
    }
    if free_count > free_table_len {
        bail!("XDBF free count {free_count} exceeds free table length {free_table_len}");
    }
    if entry_table_len > MAX_XDBF_ENTRIES || free_table_len > MAX_XDBF_ENTRIES {
        bail!("XDBF table length out of bounds");
    }

    let entry_bytes = entry_table_len
        .checked_mul(XDBF_ENTRY_LEN)
        .context("XDBF entry table size overflow")?;
    let free_bytes = free_table_len
        .checked_mul(XDBF_FREE_ENTRY_LEN)
        .context("XDBF free table size overflow")?;
    let data_base = XDBF_HEADER_LEN
        .checked_add(entry_bytes)
        .and_then(|v| v.checked_add(free_bytes))
        .context("XDBF data offset overflow")?;
    if data_base > bytes.len() {
        bail!("XDBF tables truncated past end of file");
    }

    let mut out = GpdFile::default();
    for i in 0..entry_count {
        let entry_at = XDBF_HEADER_LEN + i * XDBF_ENTRY_LEN;
        let namespace = be16(bytes, entry_at)?;
        let id = be64(bytes, entry_at + 2)?;
        let offset = be32(bytes, entry_at + 10)? as usize;
        let length = be32(bytes, entry_at + 14)? as usize;

        if id == SYNC_LIST_ID || id == SYNC_DATA_ID {
            continue;
        }
        let start = data_base
            .checked_add(offset)
            .context("XDBF entry start overflow")?;
        let end = start
            .checked_add(length)
            .context("XDBF entry end overflow")?;
        let payload = bytes
            .get(start..end)
            .with_context(|| format!("XDBF entry {i} out of bounds"))?;

        match namespace {
            NAMESPACE_ACHIEVEMENT => {
                out.achievements.push(parse_achievement_entry(payload)?);
            }
            NAMESPACE_STRING if id == TITLE_STRING_ID => {
                let (name, _) = read_utf16be_cstring(payload);
                if !name.is_empty() && out.title_name.is_empty() {
                    out.title_name = name;
                }
            }
            NAMESPACE_TITLE => {
                if id == TITLE_STRING_ID && payload.len() < TITLE_PLAYED_HEADER_LEN {
                    let (name, _) = read_utf16be_cstring(payload);
                    if !name.is_empty() && out.title_name.is_empty() {
                        out.title_name = name;
                    }
                } else if payload.len() >= TITLE_PLAYED_HEADER_LEN {
                    let title_id = be32(payload, 0)?;
                    let name_bytes = payload.get(TITLE_PLAYED_HEADER_LEN..).unwrap_or_default();
                    let (name, _) = read_utf16be_cstring(name_bytes);
                    if title_id != 0 && !name.is_empty() {
                        out.titles.insert(format!("{title_id:08X}"), name);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn parse_achievement_entry(payload: &[u8]) -> Result<GpdAchievement> {
    if payload.len() < ACHIEVEMENT_HEADER_LEN {
        bail!("XDBF achievement entry truncated");
    }
    let struct_size = be32(payload, 0)? as usize;
    if struct_size != ACHIEVEMENT_HEADER_LEN {
        bail!("unexpected XDBF achievement struct size 0x{struct_size:x}");
    }
    let id = be32(payload, 4)?;
    let image_id = be32(payload, 8)?;
    let raw_score = be32(payload, 12)? as i32;
    let gamerscore = u32::try_from(raw_score.max(0)).unwrap_or(0);
    let flags = be32(payload, 16)?;
    let unlock_time = be64(payload, 20)?;

    let rest = payload.get(ACHIEVEMENT_HEADER_LEN..).unwrap_or_default();
    let (name, rest) = read_utf16be_cstring(rest);
    let (unlocked_description, rest) = read_utf16be_cstring(rest);
    let (locked_description, _) = read_utf16be_cstring(rest);

    Ok(GpdAchievement {
        id,
        image_id,
        gamerscore,
        flags,
        unlock_time,
        name,
        unlocked_description,
        locked_description,
    })
}

/// Read one null-terminated UTF-16BE string and return `(decoded, remaining)`.
fn read_utf16be_cstring(bytes: &[u8]) -> (String, &[u8]) {
    let mut units = Vec::new();
    let mut consumed = 0usize;
    for pair in bytes.chunks_exact(2) {
        consumed += 2;
        let code = u16::from_be_bytes([pair[0], pair[1]]);
        if code == 0 {
            break;
        }
        units.push(code);
    }
    let text = String::from_utf16_lossy(&units).trim().to_string();
    let remaining = bytes.get(consumed..).unwrap_or_default();
    (text, remaining)
}

/// Load a single Xenia `<TITLE_ID>.gpd` file into an [`EmulatorTrophySet`].
pub fn load_gpd_file(path: &Path) -> Result<EmulatorTrophySet> {
    let bytes = read_bounded_file(path)?;
    let gpd = parse_gpd(&bytes)?;
    let title_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_default();

    let achievements = gpd
        .achievements
        .iter()
        .map(|a| {
            let id = a.id.to_string();
            let name = if a.name.is_empty() {
                format!("Achievement {id}")
            } else {
                a.name.clone()
            };
            Achievement {
                id: id.clone(),
                key: id,
                visible: a.is_visible(),
                name,
                description: a.description().to_string(),
                unlocked_at: a.unlocked_at(),
                points: a.gamerscore,
                source: Some(AchievementSource::Xbox),
                ..Default::default()
            }
        })
        .collect();

    Ok(EmulatorTrophySet {
        title_id,
        title_name: gpd.title_name,
        achievements,
        watch_files: vec![path.to_path_buf()],
    })
}

/// Discover a Xenia `.gpd` achievement set matching an Xbox 360 game path
/// and/or title across all configured Xenia `content` directories.
pub fn discover(
    game_path: &Path,
    title: &str,
    xenia_content_dirs: &[PathBuf],
) -> Option<EmulatorTrophySet> {
    if xenia_content_dirs.is_empty() {
        return None;
    }
    let profile_dirs = collect_profile_dirs(xenia_content_dirs);
    if profile_dirs.is_empty() {
        return None;
    }

    // 1. Exact Title ID lookup from XEX2, STFS/GOD container, or path tag.
    //    When a game's exact Title ID is known, never fall back to a different
    //    Title ID's .gpd so games stay strictly isolated.
    if let Some(title_id) = extract_game_title_id(game_path) {
        return load_matching_title_id(&profile_dirs, &title_id);
    }

    // 2. Normalized title match against each .gpd's 0x8000 title string or
    //    its profile's FFFE07D1.gpd dashboard title table.
    let target_norm = normalize_title(title);
    if target_norm.is_empty() {
        return None;
    }

    let mut matches = Vec::new();
    for profile_dir in &profile_dirs {
        let dashboard_titles = load_dashboard_titles(profile_dir);
        for gpd_path in list_game_gpd_files(profile_dir) {
            let Ok(mut set) = load_gpd_file(&gpd_path) else {
                continue;
            };
            if set.achievements.is_empty() {
                continue;
            }
            let dash_name = dashboard_titles.get(&set.title_id);
            let name_matches = (!set.title_name.is_empty()
                && normalize_title(&set.title_name) == target_norm)
                || dash_name.is_some_and(|n| normalize_title(n) == target_norm);
            if !name_matches {
                continue;
            }
            if set.title_name.is_empty()
                && let Some(dash) = dash_name
            {
                set.title_name = dash.clone();
            }
            let mtime = file_mtime_secs(&gpd_path);
            matches.push((set, mtime, gpd_path));
        }
    }
    select_best_match(matches)
}

fn load_matching_title_id(profile_dirs: &[PathBuf], title_id: &str) -> Option<EmulatorTrophySet> {
    let filename = format!("{title_id}.gpd");
    let mut matches = Vec::new();
    for profile_dir in profile_dirs {
        let Some(gpd_path) = find_child_ci(profile_dir, &filename) else {
            continue;
        };
        let Ok(mut set) = load_gpd_file(&gpd_path) else {
            continue;
        };
        if set.achievements.is_empty() {
            continue;
        }
        if set.title_name.is_empty()
            && let Some(dash) = load_dashboard_titles(profile_dir).remove(title_id)
        {
            set.title_name = dash;
        }
        let mtime = file_mtime_secs(&gpd_path);
        matches.push((set, mtime, gpd_path));
    }
    select_best_match(matches)
}

fn select_best_match(
    mut matches: Vec<(EmulatorTrophySet, u64, PathBuf)>,
) -> Option<EmulatorTrophySet> {
    if matches.is_empty() {
        return None;
    }
    let watch_files: Vec<PathBuf> = matches
        .iter()
        .map(|(_, _, path)| path.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    matches.sort_by(|(a, a_mtime, a_path), (b, b_mtime, b_path)| {
        let a_unlocked = a.achievements.iter().filter(|x| x.is_unlocked()).count();
        let b_unlocked = b.achievements.iter().filter(|x| x.is_unlocked()).count();
        b_unlocked
            .cmp(&a_unlocked)
            .then_with(|| b.achievements.len().cmp(&a.achievements.len()))
            .then_with(|| b_mtime.cmp(a_mtime))
            .then_with(|| a_path.cmp(b_path))
    });
    let mut best = matches.into_iter().next()?.0;
    best.watch_files = watch_files;
    Some(best)
}

/// Collect Xenia profile folders (`<content>/<XUID>/FFFE07D1/00010000/<profile>`
/// or `<xuid_dir>/FFFE07D1/00010000/<profile>`) across `content_dirs`.
fn collect_profile_dirs(content_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    for content_dir in content_dirs {
        if !content_dir.is_dir() {
            continue;
        }
        collect_profiles_under_xuid(content_dir, &mut found);

        let Ok(entries) = std::fs::read_dir(content_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !entry
                .file_type()
                .is_ok_and(|t| t.is_dir() || t.is_symlink())
                || !path.is_dir()
            {
                continue;
            }
            collect_profiles_under_xuid(&path, &mut found);
        }
    }
    found.into_iter().collect()
}

fn collect_profiles_under_xuid(xuid_dir: &Path, out: &mut BTreeSet<PathBuf>) {
    let Some(dash_dir) = title_id::find_child_dir_ci(xuid_dir, DASHBOARD_TITLE_ID) else {
        return;
    };
    let Some(type_dir) = title_id::find_child_dir_ci(&dash_dir, PROFILE_CONTENT_TYPE_DIR) else {
        return;
    };
    let Ok(profiles) = std::fs::read_dir(&type_dir) else {
        return;
    };
    for entry in profiles.flatten() {
        let path = entry.path();
        if entry
            .file_type()
            .is_ok_and(|t| t.is_dir() || t.is_symlink())
            && path.is_dir()
        {
            out.insert(path);
        }
    }
}

fn load_dashboard_titles(profile_dir: &Path) -> HashMap<String, String> {
    let Some(dash_path) = find_child_ci(profile_dir, DASHBOARD_GPD_NAME) else {
        return HashMap::new();
    };
    read_bounded_file(&dash_path)
        .and_then(|bytes| parse_gpd(&bytes))
        .map(|gpd| gpd.titles)
        .unwrap_or_default()
}

fn list_game_gpd_files(profile_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(profile_dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("gpd"))
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| !n.eq_ignore_ascii_case(DASHBOARD_GPD_NAME))
        })
        .collect();
    files.sort();
    files
}

fn file_mtime_secs(path: &Path) -> u64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

fn be16(buf: &[u8], at: usize) -> Result<u16> {
    let bytes: [u8; 2] = buf
        .get(at..at + 2)
        .with_context(|| format!("short XDBF u16 at {at}"))?
        .try_into()
        .context("2-byte u16")?;
    Ok(u16::from_be_bytes(bytes))
}

pub(super) fn be32(buf: &[u8], at: usize) -> Result<u32> {
    let bytes: [u8; 4] = buf
        .get(at..at + 4)
        .with_context(|| format!("short XDBF u32 at {at}"))?
        .try_into()
        .context("4-byte u32")?;
    Ok(u32::from_be_bytes(bytes))
}

fn be64(buf: &[u8], at: usize) -> Result<u64> {
    let bytes: [u8; 8] = buf
        .get(at..at + 8)
        .with_context(|| format!("short XDBF u64 at {at}"))?
        .try_into()
        .context("8-byte u64")?;
    Ok(u64::from_be_bytes(bytes))
}

#[cfg(test)]
mod tests;
