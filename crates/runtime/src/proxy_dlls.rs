//! Bounded detection of local Windows/mod proxy DLLs placed beside a game
//! executable so Wine and Proton load them (`native,builtin`) instead of
//! silently falling back to Wine's builtin Windows libraries.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use irori_core::dll_override::is_wine_builtin_proxy_dll;

/// Scan `game_root` and (when distinct) the executable's parent directory for
/// local Windows/Wine builtin proxy DLLs that Wine/Proton would otherwise
/// shadow with builtins.
///
/// Any DLL stems present in `managed_stems` (for example ReShade or OptiScaler
/// proxy DLLs already tracked by Irori) are excluded to avoid duplicates.
pub fn detect_local_proxy_dlls(
    game_root: &Path,
    exe_path: Option<&Path>,
    managed_stems: &[String],
) -> Vec<String> {
    let excluded_managed: BTreeSet<String> = managed_stems
        .iter()
        .map(|s| normalize_stem(s))
        .filter(|s| !s.is_empty())
        .collect();

    let mut dirs = Vec::with_capacity(2);
    if let Some(exe_dir) = exe_path.and_then(Path::parent)
        && exe_dir.is_dir()
    {
        dirs.push(exe_dir.to_path_buf());
    }
    if game_root.is_dir() && !dirs.iter().any(|d| d == game_root) {
        dirs.push(game_root.to_path_buf());
    }

    let mut found = BTreeSet::new();
    for dir in dirs {
        scan_dir_shallow(&dir, &excluded_managed, &mut found);
    }
    found.into_iter().collect()
}

fn scan_dir_shallow(dir: &Path, managed: &BTreeSet<String>, out: &mut BTreeSet<String>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut count = 0usize;

    for entry in rd.flatten() {
        count += 1;
        if count > 4_000 {
            break;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("dll") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let stem_lower = stem.to_ascii_lowercase();
        if !managed.contains(&stem_lower) && is_wine_builtin_proxy_dll(&stem_lower) {
            out.insert(stem_lower);
        }
    }
}

fn normalize_stem(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_string()
}

#[cfg(test)]
#[path = "proxy_dlls_tests.rs"]
mod tests;
