//! Last-resort application IDs. Keys are scoped to a specific file and
//! section. Neither account IDs nor generic "id" fields identify a title.
use crate::formats;
use crate::lookup::DirLookup;
use std::path::{Path, PathBuf};

const RULES: &[(&str, &str, &str)] = &[
    ("steam_emu.ini", "Settings", "AppId"),
    ("OnlineFix.ini", "Main", "RealAppId"),
    ("SmartSteamEmu.ini", "SmartSteamEmu", "AppId"),
    ("cream_api.ini", "steam", "appid"),
    ("steam_api.ini", "Steam", "AppId"),
    ("3DMGAME.ini", "Steam", "AppId"),
];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) enum Hint {
    #[default]
    Missing,
    Known(u32),
    Ambiguous,
}

impl Hint {
    fn merge(self, next: Self) -> Self {
        match (self, next) {
            (Self::Missing, b) => b,
            (a, Self::Missing) => a,
            (a, b) if a == b => a,
            _ => Self::Ambiguous,
        }
    }
}

fn parse(text: &str, section: &str, key: &str) -> Hint {
    let mut hint = Hint::Missing;
    for (name, pairs) in formats::ini(text) {
        if !name.eq_ignore_ascii_case(section) {
            continue;
        }
        for (k, v) in pairs {
            if k.eq_ignore_ascii_case(key) {
                if !v.bytes().all(|b| b.is_ascii_digit()) {
                    return Hint::Ambiguous;
                }
                let Some(value) = v.parse::<u32>().ok().filter(|n| *n != 0) else {
                    return Hint::Ambiguous;
                };
                hint = hint.merge(Hint::Known(value));
            }
        }
    }
    hint
}

pub(crate) fn in_dir(lookup: &mut DirLookup, dir: &Path) -> Hint {
    if let Some(hint) = lookup.configs.get(dir) {
        return *hint;
    }
    let mut hint = Hint::Missing;
    for &(file, section, key) in RULES {
        let path = lookup.resolve(dir, file);
        if !path.is_file() {
            continue;
        }
        let Ok(text) = lookup.text(&path) else {
            hint = Hint::Ambiguous;
            break;
        };
        lookup.track(&path, &text);
        lookup.io.parses += 1;
        let file_hint = parse(&text, section, key);
        hint = hint.merge(file_hint);
        if file == "steam_api.ini"
            && let Hint::Known(app) = file_hint
        {
            record_player(lookup, &text, app);
        }
    }
    lookup.configs.insert(dir.to_owned(), hint);
    hint
}

fn record_player(lookup: &mut DirLookup, text: &str, app: u32) {
    for (name, pairs) in formats::ini(text) {
        if !name.eq_ignore_ascii_case("Settings") {
            continue;
        }
        for (key, value) in pairs {
            if key.eq_ignore_ascii_case("UserName") && !value.is_empty() && value.len() <= 255 {
                lookup
                    .players
                    .entry(app)
                    .or_default()
                    .insert(value.to_ascii_lowercase());
            }
        }
    }
}

/// Resolving the AppID from a higher priority file skips the fallback
/// rules, but the local emulator can still identify the active player.
pub(crate) fn player(lookup: &mut DirLookup, dir: &Path, app: u32) {
    if lookup.configs.contains_key(dir) {
        return;
    }
    let path = lookup.resolve(dir, "steam_api.ini");
    if let Ok(text) = lookup.text(&path)
        && parse(&text, "Steam", "AppId") == Hint::Known(app)
    {
        lookup.io.parses += 1;
        lookup.track(&path, &text);
        record_player(lookup, &text, app);
    }
}

pub(crate) fn app_id(lookup: &mut DirLookup, dirs: &[PathBuf]) -> Option<u32> {
    let mut hint = Hint::Missing;
    for dir in dirs {
        hint = hint.merge(in_dir(lookup, dir));
    }
    if let Hint::Known(id) = hint {
        Some(id)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use crate::discover::{AppIdSource, GameFiles, HostDirs, Session, app_id};
    use std::fs;

    // Sanitized field-only samples. No account data, binaries, or network
    // dependency. Source identifiers allow review of the original context.
    const SAMPLES: &[(&str, &str, &str, u32)] = &[
        // github.com/wardhayden/balatro-game-files/blob/main/steam_emu.ini
        (
            "steam_emu.ini",
            "[Settings]\nAppId=2379780",
            "AppId",
            2379780,
        ),
        // reddit.com/r/LinuxCrackSupport/comments/1sar78g
        (
            "OnlineFix.ini",
            "[Main]\nRealAppId=1557740\nFakeAppId=480",
            "RealAppId",
            1557740,
        ),
        // github.com/ndelaplane/Wafflez/blob/master/SmartSteamEmu.ini
        (
            "SmartSteamEmu.ini",
            "[SmartSteamEmu]\nAppId = 281990",
            "AppId",
            281990,
        ),
        // github.com/NaughtDZ/creamapi/blob/master/cream_api.ini
        ("cream_api.ini", "[steam]\nappid = 107410", "appid", 107410),
        // playground.ru/thief_2014, public configuration example 802313
        (
            "steam_api.ini",
            "[Steam]\nAppId=0000239160",
            "AppId",
            239160,
        ),
        // sinnerclownceviri.net, thread 552, page 2
        ("3DMGAME.ini", "[Steam]\nAppId=367500", "AppId", 367500),
    ];

    #[test]
    fn only_the_documented_section_and_key_in_each_file_are_accepted() {
        for &(file, text, key, id) in SAMPLES {
            let temp = tempfile::tempdir().unwrap();
            let mut game = GameFiles {
                install_dir: temp.path().to_owned(),
                ..Default::default()
            };
            let dirs = [game.install_dir.clone()];
            let path = temp.path().join(file.to_ascii_uppercase());
            fs::write(&path, text).unwrap();
            assert_eq!(
                app_id(&game, &dirs),
                Some((id, AppIdSource::Config)),
                "{file}"
            );
            game.chosen_app_id = Some(42);
            assert_eq!(app_id(&game, &dirs), Some((42, AppIdSource::Chosen)));
            game.chosen_app_id = None;
            for invalid in [
                format!("{text}\n{key}=481"),
                format!("{text}\n{key}=0"),
                text.replace(key, "id"),
                format!("[Other]\n{key}=480"),
                format!("{text}\n{key}=1x"),
            ] {
                fs::write(&path, invalid).unwrap();
                assert_eq!(app_id(&game, &dirs), None, "{file}");
            }
        }
    }

    #[test]
    fn conflict_has_no_winner_and_higher_priority_sources_still_win() {
        let temp = tempfile::tempdir().unwrap();
        let mut game = GameFiles {
            install_dir: temp.path().to_owned(),
            ..Default::default()
        };
        let dirs = [game.install_dir.clone()];
        for (file, text) in [
            ("tenoke.ini", "[TENOKE]\nid=480"),
            ("anadius.cfg", "AppId=480"),
            ("OnlineFix.ini", "[Main]\nAppId=480\nFakeAppId=480"),
        ] {
            fs::write(temp.path().join(file), text).unwrap();
        }
        assert_eq!(app_id(&game, &dirs), None);
        for &(file, text, _, _) in SAMPLES.iter().take(2) {
            fs::write(temp.path().join(file), text).unwrap();
        }
        assert_eq!(app_id(&game, &dirs), None);
        game.variables.push(("SteamGameId".into(), "55".into()));
        assert_eq!(app_id(&game, &dirs), Some((55, AppIdSource::Variable)));
        fs::write(temp.path().join("steam_appid.txt"), "56").unwrap();
        assert_eq!(app_id(&game, &dirs), Some((56, AppIdSource::File)));
    }

    #[test]
    fn utf16_config_and_new_app_id_rebuild_the_target_set() {
        let temp = tempfile::tempdir().unwrap();
        let game = GameFiles {
            install_dir: temp.path().to_owned(),
            ..Default::default()
        };
        let path = temp.path().join("OnlineFix.ini");
        let bytes: Vec<_> = "\u{feff}[MAIN]\nRealAppID=481\nFakeAppID=480"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        fs::write(&path, bytes).unwrap();
        let mut session = Session::open(&game, &HostDirs::default(), "english").unwrap();
        assert_eq!(session.found().app_id, 481);
        assert!(session.targets().iter().any(|t| t.path == path));
        fs::write(&path, "[Main]\nRealAppID=482").unwrap();
        session.refresh(&[path]);
        assert_eq!(session.found().app_id, 482);
    }
}

#[cfg(test)]
mod isolation {
    use crate::discover::{GameFiles, HostDirs, Session};
    use std::fs;

    #[test]
    fn configured_player_and_sibling_ids_are_scoped_to_their_game() {
        let temp = tempfile::tempdir().unwrap();
        let game = GameFiles {
            install_dir: temp.path().to_owned(),
            windows: true,
            chosen_app_id: Some(480),
            ..Default::default()
        };
        let host = HostDirs {
            program_data: Some(temp.path().join("data")),
            ..Default::default()
        };
        let config = temp.path().join("steam_api.ini");
        fs::write(&config, "[Steam]\nAppId=480\n[Settings]\nUserName=Alice").unwrap();
        for name in ["Alice", "Bob"] {
            let dir = temp.path().join(format!("data/Steam/{name}/480/stats"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("achievements.ini"),
                format!("[{name}]\nState=01000000"),
            )
            .unwrap();
        }
        let dir = temp.path().join("other");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("steam_emu.ini"), "[Settings]\nAppId=481").unwrap();
        fs::write(dir.join("steam_api.dll"), "").unwrap();
        fs::write(
            dir.join("user_stats.ini"),
            "[Achievements]\nWRONG={unlocked=true}",
        )
        .unwrap();
        let mut session = Session::open(&game, &host, "english").unwrap();
        assert_eq!(
            session.found().unlocks.keys().collect::<Vec<_>>(),
            ["Alice"]
        );
        session.refresh(&[config]);
        assert_eq!(session.io_counts().listings, 0);
        assert_eq!(session.io_counts().files, 1);
    }

    #[test]
    fn explicit_id_preserves_a_matching_player_hint() {
        let temp = tempfile::tempdir().unwrap();
        let game = GameFiles {
            install_dir: temp.path().to_owned(),
            windows: true,
            ..Default::default()
        };
        let host = HostDirs {
            program_data: Some(temp.path().join("data")),
            ..Default::default()
        };
        fs::write(temp.path().join("steam_appid.txt"), "480").unwrap();
        let config = temp.path().join("steam_api.ini");
        fs::write(&config, "[Steam]\nAppId=480\n[Settings]\nUserName=Alice").unwrap();
        for name in ["Alice", "Bob"] {
            let root = temp.path().join(format!("data/Steam/{name}/480/stats"));
            fs::create_dir_all(&root).unwrap();
            fs::write(
                root.join("achievements.ini"),
                format!("[{name}]\nState=01000000"),
            )
            .unwrap();
        }
        let mut session = Session::open(&game, &host, "english").unwrap();
        assert_eq!(
            session.found().source,
            Some(crate::discover::AppIdSource::File)
        );
        assert_eq!(
            session.found().unlocks.keys().collect::<Vec<_>>(),
            ["Alice"]
        );
        fs::write(&config, "[Steam]\nAppId=480\n[Settings]\nUserName=Bob").unwrap();
        session.refresh(&[config]);
        assert_eq!(session.found().unlocks.keys().collect::<Vec<_>>(), ["Bob"]);
    }

    #[test]
    fn confirmation_observes_an_id_change_and_replaces_the_previous_save() {
        let temp = tempfile::tempdir().unwrap();
        let game = GameFiles {
            install_dir: temp.path().to_owned(),
            windows: true,
            ..Default::default()
        };
        let host = HostDirs {
            appdata: Some(temp.path().join("Roaming")),
            ..Default::default()
        };
        let config = temp.path().join("steam_emu.ini");
        fs::write(&config, "[Settings]\nAppId=480").unwrap();
        for id in [480, 481] {
            let folder = temp.path().join(format!("Roaming/.1911/{id}"));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("achievement"), format!("ACH_{id} 1 0")).unwrap();
        }
        let mut session = Session::open(&game, &host, "english").unwrap();
        assert_eq!(
            session.found().unlocks.keys().collect::<Vec<_>>(),
            ["ACH_480"]
        );
        fs::write(&config, "[Settings]\nAppId=481").unwrap();
        session.confirm(&[config]);
        assert_eq!(session.found().app_id, 481);
        assert_eq!(
            session.found().unlocks.keys().collect::<Vec<_>>(),
            ["ACH_481"]
        );
    }

    #[test]
    fn retry_preserves_all_affected_paths_when_configuration_is_incomplete() {
        let temp = tempfile::tempdir().unwrap();
        let game = GameFiles {
            install_dir: temp.path().to_owned(),
            ..Default::default()
        };
        let config = temp.path().join("steam_emu.ini");
        let save = temp.path().join("user_stats.ini");
        let original = "[Settings]\nAppId=480";
        fs::write(&config, original).unwrap();
        let mut session = Session::open(&game, &HostDirs::default(), "english").unwrap();
        fs::write(&config, "[Settings]\nAppId=").unwrap();
        fs::write(&save, "[Achievements]\nWIN={unlocked=true}").unwrap();
        let changed = [config.clone(), save];
        let retry = session.refresh(&changed);
        assert_eq!(retry, changed);
        assert!(session.found().transient_error);
        fs::write(config, original).unwrap();
        session.refresh(&retry);
        assert!(session.found().unlocks["WIN"].earned);
    }
}
