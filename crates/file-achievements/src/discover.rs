//! Finding a game's Steam app id and the files its Steam API emulator
//! keeps achievements in. Blocking file reads only; callers run it on the
//! blocking pool.
//!
//! The emulator's folder is wherever its `steam_api(64).dll` or
//! `libsteam_api.so` sits (or a `steam_settings` folder, which sits beside
//! it), found in the install folder a few levels deep. Saves are then
//! looked for in:
//!
//! * the portable folder: gbe_fork's `local_save_path` from
//!   `steam_settings/configs.user.ini`, or Goldberg's `local_save.txt`
//!   beside the library, both relative to the library's folder;
//! * the emulators' global folders (`GSE Saves`, `Goldberg SteamEmu Saves`
//!   or the name `saves_folder_name` gives): `%APPDATA%` for Windows games
//!   (in their Wine prefix: every `drive_c/users/<user>/AppData/Roaming`),
//!   `$XDG_DATA_HOME` or `~/.local/share` for native ones;
//! * for Windows games, the other shared emulator folders: CODEX, RUNE,
//!   OnlineFix, EMPRESS, CreamAPI, SmartSteamEmu, SKIDROW, RLD!, Anadius,
//!   RLE and .1911, each under the subset of `%APPDATA%`, `%LOCALAPPDATA%`,
//!   Documents, Public Documents and `%PROGRAMDATA%` that emulator uses (and
//!   their Wine prefix equivalents);
//! * game-folder formats: 3DMGAME's `3DMGAME/<profile>/stats/achievements.ini`,
//!   Profile's `Profile/<profile>/Stats/Achievements.Bin`, and UserStats'
//!   `user_stats.ini` (also under `SteamData`).
//!
//! Only sources belonging to the selected application and profile contribute.

#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

use irori_core::Achievement;

use super::formats::{self, LocalUnlock, Unlocks};
use crate::locations::{Format, candidates};
use crate::lookup::DirLookup;
pub use crate::lookup::IoCounts;
mod session;
pub use session::{Session, Target, TargetKind};

/// Files that mark a Steam API library's folder.
pub(crate) const LIBRARIES: [&str; 4] = [
    "steam_api.dll",
    "steam_api64.dll",
    "libsteam_api.so",
    "libsteam_api.dylib",
];
/// How deep under the install folder libraries are looked for.
pub(crate) const MAX_DEPTH: usize = 4;
/// Folder entries looked at before giving up, so a huge install stays quick.
pub(crate) const MAX_ENTRIES: usize = 20_000;

/// What is known of a game before looking at its files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameFiles {
    pub install_dir: PathBuf,
    /// The program Irori starts, when known.
    pub exe: Option<PathBuf>,
    /// The game's environment variables (`enviromentOptions`).
    pub variables: Vec<(String, String)>,
    /// The app id the user chose.
    pub chosen_app_id: Option<u32>,
    /// The Wine prefix holding `drive_c`, for a Windows game run through
    /// Wine or Proton.
    pub prefix: Option<PathBuf>,
    /// A Windows build (in a prefix, or on Windows itself).
    pub windows: bool,
}

pub use crate::locations::HostDirs;

/// Where an app id came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppIdSource {
    Chosen,
    File,
    Variable,
    Config,
}

/// What a game's files hold.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub app_id: u32,
    pub source: Option<AppIdSource>,
    pub unlocks: Unlocks,
    /// The definitions in the game's `steam_settings/achievements.json`.
    pub definitions: Vec<Achievement>,
    /// Save or definition files were found.
    pub emulator_files: bool,
    /// Selected logical user, independent of the installation path.
    pub profile: Option<String>,
    /// A discovery or memory budget was exhausted.
    pub truncated: bool,
    /// A source was unreadable or changed while being read.
    pub transient_error: bool,
}

/// Folders holding a Steam API library or `steam_settings`: the program's
/// folder and the install folder first, then what lies under it.
pub fn emulator_dirs(game: &GameFiles) -> Vec<PathBuf> {
    DirLookup::default().dirs(game)
}

pub(crate) const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[cfg(test)]
fn read(path: &Path) -> Option<String> {
    DirLookup::default().text(path).ok()
}

/// The game's app id, first match wins: chosen by hand,
/// `steam_settings/steam_appid.txt`, `steam_appid.txt` beside the program
/// or in the install folder (or beside the library), then `SteamAppId` or
/// `SteamGameId` in the game's variables, then scoped emulator configuration.
pub fn app_id(game: &GameFiles, dirs: &[PathBuf]) -> Option<(u32, AppIdSource)> {
    resolve_id(&mut DirLookup::default(), game, dirs)
}

fn resolve_id(
    lookup: &mut DirLookup,
    game: &GameFiles,
    dirs: &[PathBuf],
) -> Option<(u32, AppIdSource)> {
    if let Some(id) = game.chosen_app_id.filter(|id| *id > 0) {
        return Some((id, AppIdSource::Chosen));
    }
    for name in ["steam_settings/steam_appid.txt", "steam_appid.txt"] {
        for dir in dirs {
            if let Some(id) = lookup.id_file(dir, name) {
                return Some((id, AppIdSource::File));
            }
        }
    }
    for key in ["SteamAppId", "SteamGameId"] {
        if let Some(id) = game
            .variables
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| formats::app_id(v))
        {
            return Some((id, AppIdSource::Variable));
        }
    }
    crate::config::app_id(lookup, dirs).map(|id| (id, AppIdSource::Config))
}

/// Legacy Goldberg/CODEX paths only. Use [Session] to preserve formats
/// when reading mixed sources or following files that do not yet exist.
pub fn save_files(game: &GameFiles, host: &HostDirs, dirs: &[PathBuf], app: u32) -> Vec<PathBuf> {
    candidates(&mut DirLookup::default(), game, host, dirs, app)
        .files
        .into_iter()
        .filter(|f| matches!(f.format, Format::Goldberg | Format::Codex))
        .map(|f| f.path)
        .collect()
}

/// Read the legacy Goldberg and CODEX paths returned by [save_files].
pub fn read_unlocks(files: &[PathBuf]) -> (Unlocks, bool) {
    let mut lookup = DirLookup::default();
    let mut unlocks = Unlocks::new();
    let mut any = false;
    for file in files {
        let format = if file
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
        {
            Format::Codex
        } else {
            Format::Goldberg
        };
        if let Ok(text) = lookup.text(file)
            && let Some(found) = parse(&text, format)
        {
            any = true;
            for (name, u) in found {
                formats::merge(&mut unlocks, name, u);
            }
        }
    }
    (formats::fold(unlocks), any)
}

fn parse(text: &str, format: Format) -> Option<Unlocks> {
    let found = match format {
        Format::Goldberg => return formats::goldberg_unlocks(text).ok(),
        Format::Codex => formats::codex_unlocks(text),
        Format::Sections => formats::sections_unlocks(text),
        Format::Skidrow => formats::skidrow_unlocks(text),
        Format::HexState => formats::hex_state_unlocks(text),
        Format::StateAndTime => formats::state_time_unlocks(text),
        Format::TextLines => formats::text_lines_unlocks(text),
        Format::UserStats => formats::user_stats_unlocks(text),
    };
    (!found.is_empty()).then_some(found)
}

/// The definitions the first valid steam_settings/achievements.json holds.
pub fn read_definitions(dirs: &[PathBuf], steam_language: &str) -> Vec<Achievement> {
    let mut lookup = DirLookup::default();
    dirs.iter()
        .find_map(|dir| {
            let path = lookup.resolve(dir, "steam_settings/achievements.json");
            let text = lookup.text(&path).ok()?;
            formats::goldberg_definitions(&text, steam_language, path.parent()?)
                .ok()
                .filter(|defs| !defs.is_empty())
        })
        .unwrap_or_default()
}

/// One-off discovery. Sessions reuse the very same resolution for watches.
pub fn discover(game: &GameFiles, host: &HostDirs, steam_language: &str) -> Option<Found> {
    Session::open(game, host, steam_language).map(|session| session.into_found())
}

/// Apply a trusted catalogue. If it is missing, incomplete, or disagrees
/// with a save, preserve all known records and suppress completion metrics.
pub fn with_catalogue(
    mut definitions: Vec<Achievement>,
    unlocks: &Unlocks,
) -> (Vec<Achievement>, bool) {
    let mut names = std::collections::HashSet::new();
    let mut complete = !definitions.is_empty();
    definitions.retain(|a| {
        let valid = !a.id.trim().is_empty() && names.insert(a.id.to_ascii_lowercase());
        complete &= valid;
        valid
    });
    for id in unlocks.keys() {
        if names.insert(id.to_ascii_lowercase()) {
            complete = false;
            definitions.push(Achievement {
                id: id.clone(),
                key: id.clone(),
                name: id.clone(),
                visible: true,
                ..Default::default()
            });
        }
    }
    (crate::apply_unlocks(definitions, unlocks), complete)
}

/// A record of unlocks with nothing else known: each name as written.
pub fn bare_definitions(unlocks: &Unlocks) -> Vec<Achievement> {
    unlocks
        .keys()
        .map(|id| Achievement {
            id: id.clone(),
            key: id.clone(),
            visible: true,
            name: id.clone(),
            ..Default::default()
        })
        .collect()
}

/// Unlock state for `id`, matching the emulator's spelling without case.
pub fn unlock_for<'a>(unlocks: &'a Unlocks, id: &str) -> Option<&'a LocalUnlock> {
    unlocks.get(id).or_else(|| {
        unlocks
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(id))
            .map(|(_, u)| u)
    })
}

#[cfg(test)]
mod tests;
