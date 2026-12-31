use super::*;
use irori_test_server::{Resp, TestServer};
use serde_json::json;

const KEY: &str = "AbCdEf0123456789AbCdEf0123456789";

#[test]
fn login_input_round_trips_and_checks_the_key() {
    let a = parse_login_input(&login_input(" player ", KEY)).unwrap();
    assert_eq!(a.username, "player");
    assert!(!format!("{a:?}").contains(KEY));
    assert!(parse_login_input(&login_input("player", "short")).is_err());
    assert!(parse_login_input(&login_input("", KEY)).is_err());
}

#[tokio::test]
async fn matches_a_rom_by_hash_and_maps_progress() {
    let dir = tempfile::tempdir().unwrap();
    let rom = dir.path().join("game.gb");
    std::fs::write(&rom, b"a game boy game").unwrap();
    let rom_hash = hash::hash_file(hash::Method::Whole, &rom).unwrap();
    let games = rom_hash.clone();
    let server = TestServer::start(move |req| {
        let p = req.path.as_str();
        if !p.contains(KEY) {
            return Resp::status(401);
        }
        if p.starts_with("/API/API_GetUserProfile.php") {
            Resp::json(json!({"User": "Player"}))
        } else if p.starts_with("/API/API_GetGameList.php") && p.contains("i=4") {
            Resp::json(json!([{"ID": 77, "Title": "Game", "Hashes": [games.to_uppercase()]}]))
        } else if p.starts_with("/API/API_GetGameInfoAndUserProgress.php") && p.contains("g=77") {
            Resp::json(
                json!({"ID": 77, "NumDistinctPlayers": 200, "Achievements": {
                    "5": {"ID": 5, "Title": "First", "Description": "d", "Points": 10,
                          "TrueRatio": 24, "BadgeName": "123", "DisplayOrder": 1, "NumAwarded": 150,
                          "type": "progression",
                          "DateEarned": "2024-02-03 04:05:06",
                          "DateEarnedHardcore": "2024-02-03 04:05:06"},
                    "6": {"ID": 6, "Title": "Second", "Points": 25, "BadgeName": "124",
                          "DisplayOrder": 2, "NumAwarded": 10}
                }}),
            )
        } else {
            Resp::status(404)
        }
    });
    let retro = Retro::new(
        &dir.path().join("config"),
        &dir.path().join("cache"),
        Endpoints {
            site: server.base(),
        },
    );
    assert!(
        retro
            .achievements("g", "gb", &rom)
            .await
            .unwrap()
            .is_empty()
    );
    let user = retro.login(&login_input("player", KEY)).await.unwrap();
    assert_eq!(user.display_name, "Player");
    let list = retro.achievements("g", "gb", &rom).await.unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].rarity, 75.0);
    assert_eq!(list[0].points, 10);
    assert_eq!(list[0].true_points, 24);
    assert_eq!(list[0].kind, Some(AchievementKind::Progression));
    assert_eq!(list[0].source, Some(AchievementSource::RetroAchievements));
    assert_eq!(list[0].unlocked_at.as_deref(), Some("2024-02-03T04:05:06Z"));
    assert!(list[0].hardcore_unlocked_at.is_some());
    assert!(!list[1].is_unlocked());
    assert!(list[1].image_locked.ends_with("/Badge/124_lock.png"));
    // A system RetroAchievements doesn't cover has none.
    assert!(
        retro
            .achievements("d", "dos", &rom)
            .await
            .unwrap()
            .is_empty()
    );

    // Drop the previous store before simulating a restart so its SQLite
    // handle is released on Windows before `again.logout()` deletes the DB.
    drop(retro);
    // The sign-in survives a restart and goes on sign-out.
    let again = Retro::new(
        &dir.path().join("config"),
        &dir.path().join("cache"),
        Endpoints::default(),
    );
    again.load().await;
    assert_eq!(again.user().unwrap().display_name, "Player");
    assert!(again.progress.db_path().is_file());
    again.logout().await.unwrap();
    assert!(again.user().is_none());
    assert!(!again.progress.db_path().exists());
    again.load().await;
    assert!(again.user().is_none());
}

#[test]
fn hashes_chd_discs_for_retroachievements() {
    use irori_engines::chd::{SECTOR, TrackKind, builder};
    let dir = tempfile::tempdir().unwrap();
    let mut sectors = vec![[0u8; SECTOR]; 4];
    sectors[0][..16].copy_from_slice(b"SEGA SEGASATURN ");
    sectors[0][16..32].copy_from_slice(b"SATURN TEST DISC");
    let meta = b"TRACK:1 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:4 PAD:0 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0\0";
    let chd_path = dir.path().join("nights.chd");
    std::fs::write(
        &chd_path,
        builder::build_cd_chd(&sectors, TrackKind::Mode1Raw, *b"cdzl", &[(*b"CHT2", meta)]),
    )
    .unwrap();

    let raw_head = dir.path().join("head.bin");
    std::fs::write(&raw_head, &sectors[0][..512]).unwrap();
    let expected_hash = hash::hash_file(hash::Method::Whole, &raw_head).unwrap();
    let got = hash_game_file(hash::Method::SegaCd, &chd_path).unwrap();
    assert_eq!(got, expected_hash);
}

#[tokio::test]
async fn emulator_sign_in_needs_the_right_password() {
    let server = TestServer::start(|_| {
        Resp::json(json!({"Success": false, "Error": "Invalid username/password."}))
    });
    let e = sign_in_emulators_at(
        Endpoints {
            site: server.base(),
        },
        "player",
        "wrong",
        false,
        cheevos::SignInOptions::default(),
    )
    .await
    .unwrap_err();
    assert!(format!("{e:#}").contains("Invalid username/password"));
}

#[tokio::test]
async fn resolves_uninstalled_romm_ra_id_manual_override_and_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(|req| {
        let p = req.path.as_str();
        if p.starts_with("/API/API_GetUserProfile.php") {
            Resp::json(json!({"User": "Player"}))
        } else if p.starts_with("/API/API_GetGameInfoAndUserProgress.php") && p.contains("g=901") {
            Resp::json(json!({
                "ID": 901,
                "NumDistinctPlayers": 100,
                "Achievements": {
                    "1": {
                        "ID": 1,
                        "Title": "Boss Clear",
                        "Description": "Defeat final boss",
                        "Points": 25,
                        "TrueRatio": 64,
                        "BadgeName": "500",
                        "DisplayOrder": 1,
                        "NumAwarded": 10,
                        "type": "win_condition",
                        "DateEarned": "2024-05-01 12:00:00"
                    },
                    "2": {
                        "ID": 2,
                        "Title": "Secret Item",
                        "Points": 10,
                        "TrueRatio": 20,
                        "BadgeName": "501",
                        "DisplayOrder": 2,
                        "NumAwarded": 50,
                        "type": "missable"
                    }
                }
            }))
        } else if p.starts_with("/API/API_GetGameInfoAndUserProgress.php") && p.contains("g=999") {
            Resp::json(json!({
                "ID": 999,
                "NumDistinctPlayers": 10,
                "Achievements": {
                    "7": {
                        "ID": 7,
                        "Title": "Manual Override",
                        "Points": 5,
                        "TrueRatio": 8,
                        "BadgeName": "999",
                        "DisplayOrder": 1,
                        "NumAwarded": 5,
                        "type": "progression"
                    }
                }
            }))
        } else {
            Resp::status(404)
        }
    });
    let retro = Retro::new(
        &dir.path().join("config"),
        &dir.path().join("cache"),
        Endpoints {
            site: server.base(),
        },
    );
    retro.login(&login_input("player", KEY)).await.unwrap();

    let uninstalled_romm = RomEntry {
        app_name: "romm:42".into(),
        system: "snes".into(),
        title: "Chrono Trigger".into(),
        tags: Vec::new(),
        path: PathBuf::new(),
        discs: Vec::new(),
        size: 0,
        stem: "Chrono Trigger".into(),
        root: PathBuf::new(),
        exo: None,
        romm: Some(crate::romm::RommMeta {
            rom_id: 42,
            platform_id: 1,
            platform_slug: "snes".into(),
            platform_name: "SNES".into(),
            primary_file_id: None,
            fs_name: "ct.sfc".into(),
            fs_extension: "sfc".into(),
            remote_size_bytes: 4_000_000,
            multi: false,
            cover_source: None,
            local_cover: None,
            summary: None,
            genres: Vec::new(),
            release_date: None,
            developer: None,
            installed: false,
            installed_files: Vec::new(),
            owned_dir: None,
            ra_id: Some(901),
            md5_hash: None,
        }),
        scummvm: None,
    };

    // Uninstalled RomM game resolves via RommMeta::ra_id and populates kind/true_points/source.
    let list = retro
        .achievements_for(&uninstalled_romm, None)
        .await
        .unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].kind, Some(AchievementKind::WinCondition));
    assert_eq!(list[0].true_points, 64);
    assert_eq!(list[0].source, Some(AchievementSource::RetroAchievements));
    assert_eq!(list[1].kind, Some(AchievementKind::Missable));
    assert_eq!(list[1].true_points, 20);

    // Explicit manual ra_game_id override beats RomM ra_id and works on any entry.
    let overridden = retro
        .achievements_for(&uninstalled_romm, Some(999))
        .await
        .unwrap();
    assert_eq!(overridden.len(), 1);
    assert_eq!(overridden[0].name, "Manual Override");
    assert_eq!(overridden[0].kind, Some(AchievementKind::Progression));
    assert_eq!(overridden[0].true_points, 8);
}

#[tokio::test]
async fn achievement_summaries_uses_batch_completion_progress_without_per_game_calls() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let rom_played = dir.path().join("played.gb");
    let rom_unplayed = dir.path().join("unplayed.gb");
    std::fs::write(&rom_played, b"played gameboy rom").unwrap();
    std::fs::write(&rom_unplayed, b"unplayed gameboy rom").unwrap();
    let hash_played = hash::hash_file(hash::Method::Whole, &rom_played).unwrap();
    let hash_unplayed = hash::hash_file(hash::Method::Whole, &rom_unplayed).unwrap();

    let per_game_calls = Arc::new(AtomicUsize::new(0));
    let completion_calls = Arc::new(AtomicUsize::new(0));
    let per_game_ref = Arc::clone(&per_game_calls);
    let completion_ref = Arc::clone(&completion_calls);

    let server = TestServer::start(move |req| {
        let p = req.path.as_str();
        if p.starts_with("/API/API_GetUserProfile.php") {
            Resp::json(json!({"User": "Player"}))
        } else if p.starts_with("/API/API_GetUserCompletionProgress.php") {
            completion_ref.fetch_add(1, Ordering::SeqCst);
            Resp::json(json!({
                "Count": 2,
                "Total": 2,
                "Results": [
                    {
                        "GameID": 77,
                        "Title": "Played GB",
                        "ConsoleID": 4,
                        "MaxPossible": 20,
                        "NumAwarded": 20,
                        "NumAwardedHardcore": 20,
                        "HighestAwardKind": "mastered"
                    },
                    {
                        "GameID": 901,
                        "Title": "Chrono Trigger",
                        "ConsoleID": 3,
                        "MaxPossible": 50,
                        "NumAwarded": 30,
                        "NumAwardedHardcore": 12,
                        "HighestAwardKind": "beaten-softcore"
                    }
                ]
            }))
        } else if p.starts_with("/API/API_GetGameList.php") && p.contains("i=4") {
            Resp::json(json!([
                {"ID": 77, "Title": "Played GB", "NumAchievements": 20, "Hashes": [hash_played]},
                {"ID": 78, "Title": "Unplayed GB", "NumAchievements": 12, "Hashes": [hash_unplayed]}
            ]))
        } else if p.starts_with("/API/API_GetGameList.php") && p.contains("i=3") {
            Resp::json(json!([
                {"ID": 901, "Title": "Chrono Trigger", "NumAchievements": 50, "Hashes": []}
            ]))
        } else if p.starts_with("/API/API_GetGameInfoAndUserProgress.php") {
            per_game_ref.fetch_add(1, Ordering::SeqCst);
            Resp::status(500)
        } else {
            Resp::status(404)
        }
    });

    let retro = Retro::new(
        &dir.path().join("config"),
        &dir.path().join("cache"),
        Endpoints {
            site: server.base(),
        },
    );
    retro.login(&login_input("player", KEY)).await.unwrap();

    let mk_local = |app_name: &str, system: &str, path: PathBuf| RomEntry {
        app_name: app_name.into(),
        system: system.into(),
        title: app_name.into(),
        tags: Vec::new(),
        path,
        discs: Vec::new(),
        size: 0,
        stem: app_name.into(),
        root: PathBuf::new(),
        exo: None,
        romm: None,
        scummvm: None,
    };
    let played = mk_local("gb:played", "gb", rom_played);
    let unplayed = mk_local("gb:unplayed", "gb", rom_unplayed);
    let ps3 = mk_local("ps3:demo", "ps3", dir.path().join("demo.iso"));
    let xbox360 = mk_local("xbox360:halo3", "xbox360", dir.path().join("halo3.iso"));
    let romm_snes = RomEntry {
        app_name: "romm:42".into(),
        system: "snes".into(),
        title: "Chrono Trigger".into(),
        tags: Vec::new(),
        path: PathBuf::new(),
        discs: Vec::new(),
        size: 0,
        stem: "Chrono Trigger".into(),
        root: PathBuf::new(),
        exo: None,
        romm: Some(crate::romm::RommMeta {
            rom_id: 42,
            platform_id: 1,
            platform_slug: "snes".into(),
            platform_name: "SNES".into(),
            primary_file_id: None,
            fs_name: "ct.sfc".into(),
            fs_extension: "sfc".into(),
            remote_size_bytes: 4_000_000,
            multi: false,
            cover_source: None,
            local_cover: None,
            summary: None,
            genres: Vec::new(),
            release_date: None,
            developer: None,
            installed: false,
            installed_files: Vec::new(),
            owned_dir: None,
            ra_id: Some(901),
            md5_hash: None,
        }),
        scummvm: None,
    };

    let summaries = retro
        .achievement_summaries_for(&[
            (&played, None),
            (&unplayed, None),
            (&romm_snes, None),
            (&ps3, None),
            (&xbox360, None),
        ])
        .await
        .unwrap();

    assert_eq!(per_game_calls.load(Ordering::SeqCst), 0);
    assert_eq!(completion_calls.load(Ordering::SeqCst), 1);

    // Installed PS3 and Xbox 360 games are omitted so local RPCS3/Xenia discovery handles them.
    assert!(!summaries.contains_key("ps3:demo"));
    assert!(!summaries.contains_key("xbox360:halo3"));

    let s_played = summaries.get("gb:played").unwrap();
    assert_eq!(s_played.total, 20);
    assert_eq!(s_played.unlocked, 20);
    assert_eq!(s_played.hardcore, 20);
    assert!(s_played.beaten);
    assert!(s_played.mastered);

    let s_unplayed = summaries.get("gb:unplayed").unwrap();
    assert_eq!(s_unplayed.total, 12);
    assert_eq!(s_unplayed.unlocked, 0);
    assert!(!s_unplayed.beaten);
    assert!(!s_unplayed.mastered);

    let s_romm = summaries.get("romm:42").unwrap();
    assert_eq!(s_romm.total, 50);
    assert_eq!(s_romm.unlocked, 30);
    assert_eq!(s_romm.hardcore, 12);
    assert!(s_romm.beaten);
    assert!(!s_romm.mastered);
}

#[tokio::test]
async fn search_games_ranks_cached_titles_from_game_index() {
    let dir = tempfile::tempdir().unwrap();
    let server = TestServer::start(|req| {
        let p = req.path.as_str();
        if p.starts_with("/API/API_GetUserProfile.php") {
            Resp::json(json!({"User": "Player"}))
        } else if p.starts_with("/API/API_GetGameList.php") && p.contains("i=3") {
            Resp::json(json!([
                {"ID": 146, "Title": "Chrono Trigger", "NumAchievements": 108, "Hashes": ["a"]},
                {"ID": 19517, "Title": "~Hack~ Chrono Trigger: Crimson Echoes", "NumAchievements": 42, "Hashes": ["b"]},
                {"ID": 21104, "Title": "~Hack~ Chrono Trigger: Flames of Eternity", "NumAchievements": 37, "Hashes": ["c"]},
                {"ID": 300, "Title": "Super Metroid", "NumAchievements": 80, "Hashes": ["d"]}
            ]))
        } else {
            Resp::status(404)
        }
    });
    let retro = Retro::new(
        &dir.path().join("config"),
        &dir.path().join("cache"),
        Endpoints {
            site: server.base(),
        },
    );
    retro.login(&login_input("player", KEY)).await.unwrap();

    let hits = retro.search_games("snes", "Chrono Trigger").await;
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[0].id, 146);
    assert_eq!(hits[0].title, "Chrono Trigger");
    assert_eq!(hits[0].achievements, 108);
    assert!(hits.iter().any(|c| c.id == 19517));
    assert!(hits.iter().all(|c| c.id != 300));
}
