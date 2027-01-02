use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use irori_core::{
    AgeRating, ControllerSupport, ExtraInfo, GameInfo, GameMode, GameOverrides, InstallInfo,
    InstallInfoQuery, InstallPlatform, InstallRequest, InstalledInfo, LaunchPlan, LoginFlow,
    Outcome, PlaytimeRecord, RatingSystem, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::Backend;
use irori_services::field_rules::Field;
use irori_services::play_status::{PlayStatus, PlayStatusRecord};
use irori_services::store_facts::Learned;
use irori_settings_schema::{LaunchRequest, OpContext};

use super::*;
use crate::BackupsServiceExt as _;

/// Minimal RFC 4180 CSV parser for tests (handles quoted fields, doubled quotes,
/// and embedded LF/CRLF inside quoted cells).
fn parse_rfc4180(input: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut chars = input.chars().peekable();
    let mut in_quotes = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(ch);
            }
            continue;
        }
        match ch {
            '"' => in_quotes = true,
            ',' => {
                row.push(std::mem::take(&mut cell));
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            other => cell.push(other),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

#[test]
fn csv_header_preserves_legacy_prefix_and_appends_new_columns() {
    let csv = to_csv(&[]);
    assert!(csv.ends_with("\r\n"));
    let rows = parse_rfc4180(&csv);
    assert_eq!(rows.len(), 1);
    let expected_legacy = [
        "title",
        "store",
        "app_name",
        "installed",
        "platform",
        "install_path",
        "size_bytes",
        "playtime_minutes",
        "last_played",
        "favourite",
        "hidden",
        "categories",
        "release_date",
        "score",
        "date_added",
    ];
    let expected_appended = [
        "developer",
        "publisher",
        "genres",
        "tags",
        "store_tags",
        "themes",
        "series",
        "game_modes",
        "controller_support",
        "age_ratings",
        "play_status",
        "user_rating",
        "system",
        "steam_app_id",
        "hltb_main_minutes",
        "store_url",
    ];
    let header: Vec<&str> = rows[0].iter().map(String::as_str).collect();
    assert_eq!(header.len(), 31);
    assert_eq!(&header[..15], &expected_legacy);
    assert_eq!(&header[15..], &expected_appended);
}

#[test]
fn csv_escapes_commas_quotes_and_newlines_across_new_fields() {
    let game = ExportedGame {
        title: "Portal 2".into(),
        store: "Steam".into(),
        app_name: "620".into(),
        installed: true,
        platform: "Linux".into(),
        install_path: "/games/portal2".into(),
        size_bytes: 12_345,
        playtime_minutes: 420,
        last_played: "2026-10-01T12:00:00Z".into(),
        favourite: true,
        hidden: false,
        categories: vec!["Co-op, Favorites".into(), "Puzzle".into()],
        release_date: "2011-04-18".into(),
        score: Some(95),
        date_added: "2020-01-01T00:00:00Z".into(),
        developer: "Valve, \"Inc.\"".into(),
        publisher: "Line 1\nLine 2".into(),
        genres: vec!["Action, Indie".into(), "RPG".into()],
        tags: vec!["USA".into(), "Rev \"A\"".into()],
        store_tags: vec!["Souls-like".into(), "Co-op, Local".into()],
        themes: vec!["Sci-fi".into(), "Horror".into()],
        series: "Half-Life, Portal".into(),
        game_modes: vec!["single".into(), "coop".into()],
        controller_support: "full".into(),
        age_ratings: vec!["PEGI 18".into(), "ESRB M".into()],
        play_status: "beaten".into(),
        user_rating: Some(5),
        system: String::new(),
        steam_app_id: Some(620),
        hltb_main_minutes: Some(510),
        store_url: "https://store.steampowered.com/app/620".into(),
    };
    let csv = to_csv(&[game]);
    let rows = parse_rfc4180(&csv);
    assert_eq!(rows.len(), 2);
    let r = &rows[1];
    assert_eq!(r.len(), 31);
    assert_eq!(r[0], "Portal 2");
    assert_eq!(r[11], "Co-op, Favorites; Puzzle");
    assert_eq!(r[13], "95");
    assert_eq!(r[15], "Valve, \"Inc.\"");
    assert_eq!(r[16], "Line 1\nLine 2");
    assert_eq!(r[17], "Action, Indie; RPG");
    assert_eq!(r[18], "USA; Rev \"A\"");
    assert_eq!(r[19], "Souls-like; Co-op, Local");
    assert_eq!(r[20], "Sci-fi; Horror");
    assert_eq!(r[21], "Half-Life, Portal");
    assert_eq!(r[22], "single; coop");
    assert_eq!(r[23], "full");
    assert_eq!(r[24], "PEGI 18; ESRB M");
    assert_eq!(r[25], "beaten");
    assert_eq!(r[26], "5");
    assert_eq!(r[27], "");
    assert_eq!(r[28], "620");
    assert_eq!(r[29], "510");
    assert_eq!(r[30], "https://store.steampowered.com/app/620");
}

#[test]
fn json_export_preserves_legacy_keys_and_appends_metadata() {
    let game = ExportedGame {
        title: "Hades".into(),
        store: "Epic Games".into(),
        app_name: "hades".into(),
        installed: false,
        size_bytes: 0,
        playtime_minutes: 90,
        favourite: true,
        categories: vec!["Roguelikes".into()],
        release_date: "2020-09-17".into(),
        score: Some(93),
        date_added: "2021-01-02T00:00:00Z".into(),
        developer: "Supergiant Games".into(),
        publisher: "Supergiant Games".into(),
        genres: vec!["Action".into(), "Roguelike".into()],
        tags: vec!["Deck".into()],
        store_tags: vec!["Action Roguelike".into(), "Great Soundtrack".into()],
        themes: vec!["Mythology".into()],
        series: "Hades".into(),
        game_modes: vec!["single".into()],
        controller_support: "full".into(),
        age_ratings: vec!["ESRB T".into()],
        play_status: "playing".into(),
        user_rating: Some(5),
        system: String::new(),
        steam_app_id: Some(1145360),
        hltb_main_minutes: Some(1380),
        store_url: "https://store.epicgames.com/p/hades".into(),
        ..Default::default()
    };
    let val = serde_json::to_value([&game]).unwrap();
    let obj = val[0].as_object().unwrap();
    assert_eq!(obj.len(), 31);
    assert_eq!(obj["title"], "Hades");
    assert_eq!(obj["store"], "Epic Games");
    assert_eq!(obj["app_name"], "hades");
    assert_eq!(obj["installed"], false);
    assert_eq!(obj["platform"], "");
    assert_eq!(obj["install_path"], "");
    assert_eq!(obj["size_bytes"], 0);
    assert_eq!(obj["playtime_minutes"], 90);
    assert_eq!(obj["last_played"], "");
    assert_eq!(obj["favourite"], true);
    assert_eq!(obj["hidden"], false);
    assert_eq!(obj["categories"], serde_json::json!(["Roguelikes"]));
    assert_eq!(obj["release_date"], "2020-09-17");
    assert_eq!(obj["score"], 93);
    assert_eq!(obj["date_added"], "2021-01-02T00:00:00Z");
    assert_eq!(obj["developer"], "Supergiant Games");
    assert_eq!(obj["publisher"], "Supergiant Games");
    assert_eq!(obj["genres"], serde_json::json!(["Action", "Roguelike"]));
    assert_eq!(obj["tags"], serde_json::json!(["Deck"]));
    assert_eq!(
        obj["store_tags"],
        serde_json::json!(["Action Roguelike", "Great Soundtrack"])
    );
    assert_eq!(obj["themes"], serde_json::json!(["Mythology"]));
    assert_eq!(obj["series"], "Hades");
    assert_eq!(obj["game_modes"], serde_json::json!(["single"]));
    assert_eq!(obj["controller_support"], "full");
    assert_eq!(obj["age_ratings"], serde_json::json!(["ESRB T"]));
    assert_eq!(obj["play_status"], "playing");
    assert_eq!(obj["user_rating"], 5);
    assert_eq!(obj["system"], "");
    assert_eq!(obj["steam_app_id"], 1145360);
    assert_eq!(obj["hltb_main_minutes"], 1380);
    assert_eq!(obj["store_url"], "https://store.epicgames.com/p/hades");
}

#[test]
fn missing_metadata_exports_clean_defaults_without_panics() {
    let empty = ExportedGame::default();
    let csv = to_csv(std::slice::from_ref(&empty));
    let rows = parse_rfc4180(&csv);
    assert_eq!(rows.len(), 2);
    let r = &rows[1];
    assert_eq!(r.len(), 31);
    assert_eq!(r[3], "false");
    assert_eq!(r[6], "0");
    assert_eq!(r[7], "0");
    assert_eq!(r[13], "");
    assert_eq!(r[15], "");
    assert_eq!(r[26], "");
    assert_eq!(r[28], "");
    assert_eq!(r[29], "");
    for col in [13, 26, 28, 29] {
        assert_ne!(r[col], "None");
        assert_ne!(r[col], "null");
        assert_ne!(r[col], "0");
    }

    let val = serde_json::to_value(&empty).unwrap();
    assert_eq!(val["developer"], "");
    assert_eq!(val["genres"], serde_json::json!([]));
    assert_eq!(val["store_tags"], serde_json::json!([]));
    assert!(val["score"].is_null());
    assert!(val["user_rating"].is_null());
    assert!(val["steam_app_id"].is_null());
    assert!(val["hltb_main_minutes"].is_null());
}

#[test]
fn play_status_and_controller_ids_use_snake_case() {
    assert_eq!(play_status_id(PlayStatus::NotPlayed), "not_played");
    assert_eq!(play_status_id(PlayStatus::PlanToPlay), "plan_to_play");
    assert_eq!(play_status_id(PlayStatus::Playing), "playing");
    assert_eq!(play_status_id(PlayStatus::OnHold), "on_hold");
    assert_eq!(play_status_id(PlayStatus::Beaten), "beaten");
    assert_eq!(play_status_id(PlayStatus::Abandoned), "abandoned");
    assert_eq!(controller_support_id(ControllerSupport::Full), "full");
    assert_eq!(controller_support_id(ControllerSupport::Partial), "partial");
}

struct MockStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for MockStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo::default())
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("not supported")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

#[test]
fn exported_games_collects_cached_enrichment_offline() {
    crate::tests::isolate_paths();
    let steam_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "126401".into(),
            title: "Export Test Portal".into(),
            developer: Some("Valve".into()),
            publisher: Some("Valve".into()),
            genres: vec!["Role-playing (RPG)".into(), "Puzzle".into()],
            store_url: Some("https://store.steampowered.com/app/126401".into()),
            is_installed: true,
            install: Some(InstalledInfo {
                install_path: "/games/portal2".into(),
                install_size_bytes: 9_000,
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            release_date: Some("2011-04-18".into()),
            rating: Some(95),
            ..Default::default()
        }
        .finalize(),
    );
    let rom_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Emulation),
            app_name: "1264-snes-chrono".into(),
            title: "Export Test Chrono".into(),
            system: Some("snes".into()),
            tags: vec!["USA".into(), "Rev 1".into()],
            ..Default::default()
        }
        .finalize(),
    );
    let gog_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "1264-gog-linked".into(),
            title: "Export Test Cross Store".into(),
            developer: Some("Indie Studio".into()),
            store_url: Some("https://www.gog.com/game/cross_store".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let stores: Vec<irori_settings_schema::DynStore> = vec![
        Arc::new(MockStore {
            runner: Runner::Steam,
            games: vec![Arc::clone(&steam_game)],
        }),
        Arc::new(MockStore {
            runner: Runner::Emulation,
            games: vec![Arc::clone(&rom_game)],
        }),
        Arc::new(MockStore {
            runner: Runner::Gog,
            games: vec![Arc::clone(&gog_game)],
        }),
    ];
    let b = Backend::start_headless(move |_, _| stores).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while b.library().len() < 3 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(b.library().len(), 3);

    // Seed Steam tags for app 126401 (used by both the Steam game and Steam-linked GOG game).
    b.metadata
        .steam_tags
        .seed(126401, &[1, 2], "english", &[(1, "Puzzle"), (2, "Co-op")]);
    // Link GOG game to Steam app 126401 offline.
    b.metadata
        .steam_links
        .note_wiki("gog:1264-gog-linked", Some(126401));
    // Seed cached store_facts for the Steam game (series, themes, modes, controller, age rating, HLTB).
    b.metadata.store_facts.seed(
        "steam:126401",
        Learned {
            series: Some("Portal".into()),
            themes: vec!["Sci-fi".into(), "Comedy".into()],
            game_modes: vec![GameMode::Single, GameMode::Coop],
            controller: Some(ControllerSupport::Full),
            age_ratings: vec![AgeRating::new(RatingSystem::Pegi, "12", [], Some(12)).unwrap()],
            hltb_minutes: Some([510, 660, 1200]),
            ..Default::default()
        },
    );
    // Seed user data: categories, play status, rating, playtime, field rule rename, and custom override.
    b.userdata.update(None, |d| {
        d.categories
            .entry("ExportFavorites".into())
            .or_default()
            .insert("steam:126401".into());
        d.play_status.insert(
            "steam:126401".into(),
            PlayStatusRecord {
                status: PlayStatus::PlanToPlay,
                since: "2026-10-01T00:00:00Z".into(),
            },
        );
        d.ratings.insert("steam:126401".into(), 5);
        d.playtime.insert(
            "steam:126401".into(),
            PlaytimeRecord {
                total_minutes: 125,
                last_played: Some("2026-10-02T00:00:00Z".into()),
                ..Default::default()
            },
        );
        d.field_rules
            .set(Field::Genre, "Role-playing (RPG)", Some("RPG"));
        d.overrides.insert(
            "emulation:1264-snes-chrono".into(),
            GameOverrides {
                developer: Some("Square".into()),
                ..Default::default()
            },
        );
    });
    b.rebuild_library();

    let exported = b.exported_games();
    assert_eq!(exported.len(), 3);

    let portal = exported.iter().find(|g| g.app_name == "126401").unwrap();
    assert_eq!(portal.developer, "Valve");
    assert_eq!(portal.publisher, "Valve");
    assert_eq!(portal.genres, vec!["RPG", "Puzzle"]);
    assert_eq!(portal.store_tags, vec!["Puzzle", "Co-op"]);
    assert_eq!(portal.themes, vec!["Sci-fi", "Comedy"]);
    assert_eq!(portal.series, "Portal");
    assert_eq!(portal.game_modes, vec!["single", "coop"]);
    assert_eq!(portal.controller_support, "full");
    assert_eq!(portal.age_ratings, vec!["PEGI 12"]);
    assert_eq!(portal.play_status, "plan_to_play");
    assert_eq!(portal.user_rating, Some(5));
    assert_eq!(portal.system, "");
    assert_eq!(portal.steam_app_id, Some(126401));
    assert_eq!(portal.hltb_main_minutes, Some(510));
    assert_eq!(
        portal.store_url,
        "https://store.steampowered.com/app/126401"
    );

    let rom = exported
        .iter()
        .find(|g| g.app_name == "1264-snes-chrono")
        .unwrap();
    assert_eq!(rom.developer, "Square");
    assert_eq!(rom.system, "snes");
    assert_eq!(rom.tags, vec!["USA", "Rev 1"]);
    assert!(rom.store_tags.is_empty());
    assert!(rom.themes.is_empty());
    assert_eq!(rom.series, "");
    assert_eq!(rom.steam_app_id, None);
    assert_eq!(rom.hltb_main_minutes, None);
    assert_eq!(rom.user_rating, None);

    let gog = exported
        .iter()
        .find(|g| g.app_name == "1264-gog-linked")
        .unwrap();
    assert_eq!(gog.developer, "Indie Studio");
    assert_eq!(gog.steam_app_id, Some(126401));
    assert_eq!(gog.store_tags, vec!["Puzzle", "Co-op"]);
    assert_eq!(gog.store_url, "https://www.gog.com/game/cross_store");

    // Verify writing both CSV and JSON files to disk via `export_games`.
    let tmp = tempfile::tempdir().unwrap();
    let csv_path = tmp.path().join("library.csv");
    let json_path = tmp.path().join("library.json");
    assert_eq!(b.export_games(&csv_path, ExportFormat::Csv).unwrap(), 3);
    assert_eq!(b.export_games(&json_path, ExportFormat::Json).unwrap(), 3);

    let csv_rows = parse_rfc4180(&std::fs::read_to_string(&csv_path).unwrap());
    assert_eq!(csv_rows.len(), 4);
    assert!(csv_rows.iter().all(|r| r.len() == 31));

    let json_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
    assert_eq!(json_val.as_array().unwrap().len(), 3);
}
