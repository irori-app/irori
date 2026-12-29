//! Where Steam API emulators keep their achievement files, on Windows and
//! inside a Wine prefix, and which parser each file needs.

use std::path::{Path, PathBuf};

use super::discover::GameFiles;
use super::formats;
use crate::lookup::{DirLookup, MAX_TARGETS};
use std::collections::HashSet;

/// Global save folder names of Goldberg (`Goldberg SteamEmu Saves`) and
/// gbe_fork (`GSE Saves`).
const SAVE_FOLDERS: [&str; 2] = ["GSE Saves", "Goldberg SteamEmu Saves"];

/// This computer's folders the emulators save to, for games that don't run
/// in a prefix.
#[derive(Debug, Clone, Default)]
pub struct HostDirs {
    /// `%APPDATA%` (`AppData/Roaming`) on Windows.
    pub appdata: Option<PathBuf>,
    /// `%LOCALAPPDATA%` (`AppData/Local`) on Windows.
    pub local_appdata: Option<PathBuf>,
    /// The user's Documents folder on Windows.
    pub documents: Option<PathBuf>,
    /// Public Documents on Windows.
    pub public_documents: Option<PathBuf>,
    /// `%PROGRAMDATA%` on Windows.
    pub program_data: Option<PathBuf>,
    /// `$XDG_DATA_HOME`, else `~/.local/share` (every other system).
    pub data_home: Option<PathBuf>,
}

impl HostDirs {
    pub fn current() -> Self {
        if cfg!(windows) {
            HostDirs {
                appdata: dirs::config_dir(),
                local_appdata: dirs::data_local_dir(),
                documents: dirs::document_dir(),
                public_documents: std::env::var_os("PUBLIC")
                    .filter(|s| !s.is_empty())
                    .map(|p| PathBuf::from(p).join("Documents")),
                program_data: std::env::var_os("PROGRAMDATA")
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from),
                data_home: None,
            }
        } else {
            let xdg = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute());
            HostDirs {
                appdata: None,
                local_appdata: None,
                documents: None,
                public_documents: None,
                program_data: None,
                data_home: xdg.or_else(|| dirs::home_dir().map(|h| h.join(".local").join("share"))),
            }
        }
    }
}

/// How a save or definition file is parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Goldberg,
    Codex,
    Sections,
    Skidrow,
    HexState,
    StateAndTime,
    TextLines,
    UserStats,
}

#[derive(Debug, Clone)]
pub(super) struct SaveFile {
    pub path: PathBuf,
    pub format: Format,
    pub plausible: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Profiles {
    pub root: PathBuf,
    pub suffix: String,
    pub format: Format,
    pub app: u32,
}

#[derive(Default)]
pub(super) struct Candidates {
    pub files: Vec<SaveFile>,
    pub profiles: Vec<Profiles>,
    seen: HashSet<PathBuf>,
}

impl Candidates {
    fn add(
        &mut self,
        lookup: &mut DirLookup,
        base: &Path,
        relative: &str,
        format: Format,
        plausible: bool,
    ) {
        if self.files.len() + self.profiles.len() >= MAX_TARGETS {
            lookup.truncated = true;
            return;
        }
        let path = lookup.resolve(base, relative);
        if self.seen.insert(path.clone()) {
            self.files.push(SaveFile {
                path,
                format,
                plausible,
            });
        }
    }

    pub fn expand(&mut self, lookup: &mut DirLookup, profiles: &Profiles) {
        // Inspect sparse trees up to the shared traversal budget. Do
        // not spend registrations on thousands of empty profiles.
        let dirs = lookup.subdirs(&profiles.root, false);
        let watch_empty = dirs.len() <= 16;
        if !watch_empty {
            lookup.truncated = true;
        }
        for profile in dirs {
            if self.files.len() + self.profiles.len() >= MAX_TARGETS {
                lookup.truncated = true;
                break;
            }
            let path = lookup.resolve(&profile, &profiles.suffix);
            if (watch_empty || path.is_file())
                && lookup.matches_app(
                    &profiles.root,
                    path.parent().unwrap_or(&profile),
                    profiles.app,
                )
            {
                self.add(lookup, &profile, &profiles.suffix, profiles.format, true);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Root {
    Roaming,
    Local,
    Documents,
    Public,
    Program,
    Native,
}

use Format::*;
use Root::*;

/// The braces denote the already resolved AppID. Keep EMPRESS layouts
/// separate: the Public Documents variant repeats the ID.
const WINDOWS: &[(Root, &str, Format)] = &[
    (Documents, "Steam/CODEX/{}/achievements.ini", Codex),
    (Documents, "Steam/RUNE/{}/achievements.ini", Codex),
    (Public, "Steam/CODEX/{}/achievements.ini", Codex),
    (Public, "Steam/RUNE/{}/achievements.ini", Codex),
    (Public, "OnlineFix/{}/Stats/Achievements.ini", Sections),
    (Public, "OnlineFix/{}/Achievements.ini", Sections),
    (Public, "EMPRESS/{}/remote/{}/achievements.json", Goldberg),
    (Roaming, "Steam/CODEX/{}/achievements.ini", Codex),
    (Roaming, "EMPRESS/remote/{}/achievements.json", Goldberg),
    (
        Roaming,
        "CreamAPI/{}/stats/CreamAPI.Achievements.cfg",
        Sections,
    ),
    (Roaming, "SmartSteamEmu/{}/User/Achievements.ini", Sections),
    (Roaming, "RLE/{}/achievements.ini", Sections),
    (Roaming, ".1911/{}/achievement", TextLines),
    (Program, "RLD!/{}/achievements.ini", HexState),
    (Program, "Steam/Player/{}/stats/achievements.ini", HexState),
    (Program, "Steam/RLD!/{}/stats/achievements.ini", HexState),
    (Program, "Steam/dodi/{}/stats/achievements.ini", HexState),
    (
        Documents,
        "SKIDROW/{}/SteamEmu/UserStats/achiev.ini",
        Skidrow,
    ),
    (
        Documents,
        "Player/{}/SteamEmu/UserStats/achiev.ini",
        Skidrow,
    ),
    (Local, "SKIDROW/{}/SteamEmu/UserStats/achiev.ini", Skidrow),
    (
        Local,
        "anadius/LSX emu/achievement_watcher/{}/achievements.ini",
        Sections,
    ),
];

fn folders(lookup: &mut DirLookup, game: &GameFiles, host: &HostDirs) -> Vec<(Root, PathBuf)> {
    let mut roots = Vec::new();
    if let Some(prefix) = &game.prefix {
        let users = lookup.resolve(prefix, "drive_c/users");
        let public = lookup.resolve(&users, "Public/Documents");
        roots.push((Public, public));
        roots.push((Program, lookup.resolve(prefix, "drive_c/ProgramData")));
        'users: for user in lookup.subdirs(&users, true) {
            if user
                .file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("Public"))
            {
                continue;
            }
            for (kind, name) in [
                (Roaming, "AppData/Roaming"),
                (Roaming, "Application Data"),
                (Local, "AppData/Local"),
                (Documents, "Documents"),
            ] {
                let path = lookup.resolve(&user, name);
                if name != "Application Data" || path.is_dir() {
                    if roots.len() >= MAX_TARGETS {
                        lookup.truncated = true;
                        break 'users;
                    }
                    roots.push((kind, path));
                }
            }
        }
    } else if game.windows {
        for (kind, dir) in [
            (Public, &host.public_documents),
            (Documents, &host.documents),
            (Roaming, &host.appdata),
            (Local, &host.local_appdata),
            (Program, &host.program_data),
        ] {
            if let Some(dir) = dir {
                roots.push((kind, dir.clone()));
            }
        }
    } else if let Some(dir) = &host.data_home {
        roots.push((Native, dir.clone()));
    }
    let mut seen = HashSet::new();
    roots.retain(|(_, path)| {
        !path.as_os_str().is_empty()
            && seen.insert(path.canonicalize().unwrap_or_else(|_| path.clone()))
    });
    roots
}

/// Translate Windows paths only for Wine. A native backslash can be a
/// literal filename character. Wine drive mappings live in dosdevices.
fn portable(lookup: &mut DirLookup, game: &GameFiles, dir: &Path, name: &str) -> PathBuf {
    if !game.windows || cfg!(windows) {
        return dir.join(name);
    }
    let path = name.replace('\\', "/");
    if let Some(prefix) = &game.prefix
        && let Some((drive, rest)) = path.split_once(":/")
        && drive.len() == 1
        && drive.is_ascii()
    {
        let drive = drive.to_ascii_lowercase();
        let mut root = prefix.join("dosdevices").join(format!("{drive}:"));
        if drive == "c" && !root.exists() {
            root = lookup.resolve(prefix, "drive_c");
        }
        return lookup.resolve(&root, rest);
    }
    lookup.resolve(dir, path)
}

pub(super) fn candidates(
    lookup: &mut DirLookup,
    game: &GameFiles,
    host: &HostDirs,
    dirs: &[PathBuf],
    app: u32,
) -> Candidates {
    let mut out = Candidates::default();
    let mut names = Vec::new();
    let dirs: Vec<_> = dirs
        .iter()
        .filter(|dir| lookup.matches_app(&game.install_dir, dir, app))
        .collect();
    let app_id = app;
    let app = app.to_string();
    let suffix = format!("{app}/achievements.json");
    let mut goldberg = false;
    for &dir in &dirs {
        crate::config::player(lookup, dir, app_id);
        let settings = lookup.resolve(dir, "steam_settings");
        goldberg |= settings.is_dir();
        let config = lookup.resolve(dir, "steam_settings/configs.user.ini");
        if let Ok(text) = lookup.text(&config) {
            lookup.track(&config, &text);
            let saves = formats::save_settings(&text);
            if let Some(name) = saves.local_save_path.filter(|n| n.len() <= 4096) {
                let root = portable(lookup, game, dir, &name);
                out.add(lookup, &root, &suffix, Goldberg, true);
            }
            names.extend(saves.saves_folder_name.filter(|n| n.len() <= 255));
        }
        let config = lookup.resolve(dir, "local_save.txt");
        if let Ok(text) = lookup.text(&config) {
            lookup.track(&config, &text);
            let name = text.lines().next().unwrap_or_default().trim();
            if name.len() > 4096 {
                lookup.truncated = true;
                continue;
            }
            let root = portable(lookup, game, dir, name);
            out.add(lookup, &root, &suffix, Goldberg, true);
        }
    }
    names.extend(SAVE_FOLDERS.map(String::from));
    let mut seen = HashSet::new();
    names.retain(|name| seen.insert(name.to_ascii_lowercase()));
    for (kind, base) in folders(lookup, game, host) {
        if kind == Program {
            let root = lookup.resolve(&base, "Steam");
            let configured = lookup
                .players
                .get(&app_id)
                .filter(|set| set.len() == 1)
                .and_then(|set| set.iter().next().cloned());
            if (root.is_dir() || configured.is_some())
                && out.files.len() + out.profiles.len() + 1 < MAX_TARGETS
            {
                let profiles = Profiles {
                    root,
                    suffix: format!("{app}/stats/achievements.ini"),
                    format: HexState,
                    app: app_id,
                };
                if let Some(name) = configured
                    && Path::new(&name)
                        .file_name()
                        .is_some_and(|f| f == name.as_str())
                {
                    let user = lookup.resolve(&profiles.root, &name);
                    out.add(lookup, &user, &profiles.suffix, profiles.format, true);
                }
                out.profiles.push(profiles.clone());
                out.expand(lookup, &profiles);
            }
        }
        if matches!(kind, Roaming | Native) {
            for name in &names {
                let root = lookup.resolve(&base, name);
                out.add(lookup, &root, &suffix, Goldberg, goldberg || root.is_dir());
            }
        }
        for &(_, pattern, format) in WINDOWS.iter().filter(|(key, _, _)| *key == kind) {
            let relative = pattern.replace("{}", &app);
            let emulator = pattern.split('/').next().unwrap_or_default();
            let plausible = lookup.resolve(&base, emulator).is_dir()
                || (format == TextLines && base.is_dir())
                || lookup.tracked.iter().any(|(p, _)| {
                    p.file_name().is_some_and(|name| match emulator {
                        "OnlineFix" => name.eq_ignore_ascii_case("OnlineFix.ini"),
                        "SmartSteamEmu" => name.eq_ignore_ascii_case("SmartSteamEmu.ini"),
                        "CreamAPI" => name.eq_ignore_ascii_case("cream_api.ini"),
                        "Steam" => {
                            name.eq_ignore_ascii_case("steam_emu.ini")
                                || name.eq_ignore_ascii_case("steam_api.ini")
                        }
                        _ => false,
                    })
                });
            out.add(lookup, &base, &relative, format, plausible);
        }
    }
    for &dir in &dirs {
        out.add(lookup, dir, "user_stats.ini", UserStats, true);
        let data = lookup.resolve(dir, "SteamData");
        if !data.is_dir() || lookup.matches_app(dir, &data, app_id) {
            out.add(lookup, dir, "SteamData/user_stats.ini", UserStats, true);
        }
        for (name, suffix, format) in [
            ("3DMGAME", "stats/achievements.ini", StateAndTime),
            ("Profile", "Stats/Achievements.Bin", Sections),
        ] {
            if out.files.len() + out.profiles.len() >= MAX_TARGETS {
                lookup.truncated = true;
                break;
            }
            let profiles = Profiles {
                root: lookup.resolve(dir, name),
                suffix: suffix.into(),
                app: app_id,
                format,
            };
            if profiles.root.is_dir()
                || (name == "3DMGAME" && lookup.resolve(dir, "3DMGAME.ini").is_file())
            {
                out.profiles.push(profiles.clone());
                out.expand(lookup, &profiles);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn has_file(files: &[SaveFile], path: &Path, format: Format) {
        assert!(
            files.iter().any(|f| f.path == path && f.format == format),
            "missing {:?} for {}",
            format,
            path.display()
        );
    }

    #[test]
    fn candidate_paths_cover_prefix_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let prefix = root.join("prefix/pfx");
        let user = prefix.join("drive_c/users/steamuser");
        let game_dir = root.join("Game");
        fs::create_dir_all(&user).unwrap();
        fs::create_dir_all(game_dir.join("3DMGAME/Player")).unwrap();
        fs::create_dir_all(game_dir.join("Profile/Player")).unwrap();
        let game = GameFiles {
            install_dir: game_dir.clone(),
            windows: true,
            prefix: Some(prefix.clone()),
            ..Default::default()
        };
        let dirs = [game_dir.clone()];
        let files = candidates(
            &mut DirLookup::default(),
            &game,
            &HostDirs::default(),
            &dirs,
            480,
        )
        .files;
        let appdata = user.join("AppData/Roaming");
        let local = user.join("AppData/Local");
        let documents = user.join("Documents");
        let public = prefix.join("drive_c/users/Public/Documents");
        let program_data = prefix.join("drive_c/ProgramData");
        for (path, format) in [
            (
                public.join("Steam/CODEX/480/achievements.ini"),
                Format::Codex,
            ),
            (
                public.join("Steam/RUNE/480/achievements.ini"),
                Format::Codex,
            ),
            (
                public.join("OnlineFix/480/Stats/Achievements.ini"),
                Format::Sections,
            ),
            (
                public.join("OnlineFix/480/Achievements.ini"),
                Format::Sections,
            ),
            (
                public.join("EMPRESS/480/remote/480/achievements.json"),
                Format::Goldberg,
            ),
            (
                appdata.join("EMPRESS/remote/480/achievements.json"),
                Format::Goldberg,
            ),
            (
                appdata.join("CreamAPI/480/stats/CreamAPI.Achievements.cfg"),
                Format::Sections,
            ),
            (
                appdata.join("SmartSteamEmu/480/User/Achievements.ini"),
                Format::Sections,
            ),
            (appdata.join("RLE/480/achievements.ini"), Format::Sections),
            (appdata.join(".1911/480/achievement"), Format::TextLines),
            (
                program_data.join("RLD!/480/achievements.ini"),
                Format::HexState,
            ),
            (
                program_data.join("Steam/Player/480/stats/achievements.ini"),
                Format::HexState,
            ),
            (
                program_data.join("Steam/RLD!/480/stats/achievements.ini"),
                Format::HexState,
            ),
            (
                program_data.join("Steam/dodi/480/stats/achievements.ini"),
                Format::HexState,
            ),
            (
                documents.join("SKIDROW/480/SteamEmu/UserStats/achiev.ini"),
                Format::Skidrow,
            ),
            (
                documents.join("Player/480/SteamEmu/UserStats/achiev.ini"),
                Format::Skidrow,
            ),
            (
                local.join("SKIDROW/480/SteamEmu/UserStats/achiev.ini"),
                Format::Skidrow,
            ),
            (
                local.join("anadius/LSX emu/achievement_watcher/480/achievements.ini"),
                Format::Sections,
            ),
            (game_dir.join("user_stats.ini"), Format::UserStats),
            (game_dir.join("SteamData/user_stats.ini"), Format::UserStats),
            (
                game_dir.join("3DMGAME/Player/stats/achievements.ini"),
                Format::StateAndTime,
            ),
            (
                game_dir.join("Profile/Player/Stats/Achievements.Bin"),
                Format::Sections,
            ),
        ] {
            has_file(&files, &path, format);
        }
    }

    #[test]
    fn candidate_paths_cover_windows_host_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let game = GameFiles {
            install_dir: root.join("Game"),
            windows: true,
            ..Default::default()
        };
        let host = HostDirs {
            appdata: Some(root.join("Roaming")),
            local_appdata: Some(root.join("Local")),
            documents: Some(root.join("Documents")),
            public_documents: Some(root.join("Public Documents")),
            program_data: Some(root.join("ProgramData")),
            data_home: None,
        };
        let files = candidates(
            &mut DirLookup::default(),
            &game,
            &host,
            std::slice::from_ref(&game.install_dir),
            480,
        )
        .files;
        for (path, format) in [
            (
                root.join("Roaming/CreamAPI/480/stats/CreamAPI.Achievements.cfg"),
                Format::Sections,
            ),
            (
                root.join("Local/anadius/LSX emu/achievement_watcher/480/achievements.ini"),
                Format::Sections,
            ),
            (
                root.join("Documents/SKIDROW/480/SteamEmu/UserStats/achiev.ini"),
                Format::Skidrow,
            ),
            (
                root.join("Public Documents/Steam/RUNE/480/achievements.ini"),
                Format::Codex,
            ),
            (
                root.join("ProgramData/RLD!/480/achievements.ini"),
                Format::HexState,
            ),
        ] {
            has_file(&files, &path, format);
        }
    }

    #[test]
    fn subdirs_reuses_the_listing() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..5 {
            fs::create_dir(tmp.path().join(format!("profile-{i}"))).unwrap();
        }
        let mut lookup = DirLookup::default();
        assert_eq!(lookup.subdirs(tmp.path(), false).len(), 5);
        assert_eq!(lookup.subdirs(tmp.path(), false).len(), 5);
        assert_eq!(lookup.io.listings, 1);
    }

    #[test]
    fn folders_caps_wine_user_roots_at_max_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("pfx");
        for i in 0..50 {
            let user = prefix.join(format!("drive_c/users/user-{i:02}"));
            fs::create_dir_all(user.join("Application Data")).unwrap();
        }
        let game = GameFiles {
            install_dir: tmp.path().join("Game"),
            windows: true,
            prefix: Some(prefix),
            ..Default::default()
        };
        let mut lookup = DirLookup::default();
        let roots = folders(&mut lookup, &game, &HostDirs::default());
        assert_eq!(roots.len(), MAX_TARGETS);
        assert!(lookup.truncated);
    }
}
