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

#[test]
fn typed_refresh_keeps_the_format_and_does_not_read_unrelated_saves() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = game(tmp.path());
    g.windows = true;
    let host = HostDirs {
        appdata: Some(tmp.path().join("roaming")),
        ..Default::default()
    };
    let first = tmp.path().join("roaming/.1911/480/achievement");
    let second = g.install_dir.join("user_stats.ini");
    write(&g.install_dir.join("steam_appid.txt"), "480");
    write(&first, "WIN 1 1700000000");
    write(&second, "[ACHIEVEMENTS]\nABC={unlocked=true}");
    let mut session = Session::open(&g, &host, "english").unwrap();
    assert!(
        session
            .targets()
            .iter()
            .any(|t| t.kind == TargetKind::File && t.path == first)
    );
    assert!(session.found().unlocks.contains_key("ABC"));
    let legacy = save_files(&g, &host, &emulator_dirs(&g), 480);
    assert!(!legacy.contains(&first) && !legacy.contains(&second));
    write(&first, "NEW 1 1700000000");
    write(&second, "");
    assert!(session.refresh(std::slice::from_ref(&first)).is_empty());
    assert!(session.found().unlocks.contains_key("NEW"));
    assert!(session.found().unlocks.contains_key("ABC"));
    assert_eq!(session.io_counts().files, 1);
    assert_eq!(session.io_counts().parses, 1);
    assert_eq!(session.io_counts().listings, 0);
    assert_eq!(session.refresh(std::slice::from_ref(&second)), [second]);
    assert!(session.found().transient_error && session.found().unlocks.contains_key("ABC"));
}

#[cfg(unix)]
#[test]
fn wine_portable_paths_use_mapped_drives_without_changing_native_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = game(tmp.path());
    let prefix = tmp.path().join("prefix");
    g.windows = true;
    g.prefix = Some(prefix.clone());
    g.chosen_app_id = Some(480);
    let config = g.install_dir.join("steam_settings/configs.user.ini");
    write(
        &config,
        r"[user::saves]
local_save_path=.\saves",
    );
    write(
        &g.install_dir.join("SAVES/480/ACHIEVEMENTS.JSON"),
        r#"{"WIN":{"earned":true}}"#,
    );
    assert!(
        discover(&g, &HostDirs::default(), "english")
            .unwrap()
            .unlocks
            .contains_key("WIN")
    );
    write(
        &config,
        r"[user::saves]
local_save_path=D:\local",
    );
    write(
        &prefix.join("dosdevices/d:/local/480/achievements.json"),
        r#"{"MAPPED":{"earned":true}}"#,
    );
    assert!(
        discover(&g, &HostDirs::default(), "english")
            .unwrap()
            .unlocks
            .contains_key("MAPPED")
    );
    g.windows = false;
    g.prefix = None;
    write(
        &g.install_dir.join(r"D:\local/480/achievements.json"),
        r#"{"NATIVE":{"earned":true}}"#,
    );
    assert!(
        discover(&g, &HostDirs::default(), "english")
            .unwrap()
            .unlocks
            .contains_key("NATIVE")
    );
}

#[test]
fn repeated_state_and_time_sections_share_one_case_insensitive_index() {
    let saves = formats::state_time_unlocks(
        "[Time]\nach=00214365\n[State]\nACH=0101\n[Time]\nOTHER=01214365\n[State]\nOTHER=0101",
    );
    assert_eq!(saves["ACH"].time, 0x65432100);
    assert_eq!(saves["OTHER"].time, 0x65432101);
}

#[test]
fn sparse_profiles_are_bounded_without_hiding_the_last_save() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = game(tmp.path());
    g.chosen_app_id = Some(480);
    for i in 0..200 {
        fs::create_dir_all(g.install_dir.join(format!("3DMGAME/a{i}"))).unwrap();
    }
    write(
        &g.install_dir.join("3DMGAME/z/stats/achievements.ini"),
        "[State]\nLAST=0101",
    );
    let session = Session::open(&g, &HostDirs::default(), "english").unwrap();
    assert!(session.found().truncated);
    assert!(session.found().unlocks.contains_key("LAST"));
    assert!(session.targets().len() <= crate::lookup::MAX_TARGETS);
}

#[test]
fn sibling_title_and_nearest_marker_isolation_also_apply_to_manual_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = game(tmp.path());
    write(&g.install_dir.join("steam_appid.txt"), "480");
    write(
        &g.install_dir.join("user_stats.ini"),
        "[Achievements]\nRIGHT={unlocked=true}",
    );
    for dir in ["Other", "SteamData", "Sibling"] {
        let root = g.install_dir.join(dir);
        write(&root.join("steam_appid.txt"), "481");
        write(
            &root.join("user_stats.ini"),
            "[Achievements]\nWRONG={unlocked=true}",
        );
        write(&root.join("nested/steam_api64.dll"), "");
        write(
            &root.join("nested/user_stats.ini"),
            "[Achievements]\nWRONG={unlocked=true}",
        );
    }
    write(&g.install_dir.join("Other/steam_api.dll"), "");
    write(
        &g.install_dir.join("Other/steam_settings/achievements.json"),
        r#"[{"name":"WRONG"}]"#,
    );
    for manual in [None, Some(480)] {
        g.chosen_app_id = manual;
        let found = discover(&g, &HostDirs::default(), "english").unwrap();
        assert_eq!(found.app_id, 480);
        assert_eq!(found.unlocks.keys().collect::<Vec<_>>(), ["RIGHT"]);
        assert!(found.definitions.is_empty());
    }
}

#[test]
fn selected_or_unambiguous_profiles_only() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = game(tmp.path());
    g.windows = true;
    g.prefix = Some(tmp.path().join("prefix"));
    g.chosen_app_id = Some(480);
    let drive = tmp.path().join("prefix/drive_c");
    for name in ["alice", "bob", "Public"] {
        write(
            &drive.join(format!(
                "users/{name}/AppData/Roaming/gse saves/480/achievements.json"
            )),
            &format!(r#"{{"{name}":{{"earned":true}}}}"#),
        );
    }
    for name in ["alice", "bob"] {
        write(
            &g.install_dir
                .join(format!("3DMGAME/{name}/stats/achievements.ini")),
            &format!("[State]\n{name}_WIN=0101"),
        );
    }
    let found = discover(&g, &HostDirs::default(), "english").unwrap();
    assert!(!found.emulator_files);
    assert!(found.unlocks.is_empty());
    g.variables.push(("USERNAME".into(), "Alice".into()));
    let found = discover(&g, &HostDirs::default(), "english").unwrap();
    assert_eq!(found.unlocks.keys().collect::<Vec<_>>(), ["alice"]);
    assert_eq!(found.profile.as_deref(), Some("alice/"));
}

#[test]
fn program_data_custom_users_need_matching_app_and_structure() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = game(tmp.path());
    g.windows = true;
    g.chosen_app_id = Some(480);
    let host = HostDirs {
        program_data: Some(tmp.path().join("data")),
        ..Default::default()
    };
    for (profile, app) in [("alice", 480), ("bob", 481)] {
        write(
            &tmp.path()
                .join(format!("data/Steam/{profile}/{app}/stats/achievements.ini")),
            "[WIN]\nState=01000000",
        );
    }
    write(
        &tmp.path()
            .join("data/Steam/test/480/stats/achievements.ini"),
        "[Stats]\nRecords=1",
    );
    let found = discover(&g, &host, "english").unwrap();
    assert_eq!(found.profile.as_deref(), Some("/alice"));
    assert!(found.unlocks["WIN"].earned);
}

#[test]
fn incompatible_sources_do_not_claim_automatic_app_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let g = game(tmp.path());
    write(&g.install_dir.join("steam_appid.txt"), "480");
    write(&g.install_dir.join("local_save.txt"), "save");
    write(
        &g.install_dir.join("save/480/achievements.json"),
        r#"{"statistics":{"score":42}}"#,
    );
    for text in [
        "",
        "[Stats]\nCount=1",
        "[Achievements]\nBAD={not_unlocked=true}",
    ] {
        write(&g.install_dir.join("user_stats.ini"), text);
        let found = discover(&g, &HostDirs::default(), "english").unwrap();
        assert!(!found.emulator_files && !found.transient_error);
    }
    write(
        &g.install_dir.join("user_stats.ini"),
        "[Achievements]\nLOCKED={unlocked=false}",
    );
    let found = discover(&g, &HostDirs::default(), "english").unwrap();
    assert!(found.emulator_files && !found.unlocks["LOCKED"].earned);
}

#[test]
fn five_partial_sources_preserve_locked_ids_and_catalogue_case() {
    for records in [
        formats::skidrow_unlocks("[Achievements]\nWIN=1@50\nlocked=0@0@0"),
        formats::hex_state_unlocks("[WIN]\nState=01000000\n[locked]\nState=00000000"),
        formats::state_time_unlocks("[State]\nWIN=0101\nlocked=0000"),
        formats::text_lines_unlocks("WIN 1 0\nlocked 0 0"),
        formats::user_stats_unlocks("[Achievements]\nWIN={unlocked=true}\nlocked={unlocked=false}"),
    ] {
        let (bare, complete) = with_catalogue(Vec::new(), &records);
        assert!(!complete);
        assert_eq!(bare.len(), 2);
        let definitions = ["win", "LOCKED"].map(|id| Achievement {
            id: id.into(),
            ..Default::default()
        });
        let (list, complete) = with_catalogue(definitions.into(), &records);
        assert!(complete);
        assert_eq!(list[0].id, "win");
        assert!(list[0].is_unlocked() && !list[1].is_unlocked());
    }
}

#[test]
fn registration_confirmation_does_not_repeat_the_install_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = game(tmp.path());
    g.chosen_app_id = Some(480);
    let mut session = Session::open(&g, &HostDirs::default(), "english").unwrap();
    let paths: Vec<_> = session.targets().iter().map(|t| t.path.clone()).collect();
    session.confirm(&paths);
    assert_eq!(session.io_counts().listings, 0);
    assert!(!session.found().truncated);
}

#[test]
fn pending_subdirectory_cannot_import_a_different_title() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = game(tmp.path());
    g.chosen_app_id = Some(480);
    write(
        &g.install_dir.join("steam_settings/achievements.json"),
        r#"[{"name":"A"},{}]"#,
    );
    let mut session = Session::open(&g, &HostDirs::default(), "english").unwrap();
    let path = g.install_dir.join("SteamData/user_stats.ini");
    write(&g.install_dir.join("SteamData/steam_appid.txt"), "481");
    write(&path, "[ACHIEVEMENTS]\nA={unlocked=true}");
    session.refresh(&[path]);
    assert!(session.found().unlocks.is_empty());
    assert!(session.found().definitions.is_empty());
}

#[cfg(unix)]
#[test]
fn mixed_case_parent_created_in_registration_gap() {
    let tmp = tempfile::tempdir().unwrap();
    let g = game(tmp.path());
    write(&g.install_dir.join("steam_appid.txt"), "480");
    let mut session = Session::open(&g, &HostDirs::default(), "english").unwrap();
    let pending = g.install_dir.join("SteamData/user_stats.ini");
    write(
        &g.install_dir.join("STEAMDATA/User_stats.ini"),
        "[ACHIEVEMENTS]\nWIN={unlocked=true}",
    );
    let file = fs::File::open(&g.install_dir).unwrap();
    file.set_modified(std::time::UNIX_EPOCH).unwrap();
    session.confirm(&[pending]);
    assert!(session.found().unlocks["WIN"].earned);
}

#[test]
fn incremental_session_budget_preserves_the_previous_valid_file() {
    use std::fmt::Write;
    let tmp = tempfile::tempdir().unwrap();
    let mut g = game(tmp.path());
    g.windows = true;
    g.chosen_app_id = Some(480);
    let host = HostDirs {
        appdata: Some(tmp.path().join("save")),
        ..Default::default()
    };
    let path = tmp.path().join("save/.1911/480/achievement");
    let mut first = String::new();
    let mut second = String::new();
    for i in 0..17_000 {
        writeln!(first, "R{i} 1 0").unwrap();
        writeln!(second, "P{i}={{unlocked=true}}").unwrap();
    }
    write(&path, &first);
    let other = g.install_dir.join("user_stats.ini");
    write(&other, "[Achievements]\nKNOWN={unlocked=true}");
    let mut session = Session::open(&g, &host, "english").unwrap();
    assert_eq!(session.found().unlocks.len(), 17_001);
    write(&other, &format!("[Achievements]\n{second}"));
    session.refresh(std::slice::from_ref(&other));
    assert!(session.found().truncated);
    assert!(session.found().unlocks["KNOWN"].earned);
    assert_eq!(session.found().unlocks.len(), 17_001);
}

#[cfg(unix)]
#[test]
fn config_case_only_rename_resolves_without_transient_error() {
    let tmp = tempfile::tempdir().unwrap();
    let g = game(tmp.path());
    let lower = g.install_dir.join("steam_appid.txt");
    let upper = g.install_dir.join("STEAM_APPID.TXT");
    write(&lower, "480");
    let mut session = Session::open(&g, &HostDirs::default(), "english").unwrap();
    fs::rename(&lower, &upper).unwrap();
    let case_sensitive = !lower.exists();
    let retry = session.refresh(&[lower]);
    assert!(retry.is_empty());
    assert!(!session.found().transient_error);
    assert_eq!(session.found().app_id, 480);
    if case_sensitive {
        assert!(session.targets().iter().any(|t| t.path == upper));
    }
}

#[test]
fn deleted_primary_config_falls_back_to_secondary_config() {
    let tmp = tempfile::tempdir().unwrap();
    let g = game(tmp.path());
    let primary = g.install_dir.join("steam_appid.txt");
    let secondary = g.install_dir.join("steam_emu.ini");
    write(&primary, "480");
    write(&secondary, "[Settings]\nAppId=481");
    let mut session = Session::open(&g, &HostDirs::default(), "english").unwrap();
    assert_eq!(session.found().app_id, 480);
    fs::remove_file(&primary).unwrap();
    let retry = session.refresh(&[primary]);
    assert!(retry.is_empty());
    assert!(!session.found().transient_error);
    assert_eq!(session.found().app_id, 481);
}

#[test]
fn first_time_nonempty_partial_save_is_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let g = game(tmp.path());
    write(&g.install_dir.join("steam_appid.txt"), "480");
    let save = g.install_dir.join("user_stats.ini");
    let mut session = Session::open(&g, &HostDirs::default(), "english").unwrap();
    assert!(session.retry_paths().is_empty());
    write(&save, "[ACHIEVEMENTS]\nWIN={");
    let retry = session.refresh(std::slice::from_ref(&save));
    assert_eq!(retry, vec![save.clone()]);
    assert!(!session.found().transient_error);
    assert!(!session.found().emulator_files);
    write(&save, "[ACHIEVEMENTS]\nWIN={unlocked=true}");
    let retry = session.refresh(&retry);
    assert!(retry.is_empty());
    assert!(session.found().unlocks["WIN"].earned);
}
