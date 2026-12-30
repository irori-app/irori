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
    dir: &Path,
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
                || is_recomp_mods_dir(dir, name, game_dir, mod_tree, data)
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
        || recomp_prefix(dir, top, game_dir, mod_tree, data).is_some()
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
        if is_content_anchor(dir, &top, depth, game_dir, &mod_tree, data.as_deref()) {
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

/// Sidecar documentation, image, or metadata files commonly bundled beside
/// standalone recompilation packages (`.nrm`, `.otr`, `.o2r`).
fn is_recomp_sidecar(name: &str) -> bool {
    if is_doc_file(name) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    [
        ".png", ".jpg", ".jpeg", ".webp", ".gif", ".ico", ".json", ".toml", ".cfg",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

/// The game's `mods` folder spelling: preserves an existing case-matched
/// `mods` / `Mods` folder in `game_dir`, defaulting to `"mods"`.
pub fn recomp_mods_dir(game_dir: &Path) -> String {
    entries(game_dir)
        .into_iter()
        .find(|(n, is_dir)| *is_dir && n.eq_ignore_ascii_case("mods"))
        .map(|(n, _)| n)
        .unwrap_or_else(|| "mods".to_string())
}

/// Whether `top` contains entries signaling a non-recomp game root, mod loader,
/// Bethesda, Unreal, or PSARC layout that must not be rerouted into `mods/`.
fn has_non_recomp_content(
    top: &[(String, bool)],
    game_dir: &Path,
    mod_tree: &ModTree,
    data: Option<&str>,
) -> bool {
    let is_unreal = unreal_project(game_dir).is_some();
    let is_psarc_game = psarc_dir(game_dir).is_some();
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
        } else if root_has_file(game_dir, mod_tree, name)
            || is_root_loader_binary(name)
            || (data.is_some() && is_bethesda_plugin(name))
            || (is_unreal && is_unreal_package(name))
            || (is_psarc_game && is_psarc(name))
        {
            return true;
        }
    }
    unreal_prefix(top, game_dir).is_some()
        || psarc_prefix(top, game_dir).is_some()
        || marker_prefix(top, game_dir, mod_tree).is_some()
}

/// Whether `dir/name` is a `mods/` directory holding standalone recompilation
/// packages (`.nrm`, `.otr`, `.o2r`) or HedgeModManager-style `<folder>/mod.ini`
/// mods.
fn is_recomp_mods_dir(
    dir: &Path,
    name: &str,
    game_dir: &Path,
    mod_tree: &ModTree,
    data: Option<&str>,
) -> bool {
    if !name.eq_ignore_ascii_case("mods") {
        return false;
    }
    let mods_path = dir.join(name);
    let inside = entries(&mods_path);
    inside.iter().any(|(child, is_dir)| {
        if *is_dir {
            let child_dir = mods_path.join(child);
            let child_top = entries(&child_dir);
            parse_hedge_mod_ini(&child_dir, &child_top).is_some()
                && !has_non_recomp_content(&child_top, game_dir, mod_tree, data)
        } else {
            crate::recomp::is_standalone_package_name(child)
        }
    })
}

/// Parse a HedgeModManager-style `mod.ini` file (must contain a `[Desc]` or
/// `[Main]` section header). Returns `Some(title_folder)` when recognized,
/// where `title_folder` is the sanitized `[Desc] Title=...` value if present.
fn parse_hedge_mod_ini(dir: &Path, top: &[(String, bool)]) -> Option<Option<String>> {
    let (ini_name, _) = top
        .iter()
        .find(|(n, is_dir)| !*is_dir && n.eq_ignore_ascii_case("mod.ini"))?;
    let mut buf = Vec::new();
    let file = std::fs::File::open(dir.join(ini_name)).ok()?;
    std::io::Read::read_to_end(&mut std::io::Read::take(file, 64 * 1024), &mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let mut is_hedge_ini = false;
    let mut in_desc = false;
    let mut title: Option<String> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let sec = section.trim();
            if sec.eq_ignore_ascii_case("desc") {
                is_hedge_ini = true;
                in_desc = true;
            } else if sec.eq_ignore_ascii_case("main") {
                is_hedge_ini = true;
                in_desc = false;
            } else {
                in_desc = false;
            }
            continue;
        }
        if !in_desc || title.is_some() {
            continue;
        }
        if let Some((key, val)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("title")
        {
            let trimmed = val.trim().trim_matches('"').trim();
            if !trimmed.is_empty() {
                let safe = irori_core::paths::sanitize(trimmed);
                if safe != "_" {
                    title = Some(safe);
                }
            }
        }
    }
    is_hedge_ini.then_some(title)
}

/// Where standalone recompilation mods (`.nrm`, `.otr`, `.o2r`) and
/// HedgeModManager-style `mod.ini` layouts go inside `game_dir`.
fn recomp_prefix(
    content: &Path,
    top: &[(String, bool)],
    game_dir: &Path,
    mod_tree: &ModTree,
    data: Option<&str>,
) -> Option<String> {
    if top.is_empty() {
        return None;
    }
    let has_package = top
        .iter()
        .any(|(n, is_dir)| !*is_dir && crate::recomp::is_standalone_package_name(n));
    if has_package
        && top.iter().all(|(n, is_dir)| {
            !*is_dir && (crate::recomp::is_standalone_package_name(n) || is_recomp_sidecar(n))
        })
    {
        return Some(recomp_mods_dir(game_dir));
    }

    if has_non_recomp_content(top, game_dir, mod_tree, data) {
        return None;
    }

    // Loose HedgeModManager `mod.ini` at archive root without a wrapping
    // `<ModFolder>/` or `mods/` directory: place under `mods/<Title>` (or
    // `mods/mod`) so it never overwrites `game_dir/mod.ini`.
    if let Some(title) = parse_hedge_mod_ini(content, top) {
        let mods_dir = recomp_mods_dir(game_dir);
        let folder = title.unwrap_or_else(|| "mod".to_string());
        return Some(format!("{mods_dir}/{folder}"));
    }

    // One or more HedgeModManager `<ModFolder>/mod.ini` folders at root (with
    // optional sidecar docs), not already wrapped in `mods/` and not colliding
    // with game root or non-recomp loader layouts.
    let dirs: Vec<&str> = top
        .iter()
        .filter(|(_, is_dir)| *is_dir)
        .map(|(n, _)| n.as_str())
        .collect();
    let files_ok = top
        .iter()
        .filter(|(_, is_dir)| !*is_dir)
        .all(|(n, _)| is_recomp_sidecar(n));
    if !dirs.is_empty()
        && files_ok
        && dirs.iter().all(|d| {
            if d.eq_ignore_ascii_case("mods") || root_has_dir(game_dir, mod_tree, d) {
                return false;
            }
            let child_dir = content.join(d);
            let child_top = entries(&child_dir);
            parse_hedge_mod_ini(&child_dir, &child_top).is_some()
                && !has_non_recomp_content(&child_top, game_dir, mod_tree, data)
        })
    {
        return Some(recomp_mods_dir(game_dir));
    }

    None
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
    let data = data_dir(game_dir);
    if let Some(prefix) = recomp_prefix(content, &top, game_dir, &mod_tree, data.as_deref()) {
        return prefix;
    }
    let Some(data) = data else {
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
        if irori_core_io::archive_guard::relative_entry_path(Path::new(&target)).is_none() {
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
mod tests;
