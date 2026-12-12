//! Scanning ROM folders into library entries. Blocking; run on the blocking
//! pool.
//!
//! A file's system comes from the folder it sits in, its extension, or its
//! header ([`irori_engines::systems::detect`]). Files a `.cue` sheet or an
//! `.m3u` playlist lists belong to that sheet; discs of one game become one
//! entry (with a playlist written for engines that switch discs). DOS,
//! ScummVM and PlayStation 3, 4 and 5 games are folders, the PlayStation
//! ones named by their own title files; PlayStation 3 games may also be disc
//! images, named by the title file inside. Detection results are cached by path, size and
//! modification time, so a rescan of a 10,000-file library only lists
//! folders. Nothing here touches the network.

mod report;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wave3_tests;

pub use report::{FolderScanSummary, UnrecognizedReason};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use irori_engines::systems::{self, System};
use serde::{Deserialize, Serialize};
use sha1::{Digest as _, Sha1};

use crate::names::{self, RomName};

/// Folder levels searched below a ROM folder.
const MAX_DEPTH: usize = 8;

/// One game in the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RomEntry {
    pub app_name: String,
    pub system: String,
    pub title: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// What the engine opens: a ROM, a `.cue`/`.m3u`, a DOS program, or a
    /// game folder.
    pub path: PathBuf,
    /// The discs of a multi-disc game, in order (empty otherwise).
    #[serde(default)]
    pub discs: Vec<PathBuf>,
    /// Bytes on disk (all discs).
    #[serde(default)]
    pub size: u64,
    /// The file name the title came from, for thumbnails.
    #[serde(default)]
    pub stem: String,
    /// The ROM folder the game was found in.
    pub root: PathBuf,
    /// Metadata for entries discovered inside a local eXo collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exo: Option<crate::exo::ExoEntryMeta>,
    /// Metadata for entries synced from a self-hosted RomM server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub romm: Option<crate::romm::RommMeta>,
}

/// The version of the detection rules. A file detected under older rules is
/// looked at again, so a newer Irori recognises what an older one didn't
/// (1: disc images by their marker files; 2: Dreamcast, PS Vita and Switch,
/// and the tracks a `.gdi` lists; 3: DOOM's WADs aren't Wii games; 4: DOOM
/// standalone IWADs; 5: local eXo collections; 6: require `.iso.gz` for PS2
/// and exclude `.tar.*` compound archives; 7: Redump/No-Intro folder
/// matching, RVZ/WIA headers, CHD content sniffing, Genesis `.bin`, zipped
/// single ROMs, new CD/cartridge systems, and per-folder overrides; 8:
/// ZX Spectrum, Atari 5200, Vectrex, X68000, NAOMI, Xbox 360, Amstrad CPC
/// header disambiguation against Apple IIGS, and ES-DE folder aliases; 9:
/// PC-FX, Intellivision, Odyssey 2, Pokemon Mini, Atari 800, Amiga, C64,
/// Atari ST, C64 `.tap` and Atari 800 `.cas` header disambiguation, and
/// extended `.m3u` disk labels).
pub const DETECTION_RULES: u32 = 9;

/// What a file was detected as last time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub size: u64,
    pub mtime: u64,
    pub system: Option<String>,
    /// The [`DETECTION_RULES`] it was detected under (0 before they had a
    /// version).
    #[serde(default)]
    pub rules: u32,
    /// The effective folder hint (`systems::by_folder` or per-folder override)
    /// active when this file was last evaluated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Why a game-like file was unrecognized last time, so cached rescans keep
    /// accurate per-folder diagnostics without reopening files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<UnrecognizedReason>,
}

pub type ScanCache = HashMap<PathBuf, Seen>;

#[derive(Debug, Default)]
pub struct Scanned {
    pub entries: Vec<RomEntry>,
    pub cache: ScanCache,
    /// Game-like files no system claims.
    pub unrecognized: usize,
    /// Per-folder summary for configured roots and any subfolder with
    /// unrecognized files or an explicit override.
    pub folders: Vec<FolderScanSummary>,
}

/// A stable id for the game at `source` (its first disc or folder).
pub fn app_name_of(system: &str, source: &Path) -> String {
    let mut h = Sha1::new();
    h.update(system.as_bytes());
    h.update([0]);
    h.update(source.to_string_lossy().as_bytes());
    hex::encode(&h.finalize()[..8])
}

/// Scan `roots`, reusing `previous` detections and applying any per-folder
/// `overrides` (`folder_path -> system_id`). Playlists of multi-disc games
/// are written into `playlists`. `progress` is called with the number of games
/// found so far.
pub fn scan(
    roots: &[PathBuf],
    overrides: &HashMap<PathBuf, String>,
    previous: &ScanCache,
    playlists: &Path,
    progress: &dyn Fn(usize),
) -> Scanned {
    let mut out = Scanned::default();
    let mut folder_reports: BTreeMap<PathBuf, FolderScanSummary> = BTreeMap::new();
    for root in roots {
        let before_entries = out.entries.len();
        if crate::exo::is_exo_root(root) {
            out.entries.extend(crate::exo::scan_root(root, root));
            folder_reports.insert(
                root.clone(),
                FolderScanSummary {
                    path: root.clone(),
                    root: root.clone(),
                    resolved_system: None,
                    overridden: false,
                    games: out.entries.len().saturating_sub(before_entries),
                    unrecognized_no_folder_system: 0,
                    unrecognized_ambiguous: 0,
                },
            );
            progress(out.entries.len());
            continue;
        }
        let (hint, overridden) = resolve_dir_hint(root, None, overrides);
        folder_reports.insert(
            root.clone(),
            FolderScanSummary {
                path: root.clone(),
                root: root.clone(),
                resolved_system: hint.map(|s| s.id.clone()),
                overridden,
                games: 0,
                unrecognized_no_folder_system: 0,
                unrecognized_ambiguous: 0,
            },
        );
        let mut stack = vec![(root.clone(), hint, overridden, 0usize)];
        // Files a cue sheet or playlist lists, in its folder or below; a
        // folder is scanned before its subfolders.
        let mut owned: HashSet<PathBuf> = HashSet::new();
        while let Some((dir, hint, dir_overridden, depth)) = stack.pop() {
            scan_dir(
                &dir,
                root,
                hint,
                dir_overridden,
                depth,
                overrides,
                previous,
                playlists,
                &mut out,
                &mut folder_reports,
                &mut stack,
                &mut owned,
            );
            progress(out.entries.len());
        }
        if let Some(root_summary) = folder_reports.get_mut(root) {
            root_summary.games = out.entries.len().saturating_sub(before_entries);
        }
    }
    out.entries.sort_by_key(|e| e.title.to_lowercase());
    // Emit configured roots in user order, followed by any subfolders under
    // each root that have unrecognized files or an explicit user override.
    let mut emitted = HashSet::new();
    for root in roots {
        if let Some(summary) = folder_reports.get(root)
            && emitted.insert(summary.path.clone())
        {
            out.folders.push(summary.clone());
        }
        for summary in folder_reports.values() {
            if summary.root == *root
                && summary.path != *root
                && (summary.unrecognized() > 0 || summary.overridden)
                && emitted.insert(summary.path.clone())
            {
                out.folders.push(summary.clone());
            }
        }
    }
    out
}

fn resolve_dir_hint(
    dir: &Path,
    parent_hint: Option<&'static System>,
    overrides: &HashMap<PathBuf, String>,
) -> (Option<&'static System>, bool) {
    if let Some(sys) = overrides.get(dir).and_then(|id| systems::get(id.as_str())) {
        return (Some(sys), true);
    }
    let named = dir
        .file_name()
        .and_then(|n| systems::by_folder(&n.to_string_lossy()));
    (named.or(parent_hint), false)
}

struct Candidate {
    system: &'static System,
    path: PathBuf,
    size: u64,
    name: RomName,
    stem: String,
}

#[allow(clippy::too_many_arguments)] // one call site; a struct would only rename them
fn scan_dir(
    dir: &Path,
    root: &Path,
    hint: Option<&'static System>,
    dir_overridden: bool,
    depth: usize,
    overrides: &HashMap<PathBuf, String>,
    previous: &ScanCache,
    playlists: &Path,
    out: &mut Scanned,
    folder_reports: &mut BTreeMap<PathBuf, FolderScanSummary>,
    stack: &mut Vec<(PathBuf, Option<&'static System>, bool, usize)>,
    owned: &mut HashSet<PathBuf>,
) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    if dir_overridden {
        folder_reports
            .entry(dir.to_path_buf())
            .or_insert_with(|| FolderScanSummary {
                path: dir.to_path_buf(),
                root: root.to_path_buf(),
                resolved_system: hint.map(|s| s.id.clone()),
                overridden: true,
                games: 0,
                unrecognized_no_folder_system: 0,
                unrecognized_ambiguous: 0,
            });
    }
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for entry in read.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            dirs.push(entry.path());
        } else if meta.is_file() {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            files.push((entry.path(), meta.len(), mtime));
        }
    }
    files.sort();
    dirs.sort();

    // Folder games: each subfolder of a DOS or ScummVM folder is one game.
    if let Some(system) = hint.filter(|s| s.folder_games) {
        for game in &dirs {
            folder_games(system, game, dir, root, 0, &mut out.entries);
        }
        // Disc images of a system whose games are otherwise folders
        // (PlayStation 3 `.iso` files) are games of their own; nothing
        // else here is.
        if !system.disc_files.is_empty() {
            files.retain(|(path, _, _)| system.takes_disc_image(path));
            if !files.is_empty() {
                scan_files(
                    files,
                    dir,
                    root,
                    hint,
                    dir_overridden,
                    previous,
                    playlists,
                    out,
                    folder_reports,
                    owned,
                );
            }
            return;
        }
        if system.id == "dos" {
            for (path, size, _) in &files {
                if is_dos_program(path) {
                    let stem = stem_of(path);
                    let name = names::parse(&stem);
                    out.entries.push(RomEntry {
                        app_name: app_name_of(&system.id, path),
                        system: system.id.clone(),
                        title: name.title,
                        tags: name.tags,
                        path: path.clone(),
                        discs: Vec::new(),
                        size: *size,
                        stem,
                        root: root.to_path_buf(),
                        exo: None,
                        romm: None,
                    });
                }
            }
        }
        return;
    }

    // A folder holding a disc's marker file (`PS3_DISC.SFB`) is a game of
    // that disc's system wherever it sits; its insides are not searched.
    // Likewise, a local eXo collection root is scanned through its LaunchBox
    // catalog instead of walking `Images/` and `!dos/` as loose ROMs.
    let mut rest = Vec::with_capacity(dirs.len());
    for sub in dirs {
        if crate::exo::is_exo_root(&sub) {
            out.entries.extend(crate::exo::scan_root(&sub, root));
            continue;
        }
        match marked_disc_folder(&sub) {
            Some(system) => {
                if let Some(entry) = folder_game(system, &sub, dir, root) {
                    out.entries.push(entry);
                }
            }
            None => rest.push(sub),
        }
    }
    scan_files(
        files,
        dir,
        root,
        hint,
        dir_overridden,
        previous,
        playlists,
        out,
        folder_reports,
        owned,
    );

    if depth < MAX_DEPTH {
        for sub in rest.into_iter().rev() {
            let (sub_hint, sub_overridden) = resolve_dir_hint(&sub, hint, overrides);
            stack.push((sub, sub_hint, sub_overridden, depth + 1));
        }
    }
}

/// The folder-games system whose disc marker file sits in `folder`.
fn marked_disc_folder(folder: &Path) -> Option<&'static System> {
    systems::all().iter().find(|s| {
        s.folder_games
            && !s.folder_main.is_empty()
            && s.disc_files.iter().any(|m| folder.join(m).is_file())
    })
}

/// The games among the files of one folder.
#[allow(clippy::too_many_arguments)] // single internal caller from scan_dir
fn scan_files(
    files: Vec<(PathBuf, u64, u64)>,
    dir: &Path,
    root: &Path,
    hint: Option<&'static System>,
    dir_overridden: bool,
    previous: &ScanCache,
    playlists: &Path,
    out: &mut Scanned,
    folder_reports: &mut BTreeMap<PathBuf, FolderScanSummary>,
    owned: &mut HashSet<PathBuf>,
) {
    // Files a cue sheet or playlist lists are not games of their own.
    for (path, _, _) in &files {
        match extension(path).as_deref() {
            Some("cue") => owned.extend(cue_tracks(path)),
            Some("gdi") => owned.extend(gdi_tracks(path)),
            Some("m3u") => owned.extend(playlist_entries(path)),
            _ => {}
        }
    }

    let hint_id = hint.map(|s| s.id.as_str());
    let mut candidates = Vec::new();
    for (path, size, mtime) in files {
        if owned.remove(&path) {
            continue;
        }
        let (system, reason) = match previous.get(&path) {
            Some(seen)
                if seen.size == size
                    && seen.mtime == mtime
                    && seen.rules == DETECTION_RULES
                    && seen.hint.as_deref() == hint_id =>
            {
                let sys = seen.system.as_deref().and_then(systems::get);
                let reason = if sys.is_none() && is_game_like(&path) {
                    Some(
                        seen.reason
                            .unwrap_or_else(|| classify_unrecognized(&path, hint)),
                    )
                } else {
                    None
                };
                (sys, reason)
            }
            _ => {
                let sys = systems::detect(&path, hint);
                let reason = if sys.is_none() && is_game_like(&path) {
                    Some(classify_unrecognized(&path, hint))
                } else {
                    None
                };
                (sys, reason)
            }
        };
        out.cache.insert(
            path.clone(),
            Seen {
                size,
                mtime,
                system: system.map(|s| s.id.clone()),
                rules: DETECTION_RULES,
                hint: hint_id.map(str::to_string),
                reason,
            },
        );
        let Some(system) = system else {
            if let Some(reason) = reason {
                out.unrecognized += 1;
                let summary =
                    folder_reports
                        .entry(dir.to_path_buf())
                        .or_insert_with(|| FolderScanSummary {
                            path: dir.to_path_buf(),
                            root: root.to_path_buf(),
                            resolved_system: hint.map(|s| s.id.clone()),
                            overridden: dir_overridden,
                            games: 0,
                            unrecognized_no_folder_system: 0,
                            unrecognized_ambiguous: 0,
                        });
                summary.record_unrecognized(reason);
            }
            continue;
        };
        // A track `.bin` beside nothing that lists it, or a DOS program
        // outside a DOS folder, is not a game; a disc image of a system
        // whose games are otherwise folders is.
        if system.folder_games && !system.takes_disc_image(&path) {
            continue;
        }
        let (name, stem) = image_name(system, &path);
        candidates.push(Candidate {
            system,
            name,
            stem,
            path,
            size,
        });
    }

    if dir != root
        && !candidates.is_empty()
        && let Some(s) = folder_reports.get_mut(dir)
    {
        s.games += candidates.len();
    }

    // Group the discs of one game.
    let mut groups: BTreeMap<(String, String), Vec<Candidate>> = BTreeMap::new();
    for c in candidates {
        let key = if c.system.multi_disc && c.name.disc.is_some() {
            (c.system.id.clone(), c.name.group.clone())
        } else {
            (c.system.id.clone(), format!("\0{}", c.path.display()))
        };
        groups.entry(key).or_default().push(c);
    }
    for (_, mut discs) in groups {
        discs.sort_by_key(|c| c.name.disc.unwrap_or(0));
        let first = &discs[0];
        let system = first.system;
        let app_name = app_name_of(&system.id, &first.path);
        let (path, disc_paths) = if discs.len() > 1 {
            let disc_paths: Vec<PathBuf> = discs.iter().map(|c| c.path.clone()).collect();
            let path = if system.disc_images || system.has_extension("m3u") {
                write_playlist(playlists, &app_name, &disc_paths).unwrap_or(first.path.clone())
            } else {
                first.path.clone()
            };
            (path, disc_paths)
        } else {
            (first.path.clone(), Vec::new())
        };
        out.entries.push(RomEntry {
            app_name,
            system: system.id.clone(),
            title: first.name.title.clone(),
            tags: first.name.tags.clone(),
            path,
            discs: disc_paths,
            size: discs.iter().map(|c| c.size).sum(),
            stem: first.stem.clone(),
            root: root.to_path_buf(),
            exo: None,
            romm: None,
        });
    }
}

/// The name of the game file at `path`, and the stem thumbnails go by: the
/// file's name, or for a disc image the title file inside names the game
/// ([`systems::image_title`]), as it does for folder games.
fn image_name(system: &System, path: &Path) -> (RomName, String) {
    let mut stem = stem_of(path);
    let mut name = names::parse(&stem);
    if system.takes_disc_image(path)
        && !system.folder_title.is_empty()
        && let Some(title) = systems::image_title(system, path)
    {
        if !name.title.eq_ignore_ascii_case(&title) {
            stem.clone_from(&title);
        }
        name.title = title;
    }
    (name, stem)
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
}

/// Files that look like a game a user would expect to see, for the
/// "not recognised" count.
fn is_game_like(path: &Path) -> bool {
    matches!(
        extension(path).as_deref(),
        Some(
            "zip"
                | "7z"
                | "iso"
                | "bin"
                | "rom"
                | "img"
                | "chd"
                | "cue"
                | "rvz"
                | "wia"
                | "gcz"
                | "wbfs"
                | "cso"
                | "pbp"
                | "gdi"
                | "cdi"
        )
    )
}

fn classify_unrecognized(path: &Path, hint: Option<&'static System>) -> UnrecognizedReason {
    if hint.is_some() {
        return UnrecognizedReason::AmbiguousSystem;
    }
    match extension(path).as_deref() {
        Some("iso" | "bin" | "img" | "chd" | "rvz" | "wia" | "gcz" | "cso" | "pbp" | "rom") => {
            UnrecognizedReason::AmbiguousSystem
        }
        _ => UnrecognizedReason::NoFolderSystem,
    }
}

fn is_dos_program(path: &Path) -> bool {
    matches!(extension(path).as_deref(), Some("exe" | "com" | "bat"))
}

/// Programs that set a DOS game up rather than start it.
fn is_dos_helper(path: &Path) -> bool {
    let stem = stem_of(path).to_lowercase();
    [
        "setup", "install", "config", "uninst", "readme", "setsound", "sound",
    ]
    .iter()
    .any(|w| stem.starts_with(w))
}

/// Folder levels searched inside a folder of a system's folder for games
/// whose program sits deeper (`PS3/Demon's Souls/BLUS30443/PS3_GAME/…`).
const NESTED_DEPTH: usize = 3;

/// The games in `folder`, a folder inside the system folder `top`: the
/// folder itself when it is one, else, for systems whose games hold a known
/// program ([`System::folder_main`]), the games in its subfolders. A game's
/// insides are never searched.
fn folder_games(
    system: &System,
    folder: &Path,
    top: &Path,
    root: &Path,
    depth: usize,
    out: &mut Vec<RomEntry>,
) {
    if let Some(entry) = folder_game(system, folder, top, root) {
        // A patch or add-on beside the games (RPCS3's `dev_hdd0/game`) is
        // not a game.
        if !systems::folder_is_game_data(system, folder) {
            out.push(entry);
        }
        return;
    }
    if system.folder_main.is_empty() || depth >= NESTED_DEPTH {
        return;
    }
    let Ok(read) = std::fs::read_dir(folder) else {
        return;
    };
    let mut subs = Vec::new();
    let mut images = Vec::new();
    for e in read.flatten() {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            subs.push(e.path());
        } else if kind.is_file() && system.takes_disc_image(&e.path()) {
            images.push((e.path(), e.metadata().map_or(0, |m| m.len())));
        }
    }
    subs.sort();
    images.sort();
    // Disc images in a folder of the system's folder (`PS3/Discs/…`).
    for (path, size) in images {
        let system = systems::disc_system(&path).unwrap_or(system);
        let (name, stem) = image_name(system, &path);
        out.push(RomEntry {
            app_name: app_name_of(&system.id, &path),
            system: system.id.clone(),
            title: name.title,
            tags: name.tags,
            path,
            discs: Vec::new(),
            size,
            stem,
            root: root.to_path_buf(),
            exo: None,
            romm: None,
        });
    }
    for sub in subs {
        folder_games(system, &sub, top, root, depth + 1, out);
    }
}

/// The folder whose name is the game's in the game folder `folder`: the
/// folder itself, unless it is part of the game's layout (a `PS3_GAME`
/// folder on its own), then the nearest folder above it that isn't, below
/// the system folder `top`. When every folder up to `top` is a layout
/// folder, the game folder's own name is all there is.
fn naming_folder<'a>(system: &System, folder: &'a Path, top: &Path) -> &'a Path {
    folder
        .ancestors()
        .take_while(|dir| *dir != top && dir.starts_with(top))
        .find(|dir| {
            dir.file_name()
                .is_some_and(|n| !system.is_layout_folder(&n.to_string_lossy()))
        })
        .unwrap_or(folder)
}

/// A game folder (DOS, ScummVM, PlayStation 3, 4 and 5), found inside the
/// system folder `top`. Its title is the one its own files give it
/// ([`systems::folder_title`]), else its folder's name, which also wins when
/// it carries the system's [`System::folder_extension`].
fn folder_game(system: &System, folder: &Path, top: &Path, root: &Path) -> Option<RomEntry> {
    let path = if system.id == "dos" {
        dos_program(folder)?
    } else if !system.folder_main.is_empty() {
        // Not a game folder unless the program engines open is inside.
        system
            .folder_main
            .iter()
            .map(|rel| folder.join(rel))
            .find(|p| p.is_file())?
    } else {
        // ScummVM finds the game itself; an empty folder is not a game.
        std::fs::read_dir(folder).ok()?.next()?.ok()?;
        folder.to_path_buf()
    };
    let named_by = naming_folder(system, folder, top);
    let mut stem = named_by.file_name()?.to_string_lossy().into_owned();
    // Named after its game, as ES-DE names them (`Disgaea 3 (USA).ps3`):
    // the name says more than the title file.
    let named = system.named_folder_stem(&stem).map(str::to_owned);
    let own_title = if let Some(game) = named {
        stem = game;
        None
    } else {
        systems::folder_title(system, folder)
    };
    let mut name = names::parse(&stem);
    if let Some(title) = own_title {
        // Thumbnails are looked up by name: a folder named like the game
        // (with its region) says more than the title, a title id less.
        if !name.title.eq_ignore_ascii_case(&title) {
            stem.clone_from(&title);
        }
        name.title = title;
    }
    Some(RomEntry {
        app_name: app_name_of(&system.id, folder),
        system: system.id.clone(),
        title: name.title,
        tags: name.tags,
        path,
        discs: Vec::new(),
        size: 0,
        stem,
        root: root.to_path_buf(),
        exo: None,
        romm: None,
    })
}

/// The program that starts the DOS game in `folder`: its DOSBox config if it
/// has one, else the one program that isn't an installer, preferring one
/// named like the folder.
pub fn dos_program(folder: &Path) -> Option<PathBuf> {
    fn programs(dir: &Path) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|r| r.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        out.sort();
        out
    }
    let top = programs(folder);
    if let Some(conf) = top.iter().find(|p| extension(p).as_deref() == Some("conf")) {
        return Some(conf.clone());
    }
    let wanted = folder
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let pick = |list: &[PathBuf]| -> Option<PathBuf> {
        let runnable: Vec<&PathBuf> = list
            .iter()
            .filter(|p| is_dos_program(p) && !is_dos_helper(p))
            .collect();
        runnable
            .iter()
            .find(|p| {
                let s = stem_of(p).to_lowercase();
                !s.is_empty() && (wanted.starts_with(&s) || s.starts_with(&wanted))
            })
            .or_else(|| {
                runnable
                    .iter()
                    .find(|p| extension(p).as_deref() != Some("bat"))
            })
            .or(runnable.first())
            .map(|p| (*p).clone())
    };
    pick(&top).or_else(|| {
        top.iter()
            .filter(|p| p.is_dir())
            .find_map(|sub| pick(&programs(sub)))
    })
}

/// Join a relative track/playlist reference onto `dir`, normalising `/` and
/// `\` separators and dropping redundant `.` segments so lookups match paths
/// produced by `read_dir` across platforms.
fn join_owned_rel(dir: &Path, entry: &str) -> PathBuf {
    let mut path = dir.to_path_buf();
    for part in entry.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        path.push(part);
    }
    path
}

/// Track files a cue sheet lists.
fn cue_tracks(cue: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(cue) else {
        return Vec::new();
    };
    let dir = cue.parent().unwrap_or(Path::new("."));
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let rest = l.strip_prefix("FILE ")?;
            let name = match rest.strip_prefix('"') {
                Some(r) => r.split('"').next()?,
                None => rest.split_whitespace().next()?,
            };
            Some(join_owned_rel(dir, name))
        })
        .collect()
}

/// Track files a Dreamcast `.gdi` lists: after the track count, one line per
/// track of `number start type sector-size file offset`, the file quoted when
/// its name holds spaces.
fn gdi_tracks(gdi: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(gdi) else {
        return Vec::new();
    };
    let dir = gdi.parent().unwrap_or(Path::new("."));
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut rest = line.trim();
            // Number, start sector, type and sector size come first.
            for _ in 0..4 {
                rest = rest.split_once(char::is_whitespace)?.1.trim_start();
            }
            let name = match rest.strip_prefix('"') {
                Some(r) => r.split('"').next()?,
                None => rest.split_whitespace().next()?,
            };
            (!name.is_empty()).then(|| join_owned_rel(dir, name))
        })
        .collect()
}

/// Files an `.m3u` playlist lists (stripping optional RetroArch `|label` suffixes).
fn playlist_entries(m3u: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(m3u) else {
        return Vec::new();
    };
    let dir = m3u.parent().unwrap_or(Path::new("."));
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.split('|').next().unwrap_or(l).trim())
        .filter(|l| !l.is_empty())
        .map(|l| join_owned_rel(dir, l))
        .collect()
}

fn write_playlist(dir: &Path, app_name: &str, discs: &[PathBuf]) -> Option<PathBuf> {
    std::fs::create_dir_all(dir).ok()?;
    let path = dir.join(format!("{app_name}.m3u"));
    let text: String = discs.iter().map(|d| format!("{}\n", d.display())).collect();
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        irori_core::json_store::write_bytes(&path, text.as_bytes()).ok()?;
    }
    Some(path)
}
