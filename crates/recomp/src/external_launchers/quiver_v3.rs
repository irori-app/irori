//! Parser for Quiver Launcher 3.x libraries (`apps.json` or legacy `games.json`
//! paired with `settings.json`).
//!
//! In Quiver 3.x, apps installed to the default location store `"installPath": null`
//! and resolve against `AppsPath` from `settings.json` (which may begin with a UTF-8
//! BOM and use PascalCase or camelCase keys) or the `<data_dir>/Apps` fallback.

use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use super::{ExternalInstallEntry, clean_cur_dir, current_os, is_clean_abs_path};
use crate::catalog::CatalogSource;
use crate::match_asset::Os;

/// Top-level metadata files written by Quiver 3.x that do not count as an
/// installed game payload.
const V3_BOOKKEEPING: &[&str] = &[
    "version.txt",
    "installed-build.txt",
    "android-package.txt",
    "quiver-launch.log",
    "Place app files here.txt",
    ".quiver-mods.json",
    "msi-install.json",
    "selected_executable.txt",
    ".quiver-version",
];

fn read_json_value(path: &Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let trimmed = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice(trimmed).ok()
}

fn get_ci<'a>(val: &'a Value, key: &str) -> Option<&'a Value> {
    val.as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

fn field_ci<'a>(val: &'a Value, key: &str) -> Option<&'a str> {
    get_ci(val, key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn library_file(data_dir: &Path) -> Option<PathBuf> {
    ["apps.json", "games.json"]
        .into_iter()
        .map(|name| data_dir.join(name))
        .find(|p| p.is_file())
}

/// Resolve a path from Quiver 3.x config (`AppsPath`, `installPath`, or
/// `linuxPrefixPath`), rejecting `..` traversal components.
fn resolve_v3_path(base: &Path, alt_base: Option<&Path>, raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    if path.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let resolved = if path.is_absolute() {
        clean_cur_dir(path)
    } else {
        let primary = clean_cur_dir(&base.join(path));
        if primary.exists() {
            primary
        } else if let Some(alt) = alt_base {
            let secondary = clean_cur_dir(&alt.join(path));
            if secondary.exists() {
                secondary
            } else {
                primary
            }
        } else {
            primary
        }
    };
    is_clean_abs_path(&resolved).then_some(resolved)
}

fn clean_folder_name(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute()
        || !rel
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let clean = clean_cur_dir(rel);
    (!clean.as_os_str().is_empty()).then_some(clean)
}

fn has_non_bookkeeping_file(dir: &Path, depth: usize) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten().take(1000) {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if depth < 8 && has_non_bookkeeping_file(&entry.path(), depth + 1) {
                return true;
            }
        } else {
            let name = entry.file_name();
            let is_meta = depth == 0
                && V3_BOOKKEEPING
                    .iter()
                    .any(|b| name.to_string_lossy().eq_ignore_ascii_case(b));
            if !is_meta {
                return true;
            }
        }
    }
    false
}

fn is_installed_v3_dir(dir: &Path) -> bool {
    dir.is_dir()
        && !dir.join("install-incomplete.txt").exists()
        && !dir.join("flatpak-install.json").exists()
        && !dir.join("msi-install.json").exists()
        && has_non_bookkeeping_file(dir, 0)
}

fn read_v3_version(dir: &Path) -> String {
    for file in [".quiver-version", "version.txt"] {
        if let Ok(raw) = std::fs::read_to_string(dir.join(file)) {
            let trimmed = raw.trim().trim_start_matches('\u{FEFF}').trim();
            if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("unknown") {
                return trimmed.to_owned();
            }
        }
    }
    String::new()
}

fn read_v3_selected_executable(dir: &Path) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(dir.join("selected_executable.txt")).ok()?;
    let line = raw
        .lines()
        .map(|l| l.trim().trim_start_matches('\u{FEFF}').trim())
        .find(|l| !l.is_empty())?;
    resolve_v3_path(dir, None, line).filter(|p| p.is_file())
}

fn candidate_apps_dirs(data_dir: &Path, settings: &Value) -> Vec<PathBuf> {
    let current_dir = data_dir.join("current");
    let mut dirs = Vec::new();
    if let Some(raw) = field_ci(settings, "appsPath")
        && let Some(resolved) = resolve_v3_path(data_dir, Some(&current_dir), raw)
    {
        dirs.push(resolved);
    }
    for default_name in ["Apps", "apps"] {
        let cand = clean_cur_dir(&data_dir.join(default_name));
        if is_clean_abs_path(&cand) && !dirs.iter().any(|d| d == &cand) {
            dirs.push(cand);
        }
    }
    dirs
}

/// Read installed entries from a Quiver Launcher 3.x library (`apps.json` or
/// `games.json` + `settings.json`).
pub(super) fn parse_quiver_v3_library(data_dir: &Path) -> Vec<ExternalInstallEntry> {
    let Some(lib_path) = library_file(data_dir) else {
        return Vec::new();
    };
    let Some(doc) = read_json_value(&lib_path) else {
        return Vec::new();
    };
    let Some(list) = get_ci(&doc, "apps")
        .and_then(Value::as_array)
        .or_else(|| doc.as_array())
    else {
        return Vec::new();
    };
    // Guard against unrelated `apps.json` files: a Quiver library has at least
    // one entry with a repository or catalogEntryId.
    if !list
        .iter()
        .any(|a| field_ci(a, "repository").is_some() || field_ci(a, "catalogEntryId").is_some())
    {
        return Vec::new();
    }

    let settings = read_json_value(&data_dir.join("settings.json")).unwrap_or(Value::Null);
    let apps_dirs = candidate_apps_dirs(data_dir, &settings);
    let current_dir = data_dir.join("current");

    list.iter()
        .filter_map(|app| {
            let name = field_ci(app, "name")?.to_owned();
            let own = field_ci(app, "installPath")
                .and_then(|p| resolve_v3_path(data_dir, Some(&current_dir), p));
            let folder_rel = field_ci(app, "folderName").and_then(clean_folder_name);

            let folder = own
                .into_iter()
                .chain(
                    folder_rel
                        .iter()
                        .flat_map(|rel| apps_dirs.iter().map(move |base| base.join(rel))),
                )
                .find(|dir| is_clean_abs_path(dir) && is_installed_v3_dir(dir))?;

            let repo = field_ci(app, "repository")
                .filter(|r| r.contains('/'))
                .map(str::to_owned);
            let provider = field_ci(app, "repositorySource")
                .unwrap_or("github")
                .to_ascii_lowercase();
            let catalog_id = field_ci(app, "catalogEntryId").map(str::to_owned);
            let id = catalog_id
                .or_else(|| repo.as_deref().map(|r| format!("{provider}:{r}")))
                .or_else(|| field_ci(app, "folderName").map(str::to_owned))
                .unwrap_or_else(|| name.clone());

            let executable = read_v3_selected_executable(&folder);
            let prefix = if cfg!(target_os = "linux") {
                field_ci(app, "linuxPrefixPath")
                    .and_then(|p| resolve_v3_path(&folder, None, p))
                    .filter(|p| p.is_dir())
            } else {
                None
            };
            let exe_is_windows = executable.as_ref().is_some_and(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            });
            let os = if cfg!(not(windows)) && (prefix.is_some() || exe_is_windows) {
                Os::Windows
            } else {
                current_os()
            };

            Some(ExternalInstallEntry {
                launcher: CatalogSource::Quiver,
                id,
                repo,
                name,
                game: String::new(),
                version: read_v3_version(&folder),
                os,
                folder,
                executable,
                preferred_executables: Vec::new(),
                asset: String::new(),
                sha256: None,
                files: None,
                installed_at: 0,
                prefix,
                played_secs: 0,
                last_played: 0,
                sessions: Vec::new(),
                inputs: std::collections::BTreeMap::new(),
                launch_options: super::ExternalLaunchOptions::default(),
            })
        })
        .collect()
}
