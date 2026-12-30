//! Cross-platform root relocation for portable installs and moved home folders.
//!
//! Persists the active filesystem roots (`home`, `portableRoot`, `appimageDir`,
//! `config`, `data`, `cache`) plus a bounded history of prior home directories
//! in `<config>/state/roots.json`. When any root changes between launches
//! (moving an AppImage `.home` folder, a Windows portable zip, or `IRORI_HOME`),
//! [`relocate_current`] atomically rewrites matching absolute paths across
//! Irori's JSON files before the backend loads settings or stores.
//!
//! Only `main.rs` calls [`relocate_current`], so offline tests never rewrite
//! fixtures. `previousHomes` stays persisted so Wine/Proton prefix symlinks in
//! games launched during later sessions still repair cleanly.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::json_store;
use irori_core::paths::{self, Paths};

#[cfg(test)]
mod tests;

const ROOTS_FILE: &str = "roots.json";
const MAX_PREVIOUS_HOMES: usize = 16;

/// Snapshot of the roots Irori wrote paths under.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RecordedRoots {
    pub home: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub portable_root: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub appimage_dir: String,
    pub config: String,
    pub data: String,
    pub cache: String,
}

impl RecordedRoots {
    /// Snapshot for explicit paths (used directly by tests).
    pub fn from_parts(
        paths: &Paths,
        home: Option<&Path>,
        portable_root: Option<&Path>,
        appimage_dir: Option<&Path>,
    ) -> Self {
        let text = |p: &Path| p.to_string_lossy().into_owned();
        Self {
            home: home.map(text).unwrap_or_default(),
            portable_root: portable_root.map(text).unwrap_or_default(),
            appimage_dir: appimage_dir.map(text).unwrap_or_default(),
            config: text(&paths.config),
            data: text(&paths.data),
            cache: text(&paths.cache),
        }
    }

    /// Snapshot of this running process's roots.
    pub fn current() -> Self {
        let paths = Paths::get();
        let home = dirs::home_dir();
        let portable = paths::portable_root();
        let appimage_dir = std::env::var_os("APPIMAGE")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .and_then(|p| p.parent().map(Path::to_path_buf));
        Self::from_parts(
            paths,
            home.as_deref(),
            portable.as_deref(),
            appimage_dir.as_deref(),
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RootsState {
    current: RecordedRoots,
    /// Bounded history of previous home directories (newest first) used for
    /// delayed Wine/Proton prefix symlink repair in later sessions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    previous_homes: Vec<String>,
}

/// One root prefix replacement rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemapRule {
    pub from: String,
    pub to: String,
    /// When `true` (sibling `appimage_dir`), only rewrite a path if the old
    /// target no longer exists and the remapped target exists.
    pub conditional: bool,
}

/// Summary returned by a relocation pass.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RelocationReport {
    pub rewritten_files: usize,
    pub failed_writes: usize,
}

#[derive(Debug, Clone)]
struct HomeHistory {
    current_home: String,
    previous_homes: Vec<String>,
    windows: bool,
}

static HOME_HISTORY: OnceLock<HomeHistory> = OnceLock::new();

/// Check `state/roots.json` against the process's current roots, rewrite saved
/// JSON paths if the folder moved, and publish home history for prefix symlink
/// repair. Safe to call once at startup in `main.rs`.
pub fn relocate_current() -> RelocationReport {
    let paths = Paths::get();
    let current = RecordedRoots::current();
    let xdg_data = dirs::data_local_dir();
    let (report, history) = relocate_in(paths, &current, xdg_data.as_deref(), cfg!(windows), |p| {
        p.exists()
    });
    let _ = HOME_HISTORY.set(history);
    if report.rewritten_files > 0 {
        tracing::info!(
            "relocated paths in {} file(s) (failed: {})",
            report.rewritten_files,
            report.failed_writes
        );
    }
    report
}

/// Remap `path` from any recorded previous home of this install to the current
/// home, returning `None` if `path` does not live under a previous home or if
/// [`relocate_current`] has not run.
pub fn remap_home_path(path: &Path) -> Option<PathBuf> {
    let history = HOME_HISTORY.get()?;
    remap_home_path_with(
        path,
        &history.previous_homes,
        &history.current_home,
        history.windows,
    )
}

/// Pure helper backing [`remap_home_path`], exposed for runtime tests.
pub fn remap_home_path_with(
    path: &Path,
    previous_homes: &[String],
    current_home: &str,
    windows: bool,
) -> Option<PathBuf> {
    let current = trim_end(current_home);
    if current.is_empty() || is_filesystem_root(current) {
        return None;
    }
    let text = path.to_str()?;
    let mut candidates: Vec<&str> = previous_homes
        .iter()
        .map(|s| trim_end(s))
        .filter(|s| !s.is_empty() && !is_filesystem_root(s) && !same_path(s, current, windows))
        .collect();
    candidates.sort_by_key(|b| std::cmp::Reverse(b.len()));
    for old in candidates {
        if let Some(rest) = strip_path_prefix(text, old, windows) {
            let next = if rest.is_empty() {
                current.to_string()
            } else {
                format!("{current}{rest}")
            };
            return Some(PathBuf::from(next));
        }
    }
    None
}

fn relocate_in(
    paths: &Paths,
    current: &RecordedRoots,
    xdg_data_home: Option<&Path>,
    windows: bool,
    exists: impl Fn(&Path) -> bool,
) -> (RelocationReport, HomeHistory) {
    let roots_file = paths.state_dir().join(ROOTS_FILE);
    let existing: Option<RootsState> = json_store::read(&roots_file).ok().flatten();
    let (mut state, inferred) = match existing {
        Some(st) if !st.current.config.is_empty() || !st.current.home.is_empty() => (st, false),
        _ => match bootstrap_appimage_roots(&paths.settings_file(), current, windows) {
            Some(old) => (
                RootsState {
                    current: old,
                    previous_homes: Vec::new(),
                },
                true,
            ),
            None => {
                // Fresh or already-current install: write initial snapshot.
                let fresh = RootsState {
                    current: current.clone(),
                    previous_homes: Vec::new(),
                };
                if paths.config.exists()
                    && let Err(e) = json_store::write(&roots_file, &fresh)
                {
                    tracing::warn!("writing {}: {e:#}", roots_file.display());
                }
                let history = HomeHistory {
                    current_home: current.home.clone(),
                    previous_homes: Vec::new(),
                    windows,
                };
                return (RelocationReport::default(), history);
            }
        },
    };

    let rules = build_rules(&state.current, current, windows);
    if rules.is_empty() {
        let history = HomeHistory {
            current_home: current.home.clone(),
            previous_homes: state.previous_homes,
            windows,
        };
        return (RelocationReport::default(), history);
    }

    let mut report = RelocationReport::default();
    let targets = collect_target_json_files(paths, current, xdg_data_home, &roots_file);
    for (file, compact) in targets {
        match rewrite_json_file(&file, &rules, windows, compact, &exists) {
            Ok(true) => report.rewritten_files += 1,
            Ok(false) => {}
            Err(e) => {
                tracing::warn!("relocating {}: {e:#}", file.display());
                report.failed_writes += 1;
            }
        }
    }

    // Record the previous home even if a single file failed to write, so
    // in-memory prefix symlink repair still works for this session.
    let mut updated_homes = state.previous_homes.clone();
    record_previous_home(
        &mut updated_homes,
        &state.current.home,
        &current.home,
        windows,
    );

    if report.failed_writes == 0 {
        state.current = current.clone();
        state.previous_homes = updated_homes.clone();
        if let Err(e) = json_store::write(&roots_file, &state) {
            tracing::warn!("updating {}: {e:#}", roots_file.display());
        }
    } else if inferred {
        // Persist inferred old roots so the next launch retries cleanly.
        if let Err(e) = json_store::write(&roots_file, &state) {
            tracing::warn!("saving retry roots {}: {e:#}", roots_file.display());
        }
    }

    let history = HomeHistory {
        current_home: current.home.clone(),
        previous_homes: updated_homes,
        windows,
    };
    (report, history)
}

fn record_previous_home(
    history: &mut Vec<String>,
    old_home: &str,
    current_home: &str,
    windows: bool,
) {
    let old = trim_end(old_home);
    let cur = trim_end(current_home);
    if old.is_empty() || is_filesystem_root(old) || same_path(old, cur, windows) {
        return;
    }
    history.retain(|entry| !same_path(entry, old, windows) && !same_path(entry, cur, windows));
    history.insert(0, old.to_string());
    history.truncate(MAX_PREVIOUS_HOMES);
}

/// Infer old roots for a Linux AppImage `.home` install that was already moved
/// or version-renamed before `state/roots.json` existed.
fn bootstrap_appimage_roots(
    settings_file: &Path,
    current: &RecordedRoots,
    windows: bool,
) -> Option<RecordedRoots> {
    if windows || current.home.is_empty() {
        return None;
    }
    let cur_home = trim_end(&current.home);
    let cur_basename = Path::new(cur_home).file_name()?.to_str()?;
    let is_appimage_home = cur_basename.ends_with(".AppImage.home")
        || (!current.appimage_dir.is_empty() && cur_basename.ends_with(".home"));
    if !is_appimage_home {
        return None;
    }
    let raw: Value = json_store::read(settings_file).ok().flatten()?;
    let obj = raw.as_object()?;
    let old_home = [
        "defaultWinePrefixDir",
        "defaultInstallPath",
        "iroriExtrasPath",
    ]
    .into_iter()
    .filter_map(|key| obj.get(key).and_then(Value::as_str))
    .find_map(|path| extract_appimage_home_root(path, cur_basename))
    .filter(|old| !same_path(old, cur_home, false))?;

    let replace_home = |cur: &str| -> String {
        strip_path_prefix(cur, cur_home, false)
            .map(|rest| format!("{old_home}{rest}"))
            .unwrap_or_default()
    };
    let old_appimage_dir = Path::new(&old_home)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    Some(RecordedRoots {
        config: replace_home(&current.config),
        data: replace_home(&current.data),
        cache: replace_home(&current.cache),
        portable_root: String::new(),
        appimage_dir: old_appimage_dir,
        home: old_home,
    })
}

/// Extract `/.../Something.AppImage.home` (or `/.../<cur_basename>`) from a
/// saved path string.
fn extract_appimage_home_root(path: &str, cur_basename: &str) -> Option<String> {
    if !path.starts_with('/') {
        return None;
    }
    let mut prefix = String::new();
    for segment in path.split('/').skip(1) {
        prefix.push('/');
        prefix.push_str(segment);
        if segment.ends_with(".AppImage.home") || segment == cur_basename {
            return Some(prefix);
        }
    }
    None
}

/// Build ordered remap rules from `(old, current)`. Unconditional rules come
/// longest-first; conditional sibling `appimage_dir` comes last.
pub fn build_rules(old: &RecordedRoots, current: &RecordedRoots, windows: bool) -> Vec<RemapRule> {
    let mut out: Vec<RemapRule> = Vec::new();
    let pairs = [
        (&old.config, &current.config),
        (&old.data, &current.data),
        (&old.cache, &current.cache),
        (&old.portable_root, &current.portable_root),
        (&old.home, &current.home),
    ];
    for (from, to) in pairs {
        let from = trim_end(from);
        let to = trim_end(to);
        if from.is_empty()
            || to.is_empty()
            || is_filesystem_root(from)
            || is_filesystem_root(to)
            || same_path(from, to, windows)
        {
            continue;
        }
        if out.iter().any(|r| same_path(&r.from, from, windows)) {
            continue;
        }
        out.push(RemapRule {
            from: from.to_string(),
            to: to.to_string(),
            conditional: false,
        });
    }
    out.sort_by_key(|b| std::cmp::Reverse(b.from.len()));

    let old_dir = trim_end(&old.appimage_dir);
    let cur_dir = trim_end(&current.appimage_dir);
    if !old_dir.is_empty()
        && !cur_dir.is_empty()
        && !is_filesystem_root(old_dir)
        && !is_filesystem_root(cur_dir)
        && !same_path(old_dir, cur_dir, windows)
        && !out.iter().any(|r| same_path(&r.from, old_dir, windows))
    {
        out.push(RemapRule {
            from: old_dir.to_string(),
            to: cur_dir.to_string(),
            conditional: true,
        });
    }
    out
}

fn collect_target_json_files(
    paths: &Paths,
    current: &RecordedRoots,
    xdg_data_home: Option<&Path>,
    roots_file: &Path,
) -> Vec<(PathBuf, bool)> {
    let mut out = Vec::new();
    walk_json_dir(&paths.config, roots_file, &mut out);

    let screenshots = paths.screenshot_index_file();
    if is_regular_file(&screenshots) {
        out.push((screenshots, true));
    }

    // Deployed mod manifests (`<data>/mods/<game>/deployment.json`).
    let mods_dir = paths.data.join("mods");
    if let Ok(entries) = std::fs::read_dir(&mods_dir) {
        for entry in entries.flatten() {
            if entry
                .file_type()
                .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
            {
                let manifest = entry.path().join("deployment.json");
                if is_regular_file(&manifest) {
                    out.push((manifest, false));
                }
            }
        }
    }

    // Linux Vulkan implicit layer manifests installed inside the portable home
    // (`afmf-linux`, `lsfg-vk`, `mako-render`).
    if !current.home.is_empty() {
        let home_path = Path::new(&current.home);
        let mut layer_dirs = vec![home_path.join(".local/share/vulkan/implicit_layer.d")];
        if let Some(xdg) = xdg_data_home.filter(|p| p.starts_with(home_path)) {
            let candidate = xdg.join("vulkan/implicit_layer.d");
            if !layer_dirs.contains(&candidate) {
                layer_dirs.push(candidate);
            }
        }
        for dir in layer_dirs {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if is_regular_file(&path) && path.extension().is_some_and(|e| e == "json") {
                        out.push((path, false));
                    }
                }
            }
        }
    }

    out
}

fn walk_json_dir(dir: &Path, skip: &Path, out: &mut Vec<(PathBuf, bool)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            walk_json_dir(&path, skip, out);
        } else if ft.is_file() && path != skip && path.extension().is_some_and(|e| e == "json") {
            out.push((path, false));
        }
    }
}

fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
}

fn rewrite_json_file(
    path: &Path,
    rules: &[RemapRule],
    windows: bool,
    compact: bool,
    exists: &impl Fn(&Path) -> bool,
) -> anyhow::Result<bool> {
    let bytes = std::fs::read(path)?;
    if !bytes_may_match(&bytes, rules, windows) {
        return Ok(false);
    }
    let Ok(mut value) = serde_json::from_slice::<Value>(&bytes) else {
        tracing::warn!(
            "skipping invalid JSON during relocation: {}",
            path.display()
        );
        return Ok(false);
    };
    if !remap_json_value(&mut value, rules, windows, exists) {
        return Ok(false);
    }
    if compact {
        json_store::write_compact(path, &value)?;
    } else {
        json_store::write(path, &value)?;
    }
    Ok(true)
}

fn bytes_may_match(bytes: &[u8], rules: &[RemapRule], windows: bool) -> bool {
    for rule in rules {
        if windows {
            let escaped = rule.from.replace('\\', "\\\\");
            let slashed = rule.from.replace('\\', "/");
            if contains_ignore_ascii_case(bytes, escaped.as_bytes())
                || contains_ignore_ascii_case(bytes, slashed.as_bytes())
            {
                return true;
            }
        } else if contains_bytes(bytes, rule.from.as_bytes()) {
            return true;
        }
    }
    false
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn contains_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle))
}

/// Recursively rewrite matching object keys and string values in `value`.
pub fn remap_json_value(
    value: &mut Value,
    rules: &[RemapRule],
    windows: bool,
    exists: &impl Fn(&Path) -> bool,
) -> bool {
    match value {
        Value::String(s) => {
            if let Some(next) = remap_string(s, rules, windows, exists) {
                *s = next;
                true
            } else {
                false
            }
        }
        Value::Array(items) => {
            let mut changed = false;
            for item in items {
                if remap_json_value(item, rules, windows, exists) {
                    changed = true;
                }
            }
            changed
        }
        Value::Object(map) => {
            let mut changed = false;
            let keys_need_remap = map
                .keys()
                .any(|k| remap_string(k, rules, windows, exists).is_some());
            if keys_need_remap {
                let old = std::mem::take(map);
                let mut rebuilt = Map::with_capacity(old.len());
                for (k, mut v) in old {
                    let new_key = match remap_string(&k, rules, windows, exists) {
                        Some(nk) => {
                            changed = true;
                            nk
                        }
                        None => k,
                    };
                    if remap_json_value(&mut v, rules, windows, exists) {
                        changed = true;
                    }
                    rebuilt.insert(new_key, v);
                }
                *map = rebuilt;
            } else {
                for v in map.values_mut() {
                    if remap_json_value(v, rules, windows, exists) {
                        changed = true;
                    }
                }
            }
            changed
        }
        _ => false,
    }
}

/// Rewrite every matching root prefix inside a JSON string value or key.
pub fn remap_string(
    input: &str,
    rules: &[RemapRule],
    windows: bool,
    exists: &impl Fn(&Path) -> bool,
) -> Option<String> {
    let mut current: Option<String> = None;

    for rule in rules {
        let src = current.as_deref().unwrap_or(input);
        let replaced = if rule.conditional {
            remap_conditional(src, &rule.from, &rule.to, windows, exists)
        } else {
            remap_unconditional(src, &rule.from, &rule.to, windows)
        };
        if let Some(next) = replaced {
            current = Some(next);
        }
    }

    current
}

fn remap_conditional(
    src: &str,
    from: &str,
    to: &str,
    windows: bool,
    exists: &impl Fn(&Path) -> bool,
) -> Option<String> {
    // Support plain paths, single-quoted Heroic wine paths, and `file://` URLs.
    let (prefix, inner, suffix) = if let Some(rest) = src.strip_prefix("file://") {
        ("file://", rest, "")
    } else if let Some(inner) = src.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        ("'", inner, "'")
    } else {
        ("", src, "")
    };
    let rest = strip_path_prefix(inner, from, windows)?;
    let candidate = format!("{to}{rest}");
    if !exists(Path::new(inner)) && exists(Path::new(&candidate)) {
        Some(format!("{prefix}{candidate}{suffix}"))
    } else {
        None
    }
}

fn remap_unconditional(src: &str, from: &str, to: &str, windows: bool) -> Option<String> {
    if from.is_empty() || src.len() < from.len() {
        return None;
    }
    let mut out: Option<String> = None;
    let mut copied = 0usize;
    let mut pos = 0usize;

    while pos + from.len() <= src.len() {
        let Some(tail) = src.get(pos..) else {
            break;
        };
        if starts_path_token(src, pos)
            && let Some(matched_len) = match_prefix_len(tail, from, windows)
        {
            let end = pos + matched_len;
            if ends_path_token(src, end) {
                let buf = out.get_or_insert_with(|| String::with_capacity(src.len()));
                if let Some(before) = src.get(copied..pos) {
                    buf.push_str(before);
                }
                buf.push_str(to);
                copied = end;
                pos = end;
                continue;
            }
        }
        // Advance by one UTF-8 scalar value.
        let step = tail.chars().next().map_or(1, char::len_utf8);
        pos += step;
    }

    let mut buf = out?;
    if let Some(rest) = src.get(copied..) {
        buf.push_str(rest);
    }
    Some(buf)
}

fn starts_path_token(src: &str, pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    let Some(before) = src.get(..pos) else {
        return false;
    };
    if before.ends_with("file://") || before.ends_with("file:///") {
        return true;
    }
    before
        .chars()
        .next_back()
        .is_some_and(|c| matches!(c, '\'' | '"' | '=' | ':' | ';' | ' ' | '\t' | '\n'))
}

fn ends_path_token(src: &str, end: usize) -> bool {
    match src.get(end..).and_then(|s| s.chars().next()) {
        None => true,
        Some(c) => matches!(
            c,
            '/' | '\\' | '\'' | '"' | ':' | ';' | ' ' | '\t' | '\n' | '\r'
        ),
    }
}

fn strip_path_prefix<'a>(path: &'a str, root: &str, windows: bool) -> Option<&'a str> {
    let root = trim_end(root);
    let len = match_prefix_len(path, root, windows)?;
    let rest = path.get(len..)?;
    (rest.is_empty() || rest.starts_with(['/', '\\'])).then_some(rest)
}

fn match_prefix_len(text: &str, prefix: &str, windows: bool) -> Option<usize> {
    if !windows {
        return text.starts_with(prefix).then_some(prefix.len());
    }
    let mut t_chars = text.char_indices();
    let mut matched = 0usize;
    for p_ch in prefix.chars() {
        let (idx, t_ch) = t_chars.next()?;
        let sep_match = (p_ch == '/' || p_ch == '\\') && (t_ch == '/' || t_ch == '\\');
        let char_match = sep_match || t_ch.eq_ignore_ascii_case(&p_ch);
        if !char_match {
            return None;
        }
        matched = idx + t_ch.len_utf8();
    }
    Some(matched)
}

fn same_path(a: &str, b: &str, windows: bool) -> bool {
    let (a, b) = (trim_end(a), trim_end(b));
    if windows {
        match_prefix_len(a, b, true).is_some_and(|len| len == a.len())
    } else {
        a == b
    }
}

fn trim_end(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() { path } else { trimmed }
}

fn is_filesystem_root(path: &str) -> bool {
    let p = path.trim();
    if p.is_empty() || p == "/" || p == "\\" {
        return true;
    }
    let bytes = p.as_bytes();
    bytes.len() == 2
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':')
}
