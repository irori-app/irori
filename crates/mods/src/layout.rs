//! Where an unpacked mod's files go in the game folder.
//!
//! Archives wrap their files in all sorts of ways: a folder named after the
//! mod, a version folder, the game's own folders, or loose files meant for
//! the game's data folder (Bethesda games load mods from `Data`, Unreal
//! Engine games load `.pak` mods from `<Project>/Content/Paks/~mods`, and
//! Ghost of Tsushima loads `.psarc` mods from `cache_pc/psarc`). The rules
//! here turn what an archive holds into paths relative to the game folder.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::fsutil::{CaseAligner, join_rel, move_file, walk_files};
use crate::proxy::PROXY_DLLS;

/// Entries archivers add that are never part of a mod.
fn is_junk(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "__macosx" || lower == ".ds_store" || lower == "thumbs.db" || lower == "desktop.ini"
}

fn entries(dir: &Path) -> Vec<(String, bool)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, bool)> = read
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                e.file_type().is_ok_and(|t| t.is_dir()),
            )
        })
        .filter(|(n, _)| !is_junk(n))
        .collect();
    out.sort();
    out
}

/// Virtual layout of folders and root files already supplied by enabled mods.
///
/// Irori keeps `game_dir` clean between launches, so loader directories such
/// as `BepInEx/` only live in installed mods while another mod is being
/// imported.
#[derive(Default)]
struct ModTree {
    /// Lower-cased top-level folder name → preserved spelling.
    top_dirs: HashMap<String, String>,
    /// Lower-cased non-doc file names directly at the root.
    top_files: HashSet<String>,
    /// Lower-cased top-level folder → lower-cased direct child folder names.
    child_dirs: HashMap<String, HashSet<String>>,
}

impl ModTree {
    fn from_paths(paths: &[String]) -> Self {
        let mut tree = Self::default();
        for raw in paths {
            let normalized = raw.replace('\\', "/");
            let mut parts = normalized.split('/').filter(|p| !p.is_empty());
            let Some(first) = parts.next() else {
                continue;
            };
            let first_lower = first.to_lowercase();
            match parts.next() {
                Some(second) => {
                    tree.top_dirs
                        .entry(first_lower.clone())
                        .or_insert_with(|| first.to_string());
                    // Only record `second` as a directory when it has a child
                    // (every indexed entry is a file path).
                    if parts.next().is_some() {
                        tree.child_dirs
                            .entry(first_lower)
                            .or_default()
                            .insert(second.to_lowercase());
                    }
                }
                None => {
                    if !is_doc_file(first) {
                        tree.top_files.insert(first_lower);
                    }
                }
            }
        }
        tree
    }
}

fn game_has_dir(game_dir: &Path, name: &str) -> bool {
    let lower = name.to_lowercase();
    entries(game_dir)
        .iter()
        .any(|(n, is_dir)| *is_dir && n.to_lowercase() == lower)
}

fn game_has_file(game_dir: &Path, name: &str) -> bool {
    let lower = name.to_lowercase();
    entries(game_dir)
        .iter()
        .any(|(n, is_dir)| !*is_dir && n.to_lowercase() == lower)
}

fn root_has_dir(game_dir: &Path, mod_tree: &ModTree, name: &str) -> bool {
    game_has_dir(game_dir, name) || mod_tree.top_dirs.contains_key(&name.to_lowercase())
}

fn root_has_file(game_dir: &Path, mod_tree: &ModTree, name: &str) -> bool {
    !is_doc_file(name)
        && (game_has_file(game_dir, name) || mod_tree.top_files.contains(&name.to_lowercase()))
}

fn is_bethesda_plugin(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".esm", ".esp", ".esl", ".bsa", ".ba2"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn is_root_loader_binary(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".exe") {
        return true;
    }
    lower
        .strip_suffix(".dll")
        .is_some_and(|stem| PROXY_DLLS.contains(&stem))
}

/// Well-known mod loader root folders that belong at the game root even
/// before the loader itself is installed.
const MOD_LOADER_ROOTS: &[&str] = &[
    "bepinex",
    "melonloader",
    "reframework",
    "red4ext",
    "r6",
    "ue4ss",
    "nativepc",
    "qmods",
];

fn is_content_anchor(
    top: &[(String, bool)],
    depth: usize,
    game_dir: &Path,
    mod_tree: &ModTree,
    data: Option<&str>,
) -> bool {
    if top.is_empty() {
        return false;
    }
    for (name, is_dir) in top {
        let lower = name.to_ascii_lowercase();
        if *is_dir {
            if root_has_dir(game_dir, mod_tree, name)
                || lower == "fomod"
                || MOD_LOADER_ROOTS.contains(&lower.as_str())
            {
                return true;
            }
            if let Some(d) = data
                && (DATA_FOLDERS.contains(&lower.as_str()) || game_has_dir(&game_dir.join(d), name))
            {
                return true;
            }
        } else {
            if root_has_file(game_dir, mod_tree, name) {
                return true;
            }
            if data.is_some() && is_bethesda_plugin(name) {
                return true;
            }
            // Single-wrapper loader releases (`sfse_0_2_21/sfse_loader.exe`,
            // `OptiScaler/dxgi.dll`, `BepInEx_x64/winhttp.dll`) sit one level
            // inside a version folder. Restricting to `depth == 1` prevents
            // flattening nested tool folders (`UnknownLoader/bin/helper.exe`).
            if depth == 1 && is_root_loader_binary(name) {
                return true;
            }
        }
    }
    unreal_prefix(top, game_dir).is_some()
        || psarc_prefix(top, game_dir).is_some()
        || marker_prefix(top, game_dir, mod_tree).is_some()
}

/// The folder inside `extracted` where the mod starts: single wrapping
/// folders are only skipped when a deeper level has positive evidence of
/// being the mod's root (a folder/file the game or an enabled mod already
/// has, a known mod loader root, a FOMOD installer, a Bethesda/Unreal/PSARC
/// layout, or a loader binary inside a single wrapper). Unknown folder
/// hierarchies are preserved intact instead of flattened.
pub fn content_root(extracted: &Path, game_dir: &Path) -> PathBuf {
    content_root_with_mods(extracted, game_dir, &[])
}

/// Like [`content_root`], also considering files provided by already-enabled
/// mods so folders created by managed mod loaders (`BepInEx/`, etc.) are
/// recognised while `game_dir` is clean.
pub fn content_root_with_mods(extracted: &Path, game_dir: &Path, mod_files: &[String]) -> PathBuf {
    let mut current = extracted.to_path_buf();
    let mut chain = vec![current.clone()];
    for _ in 0..8 {
        let found = entries(&current);
        let [(name, true)] = found.as_slice() else {
            break;
        };
        current = current.join(name);
        chain.push(current.clone());
    }
    let mod_tree = ModTree::from_paths(mod_files);
    let data = data_dir(game_dir);
    for (depth, dir) in chain.iter().enumerate() {
        let top = entries(dir);
        if is_content_anchor(&top, depth, game_dir, &mod_tree, data.as_deref()) {
            return dir.clone();
        }
    }
    extracted.to_path_buf()
}

/// The game's data folder for loose mod files, when it has one: Bethesda
/// games keep plugins and archives (`.esp`, `.esm`, `.bsa`, `.ba2`) in
/// `Data`. Returned as the game folder spells it.
pub fn data_dir(game_dir: &Path) -> Option<String> {
    let (name, _) = entries(game_dir)
        .into_iter()
        .find(|(n, dir)| *dir && n.eq_ignore_ascii_case("data"))?;
    let plugins = entries(&game_dir.join(&name))
        .iter()
        .any(|(n, dir)| !dir && is_bethesda_plugin(n));
    plugins.then_some(name)
}

/// Folder names that only appear inside a Bethesda data folder.
const DATA_FOLDERS: &[&str] = &[
    "meshes",
    "textures",
    "scripts",
    "sound",
    "music",
    "interface",
    "materials",
    "seq",
    "skse",
    "f4se",
    "f4sevr",
    "sfse",
    "sksevr",
    "strings",
    "shadersfx",
    "lodsettings",
    "dialogueviews",
    "grass",
    "video",
    "nvse",
    "obse",
    "fose",
];

/// Files Unreal Engine loads as packages: `.pak`, and the I/O store pair
/// (`.ucas`, `.utoc`) with its signature that newer games use beside it.
fn is_unreal_package(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".pak", ".ucas", ".utoc", ".sig"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// The Unreal Engine project folder of the game (`Pal`, `Stalker2`…): the
/// folder beside `Engine` holding `Content/Paks`, as the game folder spells
/// it.
pub fn unreal_project(game_dir: &Path) -> Option<String> {
    let top = entries(game_dir);
    if !top
        .iter()
        .any(|(n, dir)| *dir && n.eq_ignore_ascii_case("engine"))
    {
        return None;
    }
    top.into_iter()
        .filter(|(n, dir)| *dir && !n.eq_ignore_ascii_case("engine"))
        .map(|(n, _)| n)
        .find(|n| {
            let content = entries(&game_dir.join(n))
                .into_iter()
                .find(|(c, dir)| *dir && c.eq_ignore_ascii_case("content"));
            content.is_some_and(|(c, _)| {
                entries(&game_dir.join(n).join(c))
                    .iter()
                    .any(|(p, dir)| *dir && p.eq_ignore_ascii_case("paks"))
            })
        })
}

/// Where an Unreal Engine mod goes, by what it starts with: packages into
/// `Content/Paks/~mods`, `~mods` and `LogicMods` (UE4SS' Blueprint mods)
/// into `Content/Paks`, `Paks` into `Content`, `Content` and `Binaries`
/// into the project folder. `None` when it is none of these.
fn unreal_prefix(top: &[(String, bool)], game_dir: &Path) -> Option<String> {
    let project = unreal_project(game_dir)?;
    if top.is_empty() {
        return None;
    }
    if top.iter().all(|(n, dir)| !dir && is_unreal_package(n)) {
        return Some(format!("{project}/Content/Paks/~mods"));
    }
    let dirs: Vec<String> = top
        .iter()
        .filter(|(_, dir)| *dir)
        .map(|(n, _)| n.to_ascii_lowercase())
        .collect();
    let only =
        |names: &[&str]| !dirs.is_empty() && dirs.iter().all(|d| names.contains(&d.as_str()));
    if only(&["~mods", "logicmods"]) {
        Some(format!("{project}/Content/Paks"))
    } else if only(&["paks"]) {
        Some(format!("{project}/Content"))
    } else if only(&["content", "binaries"]) {
        Some(project)
    } else {
        None
    }
}

/// Files PlayStation PC ports such as Ghost of Tsushima load as archives.
fn is_psarc(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".psarc")
}

/// Sidecar documentation files that archives often ship next to loose
/// packages without changing where the packages belong.
fn is_doc_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "readme" | "license" | "changelog" | "credits"
    ) || [".txt", ".md", ".rtf", ".pdf"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// The game's `.psarc` archive folder when it uses `cache_pc/psarc` (Ghost
/// of Tsushima). Returned as the game folder spells both segments.
pub fn psarc_dir(game_dir: &Path) -> Option<String> {
    let (cache, _) = entries(game_dir)
        .into_iter()
        .find(|(n, dir)| *dir && n.eq_ignore_ascii_case("cache_pc"))?;
    let (psarc, _) = entries(&game_dir.join(&cache))
        .into_iter()
        .find(|(n, dir)| *dir && n.eq_ignore_ascii_case("psarc"))?;
    Some(format!("{cache}/{psarc}"))
}

/// Where loose `.psarc` mods go when the game keeps its archives under
/// `cache_pc/psarc`: every top-level entry must be a `.psarc` file or a
/// sidecar readme/doc file, with at least one `.psarc` file.
fn psarc_prefix(top: &[(String, bool)], game_dir: &Path) -> Option<String> {
    let dir = psarc_dir(game_dir)?;
    let has_psarc = top.iter().any(|(n, is_dir)| !is_dir && is_psarc(n));
    if has_psarc
        && top
            .iter()
            .all(|(n, is_dir)| !is_dir && (is_psarc(n) || is_doc_file(n)))
    {
        Some(dir)
    } else {
        None
    }
}

/// The one folder of the game (or an enabled mod) holding every folder `top`
/// starts with, when the game root itself holds none of them: a mod made for
/// a game whose files sit one level down (`<Game>/Mods`, `bin/plugins`,
/// `BepInEx/plugins`).
fn marker_prefix(top: &[(String, bool)], game_dir: &Path, mod_tree: &ModTree) -> Option<String> {
    let dirs: Vec<&str> = top
        .iter()
        .filter(|(_, dir)| *dir)
        .map(|(n, _)| n.as_str())
        .collect();
    if dirs.is_empty() || dirs.iter().any(|d| root_has_dir(game_dir, mod_tree, d)) {
        return None;
    }
    let mut candidates: Vec<(String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (name, is_dir) in entries(game_dir) {
        if is_dir {
            let lower = name.to_lowercase();
            if seen.insert(lower.clone()) {
                candidates.push((lower, name));
            }
        }
    }
    for (lower, name) in &mod_tree.top_dirs {
        if seen.insert(lower.clone()) {
            candidates.push((lower.clone(), name.clone()));
        }
    }
    let mut holders = candidates.into_iter().filter(|(lower, name)| {
        let disk_inside = entries(&game_dir.join(name));
        let mod_inside = mod_tree.child_dirs.get(lower);
        dirs.iter().all(|d| {
            let d_lower = d.to_lowercase();
            disk_inside
                .iter()
                .any(|(i, is_dir)| *is_dir && i.eq_ignore_ascii_case(d))
                || mod_inside.is_some_and(|children| children.contains(&d_lower))
        })
    });
    let (_, first) = holders.next()?;
    // Two folders holding them: which one is meant can't be told.
    holders.next().is_none().then_some(first)
}

/// Where the files in `content` go, relative to the game folder: `""` when
/// they already mirror the game folder, the game's data folder for
/// Bethesda mods made of plugins and data folders, the project's package
/// folders for Unreal Engine mods, `cache_pc/psarc` for loose `.psarc`
/// mods, or the one folder of the game that holds every folder the mod
/// starts with.
pub fn target_prefix(content: &Path, game_dir: &Path) -> String {
    target_prefix_with_mods(content, game_dir, &[])
}

/// Like [`target_prefix`], also considering folders provided by already-enabled
/// mods.
pub fn target_prefix_with_mods(content: &Path, game_dir: &Path, mod_files: &[String]) -> String {
    let top = entries(content);
    if let Some(prefix) = unreal_prefix(&top, game_dir) {
        return prefix;
    }
    if let Some(prefix) = psarc_prefix(&top, game_dir) {
        return prefix;
    }
    let mod_tree = ModTree::from_paths(mod_files);
    let Some(data) = data_dir(game_dir) else {
        return marker_prefix(&top, game_dir, &mod_tree).unwrap_or_default();
    };
    if top.iter().any(|(n, is_dir)| {
        if *is_dir {
            root_has_dir(game_dir, &mod_tree, n)
        } else {
            root_has_file(game_dir, &mod_tree, n)
        }
    }) {
        return String::new();
    }
    let looks_like_data = top.iter().any(|(n, dir)| {
        let lower = n.to_ascii_lowercase();
        if *dir {
            DATA_FOLDERS.contains(&lower.as_str())
        } else {
            is_bethesda_plugin(n)
        }
    });
    if looks_like_data { data } else { String::new() }
}

/// Move every file under `from` into `tree` at the path `map` gives it
/// (relative to the game folder; `None` leaves the file out), spelled as
/// the game folder spells its folders. Returns the number of files moved.
pub fn import(
    from: &Path,
    tree: &Path,
    game_dir: &Path,
    mut map: impl FnMut(&str) -> Option<String>,
) -> Result<usize> {
    let mut moved = 0;
    let mut aligner = CaseAligner::new(game_dir);
    for (rel, _) in walk_files(from)? {
        if rel.split('/').any(is_junk) {
            continue;
        }
        let Some(target) = map(&rel) else {
            continue;
        };
        let target = aligner.align(&target);
        if irori_core::archive_guard::relative_entry_path(Path::new(&target)).is_none() {
            continue;
        }
        move_file(&join_rel(from, &rel), &join_rel(tree, &target))?;
        moved += 1;
    }
    Ok(moved)
}

/// `prefix` joined to `rel` with `/`.
pub fn prefixed(prefix: &str, rel: &str) -> String {
    if prefix.is_empty() {
        rel.to_string()
    } else {
        format!("{}/{rel}", prefix.trim_end_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(root: &Path, rel: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    fn unreal_game(root: &Path) -> PathBuf {
        let game = root.join("game");
        touch(&game, "Engine/Binaries/x.dll");
        touch(&game, "Pal/Content/Paks/Pal-Windows.pak");
        touch(&game, "Pal/Binaries/Win64/Pal.exe");
        touch(&game, "Palworld.exe");
        game
    }

    /// Where an archive unpacked into `name` under `root` goes.
    fn place(root: &Path, game: &Path, name: &str, files: &[&str]) -> String {
        let unpacked = root.join(name);
        for f in files {
            touch(&unpacked, f);
        }
        let content = content_root(&unpacked, game);
        target_prefix(&content, game)
    }

    #[test]
    fn unreal_packages_go_to_the_mods_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let game = unreal_game(tmp.path());
        assert_eq!(unreal_project(&game).as_deref(), Some("Pal"));
        let p = |name: &str, files: &[&str]| place(tmp.path(), &game, name, files);
        assert_eq!(
            p(
                "a",
                &[
                    "MyMod/MyMod_P.pak",
                    "MyMod/MyMod_P.ucas",
                    "MyMod/MyMod_P.utoc"
                ]
            ),
            "Pal/Content/Paks/~mods"
        );
        assert_eq!(p("b", &["~mods/x.pak"]), "Pal/Content/Paks");
        assert_eq!(
            p("c", &["LogicMods/x.pak", "~mods/y.pak"]),
            "Pal/Content/Paks"
        );
        assert_eq!(p("d", &["Paks/LogicMods/x.pak"]), "Pal/Content");
        assert_eq!(
            p(
                "e",
                &[
                    "Wrapper/Binaries/Win64/dwmapi.dll",
                    "Wrapper/Binaries/Win64/ue4ss/UE4SS.dll"
                ]
            ),
            "Pal"
        );
        // Mirroring the game folder already.
        assert_eq!(p("f", &["Pal/Content/Paks/~mods/x.pak", "readme.txt"]), "");
    }

    #[test]
    fn folders_one_level_down_are_found() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        touch(&game, "Game/Mods/readme.txt");
        touch(&game, "Game.exe");
        let p = |name: &str, files: &[&str]| place(tmp.path(), &game, name, files);
        assert_eq!(p("a", &["Mods/Cool/mod.lua", "notes.txt"]), "Game");
        assert_eq!(p("b", &["NewFolder/x.txt", "y.txt"]), "");
        // Two folders could take it: left at the root.
        touch(&game, "Other/Mods/readme.txt");
        assert_eq!(p("c", &["Mods/Cool/mod.lua", "notes.txt"]), "");
        assert!(unreal_project(&game).is_none());
    }

    #[test]
    fn psarc_mods_go_to_cache_pc_psarc() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("tsushima");
        touch(&game, "GhostOfTsushima.exe");
        touch(&game, "cache_pc/psarc/base.psarc");
        assert_eq!(psarc_dir(&game).as_deref(), Some("cache_pc/psarc"));
        let p = |name: &str, files: &[&str]| place(tmp.path(), &game, name, files);

        // Loose .psarc at archive root (issue #621).
        assert_eq!(
            p("loose", &["gapack_bitmaps_z_Colorful_maps_Water_Fog.psarc"]),
            "cache_pc/psarc"
        );
        // Wrapped in a mod folder, with multiple archives and sidecar docs.
        assert_eq!(
            p(
                "wrapped",
                &[
                    "Colorful Maps/a.psarc",
                    "Colorful Maps/b.psarc",
                    "Colorful Maps/README.txt",
                    "Colorful Maps/changelog.md",
                    "Colorful Maps/LICENSE",
                ]
            ),
            "cache_pc/psarc"
        );
        // Already mirrored from the game root (bare or wrapped).
        assert_eq!(p("mirrored", &["cache_pc/psarc/mod.psarc"]), "");
        assert_eq!(
            p("wrapped_mirrored", &["Wrapper/cache_pc/psarc/mod.psarc"]),
            ""
        );
        // Partial `psarc/` folder: placed under `cache_pc` by marker_prefix
        // whether alone or paired with a readme, landing in `cache_pc/psarc/`.
        assert_eq!(p("psarc_dir_only", &["psarc/mod.psarc"]), "cache_pc");
        assert_eq!(
            p("psarc_dir_with_doc", &["psarc/mod.psarc", "readme.txt"]),
            "cache_pc"
        );
        // Non-.psarc or mixed root files stay at the game root.
        assert_eq!(p("dll_only", &["dinput8.dll"]), "");
        assert_eq!(p("mixed", &["mod.psarc", "dinput8.dll"]), "");

        // Games without cache_pc/psarc leave loose .psarc files at the root.
        let plain = tmp.path().join("plain");
        touch(&plain, "Game.exe");
        assert!(psarc_dir(&plain).is_none());
        assert_eq!(place(tmp.path(), &plain, "plain_psarc", &["a.psarc"]), "");

        // Preserves the game folder's casing and imports to the aligned path.
        let cased = tmp.path().join("cased");
        touch(&cased, "Cache_PC/PSARC/base.psarc");
        let unpacked = tmp.path().join("cased_mod");
        touch(&unpacked, "MOD.PSARC");
        touch(&unpacked, "ReadMe.MD");
        let root = content_root(&unpacked, &cased);
        let prefix = target_prefix(&root, &cased);
        assert_eq!(prefix, "Cache_PC/PSARC");
        let tree = tmp.path().join("cased_tree");
        let moved = import(&root, &tree, &cased, |rel| Some(prefixed(&prefix, rel))).unwrap();
        assert_eq!(moved, 2);
        assert!(tree.join("Cache_PC/PSARC/MOD.PSARC").is_file());
        assert!(tree.join("Cache_PC/PSARC/ReadMe.MD").is_file());
    }

    #[test]
    fn sfse_and_f4sevr_plugin_archives_land_in_data() {
        let tmp = tempfile::tempdir().unwrap();
        let starfield = tmp.path().join("starfield");
        touch(&starfield, "Starfield.exe");
        touch(&starfield, "Data/Starfield.esm");
        let p = |name: &str, files: &[&str]| place(tmp.path(), &starfield, name, files);

        // Address Library & Engine Fixes ship SFSE/Plugins/... without a Data wrapper (issue #735).
        let addr_unpacked = tmp.path().join("addr_lib");
        touch(&addr_unpacked, "SFSE/Plugins/versionlib-1-16-244-0.bin");
        touch(&addr_unpacked, "SFSE/Plugins/versionlib-1-16-242-0.bin");
        let addr_root = content_root(&addr_unpacked, &starfield);
        assert_eq!(addr_root, addr_unpacked);
        let addr_prefix = target_prefix(&addr_root, &starfield);
        assert_eq!(addr_prefix, "Data");
        let addr_tree = tmp.path().join("addr_tree");
        let moved = import(&addr_root, &addr_tree, &starfield, |rel| {
            Some(prefixed(&addr_prefix, rel))
        })
        .unwrap();
        assert_eq!(moved, 2);
        assert!(
            addr_tree
                .join("Data/SFSE/Plugins/versionlib-1-16-244-0.bin")
                .is_file()
        );
        assert!(
            addr_tree
                .join("Data/SFSE/Plugins/versionlib-1-16-242-0.bin")
                .is_file()
        );

        assert_eq!(
            p(
                "engine_fixes",
                &[
                    "SFSE/Plugins/StarfieldEngineFixes.dll",
                    "SFSE/Plugins/StarfieldEngineFixes.ini",
                ]
            ),
            "Data"
        );
        // Wrapped in a mod folder: unwrap only the wrapper, preserve SFSE/Plugins.
        let wrapped = tmp.path().join("wrapped_sfse");
        touch(
            &wrapped,
            "EngineFixes/SFSE/Plugins/StarfieldEngineFixes.dll",
        );
        let wrapped_root = content_root(&wrapped, &starfield);
        assert!(wrapped_root.ends_with("EngineFixes"));
        assert_eq!(target_prefix(&wrapped_root, &starfield), "Data");

        // Sidecar readme next to SFSE/ still targets Data.
        assert_eq!(
            p("with_readme", &["SFSE/Plugins/mod.dll", "README.txt"]),
            "Data"
        );
        // Already mirrored from game root (e.g. Baka Achievement Enabler) stays at root.
        assert_eq!(
            p(
                "mirrored_sfse",
                &["Data/SFSE/plugins/BakaAchievementEnabler.dll"]
            ),
            ""
        );
        // SFSE itself (loader + runtime DLL) stays at the game root.
        assert_eq!(
            p(
                "sfse_itself",
                &[
                    "sfse_0_2_21/sfse_loader.exe",
                    "sfse_0_2_21/sfse_1_16_244.dll",
                    "sfse_0_2_21/sfse_readme.txt",
                ]
            ),
            ""
        );

        // Fallout 4 VR script extender folder also targets Data.
        let fo4vr = tmp.path().join("fo4vr");
        touch(&fo4vr, "Fallout4VR.exe");
        touch(&fo4vr, "Data/Fallout4.esm");
        assert_eq!(
            place(
                tmp.path(),
                &fo4vr,
                "f4sevr_plugin",
                &["F4SEVR/Plugins/fix.dll"]
            ),
            "Data"
        );
    }

    #[test]
    fn every_bethesda_script_extender_is_in_data_folders() {
        use crate::bethesda::Game;

        let all = [
            Game::Oblivion,
            Game::Fallout3,
            Game::FalloutNv,
            Game::Skyrim,
            Game::SkyrimSe,
            Game::SkyrimVr,
            Game::Fallout4,
            Game::Fallout4Vr,
            Game::Starfield,
        ];
        for game in all {
            match game {
                Game::Oblivion
                | Game::Fallout3
                | Game::FalloutNv
                | Game::Skyrim
                | Game::SkyrimSe
                | Game::SkyrimVr
                | Game::Fallout4
                | Game::Fallout4Vr
                | Game::Starfield => {}
            }
            let extender = game.extender_name().to_ascii_lowercase();
            assert!(
                DATA_FOLDERS.contains(&extender.as_str()),
                "DATA_FOLDERS is missing `{extender}` for {game:?}"
            );
        }
    }

    /// Import `files` into a temporary tree using `content_root_with_mods` and
    /// `target_prefix_with_mods`, returning the sorted resulting relative paths.
    fn import_paths(
        root: &Path,
        game: &Path,
        name: &str,
        files: &[&str],
        mod_files: &[&str],
    ) -> Vec<String> {
        let unpacked = root.join(format!("unpacked_{name}"));
        for f in files {
            touch(&unpacked, f);
        }
        let existing: Vec<String> = mod_files.iter().map(|s| (*s).to_string()).collect();
        let content = content_root_with_mods(&unpacked, game, &existing);
        let prefix = target_prefix_with_mods(&content, game, &existing);
        let tree = root.join(format!("tree_{name}"));
        import(&content, &tree, game, |rel| Some(prefixed(&prefix, rel))).unwrap();
        walk_files(&tree)
            .unwrap()
            .into_iter()
            .map(|(rel, _)| rel)
            .collect()
    }

    #[test]
    fn nested_single_dll_and_loader_archives_preserve_directory_structure() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("silksong");
        touch(&game, "Hollow Knight Silksong.exe");
        touch(&game, "Hollow Knight Silksong_Data/level0");
        touch(&game, "README.txt");

        let bepinex_core = &[
            "BepInEx/core/BepInEx.dll",
            "winhttp.dll",
            "doorstop_config.ini",
        ];
        let bepinex_with_plugin = &[
            "BepInEx/core/BepInEx.dll",
            "BepInEx/plugins/OtherMod.dll",
            "winhttp.dll",
        ];

        // Issue #744: single DLL inside `BepInEx/plugins/` must not be flattened,
        // whether BepInEx is already installed as a managed mod or not yet installed.
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "single_dll_with_loader",
                &["BepInEx/plugins/AlwaysCompass.dll"],
                bepinex_core,
            ),
            ["BepInEx/plugins/AlwaysCompass.dll"]
        );
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "single_dll_without_loader",
                &["BepInEx/plugins/AlwaysCompass.dll"],
                &[],
            ),
            ["BepInEx/plugins/AlwaysCompass.dll"]
        );

        // Multiple files under a single nested directory chain also preserve hierarchy.
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "multi_in_plugins",
                &[
                    "BepInEx/plugins/AlwaysCompass.dll",
                    "BepInEx/plugins/AlwaysCompass.cfg",
                    "BepInEx/plugins/README.txt",
                ],
                bepinex_core,
            ),
            [
                "BepInEx/plugins/AlwaysCompass.cfg",
                "BepInEx/plugins/AlwaysCompass.dll",
                "BepInEx/plugins/README.txt",
            ]
        );

        // A version wrapper around `BepInEx/` is unwrapped, keeping `BepInEx/plugins/`.
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "wrapped_bepinex_without_loader",
                &["AlwaysCompass-1.0/BepInEx/plugins/AlwaysCompass.dll"],
                &[],
            ),
            ["BepInEx/plugins/AlwaysCompass.dll"]
        );
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "wrapped_bepinex_with_loader",
                &["AlwaysCompass-1.0/BepInEx/plugins/AlwaysCompass.dll"],
                bepinex_core,
            ),
            ["BepInEx/plugins/AlwaysCompass.dll"]
        );

        // Partial `plugins/` archive lands inside `BepInEx/` via marker_prefix
        // when an enabled mod already establishes `BepInEx/plugins/`.
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "partial_plugins",
                &["plugins/AlwaysCompass.dll"],
                bepinex_with_plugin,
            ),
            ["BepInEx/plugins/AlwaysCompass.dll"]
        );
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "wrapped_partial_plugins",
                &["AlwaysCompass-1.0/plugins/AlwaysCompass.dll"],
                bepinex_with_plugin,
            ),
            ["BepInEx/plugins/AlwaysCompass.dll"]
        );

        // Unknown loader/framework hierarchies are never flattened, even with a nested .exe.
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "unknown_loader_dll",
                &["CustomLoader/plugins/SomeMod.dll"],
                &[],
            ),
            ["CustomLoader/plugins/SomeMod.dll"]
        );
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "unknown_loader_nested_exe",
                &["CustomLoader/bin/helper.exe"],
                &[],
            ),
            ["CustomLoader/bin/helper.exe"]
        );
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "mods_subfolder_tree",
                &["Mods/MyMod/manifest.json", "Mods/MyMod/MyMod.dll"],
                &[],
            ),
            ["Mods/MyMod/MyMod.dll", "Mods/MyMod/manifest.json"]
        );

        // Single-wrapper loader/proxy releases still unwrap cleanly to the game root.
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "wrapped_bepinex_release",
                &[
                    "BepInEx_win_x64_5.4.23/BepInEx/core/BepInEx.dll",
                    "BepInEx_win_x64_5.4.23/winhttp.dll",
                    "BepInEx_win_x64_5.4.23/doorstop_config.ini",
                ],
                &[],
            ),
            [
                "BepInEx/core/BepInEx.dll",
                "doorstop_config.ini",
                "winhttp.dll",
            ]
        );
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "wrapped_proxy_dll",
                &["OptiScaler_v0.7/dxgi.dll", "OptiScaler_v0.7/OptiScaler.ini"],
                &[],
            ),
            ["OptiScaler.ini", "dxgi.dll"]
        );

        // Unwrapped folder matching a custom managed mod's top-level folder is anchored.
        assert_eq!(
            import_paths(
                tmp.path(),
                &game,
                "wrapped_custom_managed_loader",
                &["Addon-v2/MyCustomLoader/scripts/fix.lua"],
                &["MyCustomLoader/core/loader.dll"],
            ),
            ["MyCustomLoader/scripts/fix.lua"]
        );
    }
}
