//! Bounded detection of local Windows/mod proxy DLLs placed beside a game
//! executable so Wine and Proton load them (`native,builtin`) instead of
//! silently falling back to Wine's builtin Windows libraries.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// Standard Windows system DLL stems frequently dropped beside a game's `.exe`
/// by mod loaders (Ultimate ASI Loader, BepInEx, SpecialK, Reloaded-II,
/// Flawless Widescreen, co-op/LAN wrappers) that Wine ignores unless overridden
/// in `WINEDLLOVERRIDES`.
const KNOWN_PROXY_STEMS: &[&str] = &[
    "winmm",
    "version",
    "dinput8",
    "dinput",
    "dsound",
    "winhttp",
    "xinput1_3",
    "xinput1_4",
    "xinput9_1_0",
    "dbghelp",
    "d3d8",
    "d3d9",
    "d3d10",
    "d3d11",
    "dxgi",
    "opengl32",
    "msacm32",
    "wsock32",
    "ws2_32",
    "iphlpapi",
    "crypt32",
    "uxtheme",
    "dwmapi",
    "dxva2",
    "nvapi64",
    "wininet",
    "vorbisfile",
    "ddraw",
    "dplayx",
    "comctl32",
    "ole32",
    "shlwapi",
];

/// DLL stem prefixes belonging to standard runtimes or game engines that
/// should never be auto-injected as proxy overrides.
const EXCLUDED_PREFIXES: &[&str] = &[
    "api-ms-",
    "ext-ms-",
    "vcruntime",
    "msvcp",
    "msvcr",
    "ucrtbase",
    "concrt",
    "vcomp",
    "d3dcompiler_",
    "d3dx",
    "xaudio",
    "x3daudio",
    "xapofx",
    "physx",
    "nvngx",
    "libxess",
    "amd_fidelityfx",
    "ffx_",
    "sl.",
    "unityplayer",
    "gameassembly",
    "mono",
    "qt5",
    "qt6",
    "sdl2",
    "sdl3",
    "fmod",
    "wwise",
    "bink",
    "oo2core",
    "eoossdk",
    "eossdk",
    "galaxy",
    "steam_api",
    "steamclient",
    "tier0",
    "vstdlib",
    "avcodec",
    "avformat",
    "avutil",
    "swscale",
    "libcurl",
    "libssl",
    "libcrypto",
    "zlib",
];

/// Scan `game_root` and (when distinct) the executable's parent directory for
/// local proxy/hook DLLs that Wine/Proton would otherwise shadow with builtins.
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
    let mut dlls: Vec<String> = Vec::new();
    let mut companion_stems: BTreeSet<String> = BTreeSet::new();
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
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let stem_lower = stem.to_ascii_lowercase();
        if ext.eq_ignore_ascii_case("dll") {
            dlls.push(stem_lower);
        } else if ext.eq_ignore_ascii_case("ini")
            || ext.eq_ignore_ascii_case("cfg")
            || ext.eq_ignore_ascii_case("asi")
        {
            companion_stems.insert(stem_lower);
        }
    }

    for stem in dlls {
        if managed.contains(&stem) || is_excluded_runtime(&stem) {
            continue;
        }
        if KNOWN_PROXY_STEMS.contains(&stem.as_str()) || companion_stems.contains(&stem) {
            out.insert(stem);
        }
    }
}

fn is_excluded_runtime(stem_lower: &str) -> bool {
    EXCLUDED_PREFIXES
        .iter()
        .any(|prefix| stem_lower.starts_with(prefix))
}

fn normalize_stem(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_known_proxies_and_ini_paired_hooks_while_skipping_runtimes() {
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("Binaries").join("Win64");
        fs::create_dir_all(&bin_dir).unwrap();
        let exe = bin_dir.join("Game-Win64-Shipping.exe");
        fs::write(&exe, b"").unwrap();

        // Known Windows proxy DLLs dropped by mod loaders.
        fs::write(bin_dir.join("winmm.dll"), b"").unwrap();
        fs::write(bin_dir.join("dinput8.dll"), b"").unwrap();
        // Custom hook DLL paired with its own .ini file.
        fs::write(bin_dir.join("CustomModHook64.dll"), b"").unwrap();
        fs::write(bin_dir.join("CustomModHook64.ini"), b"").unwrap();
        // Runtime/engine DLLs that must be skipped.
        fs::write(bin_dir.join("vcruntime140.dll"), b"").unwrap();
        fs::write(bin_dir.join("UnityPlayer.dll"), b"").unwrap();
        fs::write(bin_dir.join("d3dcompiler_47.dll"), b"").unwrap();
        // Unrelated arbitrary game DLL without companion config must be skipped.
        fs::write(bin_dir.join("GameCore.dll"), b"").unwrap();
        // Managed by ReShade/OptiScaler -> excluded when passed in managed_stems.
        fs::write(bin_dir.join("dxgi.dll"), b"").unwrap();

        let detected = detect_local_proxy_dlls(dir.path(), Some(&exe), &[String::from("dxgi.dll")]);
        assert_eq!(detected, vec!["custommodhook64", "dinput8", "winmm"]);
    }
}
