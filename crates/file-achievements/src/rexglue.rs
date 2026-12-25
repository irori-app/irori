//! Read-only discovery and TOML parsing for ReXGlue Xbox 360 PC recompilation
//! achievement files (`achievements/<TITLE ID>.toml`) and optional extracted
//! metadata (`metadata/achievements.toml` / `achievements.toml`).
//!
//! Matches upstream `rexglue/rexglue-sdk` (`AchievementManager`):
//!
//! * Unlock state lives at `<user_root>/achievements/<TITLE_ID>.toml`, where
//!   `<TITLE_ID>` is 8 hexadecimal digits (matched case-insensitively).
//!   Current builds write `[unlocked.<id>]` tables with `filetime = <u64>`
//!   (Windows NT FILETIME: 100-nanosecond ticks since `1601-01-01T00:00:00Z`),
//!   while older builds wrote `unlocked = [<id>, ...]`.
//! * Optional achievement definitions live at `metadata/achievements.toml` or
//!   `achievements.toml` with `[[achievements]]` entries (`id`, `label`,
//!   `description`, `unachieved_description`, `gamerscore`, `icon_path`,
//!   `flags`).
//!
//! All reads are strictly read-only, bounded by [`MAX_REXGLUE_TOML_BYTES`], and
//! confined to caller-supplied per-port directories so separate games never
//! mix or touch `$HOME`.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::util::{parse_rfc3339, rfc3339_from_unix};
use irori_core::{Achievement, AchievementSource};

/// Maximum bytes read from any single ReXGlue TOML file (2 MiB).
pub const MAX_REXGLUE_TOML_BYTES: u64 = 2 * 1024 * 1024;

/// 100-nanosecond ticks between `1601-01-01T00:00:00Z` (Windows NT FILETIME
/// epoch) and `1970-01-01T00:00:00Z` (Unix epoch): `11_644_473_600 * 10^7`.
const WINDOWS_EPOCH_TO_UNIX_TICKS: u64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: u64 = 10_000_000;

/// Xbox 360 `XACHIEVEMENT_DETAILS_SHOWUNACHIEVED` flag bit.
const X360_FLAG_SHOW_UNACHIEVED: u32 = 0x08;

/// Discovered local ReXGlue achievements for a single installed port.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReXGlueAchievementSet {
    /// 8-character uppercase hex Xbox 360 Title ID when an unlock file was found.
    pub title_id: Option<String>,
    /// Parsed achievements mapped into [`Achievement`].
    pub achievements: Vec<Achievement>,
    /// Files and directories to watch via `AchievementSignal::Files`.
    pub watch_paths: Vec<PathBuf>,
}

/// One definition entry loaded from an optional ReXGlue `achievements.toml`
/// metadata file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct MetadataEntry {
    id: u32,
    label: String,
    description: String,
    unachieved_description: String,
    icon_url: String,
    gamerscore: u32,
    flags: u32,
}

impl MetadataEntry {
    fn is_visible_when_locked(&self) -> bool {
        self.flags == 0 || (self.flags & X360_FLAG_SHOW_UNACHIEVED) != 0
    }
}

/// Convert a Windows NT FILETIME (100-nanosecond ticks since `1601-01-01 UTC`)
/// into an RFC 3339 UTC timestamp. Returns `None` for zero or pre-Unix times.
pub fn filetime_to_rfc3339(filetime: u64) -> Option<String> {
    let ticks_since_unix = filetime.checked_sub(WINDOWS_EPOCH_TO_UNIX_TICKS)?;
    let unix_secs = ticks_since_unix / TICKS_PER_SECOND;
    if unix_secs == 0 {
        return None;
    }
    rfc3339_from_unix(i64::try_from(unix_secs).ok()?)
}

/// Whether `stem` is an 8-character ASCII hexadecimal Xbox 360 Title ID.
pub fn is_title_id(stem: &str) -> bool {
    stem.len() == 8 && stem.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parse a ReXGlue `achievements/<TITLE ID>.toml` unlock file into a map of
/// `achievement_id -> Option<rfc3339_timestamp>`.
///
/// Returns `Err` on invalid/truncated TOML so callers can preserve previously
/// cached unlocks without losing progress.
pub fn parse_unlock_toml(content: &str) -> Result<BTreeMap<u32, Option<String>>> {
    let table: toml::Table = content
        .parse()
        .context("parsing ReXGlue achievement unlock TOML")?;
    let mut unlocks: BTreeMap<u32, Option<String>> = BTreeMap::new();

    let Some(unlocked) = table.get("unlocked") else {
        return Ok(unlocks);
    };

    if let Some(entries) = unlocked.as_table() {
        for (key, value) in entries {
            let Ok(id) = key.trim().parse::<u32>() else {
                tracing::debug!("ignoring non-numeric ReXGlue achievement key {key:?}");
                continue;
            };
            if id == 0 {
                continue;
            }
            let ts = value.as_table().and_then(extract_unlock_timestamp);
            merge_unlock_entry(&mut unlocks, id, ts);
        }
    } else if let Some(ids) = unlocked.as_array() {
        for node in ids {
            let Some(raw) = node.as_integer() else {
                continue;
            };
            let Ok(id) = u32::try_from(raw) else {
                continue;
            };
            if id == 0 {
                continue;
            }
            merge_unlock_entry(&mut unlocks, id, None);
        }
    }

    Ok(unlocks)
}

fn extract_unlock_timestamp(entry: &toml::Table) -> Option<String> {
    if let Some(raw) = entry.get("filetime")
        && let Some(ts) = parse_timestamp_value(raw, true)
    {
        return Some(ts);
    }
    for key in ["unlocked_at", "timestamp", "date", "time"] {
        if let Some(raw) = entry.get(key)
            && let Some(ts) = parse_timestamp_value(raw, false)
        {
            return Some(ts);
        }
    }
    None
}

fn parse_timestamp_value(value: &toml::Value, prefer_filetime: bool) -> Option<String> {
    match value {
        toml::Value::Integer(n) => {
            let raw = u64::try_from(*n).ok()?;
            if raw == 0 {
                return None;
            }
            if prefer_filetime || raw >= WINDOWS_EPOCH_TO_UNIX_TICKS {
                filetime_to_rfc3339(raw)
            } else if raw < 10_000_000_000 {
                rfc3339_from_unix(i64::try_from(raw).ok()?)
            } else if raw < 10_000_000_000_000 {
                // Unix milliseconds.
                rfc3339_from_unix(i64::try_from(raw / 1_000).ok()?)
            } else {
                // Unix microseconds.
                rfc3339_from_unix(i64::try_from(raw / 1_000_000).ok()?)
            }
        }
        toml::Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            if let Some(secs) = parse_rfc3339(trimmed) {
                return rfc3339_from_unix(secs);
            }
            if let Ok(raw) = trimmed.parse::<u64>() {
                return parse_timestamp_value(
                    &toml::Value::Integer(i64::try_from(raw).ok()?),
                    prefer_filetime,
                );
            }
            None
        }
        toml::Value::Datetime(dt) => {
            let s = dt.to_string();
            parse_rfc3339(&s).and_then(rfc3339_from_unix)
        }
        _ => None,
    }
}

fn merge_unlock_entry(
    unlocks: &mut BTreeMap<u32, Option<String>>,
    id: u32,
    incoming: Option<String>,
) {
    match unlocks.get_mut(&id) {
        Some(existing) => {
            *existing = earlier_timestamp(existing.as_deref(), incoming.as_deref());
        }
        None => {
            unlocks.insert(id, incoming);
        }
    }
}

/// Choose the earlier valid RFC 3339 timestamp between `a` and `b`.
pub fn earlier_timestamp(a: Option<&str>, b: Option<&str>) -> Option<String> {
    let a_clean = a.map(str::trim).filter(|s| !s.is_empty());
    let b_clean = b.map(str::trim).filter(|s| !s.is_empty());
    match (a_clean, b_clean) {
        (Some(sa), Some(sb)) => match (parse_rfc3339(sa), parse_rfc3339(sb)) {
            (Some(ta), Some(tb)) => Some(if tb < ta { sb } else { sa }.to_owned()),
            (Some(_), None) => Some(sa.to_owned()),
            (None, Some(_)) => Some(sb.to_owned()),
            (None, None) => Some(sa.to_owned()),
        },
        (Some(sa), None) => Some(sa.to_owned()),
        (None, Some(sb)) => Some(sb.to_owned()),
        (None, None) => None,
    }
}

fn parse_metadata_toml(content: &str, base_dir: &Path) -> Result<Vec<MetadataEntry>> {
    let table: toml::Table = content
        .parse()
        .context("parsing ReXGlue achievement metadata TOML")?;
    let Some(entries) = table.get("achievements").and_then(toml::Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out: Vec<MetadataEntry> = Vec::with_capacity(entries.len());
    for node in entries {
        let Some(entry) = node.as_table() else {
            continue;
        };
        let Some(id) = entry
            .get("id")
            .and_then(toml::Value::as_integer)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&id| id != 0)
        else {
            continue;
        };
        let str_field = |k: &str| {
            entry
                .get(k)
                .and_then(toml::Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_owned()
        };
        let u32_field = |k: &str| {
            entry
                .get(k)
                .and_then(toml::Value::as_integer)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0)
        };
        let icon_url = resolve_metadata_icon(base_dir, &str_field("icon_path"));
        let item = MetadataEntry {
            id,
            label: str_field("label"),
            description: str_field("description"),
            unachieved_description: str_field("unachieved_description"),
            icon_url,
            gamerscore: u32_field("gamerscore"),
            flags: u32_field("flags"),
        };
        if let Some(existing) = out.iter_mut().find(|e| e.id == id) {
            *existing = item;
        } else {
            out.push(item);
        }
    }
    Ok(out)
}

fn resolve_metadata_icon(base_dir: &Path, rel: &str) -> String {
    if rel.is_empty() {
        return String::new();
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return String::new();
    }
    let mut candidate = base_dir.to_path_buf();
    for component in rel_path.components() {
        match component {
            Component::Normal(part) => candidate.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return String::new();
            }
        }
    }
    if candidate.is_file() {
        format!("file://{}", candidate.display())
    } else {
        String::new()
    }
}

/// Discover and parse ReXGlue achievements strictly inside the caller-supplied
/// per-port `roots` (ordered highest-priority first, e.g. `app_data_dir`, then
/// `install_path`, then `exe_dir`).
///
/// Returns:
/// * `Ok(Some(set))` when at least one achievement (unlocked or metadata-defined)
///   was read.
/// * `Ok(None)` when no ReXGlue achievement files exist (or an unlock file is
///   empty with no metadata).
/// * `Err(...)` when an unlock file exists but could not be read or parsed
///   (oversized, non-UTF-8, or malformed/truncated TOML), so callers can keep
///   previously cached unlocks intact.
pub fn discover_in_dirs(roots: &[PathBuf]) -> Result<Option<ReXGlueAchievementSet>> {
    let unique_roots = dedup_paths(roots);
    let candidates = find_unlock_candidates(&unique_roots);
    let metadata = load_first_metadata(&unique_roots);
    let watch = watch_paths(&unique_roots);

    let (title_id, unlocks, parse_error) = read_primary_title_unlocks(&candidates);

    if let Some(err) = parse_error
        && unlocks.is_empty()
    {
        return Err(err);
    }

    let achievements = build_achievements(metadata, &unlocks);
    if achievements.is_empty() {
        return Ok(None);
    }

    Ok(Some(ReXGlueAchievementSet {
        title_id,
        achievements,
        watch_paths: watch,
    }))
}

/// Paths to pass to `AchievementSignal::Files` for live watching of one port's
/// ReXGlue unlock files, including `<root>/achievements` and
/// `<root>/user/achievements` directories even before the first unlock creates
/// them.
pub fn watch_paths(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push_unique = |path: PathBuf| {
        if seen.insert(path.clone()) {
            out.push(path);
        }
    };

    for root in dedup_paths(roots) {
        if root.as_os_str().is_empty() {
            continue;
        }
        let direct_dir =
            find_child_dir_ci(&root, "achievements").unwrap_or_else(|| root.join("achievements"));
        for file in list_title_toml_files(&direct_dir) {
            push_unique(file);
        }
        push_unique(direct_dir);

        let user_dir = find_child_dir_ci(&root, "user").unwrap_or_else(|| root.join("user"));
        let nested_dir = find_child_dir_ci(&user_dir, "achievements")
            .unwrap_or_else(|| user_dir.join("achievements"));
        for file in list_title_toml_files(&nested_dir) {
            push_unique(file);
        }
        push_unique(nested_dir);
    }
    out
}

/// Whether any ReXGlue achievement directory or file already exists under `roots`.
pub fn has_rexglue_markers(roots: &[PathBuf]) -> bool {
    for root in dedup_paths(roots) {
        if find_child_dir_ci(&root, "achievements").is_some() {
            return true;
        }
        if let Some(user_dir) = find_child_dir_ci(&root, "user")
            && find_child_dir_ci(&user_dir, "achievements").is_some()
        {
            return true;
        }
        if find_metadata_file(&root).is_some() {
            return true;
        }
    }
    false
}

fn read_primary_title_unlocks(
    candidates: &[(String, PathBuf)],
) -> (
    Option<String>,
    BTreeMap<u32, Option<String>>,
    Option<anyhow::Error>,
) {
    if candidates.is_empty() {
        return (None, BTreeMap::new(), None);
    }

    // Group candidate files by uppercase Title ID while preserving root-priority
    // discovery order so distinct Title IDs are never mixed into one list.
    let mut order: Vec<String> = Vec::new();
    let mut by_title: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for (tid, path) in candidates {
        if !by_title.contains_key(tid) {
            order.push(tid.clone());
        }
        by_title.entry(tid.clone()).or_default().push(path.clone());
    }

    let mut first_empty_tid: Option<String> = None;
    let mut first_err: Option<anyhow::Error> = None;

    for tid in order {
        let Some(paths) = by_title.get(&tid) else {
            continue;
        };
        let mut merged: BTreeMap<u32, Option<String>> = BTreeMap::new();
        let mut title_err: Option<anyhow::Error> = None;
        for path in paths {
            match read_bounded_utf8(path, MAX_REXGLUE_TOML_BYTES)
                .and_then(|text| parse_unlock_toml(&text))
            {
                Ok(parsed) => {
                    for (id, ts) in parsed {
                        merge_unlock_entry(&mut merged, id, ts);
                    }
                }
                Err(e) => {
                    tracing::debug!(
                        "failed to read ReXGlue unlock file {}: {e:#}",
                        path.display()
                    );
                    if title_err.is_none() {
                        title_err = Some(e);
                    }
                }
            }
        }
        if !merged.is_empty() {
            return (Some(tid), merged, None);
        }
        if let Some(err) = title_err
            && first_err.is_none()
        {
            first_err = Some(err);
        }
        if first_empty_tid.is_none() {
            first_empty_tid = Some(tid);
        }
    }

    (first_empty_tid, BTreeMap::new(), first_err)
}

fn build_achievements(
    metadata: Vec<MetadataEntry>,
    unlocks: &BTreeMap<u32, Option<String>>,
) -> Vec<Achievement> {
    if metadata.is_empty() {
        return unlocks
            .iter()
            .map(|(&id, ts)| bare_achievement(id, ts.as_deref()))
            .collect();
    }

    let mut seen_ids = HashSet::with_capacity(metadata.len());
    let mut out = Vec::with_capacity(metadata.len().max(unlocks.len()));
    for entry in metadata {
        seen_ids.insert(entry.id);
        let unlock = unlocks.get(&entry.id);
        let is_unlocked = unlock.is_some();
        let unlocked_at = unlock.map(|ts| ts.clone().unwrap_or_default());
        let name = if entry.label.is_empty() {
            format!("Achievement #{}", entry.id)
        } else {
            entry.label.clone()
        };
        let description = if is_unlocked {
            if !entry.description.is_empty() {
                entry.description.clone()
            } else {
                entry.unachieved_description.clone()
            }
        } else if !entry.unachieved_description.is_empty() {
            entry.unachieved_description.clone()
        } else {
            entry.description.clone()
        };
        let id_str = entry.id.to_string();
        out.push(Achievement {
            id: id_str.clone(),
            key: id_str,
            visible: is_unlocked || entry.is_visible_when_locked(),
            name,
            description,
            image_unlocked: entry.icon_url.clone(),
            image_locked: entry.icon_url,
            unlocked_at,
            points: entry.gamerscore,
            source: Some(AchievementSource::LocalFile),
            ..Default::default()
        });
    }

    for (&id, ts) in unlocks {
        if !seen_ids.contains(&id) {
            out.push(bare_achievement(id, ts.as_deref()));
        }
    }

    out
}

fn bare_achievement(id: u32, timestamp: Option<&str>) -> Achievement {
    let id_str = id.to_string();
    Achievement {
        id: id_str.clone(),
        key: id_str,
        visible: true,
        name: format!("Achievement #{id}"),
        unlocked_at: Some(timestamp.unwrap_or_default().to_owned()),
        source: Some(AchievementSource::LocalFile),
        ..Default::default()
    }
}

fn find_unlock_candidates(roots: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for root in roots {
        if let Some(dir) = find_child_dir_ci(root, "achievements") {
            collect_title_candidates(&dir, &mut out);
        }
        if let Some(user_dir) = find_child_dir_ci(root, "user")
            && let Some(dir) = find_child_dir_ci(&user_dir, "achievements")
        {
            collect_title_candidates(&dir, &mut out);
        }
    }
    out
}

fn collect_title_candidates(dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    for path in list_title_toml_files(dir) {
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            out.push((stem.to_ascii_uppercase(), path));
        }
    }
}

fn list_title_toml_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let ext = path.extension()?.to_str()?;
            if !ext.eq_ignore_ascii_case("toml") {
                return None;
            }
            let stem = path.file_stem()?.to_str()?;
            is_title_id(stem).then_some(path)
        })
        .collect();
    files.sort_by(|a, b| {
        let a_key = a
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase());
        let b_key = b
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase());
        a_key.cmp(&b_key).then_with(|| a.cmp(b))
    });
    files
}

fn load_first_metadata(roots: &[PathBuf]) -> Vec<MetadataEntry> {
    for root in roots {
        let Some(path) = find_metadata_file(root) else {
            continue;
        };
        let base_dir = path.parent().unwrap_or(root);
        match read_bounded_utf8(&path, MAX_REXGLUE_TOML_BYTES)
            .and_then(|text| parse_metadata_toml(&text, base_dir))
        {
            Ok(entries) if !entries.is_empty() => return entries,
            Ok(_) => {}
            Err(e) => {
                tracing::debug!(
                    "ignoring invalid ReXGlue metadata {}: {e:#}",
                    path.display()
                );
            }
        }
    }
    Vec::new()
}

fn find_metadata_file(root: &Path) -> Option<PathBuf> {
    if let Some(meta_dir) = find_child_dir_ci(root, "metadata")
        && let Some(file) = find_child_file_ci(&meta_dir, "achievements.toml")
    {
        return Some(file);
    }
    find_child_file_ci(root, "achievements.toml")
}

fn find_child_dir_ci(parent: &Path, name: &str) -> Option<PathBuf> {
    let exact = parent.join(name);
    if exact.is_dir() {
        return Some(exact);
    }
    let entries = std::fs::read_dir(parent).ok()?;
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|entry| {
            let ok = entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(name);
            let path = entry.path();
            (ok && path.is_dir()).then_some(path)
        })
        .collect();
    matches.sort();
    matches.into_iter().next()
}

fn find_child_file_ci(parent: &Path, name: &str) -> Option<PathBuf> {
    let exact = parent.join(name);
    if exact.is_file() {
        return Some(exact);
    }
    let entries = std::fs::read_dir(parent).ok()?;
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|entry| {
            let ok = entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(name);
            let path = entry.path();
            (ok && path.is_file()).then_some(path)
        })
        .collect();
    matches.sort();
    matches.into_iter().next()
}

fn dedup_paths(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(roots.len());
    for root in roots {
        if !root.as_os_str().is_empty() && seen.insert(root.clone()) {
            out.push(root.clone());
        }
    }
    out
}

fn read_bounded_utf8(path: &Path, limit: u64) -> Result<String> {
    let meta = std::fs::metadata(path).with_context(|| format!("inspecting {}", path.display()))?;
    if meta.len() > limit {
        bail!(
            "{} exceeds maximum ReXGlue TOML size ({limit} bytes)",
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
            "{} exceeds maximum ReXGlue TOML size ({limit} bytes)",
            path.display()
        );
    }
    String::from_utf8(buf).with_context(|| format!("decoding UTF-8 in {}", path.display()))
}

#[cfg(test)]
mod tests;
