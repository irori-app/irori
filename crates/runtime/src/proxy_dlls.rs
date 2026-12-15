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
mod tests {
    use super::*;

    #[test]
    fn detects_only_wine_builtin_proxies_and_ignores_non_system_dlls() {
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("Binaries").join("Win64");
        fs::create_dir_all(&bin_dir).unwrap();
        let exe = bin_dir.join("Game-Win64-Shipping.exe");
        fs::write(&exe, b"").unwrap();

        // Known Wine builtin proxy DLLs dropped by mod loaders.
        fs::write(bin_dir.join("d3d8.dll"), b"").unwrap();
        fs::write(bin_dir.join("d3d9.dll"), b"").unwrap();
        fs::write(bin_dir.join("d3d12.dll"), b"").unwrap();
        fs::write(bin_dir.join("msimg32.dll"), b"").unwrap();
        fs::write(bin_dir.join("winmm.dll"), b"").unwrap();
        fs::write(bin_dir.join("dinput8.dll"), b"").unwrap();

        // Non-system game or mod DLLs paired with .ini/.cfg/.asi must NOT be overridden.
        fs::write(bin_dir.join("dacom.dll"), b"").unwrap();
        fs::write(bin_dir.join("dacom.ini"), b"").unwrap();
        fs::write(bin_dir.join("dxwrapper.dll"), b"").unwrap();
        fs::write(bin_dir.join("dxwrapper.ini"), b"").unwrap();
        fs::write(bin_dir.join("flplusplus.dll"), b"").unwrap();
        fs::write(bin_dir.join("flplusplus.cfg"), b"").unwrap();
        fs::write(bin_dir.join("CustomModHook64.dll"), b"").unwrap();
        fs::write(bin_dir.join("CustomModHook64.asi"), b"").unwrap();
        fs::write(bin_dir.join("vorbisfile.dll"), b"").unwrap();
        fs::write(bin_dir.join("vorbisfile.ini"), b"").unwrap();

        // Runtime/engine and arbitrary game DLLs must be skipped.
        fs::write(bin_dir.join("vcruntime140.dll"), b"").unwrap();
        fs::write(bin_dir.join("UnityPlayer.dll"), b"").unwrap();
        fs::write(bin_dir.join("d3dcompiler_47.dll"), b"").unwrap();
        fs::write(bin_dir.join("GameCore.dll"), b"").unwrap();

        // Managed by ReShade/OptiScaler -> excluded when passed in managed_stems.
        fs::write(bin_dir.join("dxgi.dll"), b"").unwrap();

        let detected = detect_local_proxy_dlls(dir.path(), Some(&exe), &[String::from("dxgi.dll")]);
        assert_eq!(
            detected,
            vec!["d3d12", "d3d8", "d3d9", "dinput8", "msimg32", "winmm"]
        );
    }
}
