use super::*;
use std::collections::HashSet;

use crate::search::Query;
use crate::userdata::UserData;
use irori_core::InstallPlatform;

#[test]
fn art_media_override_replaces_or_clears_candidates() {
    let mut game = GameInfo {
        art_media: vec![
            "https://images.launchbox-app.com/cart1.png".into(),
            "https://images.launchbox-app.com/cart2.png".into(),
        ],
        ..Default::default()
    };
    apply_display_overrides(
        &mut game,
        &irori_core::GameOverrides {
            art_media: Some("https://example.org/custom.png".into()),
            ..Default::default()
        },
    );
    assert_eq!(game.art_media, ["https://example.org/custom.png"]);

    apply_display_overrides(
        &mut game,
        &irori_core::GameOverrides {
            art_media: Some("   ".into()),
            ..Default::default()
        },
    );
    assert!(game.art_media.is_empty());
}

fn game(runner: Runner, app: &str, title: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: title.into(),
            is_installed: installed,
            ..Default::default()
        }
        .finalize(),
    )
}

fn snapshot(games: Vec<Arc<GameInfo>>) -> LibrarySnapshot {
    LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            entries: games,
            ..Default::default()
        },
        HashMap::new(),
    )
}

#[test]
fn an_entry_of_several_copies_shows_each_by_its_store() {
    let games = vec![
        game(Runner::Steam, "620", "Portal 2", false),
        game(Runner::Legendary, "p2", "Portal 2", true),
        game(Runner::Gog, "1", "Celeste", false),
    ];
    let lib = LibrarySnapshot::new(
        1,
        crate::copies::group(games, &UserData::default(), true, &[]),
        HashMap::new(),
    );
    let (steam, epic) = (
        GameId::new(Runner::Steam, "620"),
        GameId::new(Runner::Legendary, "p2"),
    );
    assert_eq!(lib.len(), 2);
    assert_eq!(lib.all_games().count(), 3);
    assert_eq!(lib.count(&Runner::Steam), 1);
    // The installed copy leads; both are found, each by its own id.
    assert_eq!(lib.copies_of(&steam), [epic.clone(), steam.clone()]);
    assert_eq!(lib.entry_of(&steam).unwrap().id(), epic);
    assert_eq!(lib.get(&steam).unwrap().id(), steam);
    assert!(lib.copies_of(&GameId::new(Runner::Gog, "1")).is_empty());
    let none = HashSet::new();
    let shown = |store| -> Vec<String> {
        LibraryFilter {
            store,
            ..Default::default()
        }
        .apply(&lib, &UserData::default(), &none)
        .iter()
        .map(|g| g.id().key())
        .collect()
    };
    assert_eq!(shown(StoreFilter::All), ["legendary:p2", "gog:1"]);
    assert_eq!(shown(StoreFilter::Store(Runner::Steam)), ["steam:620"]);
    assert_eq!(
        shown(StoreFilter::Store(Runner::Legendary)),
        ["legendary:p2"]
    );
}

#[test]
fn sorts_by_times_played_and_rating_unknown_last() {
    use crate::sessions::{Session, SessionStats};
    let mut games = vec![
        game(Runner::Gog, "1", "Game 10", true),
        game(Runner::Gog, "2", "Game 2", true),
        game(Runner::Gog, "3", "Game 1", true),
    ];
    // As the library is built.
    games.sort_by(|a, b| a.sort_title.cmp(&b.sort_title));
    let lib = snapshot(games);
    let session = |game: &str| Session {
        game: game.into(),
        started: "2026-10-23T10:00:00Z".into(),
        seconds: 60,
        ..Default::default()
    };
    let plays =
        SessionStats::from_sessions(&[session("gog:1"), session("gog:1"), session("gog:2")]);
    let mut user = UserData::default();
    user.ratings.insert("gog:3".into(), 5);
    user.ratings.insert("gog:2".into(), 3);
    let none = HashSet::new();
    let order = |sort, descending| -> Vec<String> {
        LibraryFilter {
            sort,
            descending,
            ..Default::default()
        }
        .apply_with(&lib, &user, &none, &plays)
        .iter()
        .map(|g| g.title.clone())
        .collect()
    };
    // Titles in number order.
    assert_eq!(
        order(LibrarySort::Title, false),
        ["Game 1", "Game 2", "Game 10"]
    );
    assert_eq!(
        order(LibrarySort::TimesPlayed, false),
        ["Game 10", "Game 2", "Game 1"]
    );
    assert_eq!(
        order(LibrarySort::TimesPlayed, true),
        ["Game 2", "Game 10", "Game 1"]
    );
    assert_eq!(
        order(LibrarySort::Rating, false),
        ["Game 1", "Game 2", "Game 10"]
    );
    assert_eq!(
        order(LibrarySort::Rating, true),
        ["Game 2", "Game 1", "Game 10"]
    );
}

#[test]
fn filters_and_searches() {
    let lib = snapshot(vec![
        game(Runner::Gog, "1", "The Witcher 3", true),
        game(Runner::Legendary, "a", "Alan Wake", false),
        game(Runner::Legendary, "b", "Hades", true),
    ]);
    let mut user = UserData::default();
    user.hidden.insert("legendary:b".into());
    let none = HashSet::new();

    let f = LibraryFilter::default();
    let titles: Vec<_> = f
        .apply(&lib, &user, &none)
        .iter()
        .map(|g| g.title.clone())
        .collect();
    assert_eq!(titles, vec!["The Witcher 3", "Alan Wake"]);

    let f = LibraryFilter {
        store: StoreFilter::Store(Runner::Legendary),
        show_hidden: true,
        installed_only: true,
        ..Default::default()
    };
    assert_eq!(f.apply(&lib, &user, &none)[0].title, "Hades");

    let f = LibraryFilter {
        query: "wtch".into(),
        ..Default::default()
    };
    assert_eq!(f.apply(&lib, &user, &none)[0].title, "The Witcher 3");

    let f = LibraryFilter {
        hidden_only: true,
        ..Default::default()
    };
    assert_eq!(f.apply(&lib, &user, &none).len(), 1);

    // Behind the PIN, no filter shows hidden games.
    let mut lib = lib;
    lib.hidden_locked = true;
    assert!(f.apply(&lib, &user, &none).is_empty());
    let f = LibraryFilter {
        show_hidden: true,
        ..Default::default()
    };
    assert!(
        f.apply(&lib, &user, &none)
            .iter()
            .all(|g| !user.hidden.contains(&g.id().key()))
    );
}

#[test]
fn mode_terms_narrow_a_search() {
    use irori_core::GameMode;
    let with = |app: &str, title: &str, modes: &[GameMode]| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Steam),
                app_name: app.into(),
                title: title.into(),
                game_modes: modes.to_vec(),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let lib = snapshot(vec![
        with("1", "Portal", &[GameMode::Single]),
        with(
            "2",
            "Portal 2",
            &[GameMode::Single, GameMode::Coop, GameMode::Local],
        ),
        with("3", "Rocket League", &[GameMode::Local, GameMode::Online]),
        with("4", "Unknown", &[]),
    ]);
    let user = UserData::default();
    let none = HashSet::new();
    let found = |query: &str| -> Vec<String> {
        LibraryFilter {
            query: query.into(),
            ..Default::default()
        }
        .apply(&lib, &user, &none)
        .iter()
        .map(|g| g.title.clone())
        .collect()
    };
    assert_eq!(found("mode:coop"), ["Portal 2"]);
    assert_eq!(found("mode:split-screen"), ["Portal 2", "Rocket League"]);
    assert_eq!(found("portal mode:single"), ["Portal", "Portal 2"]);
    assert_eq!(found("mode:local mode:online"), ["Rocket League"]);
    assert_eq!(found("mode:multiplayer").len(), 2);
    assert!(found("mode:mmo").is_empty());
}

#[test]
fn category_terms_narrow_a_search_by_any_copy() {
    let games = vec![
        game(Runner::Steam, "620", "Portal 2", false),
        game(Runner::Legendary, "p2", "Portal 2", true),
        game(Runner::Gog, "1", "Celeste", false),
        game(Runner::Gog, "2", "Portal", false),
    ];
    let mut user = UserData::default();
    // The Steam copy is in the category; the entry shows the Epic one.
    user.categories.insert(
        "Co-op nights".into(),
        ["steam:620".to_string(), "gog:1".to_string()].into(),
    );
    let lib = LibrarySnapshot::new(
        1,
        crate::copies::group(games, &user, true, &[]),
        HashMap::new(),
    );
    let none = HashSet::new();
    let found = |query: &str| -> Vec<String> {
        let mut titles: Vec<String> = LibraryFilter {
            query: query.into(),
            ..Default::default()
        }
        .apply(&lib, &user, &none)
        .iter()
        .map(|g| g.title.clone())
        .collect();
        titles.sort();
        titles
    };
    assert_eq!(found("category:coop-nights"), ["Celeste", "Portal 2"]);
    assert_eq!(found("portal category:co-op"), ["Portal 2"]);
    assert!(found("category:solo").is_empty());
}

#[test]
fn date_and_score_sorts_put_unknowns_last() {
    let with = |app: &str, title: &str, f: &dyn Fn(&mut GameInfo)| {
        let mut g = GameInfo {
            runner: Some(Runner::Gog),
            app_name: app.into(),
            title: title.into(),
            ..Default::default()
        };
        f(&mut g);
        Arc::new(g.finalize())
    };
    let lib = snapshot(vec![
        with("1", "Alpha", &|g| {
            g.release_date = Some("2015-05-19".into());
            g.rating = Some(92);
        }),
        with("2", "Beta", &|g| {
            g.release_date = Some("2020-12-10T00:00:00+0000".into());
            g.rating = Some(75);
            g.date_added = Some("2021-01-01T10:00:00Z".into());
        }),
        with("3", "Gamma", &|_| {}),
    ]);
    let mut user = UserData::default();
    user.first_seen
        .insert("gog:1".into(), "2026-10-23T10:00:00.123Z".into());
    let none = HashSet::new();
    let titles = |sort: LibrarySort, descending: bool| -> Vec<String> {
        LibraryFilter {
            sort,
            descending,
            ..Default::default()
        }
        .apply(&lib, &user, &none)
        .iter()
        .map(|g| g.title.clone())
        .collect()
    };
    assert_eq!(
        titles(LibrarySort::ReleaseDate, false),
        ["Beta", "Alpha", "Gamma"]
    );
    assert_eq!(
        titles(LibrarySort::ReleaseDate, true),
        ["Alpha", "Beta", "Gamma"]
    );
    assert_eq!(
        titles(LibrarySort::Score, false),
        ["Alpha", "Beta", "Gamma"]
    );
    // The store's date first, the first-seen time otherwise.
    assert_eq!(
        titles(LibrarySort::DateAdded, false),
        ["Alpha", "Beta", "Gamma"]
    );
}

#[test]
fn provider_score_sorting_is_strict_with_no_fallback_and_none_at_end() {
    let mut a = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "a".into(),
        title: "Alpha".into(),
        rating: Some(99),
        scores: irori_core::ReviewScores {
            metacritic: Some(80),
            opencritic: None,
            igdb: Some(92),
        },
        ..Default::default()
    }
    .finalize();
    a.is_installed = true;
    let b = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "b".into(),
        title: "Beta".into(),
        rating: Some(60),
        scores: irori_core::ReviewScores {
            metacritic: Some(95),
            opencritic: Some(85),
            igdb: None,
        },
        ..Default::default()
    }
    .finalize();
    let c = GameInfo {
        runner: Some(Runner::Legendary),
        app_name: "c".into(),
        title: "Gamma".into(),
        rating: Some(98),
        scores: irori_core::ReviewScores {
            metacritic: None,
            opencritic: Some(91),
            igdb: Some(75),
        },
        ..Default::default()
    }
    .finalize();
    let lib = snapshot(vec![Arc::new(a), Arc::new(b), Arc::new(c)]);
    let user = UserData::default();
    let none = HashSet::new();
    let order = |score_provider: ScoreProvider, descending: bool| -> Vec<String> {
        LibraryFilter {
            sort: LibrarySort::Score,
            score_provider,
            descending,
            ..Default::default()
        }
        .apply(&lib, &user, &none)
        .iter()
        .map(|g| g.title.clone())
        .collect()
    };

    // Default uses aggregated `rating`: Alpha (99), Gamma (98), Beta (60).
    assert_eq!(
        order(ScoreProvider::Default, false),
        ["Alpha", "Gamma", "Beta"]
    );

    // Metacritic: Beta (95), Alpha (80), Gamma (None -> end, despite rating 98!).
    assert_eq!(
        order(ScoreProvider::Metacritic, false),
        ["Beta", "Alpha", "Gamma"]
    );
    assert_eq!(
        order(ScoreProvider::Metacritic, true),
        ["Alpha", "Beta", "Gamma"]
    );

    // OpenCritic: Gamma (91), Beta (85), Alpha (None -> end, despite rating 99!).
    assert_eq!(
        order(ScoreProvider::OpenCritic, false),
        ["Gamma", "Beta", "Alpha"]
    );
    assert_eq!(
        order(ScoreProvider::OpenCritic, true),
        ["Beta", "Gamma", "Alpha"]
    );

    // IGDB: Alpha (92), Gamma (75), Beta (None -> end, despite MC 95!).
    assert_eq!(
        order(ScoreProvider::Igdb, false),
        ["Alpha", "Gamma", "Beta"]
    );
    assert_eq!(order(ScoreProvider::Igdb, true), ["Gamma", "Alpha", "Beta"]);

    // CamelCase serde roundtrip and unknown fallback.
    let val = serde_json::to_value(ScoreProvider::OpenCritic).unwrap();
    assert_eq!(val, serde_json::json!("openCritic"));
    assert_eq!(
        serde_json::from_value::<ScoreProvider>(val).unwrap(),
        ScoreProvider::OpenCritic
    );
    assert_eq!(
        serde_json::from_str::<ScoreProvider>(r#""futureSource""#).unwrap(),
        ScoreProvider::Default
    );
    let default_json = serde_json::to_value(LibraryFilter::default()).unwrap();
    assert!(default_json.get("score_provider").is_none());
}

#[test]
fn recent_activity_sorts_by_the_newer_of_last_played_and_added() {
    let with = |app: &str, title: &str, added: Option<&str>| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Gog),
                app_name: app.into(),
                title: title.into(),
                date_added: added.map(Into::into),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let lib = snapshot(vec![
        with("1", "Alpha", Some("2020-01-01T00:00:00Z")),
        with("2", "Beta", Some("2026-03-01")),
        with("3", "Delta", Some("2025-06-01T12:00:00Z")),
        with("4", "Epsilon", Some("2025-06-01T12:00:00+00:00")),
        with("5", "Gamma", None),
        with("6", "Zeta", None),
    ]);
    let mut user = UserData::default();
    let mut play = |key: &str, when: &str| {
        user.playtime.insert(
            key.into(),
            irori_core::game::PlaytimeRecord {
                last_played: Some(when.into()),
                ..Default::default()
            },
        );
    };
    play("gog:1", "2026-05-01T08:00:00Z");
    play("gog:3", "2025-06-01T12:00:00Z");
    play("gog:6", "2024-01-01T00:00:00Z");
    // Irori's first sight of a game isn't activity: every sync stamps it on
    // all the games it finds.
    user.first_seen
        .insert("gog:5".into(), "2026-12-01T00:00:00Z".into());
    let none = HashSet::new();
    let titles = |descending: bool| -> Vec<String> {
        LibraryFilter {
            sort: LibrarySort::RecentActivity,
            descending,
            ..Default::default()
        }
        .apply(&lib, &user, &none)
        .iter()
        .map(|g| g.title.clone())
        .collect()
    };
    assert_eq!(
        titles(false),
        ["Alpha", "Beta", "Delta", "Epsilon", "Zeta", "Gamma"]
    );
    assert_eq!(
        titles(true),
        ["Zeta", "Delta", "Epsilon", "Beta", "Alpha", "Gamma"]
    );
}

#[test]
fn recent_activity_is_the_newer_known_time() {
    let at = |s: &str| irori_core::util::parse_rfc3339(s);
    let (old, new) = ("2020-01-01T00:00:00Z", "2026-01-01T00:00:00Z");
    assert_eq!(recent_activity(None, Some(new), Some(old)), at(new));
    assert_eq!(recent_activity(None, Some(old), Some(new)), at(new));
    assert_eq!(recent_activity(None, None, Some(old)), at(old));
    assert_eq!(recent_activity(None, Some(old), None), at(old));
    assert_eq!(recent_activity(None, Some("soon"), Some(old)), at(old));
    assert_eq!(recent_activity(None, None, Some("2026-01-01")), at(new));
    assert_eq!(recent_activity(None, None, None), None);
}

#[test]
fn a_store_activity_time_comes_first() {
    let at = |s: &str| irori_core::util::parse_rfc3339(s);
    let (old, mid, new) = (
        "2020-01-01T00:00:00Z",
        "2023-01-01T00:00:00Z",
        "2026-01-01T00:00:00Z",
    );
    assert_eq!(recent_activity(Some(mid), Some(old), Some(old)), at(mid));
    // A session in Irori after the store's time still counts.
    assert_eq!(recent_activity(Some(mid), Some(new), None), at(new));
    // The store's time already covers when the game was added.
    assert_eq!(recent_activity(Some(mid), None, Some(new)), at(mid));
    assert_eq!(recent_activity(Some("soon"), Some(old), Some(mid)), at(mid));
}

#[test]
fn search_index_clears_and_rebuilds_on_demand() {
    let g = game(Runner::Gog, "1", "Hollow Knight", false);
    let snap = snapshot(vec![Arc::clone(&g)]);
    assert!(!snap.has_cached_search_index());
    let first = snap.search();
    assert!(snap.has_cached_search_index());
    let q = Query::new("hollow").expect("non-empty query");
    assert!(first.score(0, &q, &g).is_some());

    snap.clear_search_index();
    assert!(!snap.has_cached_search_index());

    let rebuilt = snap.search();
    assert!(!Arc::ptr_eq(&first, &rebuilt));
    assert!(rebuilt.score(0, &q, &g).is_some());
}

#[test]
fn enrichment_predicates_and_cow_rebuild_preserve_unchanged_arcs() {
    use std::path::Path;

    use anyhow::{Result, bail};
    use irori_core::{
        ExtraInfo, GameOverrides, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        LaunchPlan, LoginFlow, Outcome, RemoveArgs, Store, UpdateRequest, UserInfo, async_trait,
    };
    use irori_settings_schema::{LaunchRequest, OpContext};

    crate::tests::isolate_paths();

    struct StubStore(Vec<Arc<GameInfo>>);
    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for StubStore {
        fn runner(&self) -> Runner {
            Runner::Gog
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
            self.0.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.0.iter().find(|g| g.app_name == app_name).cloned()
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
            bail!("not supported")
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

    let untouched = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "u1".into(),
            title: "Celeste".into(),
            genres: vec!["Platformer".into()],
            developer: Some("EXOK".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let ruled = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "r1".into(),
            title: "Hades".into(),
            genres: vec!["Rogue-lite".into()],
            developer: Some("Supergiant".into()),
            ..Default::default()
        }
        .finalize(),
    );

    let mut rules = crate::field_rules::FieldRules::default();
    rules.set(
        crate::field_rules::Field::Genre,
        "Rogue-lite",
        Some("Roguelike"),
    );
    assert!(!rules.would_apply(&untouched));
    assert!(rules.would_apply(&ruled));

    let noop_override = GameOverrides {
        title: Some("Celeste".into()),
        developer: Some("EXOK".into()),
        ..Default::default()
    };
    assert!(!noop_override.would_change_display(&untouched));
    assert!(!noop_override.would_change_metadata(&untouched));

    let store_games = vec![Arc::clone(&untouched), Arc::clone(&ruled)];
    let backend =
        crate::Backend::start_for_tests(move |_, _| vec![Arc::new(StubStore(store_games))])
            .expect("backend");
    // The startup snapshot must finish before the test publishes its own revision.
    assert!(
        backend
            .runtime()
            .block_on(backend.wait_until_stores_ready(std::time::Duration::from_secs(5)))
    );
    backend.userdata.set_field_rule(
        crate::field_rules::Field::Genre,
        "Rogue-lite",
        Some("Roguelike"),
    );
    backend.rebuild_library();

    let lib = backend.library();
    let got_untouched = lib
        .get(&GameId::new(Runner::Gog, "u1"))
        .expect("untouched game");
    let got_ruled = lib
        .get(&GameId::new(Runner::Gog, "r1"))
        .expect("ruled game");
    assert!(
        Arc::ptr_eq(&untouched, got_untouched),
        "unchanged game should reuse store Arc<GameInfo> without cloning"
    );
    assert!(
        !Arc::ptr_eq(&ruled, got_ruled),
        "rule-modified game should clone on write"
    );
    assert_eq!(got_ruled.genres, vec!["Roguelike"]);
}

struct MultiStore(Runner, Vec<Arc<GameInfo>>);

#[irori_core::async_trait]
impl irori_core::Store<irori_settings_schema::GameSettings> for MultiStore {
    fn runner(&self) -> Runner {
        self.0.clone()
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<irori_core::UserInfo> {
        Some(irori_core::UserInfo::default())
    }
    fn login_flow(&self) -> irori_core::LoginFlow {
        irori_core::LoginFlow::None
    }
    async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
        anyhow::bail!("not supported")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.1.clone()
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        self.1.iter().find(|g| g.app_name == app).cloned()
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
        Ok(irori_core::ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &irori_core::InstallInfoQuery,
    ) -> anyhow::Result<irori_core::InstallInfo> {
        anyhow::bail!("not supported")
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(
        &self,
        _: &str,
        _: &irori_core::InstallRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("not supported")
    }
    async fn update(
        &self,
        _: &str,
        _: &irori_core::UpdateRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("not supported")
    }
    async fn repair(
        &self,
        _: &str,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> anyhow::Result<()> {
        anyhow::bail!("not supported")
    }
    async fn import(&self, _: &str, _: &std::path::Path, _: InstallPlatform) -> anyhow::Result<()> {
        anyhow::bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &std::path::Path) -> anyhow::Result<()> {
        anyhow::bail!("not supported")
    }
    async fn launch(
        &self,
        _: &str,
        _: &irori_settings_schema::LaunchRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::LaunchPlan> {
        anyhow::bail!("not supported")
    }
}

#[test]
fn rebuild_library_keeps_store_arc_shared_under_enrichment_and_interns_tags() {
    use irori_core::{AgeRating, ControllerSupport, GameMode, RatingSystem, ReviewScores};

    crate::tests::isolate_paths();

    let steam_a = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "620".into(),
            title: "Portal 2".into(),
            description: Some("A long store description that must not be cloned".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let steam_b = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "400".into(),
            title: "Portal".into(),
            description: Some("Another long store description".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let epic = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "Fowl".into(),
            title: "Epic Game".into(),
            ..Default::default()
        }
        .finalize(),
    );

    let steam_games = vec![Arc::clone(&steam_a), Arc::clone(&steam_b)];
    let epic_games = vec![Arc::clone(&epic)];
    let backend = crate::Backend::start_for_tests(move |_, _| {
        vec![
            Arc::new(MultiStore(Runner::Steam, steam_games)),
            Arc::new(MultiStore(Runner::Legendary, epic_games)),
        ]
    })
    .expect("backend");

    // Seed all three enrichment services: steam_tags, facts, and store_facts.
    backend
        .metadata
        .steam_tags
        .seed(620, &[1, 2], "english", &[(1, "Puzzle"), (2, "Co-op")]);
    backend
        .metadata
        .steam_tags
        .seed(400, &[1], "english", &[(1, "Puzzle"), (2, "Co-op")]);
    backend
        .metadata
        .facts
        .seed("legendary:Fowl", Some("2021-06-15"), Some(84));
    backend.metadata.store_facts.seed(
        "steam:620",
        crate::store_facts::Learned {
            age_ratings: vec![AgeRating::new(RatingSystem::Pegi, "12", Vec::new(), None).unwrap()],
            game_modes: vec![GameMode::Single, GameMode::Coop],
            score: Some(95),
            scores: ReviewScores {
                metacritic: Some(95),
                opencritic: Some(93),
                igdb: Some(91),
            },
            controller: Some(ControllerSupport::Full),
            ..Default::default()
        },
    );
    backend.rebuild_library();

    let lib = backend.library();
    let got_a = lib.get(&steam_a.id()).expect("steam_a in snapshot");
    let got_b = lib.get(&steam_b.id()).expect("steam_b in snapshot");
    let got_epic = lib.get(&epic.id()).expect("epic in snapshot");

    // Zero GameInfo cloning: snapshot reuses the exact store Arc<GameInfo> pointers.
    assert!(Arc::ptr_eq(&steam_a, got_a));
    assert!(Arc::ptr_eq(&steam_b, got_b));
    assert!(Arc::ptr_eq(&epic, got_epic));

    // Enriched overlays are visible via LibrarySnapshot accessors.
    let tags_a = lib.store_tags(got_a);
    let tags_b = lib.store_tags(got_b);
    assert_eq!(
        tags_a.iter().map(Arc::as_ref).collect::<Vec<_>>(),
        ["Puzzle", "Co-op"]
    );
    assert_eq!(
        tags_b.iter().map(Arc::as_ref).collect::<Vec<_>>(),
        ["Puzzle"]
    );
    // Interned tag strings share a single Arc<str> allocation across games.
    assert!(Arc::ptr_eq(&tags_a[0], &tags_b[0]));

    assert_eq!(lib.release_date(got_epic), Some("2021-06-15"));
    assert_eq!(lib.rating(got_epic), Some(84));
    // External metadata lookups read enriched release dates on unmaterialized snapshot games.
    assert_eq!(
        backend.metadata.igdb_lookup(got_epic).release_year,
        Some(2021)
    );
    assert_eq!(
        backend.metadata.vndb_lookup(got_epic).release_year,
        Some(2021)
    );
    assert_eq!(backend.metadata.wiki_ids(got_epic).release_year, Some(2021));
    assert_eq!(crate::steam_link::release_year(&lib, got_epic), Some(2021));
    assert_eq!(lib.rating(got_a), Some(95));
    assert_eq!(lib.scores(got_a).metacritic, Some(95));
    assert_eq!(lib.game_modes(got_a), &[GameMode::Single, GameMode::Coop]);
    assert_eq!(lib.controller_support(got_a), Some(ControllerSupport::Full));
    assert_eq!(lib.age_ratings(got_a).len(), 1);

    // Filter + sort read overlays cleanly.
    let user = UserData::default();
    let none = HashSet::new();
    let tagged = LibraryFilter {
        query: "tag:co-op mode:coop".into(),
        ..Default::default()
    }
    .apply(&lib, &user, &none);
    assert_eq!(tagged.len(), 1);
    assert_eq!(tagged[0].id(), steam_a.id());

    let by_mc = LibraryFilter {
        sort: LibrarySort::Score,
        score_provider: ScoreProvider::Metacritic,
        ..Default::default()
    }
    .apply(&lib, &user, &none);
    assert_eq!(by_mc[0].id(), steam_a.id());

    // Smart category evaluation sees enriched tags, modes, age ratings, scores, and dates.
    let mut smart_user = UserData::default();
    let mut smart_cat = crate::smart_categories::SmartCategory::default();
    smart_cat.name = "Co-op Puzzle".into();
    smart_cat.matching = crate::smart_categories::Match::All;
    smart_cat.rules = vec![
        crate::smart_categories::Condition::new(crate::smart_categories::Rule::Tags {
            tags: vec!["Puzzle".into()],
        }),
        crate::smart_categories::Condition::new(crate::smart_categories::Rule::Mode {
            modes: [GameMode::Coop].into(),
        }),
        crate::smart_categories::Condition::new(crate::smart_categories::Rule::Controller {
            full: true,
        }),
        crate::smart_categories::Condition::new(crate::smart_categories::Rule::Score {
            min_score: Some(90),
            max_score: None,
        }),
    ];
    smart_user
        .smart_categories
        .insert("coop-puzzle".into(), smart_cat);
    let idx = crate::smart_categories::CategoryIndex::build(
        crate::smart_categories::IndexKey::default(),
        &lib,
        &smart_user,
        &crate::smart_categories::Inputs::default(),
        &chrono::Utc,
    );
    assert!(idx.contains("coop-puzzle", &steam_a.id()));
    assert!(!idx.contains("coop-puzzle", &steam_b.id()));

    // Related games read enriched tags without cloning the whole library.
    let rel = crate::related::related_games(got_a, &[], &lib, &user, 5);
    assert_eq!(rel.len(), 1);
    assert_eq!(rel[0].game.id(), steam_b.id());

    // Single-game materialization (`Backend::game` / `LibrarySnapshot::enriched`) populates fields.
    let page_game = backend.game(&steam_a.id()).expect("materialized game");
    assert_eq!(
        page_game
            .store_tags
            .iter()
            .map(Arc::as_ref)
            .collect::<Vec<_>>(),
        ["Puzzle", "Co-op"]
    );
    assert_eq!(page_game.rating, Some(95));
    assert_eq!(page_game.scores.metacritic, Some(95));
    assert_eq!(page_game.game_modes, vec![GameMode::Single, GameMode::Coop]);
    assert_eq!(page_game.controller_support, Some(ControllerSupport::Full));
    assert_eq!(page_game.age_ratings.len(), 1);
}

#[test]
fn default_rating_falls_back_to_provider_scores_and_grouped_copies() {
    use irori_core::ReviewScores;
    crate::tests::isolate_paths();

    let steam_copy = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "999001".into(),
            title: "Shared Action Game".into(),
            ..Default::default()
        }
        .finalize(),
    );
    let epic_copy = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "epic-shared".into(),
            title: "Shared Action Game".into(),
            ..Default::default()
        }
        .finalize(),
    );
    let oc_only = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "999002".into(),
            title: "OpenCritic Only".into(),
            scores: ReviewScores {
                opencritic: Some(86),
                ..Default::default()
            },
            ..Default::default()
        }
        .finalize(),
    );

    let backend = crate::Backend::start_for_tests({
        let steam_copy = Arc::clone(&steam_copy);
        let epic_copy = Arc::clone(&epic_copy);
        let oc_only = Arc::clone(&oc_only);
        move |_, _| {
            vec![
                Arc::new(MultiStore(
                    Runner::Steam,
                    vec![Arc::clone(&steam_copy), Arc::clone(&oc_only)],
                )),
                Arc::new(MultiStore(Runner::Legendary, vec![Arc::clone(&epic_copy)])),
            ]
        }
    })
    .unwrap();
    backend.settings.update_app(|s| s.ui.group_copies = true);
    backend
        .metadata
        .facts
        .seed("legendary:epic-shared", Some("2023-04-21"), Some(78));
    backend.rebuild_library();

    let lib = backend.library();
    let grouped = lib
        .games
        .iter()
        .find(|g| g.title == "Shared Action Game")
        .expect("grouped entry");
    assert_eq!(lib.copies_of(&grouped.id()).len(), 2);
    assert_eq!(
        lib.rating(grouped),
        Some(78),
        "primary copy should inherit rating from secondary copy"
    );

    let oc_game = lib.get(&oc_only.id()).expect("oc game");
    assert_eq!(
        lib.rating(oc_game),
        Some(86),
        "default rating should fall back to cached provider scores"
    );
    assert_eq!(ScoreProvider::Default.score_in(&lib, oc_game), Some(86));
    assert_eq!(ScoreProvider::OpenCritic.score_in(&lib, oc_game), Some(86));
    assert_eq!(ScoreProvider::Metacritic.score_in(&lib, oc_game), None);
}
