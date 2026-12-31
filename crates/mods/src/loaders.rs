//! Game-specific mod loader detection and Wine proxy DLL resolution:
//!
//! - Elder Scrolls / Fallout / Bethesda script extenders (reusing
//!   [`crate::bethesda::detect`] and adding Morrowind `MWSE` and Oblivion
//!   Remastered `OBSE64` without altering `Plugins.txt` behavior).
//! - Unity engine detection and `BepInEx` / `MelonLoader` selection,
//!   managed loader classification, and `WINEDLLOVERRIDES` directives.

use std::collections::BTreeSet;
use std::path::Path;

use crate::bethesda::{self, Game as BethesdaGame};
use crate::fsutil::{CaseAligner, join_rel};
use crate::model::{ModEntry, ModSource, UnityModLoader};

/// Maximum directory entries inspected during shallow game-folder probes.
const MAX_SCAN_ENTRIES: usize = 512;

/// Proxy DLL loaded by BepInEx via Unity Doorstop.
const BEPINEX_PROXY_DLL: &str = "winhttp";

/// Proxy DLL loaded by MelonLoader.
const MELONLOADER_PROXY_DLL: &str = "version";

/// Script extender metadata for a detected Elder Scrolls, Fallout, or Bethesda title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtenderSpec {
    /// Short display name (`SKSE`, `F4SE`, `OBSE`, `OBSE64`, `NVSE`, `FOSE`, `MWSE`, `SFSE`).
    pub name: &'static str,
    /// Candidate loader executable paths relative to `game_dir` (`/`-separated),
    /// ordered from most specific to fallback.
    pub loaders: &'static [&'static str],
}

/// Detect whether `game_dir` holds an Elder Scrolls, Fallout, or Bethesda title
/// with a known script extender.
pub fn detect_bethesda_extender(game_dir: &Path) -> Option<ExtenderSpec> {
    if let Some(game) = bethesda::detect(game_dir) {
        let loaders: &'static [&'static str] = match game {
            BethesdaGame::Oblivion => &["obse_loader.exe"],
            BethesdaGame::Fallout3 => &["fose_loader.exe"],
            BethesdaGame::FalloutNv => &["nvse_loader.exe"],
            BethesdaGame::Skyrim => &["skse_loader.exe"],
            BethesdaGame::SkyrimSe => &["skse64_loader.exe"],
            BethesdaGame::SkyrimVr => &["sksevr_loader.exe"],
            BethesdaGame::Fallout4 => &["f4se_loader.exe"],
            BethesdaGame::Fallout4Vr => &["f4sevr_loader.exe"],
            BethesdaGame::Starfield => &["sfse_loader.exe"],
        };
        return Some(ExtenderSpec {
            name: game.extender_name(),
            loaders,
        });
    }

    if is_oblivion_remastered(game_dir) {
        return Some(ExtenderSpec {
            name: "OBSE64",
            loaders: &[
                "OblivionRemastered/Binaries/Win64/obse64_loader.exe",
                "obse64_loader.exe",
            ],
        });
    }

    if has_root_file_ci(game_dir, "morrowind.exe") {
        return Some(ExtenderSpec {
            name: "MWSE",
            loaders: &["MWSE Loader.exe", "mwse_loader.exe"],
        });
    }

    None
}

/// Find the first matching script extender loader path (relative to `game_dir`,
/// `/`-separated) present either directly in `game_dir` or in an enabled mod's
/// indexed files, preserving exact on-disk casing.
pub fn find_extender_loader(
    game_dir: &Path,
    enabled: &[(String, Vec<String>)],
    candidates: &[&str],
) -> Option<String> {
    let mut aligner = CaseAligner::new(game_dir);
    for candidate in candidates {
        let aligned = aligner.align(candidate);
        if join_rel(game_dir, &aligned).is_file() {
            return Some(aligned);
        }
    }
    for candidate in candidates {
        if let Some(found) = enabled.iter().flat_map(|(_, files)| files).find(|f| {
            let norm = f.replace('\\', "/");
            norm.eq_ignore_ascii_case(candidate)
        }) {
            return Some(found.replace('\\', "/"));
        }
    }
    None
}

/// Whether `target_exe` points to any of the candidate script extender loaders
/// (compared by filename without ASCII case).
pub fn target_matches_extender(target_exe: &str, candidates: &[&str]) -> bool {
    let target = target_exe.trim().rsplit(['/', '\\']).next().unwrap_or("");
    if target.is_empty() {
        return false;
    }
    candidates.iter().any(|cand| {
        let name = cand.rsplit(['/', '\\']).next().unwrap_or(cand);
        target.eq_ignore_ascii_case(name)
    })
}

/// Fast, bounded check for whether `game_dir` (or `exe_path`'s parent folder
/// when inside `game_dir`) is a Unity game.
pub fn is_unity_game(game_dir: &Path, exe_path: Option<&Path>) -> bool {
    if let Some(exe_dir) = exe_path.and_then(Path::parent)
        && exe_dir != game_dir
        && exe_dir.starts_with(game_dir)
        && dir_looks_like_unity(exe_dir)
    {
        return true;
    }
    dir_looks_like_unity(game_dir)
}

/// Presence of unmanaged `BepInEx` / `MelonLoader` installations directly in
/// `game_dir`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnmanagedUnityLoaders {
    pub bepinex: bool,
    pub melonloader: bool,
}

/// Shallow case-insensitive scan of `game_dir` for unmanaged `BepInEx` or
/// `MelonLoader` files.
pub fn detect_unmanaged_unity_loaders(game_dir: &Path) -> UnmanagedUnityLoaders {
    let Ok(rd) = std::fs::read_dir(game_dir) else {
        return UnmanagedUnityLoaders::default();
    };
    let mut has_bepinex_dir = false;
    let mut has_melon_dir = false;
    let mut has_doorstop_ini = false;
    let mut has_winhttp = false;
    let mut has_dobby = false;
    let mut has_version = false;

    for entry in rd.take(MAX_SCAN_ENTRIES).flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if is_dir {
            if name == "bepinex" {
                has_bepinex_dir = true;
            } else if name == "melonloader" {
                has_melon_dir = true;
            }
        } else {
            match name.as_str() {
                "doorstop_config.ini" => has_doorstop_ini = true,
                "winhttp.dll" => has_winhttp = true,
                "dobby.dll" => has_dobby = true,
                "version.dll" => has_version = true,
                _ => {}
            }
        }
    }

    UnmanagedUnityLoaders {
        bepinex: has_bepinex_dir || (has_doorstop_ini && has_winhttp),
        melonloader: has_melon_dir || (has_dobby && has_version),
    }
}

/// Classify whether a managed mod entry is a Unity mod loader package itself
/// (`BepInEx` or `MelonLoader`), as opposed to a regular plugin mod.
pub fn classify_unity_loader_mod(entry: &ModEntry, files: &[String]) -> Option<UnityModLoader> {
    if !files.is_empty() {
        let mut is_bepinex = false;
        let mut is_melon = false;
        for rel in files {
            let norm = rel.replace('\\', "/").to_ascii_lowercase();
            if norm.starts_with("bepinex/core/")
                || norm.starts_with("bepinex/preloader/")
                || norm == "doorstop_config.ini"
            {
                is_bepinex = true;
            } else if norm.starts_with("melonloader/") || norm == "dobby.dll" {
                is_melon = true;
            }
        }
        if is_bepinex && !is_melon {
            return Some(UnityModLoader::BepInEx);
        }
        if is_melon && !is_bepinex {
            return Some(UnityModLoader::MelonLoader);
        }
        return None;
    }

    let lower_name = entry.name.trim().to_ascii_lowercase();
    if lower_name.contains("bepinexpack") || lower_name == "bepinex" {
        return Some(UnityModLoader::BepInEx);
    }
    if lower_name == "melonloader" {
        return Some(UnityModLoader::MelonLoader);
    }
    if let ModSource::Thunderstore { name, .. } = &entry.source {
        let ts = name.trim().to_ascii_lowercase();
        if ts.contains("bepinexpack") || ts == "bepinex" {
            return Some(UnityModLoader::BepInEx);
        }
        if ts == "melonloader" {
            return Some(UnityModLoader::MelonLoader);
        }
    }
    None
}

/// Resolve the effective active [`UnityModLoader`] for UI display and launch
/// decisions when `explicit` may be `None` (legacy / untouched `mods.json`).
pub fn resolve_active_unity_loader(
    explicit: Option<UnityModLoader>,
    managed_bepinex_enabled: bool,
    managed_melon_enabled: bool,
    unmanaged: UnmanagedUnityLoaders,
    is_windows: bool,
) -> UnityModLoader {
    if let Some(choice) = explicit {
        return choice;
    }
    if managed_bepinex_enabled {
        return UnityModLoader::BepInEx;
    }
    if managed_melon_enabled {
        return UnityModLoader::MelonLoader;
    }
    if is_windows {
        if unmanaged.bepinex && !unmanaged.melonloader {
            return UnityModLoader::BepInEx;
        }
        if unmanaged.melonloader && !unmanaged.bepinex {
            return UnityModLoader::MelonLoader;
        }
    }
    UnityModLoader::Off
}

/// Wine DLL override directives for mod proxy DLLs.
///
/// - `native_builtin`: DLL stems that should be loaded with `n,b`
/// - `builtin_only`: DLL stems that should be forced to `b` (builtin) so an
///   unmanaged loader DLL in `game_dir` does not load when turned off or when
///   the competing Unity loader is selected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnityProxyDirectives {
    pub native_builtin: Vec<String>,
    pub builtin_only: Vec<String>,
}

/// Combine managed mod proxy DLLs (`base_proxy_dlls`) with an optional explicit
/// Unity mod loader selection and unmanaged loader detection in `game_dir`.
pub fn resolve_unity_proxy_directives(
    game_dir: &Path,
    selection: Option<UnityModLoader>,
    base_proxy_dlls: &[String],
) -> UnityProxyDirectives {
    let mut native: BTreeSet<String> = base_proxy_dlls
        .iter()
        .map(|d| d.trim().to_ascii_lowercase())
        .filter(|d| !d.is_empty())
        .collect();
    let mut builtin = BTreeSet::new();

    let Some(loader) = selection else {
        return UnityProxyDirectives {
            native_builtin: native.into_iter().collect(),
            builtin_only: Vec::new(),
        };
    };

    let unmanaged = detect_unmanaged_unity_loaders(game_dir);
    match loader {
        UnityModLoader::BepInEx => {
            native.insert(BEPINEX_PROXY_DLL.to_string());
            if unmanaged.melonloader {
                native.remove(MELONLOADER_PROXY_DLL);
                builtin.insert(MELONLOADER_PROXY_DLL.to_string());
            }
        }
        UnityModLoader::MelonLoader => {
            native.insert(MELONLOADER_PROXY_DLL.to_string());
            if unmanaged.bepinex {
                native.remove(BEPINEX_PROXY_DLL);
                builtin.insert(BEPINEX_PROXY_DLL.to_string());
            }
        }
        UnityModLoader::Off => {
            if unmanaged.bepinex {
                native.remove(BEPINEX_PROXY_DLL);
                builtin.insert(BEPINEX_PROXY_DLL.to_string());
            }
            if unmanaged.melonloader {
                native.remove(MELONLOADER_PROXY_DLL);
                builtin.insert(MELONLOADER_PROXY_DLL.to_string());
            }
        }
    }

    UnityProxyDirectives {
        native_builtin: native.into_iter().collect(),
        builtin_only: builtin.into_iter().collect(),
    }
}

fn is_oblivion_remastered(game_dir: &Path) -> bool {
    if has_root_file_ci(game_dir, "oblivionremastered.exe") {
        return true;
    }
    let mut aligner = CaseAligner::new(game_dir);
    let shipping =
        aligner.align("OblivionRemastered/Binaries/Win64/OblivionRemastered-Win64-Shipping.exe");
    join_rel(game_dir, &shipping).is_file()
}

fn has_root_file_ci(dir: &Path, target_lower: &str) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    rd.take(MAX_SCAN_ENTRIES).flatten().any(|e| {
        e.file_type().is_ok_and(|t| t.is_file())
            && e.file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(target_lower)
    })
}

fn dir_looks_like_unity(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.take(MAX_SCAN_ENTRIES).flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_file() {
            if matches!(
                name.as_str(),
                "unityplayer.dll" | "unityplayer.so" | "unityplayer.dylib" | "gameassembly.dll"
            ) {
                return true;
            }
        } else if ft.is_dir() && name.ends_with("_data") && data_dir_has_unity_marker(&entry.path())
        {
            return true;
        }
    }
    false
}

fn data_dir_has_unity_marker(data_dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(data_dir) else {
        return false;
    };
    for entry in rd.take(MAX_SCAN_ENTRIES).flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_file()
            && matches!(
                name.as_str(),
                "globalgamemanagers" | "globalgamemanagers.assets" | "data.unity3d" | "boot.config"
            )
        {
            return true;
        }
        if ft.is_dir() && matches!(name.as_str(), "managed" | "il2cpp_data") {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ModList;

    fn touch(root: &Path, rel: &str) {
        let path = join_rel(root, rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, b"x").unwrap();
    }

    fn mod_entry(name: &str, source: ModSource) -> ModEntry {
        ModEntry {
            id: "mod-1".into(),
            name: name.into(),
            version: None,
            author: None,
            summary: None,
            source,
            addon: false,
            enabled: true,
            installed_at: String::new(),
            size: 0,
            files: 0,
            dependencies: Vec::new(),
            deploy_to_root: false,
            root_strip_prefix: None,
        }
    }

    #[test]
    fn bethesda_extenders_cover_all_elder_scrolls_fallout_and_starfield() {
        let cases = [
            ("Oblivion.exe", "OBSE", "obse_loader.exe"),
            ("Fallout3.exe", "FOSE", "fose_loader.exe"),
            ("FalloutNV.exe", "NVSE", "nvse_loader.exe"),
            ("TESV.exe", "SKSE", "skse_loader.exe"),
            ("SkyrimSE.exe", "SKSE", "skse64_loader.exe"),
            ("SkyrimVR.exe", "SKSEVR", "sksevr_loader.exe"),
            ("Fallout4.exe", "F4SE", "f4se_loader.exe"),
            ("Fallout4VR.exe", "F4SEVR", "f4sevr_loader.exe"),
            ("Starfield.exe", "SFSE", "sfse_loader.exe"),
            ("Morrowind.exe", "MWSE", "MWSE Loader.exe"),
            (
                "OblivionRemastered.exe",
                "OBSE64",
                "OblivionRemastered/Binaries/Win64/obse64_loader.exe",
            ),
        ];
        for (exe, expected_name, expected_first_loader) in cases {
            let tmp = tempfile::tempdir().unwrap();
            touch(tmp.path(), exe);
            let spec = detect_bethesda_extender(tmp.path())
                .unwrap_or_else(|| panic!("expected extender for {exe}"));
            assert_eq!(spec.name, expected_name);
            assert_eq!(spec.loaders.first().copied(), Some(expected_first_loader));
        }

        // Nested Oblivion Remastered Shipping exe without root stub.
        let remastered = tempfile::tempdir().unwrap();
        touch(
            remastered.path(),
            "OblivionRemastered/Binaries/Win64/OblivionRemastered-Win64-Shipping.exe",
        );
        let spec = detect_bethesda_extender(remastered.path()).unwrap();
        assert_eq!(spec.name, "OBSE64");
        touch(
            remastered.path(),
            "OblivionRemastered/Binaries/Win64/OBSE64_Loader.exe",
        );
        assert_eq!(
            find_extender_loader(remastered.path(), &[], spec.loaders).as_deref(),
            Some("OblivionRemastered/Binaries/Win64/OBSE64_Loader.exe")
        );

        // Non-Bethesda game returns None.
        let other = tempfile::tempdir().unwrap();
        touch(other.path(), "Game.exe");
        assert_eq!(detect_bethesda_extender(other.path()), None);
    }

    #[test]
    fn unity_detection_matches_unity_layouts_and_rejects_others() {
        let dll = tempfile::tempdir().unwrap();
        touch(dll.path(), "UnityPlayer.dll");
        assert!(is_unity_game(dll.path(), None));

        let linux = tempfile::tempdir().unwrap();
        touch(linux.path(), "UnityPlayer.so");
        assert!(is_unity_game(linux.path(), None));

        let il2cpp = tempfile::tempdir().unwrap();
        touch(il2cpp.path(), "GameAssembly.dll");
        assert!(is_unity_game(il2cpp.path(), None));

        let data_dir = tempfile::tempdir().unwrap();
        touch(data_dir.path(), "Valheim_Data/globalgamemanagers");
        assert!(is_unity_game(data_dir.path(), None));

        let managed = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(managed.path().join("MyGame_Data/Managed")).unwrap();
        assert!(is_unity_game(managed.path(), None));

        let nested = tempfile::tempdir().unwrap();
        touch(nested.path(), "Bin/UnityPlayer.dll");
        let exe = nested.path().join("Bin/Game.exe");
        assert!(!is_unity_game(nested.path(), None));
        assert!(is_unity_game(nested.path(), Some(&exe)));

        // Non-Unity titles (Bethesda, Unreal, generic).
        let skyrim = tempfile::tempdir().unwrap();
        touch(skyrim.path(), "SkyrimSE.exe");
        touch(skyrim.path(), "Data/Skyrim.esm");
        assert!(!is_unity_game(skyrim.path(), None));

        let unreal = tempfile::tempdir().unwrap();
        touch(unreal.path(), "Engine/Binaries/Win64/Unreal.dll");
        assert!(!is_unity_game(unreal.path(), None));

        let empty = tempfile::tempdir().unwrap();
        assert!(!is_unity_game(empty.path(), None));
    }

    #[test]
    fn classify_loader_mod_distinguishes_loaders_from_plugins() {
        let archive = ModSource::Archive {
            file_name: "x.zip".into(),
        };
        let bep = mod_entry("BepInExPack", archive.clone());
        assert_eq!(
            classify_unity_loader_mod(
                &bep,
                &[
                    "BepInEx/core/BepInEx.dll".into(),
                    "winhttp.dll".into(),
                    "doorstop_config.ini".into(),
                ]
            ),
            Some(UnityModLoader::BepInEx)
        );
        // Regular BepInEx plugin must NOT be classified as a loader.
        let plugin = mod_entry("BepInExConfigManager", archive.clone());
        assert_eq!(
            classify_unity_loader_mod(&plugin, &["BepInEx/plugins/ConfigManager.dll".into()]),
            None
        );
        // MelonLoader package vs MelonLoader mod.
        let melon = mod_entry("MelonLoader", archive.clone());
        assert_eq!(
            classify_unity_loader_mod(
                &melon,
                &[
                    "MelonLoader/net6/MelonLoader.dll".into(),
                    "version.dll".into()
                ]
            ),
            Some(UnityModLoader::MelonLoader)
        );
        let melon_mod = mod_entry("CoolMod", archive);
        assert_eq!(
            classify_unity_loader_mod(&melon_mod, &["Mods/CoolMod.dll".into()]),
            None
        );
    }

    #[test]
    fn unity_proxy_directives_handle_managed_unmanaged_and_suppression() {
        let tmp = tempfile::tempdir().unwrap();
        touch(tmp.path(), "BepInEx/core/BepInEx.dll");
        touch(tmp.path(), "winhttp.dll");
        touch(tmp.path(), "MelonLoader/net6/MelonLoader.dll");
        touch(tmp.path(), "version.dll");

        // None preserves base proxy DLLs untouched.
        assert_eq!(
            resolve_unity_proxy_directives(tmp.path(), None, &["dinput8".into()]),
            UnityProxyDirectives {
                native_builtin: vec!["dinput8".into()],
                builtin_only: vec![],
            }
        );

        // BepInEx forces winhttp=n,b and suppresses unmanaged MelonLoader's version=b.
        assert_eq!(
            resolve_unity_proxy_directives(
                tmp.path(),
                Some(UnityModLoader::BepInEx),
                &["dinput8".into(), "version".into()]
            ),
            UnityProxyDirectives {
                native_builtin: vec!["dinput8".into(), "winhttp".into()],
                builtin_only: vec!["version".into()],
            }
        );

        // MelonLoader forces version=n,b and suppresses unmanaged BepInEx's winhttp=b.
        assert_eq!(
            resolve_unity_proxy_directives(
                tmp.path(),
                Some(UnityModLoader::MelonLoader),
                &["winhttp".into()]
            ),
            UnityProxyDirectives {
                native_builtin: vec!["version".into()],
                builtin_only: vec!["winhttp".into()],
            }
        );

        // Off suppresses both unmanaged loaders while preserving unrelated proxy DLLs.
        assert_eq!(
            resolve_unity_proxy_directives(
                tmp.path(),
                Some(UnityModLoader::Off),
                &["dinput8".into(), "winhttp".into()]
            ),
            UnityProxyDirectives {
                native_builtin: vec!["dinput8".into()],
                builtin_only: vec!["version".into(), "winhttp".into()],
            }
        );
    }

    #[test]
    fn mod_list_unity_loader_is_compat_safe_in_serde() {
        let legacy: ModList = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.unity_loader, None);
        let serialized_none = serde_json::to_string(&legacy).unwrap();
        assert!(!serialized_none.contains("unityLoader"));

        let with_bep = ModList {
            unity_loader: Some(UnityModLoader::BepInEx),
            ..Default::default()
        };
        let json = serde_json::to_string(&with_bep).unwrap();
        assert!(json.contains("\"unityLoader\":\"bepInEx\""));
        let roundtrip: ModList = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtrip.unity_loader, Some(UnityModLoader::BepInEx));
    }
}
