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
//! Every file found adds to the unlocks.

use std::path::{Path, PathBuf};

use irori_core::Achievement;

use super::formats::{self, LocalUnlock, Unlocks};
use crate::locations::{Format, SaveFile, child, save_files as save_files_with_formats};

/// Files that mark a Steam API library's folder.
const LIBRARIES: [&str; 4] = [
    "steam_api.dll",
    "steam_api64.dll",
    "libsteam_api.so",
    "libsteam_api.dylib",
];
/// How deep under the install folder libraries are looked for.
const MAX_DEPTH: usize = 4;
/// Folder entries looked at before giving up, so a huge install stays quick.
const MAX_ENTRIES: usize = 20_000;

/// What is known of a game before looking at its files.
#[derive(Debug, Clone, Default)]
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
}

/// Folders holding a Steam API library or `steam_settings`: the program's
/// folder and the install folder first, then what lies under it.
pub fn emulator_dirs(game: &GameFiles) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let add = |d: PathBuf, dirs: &mut Vec<PathBuf>| {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    };
    if let Some(parent) = game.exe.as_deref().and_then(Path::parent) {
        add(parent.to_path_buf(), &mut dirs);
    }
    add(game.install_dir.clone(), &mut dirs);
    let mut seen = 0usize;
    let mut stack = vec![(game.install_dir.clone(), 0usize)];
    let mut found = Vec::new();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut marked = false;
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                break;
            }
            // `file_type` doesn't follow links, so a link can't lead the
            // walk out of the game's folder.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_dir() {
                if name.eq_ignore_ascii_case("steam_settings") {
                    marked = true;
                } else if depth < MAX_DEPTH {
                    stack.push((entry.path(), depth + 1));
                }
            } else if LIBRARIES.iter().any(|l| name.eq_ignore_ascii_case(l)) {
                marked = true;
            }
        }
        if marked {
            found.push(dir);
        }
        if seen > MAX_ENTRIES {
            break;
        }
    }
    found.sort();
    for d in found {
        add(d, &mut dirs);
    }
    dirs
}

/// Largest achievement file read, so a huge or corrupt file stays cheap.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

pub(super) fn read(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read(path).ok().map(|b| formats::decode(&b))
}

/// The game's app id, first match wins: chosen by hand,
/// `steam_settings/steam_appid.txt`, `steam_appid.txt` beside the program
/// or in the install folder (or beside the library), then `SteamAppId` or
/// `SteamGameId` in the game's variables.
pub fn app_id(game: &GameFiles, dirs: &[PathBuf]) -> Option<(u32, AppIdSource)> {
    if let Some(id) = game.chosen_app_id.filter(|id| *id > 0) {
        return Some((id, AppIdSource::Chosen));
    }
    let from_file = |path: PathBuf| read(&path).as_deref().and_then(formats::app_id);
    for dir in dirs {
        if let Some(id) = from_file(child(&child(dir, "steam_settings"), "steam_appid.txt")) {
            return Some((id, AppIdSource::File));
        }
    }
    // `dirs` starts with the program's folder and the install folder.
    for dir in dirs {
        if let Some(id) = from_file(child(dir, "steam_appid.txt")) {
            return Some((id, AppIdSource::File));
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
    None
}

/// Every emulator achievement file that may hold `app`'s unlocks, in the
/// order they are read.
pub fn save_files(game: &GameFiles, host: &HostDirs, dirs: &[PathBuf], app: u32) -> Vec<PathBuf> {
    save_files_with_formats(game, host, dirs, app)
        .into_iter()
        .map(|file| file.path)
        .collect()
}

/// Read every unlock in `files` that exists; `.ini` files are parsed as
/// CODEX/RUNE section files and the rest as Goldberg JSON.
pub fn read_unlocks(files: &[PathBuf]) -> (Unlocks, bool) {
    let saves = files
        .iter()
        .map(|path| SaveFile {
            path: path.clone(),
            format: if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
            {
                Format::Codex
            } else {
                Format::Goldberg
            },
        })
        .collect::<Vec<_>>();
    read_save_unlocks(&saves)
}

/// Read every unlock in `files` with the parser each path needs.
fn read_save_unlocks(files: &[SaveFile]) -> (Unlocks, bool) {
    let mut unlocks = Unlocks::new();
    let mut any = false;
    for file in files {
        let Some(text) = read(&file.path) else {
            continue;
        };
        let found = match file.format {
            Format::Goldberg => match formats::goldberg_unlocks(&text) {
                Ok(found) => found,
                Err(e) => {
                    tracing::debug!("reading {}: {e:#}", file.path.display());
                    continue;
                }
            },
            Format::Codex => formats::codex_unlocks(&text),
            Format::Sections => formats::sections_unlocks(&text),
            Format::Skidrow => formats::skidrow_unlocks(&text),
            Format::HexState => formats::hex_state_unlocks(&text),
            Format::StateAndTime => formats::state_time_unlocks(&text),
            Format::TextLines => formats::text_lines_unlocks(&text),
            Format::UserStats => formats::user_stats_unlocks(&text),
        };
        any = true;
        for (name, unlock) in found {
            formats::merge(&mut unlocks, name, unlock);
        }
    }
    (unlocks, any)
}

/// The definitions the first `steam_settings/achievements.json` holds.
pub fn read_definitions(dirs: &[PathBuf], steam_language: &str) -> Vec<Achievement> {
    for dir in dirs {
        let settings = child(dir, "steam_settings");
        let Some(text) = read(&child(&settings, "achievements.json")) else {
            continue;
        };
        match formats::goldberg_definitions(&text, steam_language, &settings) {
            Ok(defs) if !defs.is_empty() => return defs,
            Ok(_) => {}
            Err(e) => tracing::debug!("reading {}: {e:#}", settings.display()),
        }
    }
    Vec::new()
}

/// Everything a game's files say about its achievements. `None` without an
/// app id.
pub fn discover(game: &GameFiles, host: &HostDirs, steam_language: &str) -> Option<Found> {
    let dirs = emulator_dirs(game);
    let (app_id, source) = app_id(game, &dirs)?;
    let files = save_files_with_formats(game, host, &dirs, app_id);
    let (unlocks, saves) = read_save_unlocks(&files);
    let definitions = read_definitions(&dirs, steam_language);
    Some(Found {
        app_id,
        source: Some(source),
        emulator_files: saves || !definitions.is_empty(),
        unlocks,
        definitions,
    })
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
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn game(root: &Path) -> GameFiles {
        GameFiles {
            install_dir: root.join("Game"),
            exe: Some(root.join("Game/bin/game.exe")),
            ..Default::default()
        }
    }

    #[test]
    fn finds_the_app_id_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut g = game(root);
        g.variables = vec![("SteamGameId".into(), "30".into())];
        write(&root.join("Game/bin/game.exe"), "");
        let dirs = emulator_dirs(&g);
        assert_eq!(app_id(&g, &dirs), Some((30, AppIdSource::Variable)));
        g.variables.insert(0, ("SteamAppId".into(), "20".into()));
        assert_eq!(app_id(&g, &dirs), Some((20, AppIdSource::Variable)));

        write(&root.join("Game/steam_appid.txt"), "10\n");
        assert_eq!(app_id(&g, &dirs), Some((10, AppIdSource::File)));
        write(&root.join("Game/bin/steam_appid.txt"), "11");
        assert_eq!(app_id(&g, &dirs), Some((11, AppIdSource::File)));

        // steam_settings beside a library deeper down beats both.
        write(&root.join("Game/bin/x64/steam_api64.dll"), "");
        write(
            &root.join("Game/bin/x64/steam_settings/steam_appid.txt"),
            "12",
        );
        let dirs = emulator_dirs(&g);
        assert!(dirs.contains(&root.join("Game/bin/x64")));
        assert_eq!(app_id(&g, &dirs), Some((12, AppIdSource::File)));

        g.chosen_app_id = Some(99);
        assert_eq!(app_id(&g, &dirs), Some((99, AppIdSource::Chosen)));
        g.chosen_app_id = Some(0);
        assert_eq!(app_id(&g, &dirs).map(|(id, _)| id), Some(12));
    }

    #[test]
    fn no_app_id_without_a_hint() {
        let tmp = tempfile::tempdir().unwrap();
        let g = game(tmp.path());
        write(&tmp.path().join("Game/bin/game.exe"), "");
        assert!(discover(&g, &HostDirs::default(), "english").is_none());
    }

    #[test]
    fn reads_saves_in_a_proton_prefix() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let prefix = root.join("prefix/pfx");
        let mut g = game(root);
        g.prefix = Some(prefix.clone());
        g.windows = true;
        write(&root.join("Game/bin/steam_appid.txt"), "480");
        write(
            &prefix.join("drive_c/users/steamuser/AppData/Roaming/GSE Saves/480/achievements.json"),
            r#"{"ACH_A": {"earned": true, "earned_time": 100}}"#,
        );
        write(
            &prefix.join(
                "drive_c/users/steamuser/AppData/Roaming/Goldberg SteamEmu Saves/480/achievements.json",
            ),
            r#"{"ACH_B": {"earned": true, "earned_time": 200}}"#,
        );
        write(
            &prefix.join("drive_c/users/Public/Documents/Steam/CODEX/480/achievements.ini"),
            "[ACH_C]\nAchieved=1\nUnlockTime=300\n",
        );
        // Another game's saves stay out.
        write(
            &prefix.join("drive_c/users/steamuser/AppData/Roaming/GSE Saves/481/achievements.json"),
            r#"{"ACH_X": {"earned": true}}"#,
        );
        let found = discover(&g, &HostDirs::default(), "english").unwrap();
        assert_eq!(found.app_id, 480);
        assert!(found.emulator_files);
        assert_eq!(
            found.unlocks.keys().collect::<Vec<_>>(),
            ["ACH_A", "ACH_B", "ACH_C"]
        );
        assert_eq!(found.unlocks["ACH_C"].time, 300);
    }

    #[test]
    fn reads_portable_and_native_saves() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let g = GameFiles {
            install_dir: root.join("Game"),
            exe: Some(root.join("Game/game.x86_64")),
            ..Default::default()
        };
        write(&root.join("Game/lib/libsteam_api.so"), "");
        write(
            &root.join("Game/lib/steam_settings/configs.user.ini"),
            "[user::saves]\nlocal_save_path=./saves\nsaves_folder_name=Custom\n",
        );
        write(&root.join("Game/lib/steam_settings/steam_appid.txt"), "70");
        write(
            &root.join("Game/lib/saves/70/achievements.json"),
            r#"{"ACH_PORTABLE": {"earned": true, "earned_time": 5}}"#,
        );
        let data = root.join("data");
        write(
            &data.join("Custom/70/achievements.json"),
            r#"{"ACH_CUSTOM": {"earned": true}}"#,
        );
        write(
            &data.join("Goldberg SteamEmu Saves/70/achievements.json"),
            r#"{"ACH_OLD": {"earned": false, "progress": 1, "max_progress": 2}}"#,
        );
        // CODEX only for Windows builds.
        let docs = root.join("docs");
        write(
            &docs.join("Steam/CODEX/70/achievements.ini"),
            "[ACH_CODEX]\nAchieved=1\n",
        );
        write(
            &root.join("Game/lib/steam_settings/achievements.json"),
            r#"[{"name": "ACH_PORTABLE", "displayName": "Portable"}]"#,
        );
        let host = HostDirs {
            data_home: Some(data),
            public_documents: Some(docs),
            ..Default::default()
        };
        let found = discover(&g, &host, "english").unwrap();
        assert_eq!(found.app_id, 70);
        assert_eq!(
            found.unlocks.keys().collect::<Vec<_>>(),
            ["ACH_CUSTOM", "ACH_OLD", "ACH_PORTABLE"]
        );
        assert_eq!(found.unlocks["ACH_OLD"].progress, Some(0.5));
        assert_eq!(found.definitions[0].name, "Portable");
    }

    #[test]
    fn reads_goldberg_local_save_txt() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut g = game(root);
        g.windows = true;
        write(&root.join("Game/bin/steam_api.dll"), "");
        write(&root.join("Game/bin/steam_appid.txt"), "5");
        write(&root.join("Game/bin/local_save.txt"), "SAVE\n");
        write(
            &root.join("Game/bin/SAVE/5/achievements.json"),
            r#"{"ACH": {"earned": true, "earned_time": 9}}"#,
        );
        let found = discover(&g, &HostDirs::default(), "english").unwrap();
        assert!(found.unlocks["ACH"].earned);
        assert!(found.definitions.is_empty());
    }

    #[test]
    fn read_rejects_oversized_and_non_file_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let at_limit = tmp.path().join("limit.txt");
        fs::write(&at_limit, vec![b'a'; MAX_FILE_BYTES as usize]).unwrap();
        assert!(read(&at_limit).is_some());
        let too_big = tmp.path().join("big.txt");
        fs::write(&too_big, vec![b'a'; MAX_FILE_BYTES as usize + 1]).unwrap();
        assert!(read(&too_big).is_none());
        let dir = tmp.path().join("dir.txt");
        fs::create_dir(&dir).unwrap();
        assert!(read(&dir).is_none());
        assert!(read(&tmp.path().join("missing.txt")).is_none());
    }

    #[test]
    fn a_chosen_id_without_files_finds_nothing_to_read() {
        let tmp = tempfile::tempdir().unwrap();
        let mut g = game(tmp.path());
        g.chosen_app_id = Some(620);
        let found = discover(&g, &HostDirs::default(), "english").unwrap();
        assert_eq!(found.source, Some(AppIdSource::Chosen));
        assert!(!found.emulator_files);
        assert!(found.unlocks.is_empty());
    }
    #[test]
    fn reads_more_emulator_formats_in_a_prefix() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let prefix = root.join("prefix/pfx");
        let mut g = game(root);
        g.prefix = Some(prefix.clone());
        g.windows = true;
        write(&root.join("Game/bin/steam_appid.txt"), "480");
        let users = prefix.join("drive_c/users");
        let user = users.join("steamuser");
        write(
            &users.join("Public/Documents/OnlineFix/480/Stats/Achievements.ini"),
            "[ACH_ONLINE]\nAchieved=true\nTimeUnlocked=100\n",
        );
        write(
            &user.join("AppData/Roaming/EMPRESS/remote/480/achievements.json"),
            r#"{"ACH_EMPRESS": {"earned": true, "earned_time": 110}}"#,
        );
        write(
            &user.join("AppData/Roaming/CreamAPI/480/stats/CreamAPI.Achievements.cfg"),
            "[ACH_CREAM]\nachieved = true\nunlocktime = 120\n",
        );
        write(
            &user.join("AppData/Roaming/SmartSteamEmu/480/User/Achievements.ini"),
            "[ACH_SSE]\nUnlocked=1\ntime=130\n",
        );
        write(
            &user.join("Documents/SKIDROW/480/SteamEmu/UserStats/achiev.ini"),
            "[Achievements]\nACH_SKIDROW=1@0@140\n",
        );
        write(
            &prefix.join("drive_c/ProgramData/RLD!/480/achievements.ini"),
            "[ACH_RLD]\nState=01000000\nTime=00214365\n",
        );
        write(
            &user.join("AppData/Local/anadius/LSX emu/achievement_watcher/480/achievements.ini"),
            "[ACH_ANADIUS]\nAchieved=1\nUnlockTime=150\n",
        );
        write(
            &user.join("AppData/Roaming/RLE/480/achievements.ini"),
            "[ACH_RLE]\nAchieved=1\nUnlockTime=160\n",
        );
        write(
            &user.join("AppData/Roaming/.1911/480/achievement"),
            "ACH_1911 1 170\n",
        );
        write(
            &root.join("Game/3DMGAME/Player/stats/achievements.ini"),
            "[State]\nACH_3DM=0101\n\n[Time]\nACH_3DM=00214365\n",
        );
        write(
            &root.join("Game/Profile/Player/Stats/Achievements.Bin"),
            "[ACH_PROFILE]\nHaveAchieved=1\nHaveAchievedTime=180\n",
        );
        write(
            &root.join("Game/SteamData/user_stats.ini"),
            "[ACHIEVEMENTS]\n\"ACH_USERSTATS\" = {unlocked = true, time = 190}\n",
        );
        let found = discover(&g, &HostDirs::default(), "english").unwrap();
        assert_eq!(found.app_id, 480);
        assert!(found.emulator_files);
        for name in [
            "ACH_ONLINE",
            "ACH_EMPRESS",
            "ACH_CREAM",
            "ACH_SSE",
            "ACH_SKIDROW",
            "ACH_RLD",
            "ACH_ANADIUS",
            "ACH_RLE",
            "ACH_1911",
            "ACH_3DM",
            "ACH_PROFILE",
            "ACH_USERSTATS",
        ] {
            assert!(found.unlocks.contains_key(name), "missing {name}");
            assert!(found.unlocks[name].earned, "{name}");
        }
        assert_eq!(found.unlocks["ACH_RLD"].time, 0x6543_2100);
    }
}
