//! Pure INI and description parsing for `scummvm.ini` / `ScummVM Preferences`.

use std::collections::HashSet;
use std::io::{BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};

use super::{ScummvmConfigSource, ScummvmPlannedGame};

/// Hard ceiling on `scummvm.ini` file size read from disk (16 MiB).
pub const MAX_INI_BYTES: u64 = 16 * 1024 * 1024;

/// Non-game global sections written by ScummVM.
const IGNORED_SECTIONS: &[&str] = &["scummvm", "cloud", "keymapper", "updates", "tts", "global"];

/// Parse a ScummVM `description` (such as `"Codename: Iceman (DOS/English)"`)
/// into a clean title and platform/language/edition tags.
pub fn parse_description(description: &str) -> (String, Vec<String>) {
    let trimmed = description.trim();
    if trimmed.is_empty() {
        return (String::new(), Vec::new());
    }
    let mut base = trimmed;
    let mut groups: Vec<&str> = Vec::new();
    while let Some(without_close) = base.strip_suffix(')') {
        let Some(open) = without_close.rfind('(') else {
            break;
        };
        let inside = without_close.get(open + 1..).unwrap_or_default().trim();
        let before = without_close.get(..open).unwrap_or_default().trim_end();
        if before.is_empty() {
            break;
        }
        if !inside.is_empty() {
            groups.push(inside);
        }
        base = before;
    }
    groups.reverse();

    let mut seen: HashSet<String> = HashSet::new();
    let mut tags: Vec<String> = Vec::new();
    for group in groups {
        for part in group.split(['/', ',']) {
            let token = part.trim();
            if token.is_empty() {
                continue;
            }
            if seen.insert(token.to_ascii_lowercase()) {
                tags.push(token.to_string());
            }
        }
    }
    let title = base.split_whitespace().collect::<Vec<_>>().join(" ");
    (title, tags)
}

/// Borrowed fields collected for one non-ignored INI section before turning it
/// into a [`ScummvmPlannedGame`]. Zero allocations for ignored sections or
/// unused ScummVM settings keys.
#[derive(Default)]
struct RawSection<'a> {
    target: &'a str,
    path: Option<&'a str>,
    game_id: Option<&'a str>,
    engine_id: Option<&'a str>,
    description: Option<&'a str>,
    platform: Option<&'a str>,
    language: Option<&'a str>,
}

impl<'a> RawSection<'a> {
    fn into_planned(
        self,
        config_path: &Path,
        source: ScummvmConfigSource,
    ) -> Option<ScummvmPlannedGame> {
        let raw_path = self.path.filter(|s| !s.is_empty());
        let game_id = self.game_id.filter(|s| !s.is_empty()).map(str::to_string);
        if raw_path.is_none() && game_id.is_none() {
            return None;
        }
        let path = raw_path
            .map(irori_core::paths::expand_home)
            .unwrap_or_default();
        let path_exists = !path.as_os_str().is_empty() && path.exists();
        let description = self.description.filter(|s| !s.is_empty());
        let (mut title, mut tags) = match description {
            Some(desc) => parse_description(desc),
            None => (self.target.to_string(), Vec::new()),
        };
        if title.is_empty() {
            title = self.target.to_string();
        }
        if tags.is_empty() {
            let mut seen = HashSet::new();
            for val in [self.platform, self.language]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
            {
                if seen.insert(val.to_ascii_lowercase()) {
                    tags.push(val.to_string());
                }
            }
        }
        let engine_id = self.engine_id.filter(|s| !s.is_empty()).map(str::to_string);
        let stem = description
            .map(str::to_string)
            .unwrap_or_else(|| title.clone());
        Some(ScummvmPlannedGame {
            target: self.target.to_string(),
            title,
            tags,
            stem,
            path,
            path_exists,
            game_id,
            engine_id,
            config_path: config_path.to_path_buf(),
            source,
        })
    }
}

/// Parse the text of one `scummvm.ini` (or macOS `ScummVM Preferences`) file
/// into [`ScummvmPlannedGame`] entries, checking whether each game's data
/// folder currently exists on disk.
pub fn parse_ini(
    content: &str,
    config_path: &Path,
    source: ScummvmConfigSource,
) -> Vec<ScummvmPlannedGame> {
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut out = Vec::new();
    let mut current: Option<RawSection<'_>> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[')
            && let Some(section) = rest.strip_suffix(']')
        {
            if let Some(prev) = current.take()
                && let Some(game) = prev.into_planned(config_path, source)
            {
                out.push(game);
            }
            let name = section.trim();
            if !name.is_empty()
                && !IGNORED_SECTIONS
                    .iter()
                    .any(|ignored| ignored.eq_ignore_ascii_case(name))
            {
                current = Some(RawSection {
                    target: name,
                    ..Default::default()
                });
            }
            continue;
        }
        let Some(sec) = current.as_mut() else {
            continue;
        };
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let k = key.trim();
        let v = val.trim();
        if k.eq_ignore_ascii_case("path") {
            sec.path = Some(v);
        } else if k.eq_ignore_ascii_case("gameid") {
            sec.game_id = Some(v);
        } else if k.eq_ignore_ascii_case("engineid") {
            sec.engine_id = Some(v);
        } else if k.eq_ignore_ascii_case("description") {
            sec.description = Some(v);
        } else if k.eq_ignore_ascii_case("platform") {
            sec.platform = Some(v);
        } else if k.eq_ignore_ascii_case("language") {
            sec.language = Some(v);
        }
    }
    if let Some(last) = current
        && let Some(game) = last.into_planned(config_path, source)
    {
        out.push(game);
    }
    out
}

/// Read up to `max_bytes` of UTF-8 text from `path`, rejecting files larger
/// than `max_bytes` without relying on a racy `metadata().len()` pre-check.
pub(super) fn read_bounded_utf8(path: &Path, max_bytes: u64) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "{}: file exceeds {} MiB limit",
            path.display(),
            max_bytes / (1024 * 1024)
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether `path` looks like a ScummVM INI configuration file.
pub(super) fn looks_like_scummvm_config(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if name.eq_ignore_ascii_case("scummvm.ini") || name.eq_ignore_ascii_case("ScummVM Preferences")
    {
        return path.is_file();
    }
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
        || !path.is_file()
    {
        return false;
    }
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut reader = BufReader::new(file.take(MAX_INI_BYTES));
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return false,
            Ok(_) => {
                if line
                    .strip_prefix('\u{feff}')
                    .unwrap_or(&line)
                    .trim()
                    .eq_ignore_ascii_case("[scummvm]")
                {
                    return true;
                }
            }
        }
    }
}

/// Resolve a candidate path (config file or enclosing folder) to the ScummVM
/// config file inside it.
pub fn resolve_custom(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return looks_like_scummvm_config(path).then(|| path.to_path_buf());
    }
    if !path.is_dir() {
        return None;
    }
    const CANDIDATES: &[&str] = &[
        "scummvm.ini",
        "ScummVM Preferences",
        "scummvm/scummvm.ini",
        "config/scummvm/scummvm.ini",
        "ScummVM/scummvm.ini",
    ];
    CANDIDATES
        .iter()
        .map(|rel| path.join(rel))
        .find(|candidate| candidate.is_file())
}
