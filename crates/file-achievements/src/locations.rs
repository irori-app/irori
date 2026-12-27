//! Where Steam API emulators keep their achievement files, on Windows and
//! inside a Wine prefix, and which parser each file needs.

use std::path::{Path, PathBuf};

use super::discover::{GameFiles, read};
use super::formats;

/// Global save folder names of Goldberg (`Goldberg SteamEmu Saves`) and
/// gbe_fork (`GSE Saves`).
const SAVE_FOLDERS: [&str; 2] = ["GSE Saves", "Goldberg SteamEmu Saves"];
/// Folder entries looked at before giving up, so a huge directory stays quick.
const MAX_ENTRIES: usize = 20_000;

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
                    .map(|p| PathBuf::from(p).join("Documents")),
                program_data: std::env::var_os("PROGRAMDATA").map(PathBuf::from),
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

/// A child of `dir` named `name` in any letter case (Windows games don't
/// care, and their files may arrive spelled either way on Linux).
pub(super) fn child(dir: &Path, name: &str) -> PathBuf {
    let exact = dir.join(name);
    if exact.exists() {
        return exact;
    }
    std::fs::read_dir(dir)
        .ok()
        .and_then(|entries| {
            entries
                .flatten()
                .take(MAX_ENTRIES)
                .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
                .map(|e| e.path())
        })
        .unwrap_or(exact)
}

fn subdirs(dir: &Path, follow_symlinks: bool, limit: usize) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .take(limit)
        .filter(|e| {
            e.file_type()
                .is_ok_and(|t| t.is_dir() || (follow_symlinks && t.is_symlink()))
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs
}

/// The user folders of a Wine prefix (`drive_c/users/*`).
fn prefix_users(prefix: &Path) -> Vec<PathBuf> {
    subdirs(
        &child(&child(prefix, "drive_c"), "users"),
        true,
        MAX_ENTRIES,
    )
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

/// An emulator file and the parser it needs.
#[derive(Debug, Clone)]
pub(super) struct SaveFile {
    pub(super) path: PathBuf,
    pub(super) format: Format,
}

/// The Windows folders achievements are saved under, gathered from a Wine
/// prefix or the host.
struct WindowsFolders {
    appdata: Vec<PathBuf>,
    local_appdata: Vec<PathBuf>,
    documents: Vec<PathBuf>,
    public_documents: Vec<PathBuf>,
    program_data: Vec<PathBuf>,
    native_data: Vec<PathBuf>,
}

fn windows_folders(game: &GameFiles, host: &HostDirs) -> WindowsFolders {
    let mut folders = WindowsFolders {
        appdata: Vec::new(),
        local_appdata: Vec::new(),
        documents: Vec::new(),
        public_documents: Vec::new(),
        program_data: Vec::new(),
        native_data: Vec::new(),
    };
    match &game.prefix {
        Some(prefix) => {
            for user in prefix_users(prefix) {
                folders
                    .appdata
                    .push(child(&child(&user, "AppData"), "Roaming"));
                folders.appdata.push(child(&user, "Application Data"));
                folders
                    .local_appdata
                    .push(child(&child(&user, "AppData"), "Local"));
                folders.documents.push(child(&user, "Documents"));
            }
            let drive_c = child(prefix, "drive_c");
            let users = child(&drive_c, "users");
            folders
                .public_documents
                .push(child(&child(&users, "Public"), "Documents"));
            folders.program_data.push(child(&drive_c, "ProgramData"));
        }
        None if game.windows => {
            folders.appdata.extend(host.appdata.clone());
            folders.local_appdata.extend(host.local_appdata.clone());
            folders.documents.extend(host.documents.clone());
            folders
                .public_documents
                .extend(host.public_documents.clone());
            folders.program_data.extend(host.program_data.clone());
        }
        None => folders.native_data.extend(host.data_home.clone()),
    }
    folders
}

/// Portable Goldberg save roots from `steam_settings`, plus the global save
/// folder names the emulators use.
fn goldberg_roots(dirs: &[PathBuf]) -> (Vec<PathBuf>, Vec<String>) {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for dir in dirs {
        let settings = child(dir, "steam_settings");
        if let Some(text) = read(&child(&settings, "configs.user.ini")) {
            let saves = formats::save_settings(&text);
            if let Some(path) = saves.local_save_path {
                roots.push(dir.join(path));
            }
            names.extend(saves.saves_folder_name);
        }
        if let Some(text) = read(&child(dir, "local_save.txt")) {
            // Goldberg takes the file's text as a folder beside the library;
            // an empty file means the library's own folder.
            let name = text.lines().next().unwrap_or_default().trim();
            roots.push(if name.is_empty() {
                dir.clone()
            } else {
                dir.join(name)
            });
        }
    }
    names.extend(SAVE_FOLDERS.iter().map(|s| s.to_string()));
    names.dedup();
    (roots, names)
}

fn push_shared_files(
    push: &mut impl FnMut(PathBuf, Format),
    folders: &WindowsFolders,
    goldberg_roots: &[PathBuf],
    app: &str,
    windows: bool,
) {
    for root in goldberg_roots {
        push(
            child(&child(root, app), "achievements.json"),
            Format::Goldberg,
        );
    }
    if !windows {
        return;
    }
    for docs in folders.public_documents.iter().chain(&folders.documents) {
        let steam = child(docs, "Steam");
        push(
            child(&child(&child(&steam, "CODEX"), app), "achievements.ini"),
            Format::Codex,
        );
        push(
            child(&child(&child(&steam, "RUNE"), app), "achievements.ini"),
            Format::Codex,
        );
    }
    for docs in &folders.public_documents {
        let online_fix = child(docs, "OnlineFix");
        push(
            child(
                &child(&child(&online_fix, app), "Stats"),
                "Achievements.ini",
            ),
            Format::Sections,
        );
        push(
            child(&child(&online_fix, app), "Achievements.ini"),
            Format::Sections,
        );
        let empress = child(docs, "EMPRESS");
        push(
            child(
                &child(&child(&child(&empress, app), "remote"), app),
                "achievements.json",
            ),
            Format::Goldberg,
        );
    }
    for base in &folders.appdata {
        let steam = child(base, "Steam");
        push(
            child(&child(&child(&steam, "CODEX"), app), "achievements.ini"),
            Format::Codex,
        );
        let empress = child(base, "EMPRESS");
        push(
            child(&child(&child(&empress, "remote"), app), "achievements.json"),
            Format::Goldberg,
        );
        let cream = child(&child(&child(base, "CreamAPI"), app), "stats");
        push(child(&cream, "CreamAPI.Achievements.cfg"), Format::Sections);
        let sse = child(&child(base, "SmartSteamEmu"), app);
        push(
            child(&child(&sse, "User"), "Achievements.ini"),
            Format::Sections,
        );
        push(
            child(&child(&child(base, "RLE"), app), "achievements.ini"),
            Format::Sections,
        );
        push(
            child(&child(&child(base, ".1911"), app), "achievement"),
            Format::TextLines,
        );
    }
    for root in &folders.program_data {
        push(
            child(&child(&child(root, "RLD!"), app), "achievements.ini"),
            Format::HexState,
        );
        let steam = child(root, "Steam");
        push(
            child(
                &child(&child(&child(&steam, "Player"), app), "stats"),
                "achievements.ini",
            ),
            Format::HexState,
        );
        push(
            child(
                &child(&child(&child(&steam, "RLD!"), app), "stats"),
                "achievements.ini",
            ),
            Format::HexState,
        );
        push(
            child(
                &child(&child(&child(&steam, "dodi"), app), "stats"),
                "achievements.ini",
            ),
            Format::HexState,
        );
    }
    for docs in &folders.documents {
        let skidrow = child(&child(&child(docs, "SKIDROW"), app), "SteamEmu");
        push(
            child(&child(&skidrow, "UserStats"), "achiev.ini"),
            Format::Skidrow,
        );
        let player = child(&child(&child(docs, "Player"), app), "SteamEmu");
        push(
            child(&child(&player, "UserStats"), "achiev.ini"),
            Format::Skidrow,
        );
    }
    for base in &folders.local_appdata {
        let skidrow = child(&child(&child(base, "SKIDROW"), app), "SteamEmu");
        push(
            child(&child(&skidrow, "UserStats"), "achiev.ini"),
            Format::Skidrow,
        );
        let anadius = child(
            &child(
                &child(
                    &child(&child(base, "anadius"), "LSX emu"),
                    "achievement_watcher",
                ),
                app,
            ),
            "achievements.ini",
        );
        push(anadius, Format::Sections);
    }
}

fn push_game_dir_files(push: &mut impl FnMut(PathBuf, Format), dirs: &[PathBuf]) {
    for dir in dirs {
        push(child(dir, "user_stats.ini"), Format::UserStats);
        push(
            child(&child(dir, "SteamData"), "user_stats.ini"),
            Format::UserStats,
        );
        for profile in subdirs(&child(dir, "3DMGAME"), false, MAX_ENTRIES) {
            push(
                child(&child(&profile, "stats"), "achievements.ini"),
                Format::StateAndTime,
            );
        }
        for profile in subdirs(&child(dir, "Profile"), false, MAX_ENTRIES) {
            push(
                child(&child(&profile, "Stats"), "Achievements.Bin"),
                Format::Sections,
            );
        }
    }
}

/// Every emulator achievement file that may hold `app`'s unlocks, in the
/// order they are read.
pub(super) fn save_files(
    game: &GameFiles,
    host: &HostDirs,
    dirs: &[PathBuf],
    app: u32,
) -> Vec<SaveFile> {
    let (portable_roots, names) = goldberg_roots(dirs);
    let folders = windows_folders(game, host);
    let mut roots = portable_roots;
    for base in folders.appdata.iter().chain(&folders.native_data) {
        for name in &names {
            roots.push(base.join(name));
        }
    }
    let app = app.to_string();
    let mut files: Vec<SaveFile> = Vec::new();
    let mut push = |path: PathBuf, format: Format| {
        if !files.iter().any(|f| f.path == path) {
            files.push(SaveFile { path, format });
        }
    };
    push_shared_files(&mut push, &folders, &roots, &app, game.windows);
    push_game_dir_files(&mut push, dirs);
    files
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
        let files = save_files(&game, &HostDirs::default(), &dirs, 480);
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
        let files = save_files(&game, &host, std::slice::from_ref(&game.install_dir), 480);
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
    fn subdirs_stops_at_the_entry_limit() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..5 {
            fs::create_dir(tmp.path().join(format!("profile-{i}"))).unwrap();
        }
        assert_eq!(subdirs(tmp.path(), false, 3).len(), 3);
    }
}
