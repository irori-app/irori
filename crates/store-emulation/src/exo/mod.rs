//! Local eXo game collection support (`eXoDOS`, `eXoWin3x`, `eXoWin9x`,
//! `eXoScummVM`, `eXoDemoscene`, `eXoAppleIIGS`, `eXoDREAMM`, `eXoIF`, and
//! `Retro Learning Pack (RLP)`).
//!
//! Irori only reads user-owned collections already on disk: it never bundles
//! torrents, streams game archives from external swarms, or downloads ROMs.

pub mod apple2gs;
pub mod conf;
pub mod dreamm;
pub mod extract;
pub mod interactive_fiction;
pub mod launch;
pub mod media;
pub mod scummvm;
pub mod win9x;
pub mod xml;

#[cfg(test)]
mod launch_tests;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::scan::{RomEntry, app_name_of};
use media::MediaIndex;
use win9x::Win9xEngineMap;
use xml::{extract_game_path_parts, extract_language, parse_platform_xml};

/// Supported local eXo game collections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExoCollectionKind {
    ExoDos,
    ExoWin3x,
    ExoWin9x,
    ExoScummVm,
    ExoDemoscene,
    ExoAppleIigs,
    ExoDreamm,
    ExoIf,
    ExoRlp,
}

impl ExoCollectionKind {
    /// Human-readable collection identifier shown as a tag and metadata source.
    pub fn id(self) -> &'static str {
        match self {
            Self::ExoDos => "eXoDOS",
            Self::ExoWin3x => "eXoWin3x",
            Self::ExoWin9x => "eXoWin9x",
            Self::ExoScummVm => "eXoScummVM",
            Self::ExoDemoscene => "eXoDemoscene",
            Self::ExoAppleIigs => "eXoAppleIIGS",
            Self::ExoDreamm => "eXoDREAMM",
            Self::ExoIf => "eXoIF",
            Self::ExoRlp => "RLP",
        }
    }

    /// Matching Irori `systems.json` id.
    pub fn system_id(self) -> &'static str {
        match self {
            Self::ExoDos | Self::ExoDemoscene | Self::ExoRlp => "dos",
            Self::ExoWin3x => "win3x",
            Self::ExoWin9x => "win9x",
            Self::ExoScummVm => "scummvm",
            Self::ExoAppleIigs => "apple2gs",
            Self::ExoDreamm => "dreamm",
            Self::ExoIf => "if",
        }
    }

    /// Relative folder under `<exo_root>` holding game folders and `.zip` archives.
    pub fn game_subpath(self) -> &'static str {
        match self {
            Self::ExoDos | Self::ExoRlp => "eXo/eXoDOS",
            Self::ExoWin3x => "eXo/eXoWin3x",
            Self::ExoWin9x => "eXo/eXoWin9x",
            Self::ExoScummVm => "eXo/eXoScummVM",
            Self::ExoDemoscene => "eXo/eXoDemoscene",
            Self::ExoAppleIigs => "eXo/eXoAppleIIGS",
            Self::ExoDreamm => "eXo/eXoDREAMM",
            Self::ExoIf => "eXo/eXoIF",
        }
    }

    /// Candidate relative game subpaths for collections that ship under multiple layouts.
    fn candidate_subpaths(self) -> &'static [&'static str] {
        match self {
            Self::ExoRlp => &["eXo/RLP", "eXo/eXoRLP", "eXo/eXoDOS"],
            _ => match self {
                Self::ExoDos => &["eXo/eXoDOS"],
                Self::ExoWin3x => &["eXo/eXoWin3x"],
                Self::ExoWin9x => &["eXo/eXoWin9x"],
                Self::ExoScummVm => &["eXo/eXoScummVM"],
                Self::ExoDemoscene => &["eXo/eXoDemoscene"],
                Self::ExoAppleIigs => &["eXo/eXoAppleIIGS"],
                Self::ExoDreamm => &["eXo/eXoDREAMM"],
                Self::ExoIf => &["eXo/eXoIF"],
                Self::ExoRlp => &["eXo/RLP", "eXo/eXoRLP", "eXo/eXoDOS"],
            },
        }
    }

    /// Config folder segment inside `game_subpath` (`!dos`, `!win3x`, `!win9x`, ...).
    pub fn config_segment(self) -> &'static str {
        match self {
            Self::ExoDos | Self::ExoRlp => "!dos",
            Self::ExoWin3x => "!win3x",
            Self::ExoWin9x => "!win9x",
            Self::ExoScummVm => "!ScummVM",
            Self::ExoDemoscene => "!demos",
            Self::ExoAppleIigs => "!appleiigs",
            Self::ExoDreamm => "!dreamm",
            Self::ExoIf => "!if",
        }
    }

    /// Candidate config segments accepted in LaunchBox `ApplicationPath`.
    fn config_segments(self) -> &'static [&'static str] {
        match self {
            Self::ExoRlp => &["!rlp", "!dos"],
            Self::ExoWin9x => &["!win9x"],
            Self::ExoAppleIigs => &["!appleiigs"],
            Self::ExoDreamm => &["!dreamm"],
            Self::ExoIf => &["!if"],
            Self::ExoDos => &["!dos"],
            Self::ExoWin3x => &["!win3x"],
            Self::ExoScummVm => &["!ScummVM"],
            Self::ExoDemoscene => &["!demos"],
        }
    }

    /// Whether titles inside this collection are grouped into 4-digit release-year
    /// subdirectories (`eXo/eXoWin9x/<year>/<Title (Year)>.zip`).
    pub fn uses_year_subdirs(self) -> bool {
        matches!(self, Self::ExoWin9x)
    }

    /// Folder name token used when `ApplicationPath` omits a `!<config_segment>`
    /// prefix (e.g. `eXo\eXoDREAMM\<game>\<file>` or `eXo\eXoIF\<game>\<story>`).
    fn direct_subpath_marker(self) -> Option<&'static str> {
        match self {
            Self::ExoDreamm => Some("eXoDREAMM"),
            Self::ExoIf => Some("eXoIF"),
            Self::ExoAppleIigs => Some("eXoAppleIIGS"),
            _ => None,
        }
    }

    /// Map a LaunchBox `<Platform>` name (or XML file stem) to a supported eXo collection.
    pub fn from_platform(platform: &str) -> Option<Self> {
        match platform.trim().to_ascii_lowercase().as_str() {
            "ms-dos" | "msdos" | "dos" | "exodos" => Some(Self::ExoDos),
            "windows 3x" | "windows 3.x" | "win3x" | "exowin3x" => Some(Self::ExoWin3x),
            "windows 9x" | "windows 95" | "windows 98" | "win9x" | "exowin9x" => {
                Some(Self::ExoWin9x)
            }
            "scummvm" | "scummvm svn" | "exoscummvm" => Some(Self::ExoScummVm),
            "exodemoscene" | "demoscene" | "ms-dos demoscene" => Some(Self::ExoDemoscene),
            "apple iigs" | "apple 2gs" | "apple2gs" | "exoappleiigs" => Some(Self::ExoAppleIigs),
            "dreamm" | "exodreamm" => Some(Self::ExoDreamm),
            "interactive fiction" | "exoif" | "if" => Some(Self::ExoIf),
            "retro learning pack" | "rlp" | "exorlp" => Some(Self::ExoRlp),
            _ => None,
        }
    }
}

/// eXo-specific metadata persisted alongside a [`RomEntry`] in `library.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExoEntryMeta {
    pub collection: ExoCollectionKind,
    /// Exact LaunchBox `<Platform>` name (used for `Images/<Platform>/`).
    pub platform: String,
    pub shortcode: String,
    pub exo_root: PathBuf,
    /// Where extracted game files live (or will be extracted from `archive_path`).
    pub game_dir: PathBuf,
    /// Per-game eXo config folder (`eXo/<Collection>/!<seg>/[<lang>/]<shortcode>`).
    pub config_dir: PathBuf,
    /// Path to the primary config file (`dosbox.conf`, `Play.conf`, `play.cfg`,
    /// or `config.txt`), when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conf_path: Option<PathBuf>,
    /// Optional 4-digit release-year subdirectory (`eXoWin9x` layout).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year_dir: Option<String>,
    /// Collection-selected emulator id (e.g. `"dosbox-x"` vs `"86box"` from
    /// `eXoWin9x`'s `util/win9x.txt`), used when the game has no user override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_engine: Option<String>,
    /// Local compressed game archive on disk (e.g. eXoDOS Full `.zip`), when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_path: Option<PathBuf>,
    /// Native eXo launch script (`.command`/`.bsh` on Unix, `.bat` on Windows), when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_path: Option<PathBuf>,
    /// True when extracted game files are present on disk; false when only `archive_path` exists.
    pub installed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_cover: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_logo: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_background: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_screenshots: Vec<PathBuf>,
}

/// Whether `dir` looks like the root folder of a local eXo collection.
pub fn is_exo_root(dir: &Path) -> bool {
    resolve_exo_root(dir).is_some()
}

/// Resolve the collection root for `dir`: either `dir` itself (when it holds
/// `eXo/` + `Data/Platforms` or `xml/all`), or its parent when the user picked
/// the inner `eXo/` directory directly.
pub fn resolve_exo_root(dir: &Path) -> Option<PathBuf> {
    if has_exo_root_layout(dir) {
        return Some(dir.to_path_buf());
    }
    if dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("exo"))
        && let Some(parent) = dir.parent()
        && has_exo_root_layout(parent)
    {
        return Some(parent.to_path_buf());
    }
    None
}

fn has_exo_root_layout(dir: &Path) -> bool {
    dir.join("eXo").is_dir()
        && (dir.join("Data").join("Platforms").is_dir() || dir.join("xml").join("all").is_dir())
}

/// Whether `dir` is an eXo root or a parent folder holding child eXo roots.
pub fn contains_exo_roots(dir: &Path) -> bool {
    if is_exo_root(dir) {
        return true;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return false;
    };
    read.flatten()
        .take(64)
        .any(|e| e.file_type().is_ok_and(|t| t.is_dir()) && is_exo_root(&e.path()))
}

/// Lightweight watch directories for an eXo collection root (or a parent folder
/// containing multiple eXo roots) so Linux `notify` avoids burning thousands of
/// inotify watches on `Images/` and `!dos/`.
pub fn watch_dirs(root: &Path) -> Vec<PathBuf> {
    if let Some(resolved) = resolve_exo_root(root) {
        return watch_dirs_single(&resolved);
    }
    let mut dirs = Vec::new();
    if let Ok(read) = std::fs::read_dir(root) {
        for entry in read.flatten().take(64) {
            if entry.file_type().is_ok_and(|t| t.is_dir())
                && let Some(resolved) = resolve_exo_root(&entry.path())
            {
                dirs.extend(watch_dirs_single(&resolved));
            }
        }
    }
    if dirs.is_empty() && root.is_dir() {
        dirs.push(root.to_path_buf());
    }
    dirs
}

fn watch_dirs_single(resolved: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for rel in [
        "Data/Platforms",
        "xml/all",
        "eXo/eXoDOS",
        "eXo/eXoWin3x",
        "eXo/eXoWin9x",
        "eXo/eXoScummVM",
        "eXo/eXoDemoscene",
        "eXo/eXoAppleIIGS",
        "eXo/eXoDREAMM",
        "eXo/eXoIF",
        "eXo/RLP",
        "eXo/eXoRLP",
    ] {
        let p = resolved.join(rel);
        if p.is_dir() {
            dirs.push(p);
        }
    }
    if dirs.is_empty() && resolved.is_dir() {
        dirs.push(resolved.to_path_buf());
    }
    dirs
}

/// Platform XML catalogs under `root` (`Data/Platforms/*.xml`, else `xml/all/*.xml`).
pub fn platform_xml_files(root: &Path) -> Vec<PathBuf> {
    for rel in ["Data/Platforms", "xml/all"] {
        let dir = root.join(rel);
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut xmls: Vec<PathBuf> = read
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let is_xml = e.file_type().is_ok_and(|t| t.is_file())
                    && p.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case("xml"));
                is_xml.then_some(p)
            })
            .collect();
        xmls.sort();
        if !xmls.is_empty() {
            return xmls;
        }
    }
    Vec::new()
}

/// Scan a local eXo collection rooted at `exo_root` into [`RomEntry`] records.
///
/// Only titles with local files on disk (either an extracted game directory or
/// a local `.zip` archive ready for extraction) are included; un-downloaded
/// Lite catalog stubs are skipped cleanly.
pub fn scan_root(exo_root: &Path, rom_root: &Path) -> Vec<RomEntry> {
    let resolved_root = resolve_exo_root(exo_root).unwrap_or_else(|| exo_root.to_path_buf());
    let exo_root = resolved_root.as_path();
    let xml_files = platform_xml_files(exo_root);
    if xml_files.is_empty() {
        return Vec::new();
    }

    let mut media_cache: HashMap<String, MediaIndex> = HashMap::new();
    let mut zip_cache: HashMap<PathBuf, HashMap<String, (PathBuf, u64)>> = HashMap::new();
    let mut win9x_map: Option<Win9xEngineMap> = None;
    let mut skipped_platforms: HashSet<String> = HashSet::new();
    let mut seen_apps: HashSet<String> = HashSet::new();
    let mut entries = Vec::new();

    for xml_path in xml_files {
        let fallback_platform = xml_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let games = match parse_platform_xml(&xml_path) {
            Ok(g) => g,
            Err(e) => {
                tracing::warn!("reading eXo catalog {}: {e:#}", xml_path.display());
                continue;
            }
        };

        for game in games {
            let platform = game
                .platform
                .clone()
                .unwrap_or_else(|| fallback_platform.clone());
            let Some(kind) = ExoCollectionKind::from_platform(&platform) else {
                if skipped_platforms.insert(platform.clone()) {
                    tracing::info!(
                        "eXo collection: skipping unsupported platform '{platform}' in {}",
                        exo_root.display()
                    );
                }
                continue;
            };
            let Some(app_path) = game.application_path.as_deref() else {
                continue;
            };
            let Some(parts) = extract_game_path_parts(
                app_path,
                kind.config_segments(),
                kind.direct_subpath_marker(),
                kind.uses_year_subdirs(),
            ) else {
                continue;
            };
            let shortcode = parts.shortcode;
            let lang_dir = parts.lang_dir;
            let year_dir = parts.year_dir;
            let config_seg = parts
                .matched_config_segment
                .as_deref()
                .unwrap_or(kind.config_segment());

            let base_dir = resolve_collection_base(exo_root, kind, app_path);
            let config_dir = build_collection_dir(
                &base_dir.join(config_seg),
                lang_dir.as_deref(),
                year_dir.as_deref(),
                &shortcode,
            );
            let game_dir = build_collection_dir(
                &base_dir,
                lang_dir.as_deref(),
                year_dir.as_deref(),
                &shortcode,
            );
            let archive_dir =
                build_archive_dir(&base_dir, lang_dir.as_deref(), year_dir.as_deref());

            let installed = dir_has_files(&game_dir)
                || (kind == ExoCollectionKind::ExoIf
                    && interactive_fiction::find_story_file(&game_dir, &config_dir).is_some());
            let zip_map = zip_cache
                .entry(archive_dir.clone())
                .or_insert_with(|| index_zips(&archive_dir));
            let archive = find_game_zip(
                zip_map,
                app_path,
                &game.title,
                game.release_date.as_deref(),
                &shortcode,
            );

            // Skip un-downloaded eXo Lite stubs (neither extracted nor packed locally).
            if !installed && archive.is_none() {
                continue;
            }

            let preferred_engine = if kind == ExoCollectionKind::ExoWin9x {
                let map = win9x_map.get_or_insert_with(|| Win9xEngineMap::load(exo_root));
                Some(
                    win9x::detect_engine(&config_dir, &shortcode, &game.title, map)
                        .engine_id()
                        .to_string(),
                )
            } else {
                None
            };
            let conf_path = match kind {
                ExoCollectionKind::ExoWin9x => {
                    let engine = if preferred_engine.as_deref() == Some("86box") {
                        win9x::Win9xEngine::Box86
                    } else {
                        win9x::Win9xEngine::DosboxX
                    };
                    win9x::find_config(&config_dir, engine)
                }
                ExoCollectionKind::ExoAppleIigs => apple2gs::find_config(&config_dir, &game_dir),
                _ => find_file_ci(&config_dir, "dosbox.conf"),
            };
            let script_path = resolve_native_script(exo_root, app_path, &config_dir);
            let (archive_path, archive_size) = match archive {
                Some((p, size)) => (Some(p), size),
                None => (None, 0),
            };

            let app_name = app_name_of(&format!("exo:{}", kind.id()), &config_dir);
            if !seen_apps.insert(app_name.clone()) {
                continue;
            }

            let media_idx = media_cache
                .entry(platform.clone())
                .or_insert_with(|| MediaIndex::load(exo_root, &platform));
            let local_media = media_idx.lookup(&game.title);
            let manual_path = media::resolve_manual(exo_root, game.manual_path.as_deref());
            let language = extract_language(game.series.as_deref(), lang_dir.as_deref());

            let mut tags = vec![kind.id().to_string()];
            if let Some(lang) = &language {
                tags.push(lang.clone());
            }
            if let Some(region) = &game.region
                && !tags.iter().any(|t| t.eq_ignore_ascii_case(region))
            {
                tags.push(region.clone());
            }

            let entry_path = compute_entry_path(
                kind,
                installed,
                &game_dir,
                &config_dir,
                conf_path.as_deref(),
                archive_path.as_deref(),
            );

            let stem = game.title.clone();
            entries.push(RomEntry {
                app_name,
                system: kind.system_id().to_string(),
                title: game.title,
                tags,
                path: entry_path,
                discs: Vec::new(),
                size: if installed { 0 } else { archive_size },
                stem,
                root: rom_root.to_path_buf(),
                exo: Some(ExoEntryMeta {
                    collection: kind,
                    platform,
                    shortcode,
                    exo_root: exo_root.to_path_buf(),
                    game_dir,
                    config_dir,
                    conf_path,
                    year_dir,
                    preferred_engine,
                    archive_path,
                    script_path,
                    installed,
                    language,
                    developer: game.developer,
                    publisher: game.publisher,
                    release_date: game.release_date,
                    genres: game.genres,
                    notes: game.notes,
                    manual_path,
                    local_cover: local_media.cover,
                    local_logo: local_media.logo,
                    local_background: local_media.background,
                    local_screenshots: local_media.screenshots,
                }),
                romm: None,
                scummvm: None,
            });
        }
    }

    entries
}

fn resolve_collection_base(exo_root: &Path, kind: ExoCollectionKind, app_path: &str) -> PathBuf {
    let app_lower = app_path.replace('\\', "/").to_ascii_lowercase();
    for rel in kind.candidate_subpaths() {
        let rel_lower = rel.to_ascii_lowercase();
        if app_lower.contains(&rel_lower) {
            return exo_root.join(rel);
        }
    }
    for rel in kind.candidate_subpaths() {
        let candidate = exo_root.join(rel);
        if candidate.is_dir() {
            return candidate;
        }
    }
    exo_root.join(kind.game_subpath())
}

fn build_collection_dir(
    root: &Path,
    lang_dir: Option<&str>,
    year_dir: Option<&str>,
    shortcode: &str,
) -> PathBuf {
    let mut path = root.to_path_buf();
    if let Some(lang) = lang_dir {
        path.push(lang);
    }
    if let Some(year) = year_dir {
        path.push(year);
    }
    path.push(shortcode);
    path
}

fn build_archive_dir(root: &Path, lang_dir: Option<&str>, year_dir: Option<&str>) -> PathBuf {
    let mut path = root.to_path_buf();
    if let Some(lang) = lang_dir {
        path.push(lang);
    }
    if let Some(year) = year_dir {
        path.push(year);
    }
    path
}

pub(crate) fn compute_entry_path(
    kind: ExoCollectionKind,
    installed: bool,
    game_dir: &Path,
    config_dir: &Path,
    conf_path: Option<&Path>,
    archive_path: Option<&Path>,
) -> PathBuf {
    match kind {
        ExoCollectionKind::ExoScummVm | ExoCollectionKind::ExoDreamm => {
            if installed {
                game_dir.to_path_buf()
            } else {
                archive_path
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| game_dir.to_path_buf())
            }
        }
        ExoCollectionKind::ExoIf => {
            if installed {
                interactive_fiction::find_story_file(game_dir, config_dir)
                    .unwrap_or_else(|| game_dir.to_path_buf())
            } else {
                archive_path
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| game_dir.to_path_buf())
            }
        }
        _ => conf_path
            .map(Path::to_path_buf)
            .or_else(|| installed.then(|| game_dir.to_path_buf()))
            .or_else(|| archive_path.map(Path::to_path_buf))
            .unwrap_or_else(|| game_dir.to_path_buf()),
    }
}

/// Whether `dir` exists and holds at least one non-hidden entry.
pub(crate) fn dir_has_files(dir: &Path) -> bool {
    let Ok(read) = std::fs::read_dir(dir) else {
        return false;
    };
    read.flatten()
        .any(|e| !e.file_name().to_string_lossy().starts_with('.'))
}

/// Index `*.zip` files directly inside `dir` by lowercased stem.
fn index_zips(dir: &Path) -> HashMap<String, (PathBuf, u64)> {
    let mut out = HashMap::new();
    let Ok(read) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let is_zip = entry.file_type().is_ok_and(|t| t.is_file())
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if !is_zip {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let size = entry.metadata().map_or(0, |m| m.len());
        out.insert(stem.to_ascii_lowercase(), (path, size));
    }
    out
}

/// Match a game's local `.zip` archive in `zip_map` by script stem, `Title (Year)`,
/// `Title`, or `shortcode`.
fn find_game_zip(
    zip_map: &HashMap<String, (PathBuf, u64)>,
    app_path: &str,
    title: &str,
    release_date: Option<&str>,
    shortcode: &str,
) -> Option<(PathBuf, u64)> {
    if zip_map.is_empty() {
        return None;
    }
    // LaunchBox ApplicationPath ends with `<Game Name (Year)>.bat`, whose stem
    // matches eXo's archive name (`<Game Name (Year)>.zip`).
    let file_name = app_path.rsplit(['\\', '/']).next().unwrap_or("");
    let script_stem = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(file_name);
    if !script_stem.is_empty()
        && let Some(found) = zip_map.get(&script_stem.to_ascii_lowercase())
    {
        return Some(found.clone());
    }
    if let Some(year) = release_date.and_then(|d| d.get(..4)) {
        let titled_year = format!("{title} ({year})").to_ascii_lowercase();
        if let Some(found) = zip_map.get(&titled_year) {
            return Some(found.clone());
        }
    }
    zip_map
        .get(&title.to_ascii_lowercase())
        .or_else(|| zip_map.get(&shortcode.to_ascii_lowercase()))
        .cloned()
}

/// Find a file directly inside `dir` matching `want` ASCII case-insensitively.
pub(crate) fn find_file_ci(dir: &Path, want: &str) -> Option<PathBuf> {
    let exact = dir.join(want);
    if exact.is_file() {
        return Some(exact);
    }
    let read = std::fs::read_dir(dir).ok()?;
    for entry in read.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_file())
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(want)
        {
            return Some(entry.path());
        }
    }
    None
}

/// Locate the native eXo launch script corresponding to `ApplicationPath`
/// (`.command` then `.bsh` on Unix; `.bat` on Windows), when present on disk.
fn resolve_native_script(exo_root: &Path, app_path: &str, config_dir: &Path) -> Option<PathBuf> {
    let file_name = app_path.rsplit(['\\', '/']).next()?;
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    if stem.is_empty() {
        return None;
    }
    let candidates: &[&str] = if cfg!(windows) {
        &["bat", "cmd"]
    } else {
        &["command", "bsh", "sh"]
    };
    for ext in candidates {
        let name = format!("{stem}.{ext}");
        if let Some(found) = find_file_ci(config_dir, &name) {
            return Some(found);
        }
    }
    // Fall back to the normalized relative ApplicationPath directly on Windows.
    if cfg!(windows) {
        let normalized = app_path.replace('\\', "/");
        if let Some(rel) = irori_core_io::archive_guard::relative_entry_path(Path::new(&normalized))
        {
            let direct = exo_root.join(rel);
            if direct.is_file() {
                return Some(direct);
            }
        }
    }
    None
}
