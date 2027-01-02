use super::*;
use irori_core::{ExtraInfo, RatingSystem, Runner};
use irori_test_server::{Resp, TestServer};

fn service() -> StoreFactsService {
    crate::tests::isolate_paths();
    StoreFactsService {
        known: RwLock::new(HashMap::new()),
        hltb: RwLock::new(HltbTimes::default()),
        queue: Default::default(),
        harvested: RwLock::new(HashSet::new()),
    }
}

#[test]
fn main_story_times_are_kept_apart_and_counted_by_revision() {
    let service = service();
    let key = "gog:7".to_string();
    assert!(!service.learn_hltb(key.clone(), None, None, false));
    assert!(!service.learn_hltb(key.clone(), Some(0), Some([0, 0, 0]), false));
    assert!(service.learn_hltb(key.clone(), Some(12), Some([720, 1500, 2700]), false));
    let times = service.hltb_times();
    assert_eq!(times.revision, 1);
    assert_eq!(times.hours.get(&key), Some(&12));
    assert_eq!(times.minutes.get(&key), Some(&[720, 1500, 2700]));
    assert!(!service.learn_hltb(key.clone(), None, None, false));
    assert!(!service.learn_hltb(key.clone(), Some(12), Some([720, 1500, 2700]), false));
    assert_eq!(service.hltb_times().revision, 1);
    assert!(service.learn_wiki(
        key.clone(),
        &[GameMode::Single],
        None,
        ReviewScores::default()
    ));
    assert_eq!(service.hltb_times().revision, 1);
    assert!(service.learn_hltb(key.clone(), None, None, true));
    let times = service.hltb_times();
    assert_eq!(times.revision, 2);
    assert!(times.hours.is_empty());
    assert!(times.minutes.is_empty());
}

#[test]
fn legacy_hltb_main_hours_json_loads_back_with_minutes_fallback() {
    crate::tests::isolate_paths();
    let legacy = serde_json::json!({
        "steam:42": { "hltb_main_hours": 15 },
        "gog:99": { "hltb_main_hours": 26, "hltb_minutes": [1530, 3600, 6240] }
    });
    json_store::write(&file(), &legacy).unwrap();

    let loaded = StoreFactsService::load();
    let times = loaded.hltb_times();
    assert_eq!(times.hours.get("steam:42"), Some(&15));
    assert_eq!(times.minutes.get("steam:42"), Some(&[900, 0, 0]));
    assert_eq!(times.hours.get("gog:99"), Some(&26));
    assert_eq!(times.minutes.get("gog:99"), Some(&[1530, 3600, 6240]));
}

fn page(ratings: &[AgeRating], modes: &[GameMode]) -> ExtraInfo {
    ExtraInfo {
        age_ratings: ratings.to_vec(),
        game_modes: modes.to_vec(),
        ..Default::default()
    }
}

#[test]
fn controller_support_comes_from_the_store_then_the_wiki() {
    let service = service();
    let key = "gog:7".to_string();
    let game = || GameInfo {
        runner: Some(Runner::Gog),
        app_name: "7".into(),
        ..Default::default()
    };
    assert!(service.learn_wiki(
        key.clone(),
        &[],
        Some(ControllerSupport::Partial),
        ReviewScores::default()
    ));
    let mut g = game();
    service.complete(&mut g);
    assert_eq!(g.controller_support, Some(ControllerSupport::Partial));
    let page = ExtraInfo {
        controller_support: Some(ControllerSupport::Full),
        ..Default::default()
    };
    assert!(service.learn_store_page(key.clone(), &page));
    let mut g = game();
    service.complete(&mut g);
    assert_eq!(g.controller_support, Some(ControllerSupport::Full));
    assert!(!service.learn_store_page(key.clone(), &ExtraInfo::default()));
}

#[test]
fn a_critics_score_fills_games_without_one() {
    let service = service();
    let key = "sideload:x".to_string();
    let scored = ExtraInfo {
        score: irori_core::CriticScore::new("Metacritic", 87.0),
        ..Default::default()
    };
    assert!(service.learn_store_page(key.clone(), &scored));
    assert!(!service.learn_store_page(key.clone(), &page(&[], &[])));
    let game = || GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "x".into(),
        ..Default::default()
    };
    let mut g = game();
    service.complete(&mut g);
    assert_eq!(g.rating, Some(87));
    let mut g = GameInfo {
        rating: Some(70),
        ..game()
    };
    service.complete(&mut g);
    assert_eq!(g.rating, Some(70));
}

#[test]
fn learned_ratings_fill_in_boards_the_store_data_lacks() {
    let service = service();
    let pegi = AgeRating::new(RatingSystem::Pegi, "16", Vec::new(), None).unwrap();
    let esrb = AgeRating::new(RatingSystem::Esrb, "t", Vec::new(), None).unwrap();
    let key = "steam:220".to_string();
    assert!(!service.learn_store_page(key.clone(), &page(&[], &[])));
    service.known.write().insert(
        key.clone(),
        Learned {
            age_ratings: vec![pegi.clone(), esrb.clone()],
            ..Default::default()
        },
    );
    assert!(!service.learn_store_page(key.clone(), &page(&[pegi.clone(), esrb.clone()], &[])));

    let mut game = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "220".into(),
        age_ratings: vec![AgeRating::new(RatingSystem::Pegi, "18", Vec::new(), None).unwrap()],
        ..Default::default()
    };
    service.complete(&mut game);
    let titles: Vec<String> = game.age_ratings.iter().map(AgeRating::title).collect();
    assert_eq!(titles, ["PEGI 18", "ESRB T"]);

    let mut other = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "1".into(),
        ..Default::default()
    };
    service.complete(&mut other);
    assert!(other.age_ratings.is_empty());
}

#[test]
fn store_page_modes_come_before_the_wiki_s() {
    let service = service();
    let key = "gog:1".to_string();
    let game = || GameInfo {
        runner: Some(Runner::Gog),
        app_name: "1".into(),
        ..Default::default()
    };
    assert!(service.learn_wiki(
        key.clone(),
        &[GameMode::Online, GameMode::Single],
        None,
        ReviewScores::default()
    ));
    assert!(!service.learn_wiki(
        key.clone(),
        &[GameMode::Single, GameMode::Online],
        None,
        ReviewScores::default()
    ));
    let mut g = game();
    service.complete(&mut g);
    assert_eq!(g.game_modes, [GameMode::Single, GameMode::Online]);

    assert!(service.learn_store_page(key.clone(), &page(&[], &[GameMode::Coop])));
    assert!(!service.learn_store_page(key.clone(), &page(&[], &[])));
    let mut g = game();
    service.complete(&mut g);
    assert_eq!(g.game_modes, [GameMode::Coop]);

    let mut g = GameInfo {
        game_modes: vec![GameMode::Mmo],
        ..game()
    };
    service.complete(&mut g);
    assert_eq!(g.game_modes, [GameMode::Mmo]);

    let json = serde_json::to_string(&*service.known.read()).unwrap();
    let back: HashMap<String, Learned> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, *service.known.read());
}

#[tokio::test]
async fn hltb_nds_and_unlinked_cache() {
    crate::tests::isolate_paths();
    let backend = crate::MetadataService::start_for_tests(|_, _| Vec::new()).unwrap();
    for runner in [Runner::Emulation, Runner::Sideload] {
        let game = GameInfo {
            runner: Some(runner.clone()),
            app_name: "bleach-cached-test".into(),
            system: (runner == Runner::Emulation).then(|| "nds".into()),
            title: "Bleach: The 3rd Phantom".into(),
            ..Default::default()
        };
        let ids = backend.wiki_ids(&game);
        if runner == Runner::Emulation {
            assert_eq!(ids.platform.as_deref(), Some("Nintendo DS"));
        }
        let path =
            Paths::get()
                .cache
                .join("wiki")
                .join(format!("{}-{}.json", runner.id(), game.app_name));
        let payload = serde_json::json!({"saved_at":irori_core::util::unix_now(),"value":{"howlongtobeat":{"main_story":47,"main_extra":49,"completionist":59}}});
        json_store::write(&path, &payload).unwrap();
        let cached = backend.cached_wiki_info(&game).await.unwrap();
        let full = backend.wiki_info(&game).await.unwrap();
        for info in [cached, full] {
            assert_eq!(
                info.howlongtobeat.as_ref().unwrap().durations(),
                [47., 49., 59.]
            );
            assert!(info.pcgamingwiki.is_none());
        }
        assert_eq!(
            backend.hltb_times().minutes.get(&game.id().key()),
            Some(&[47 * 60, 49 * 60, 59 * 60])
        );
        backend.set_hltb_match(&game.id(), Some("none".into()));
        assert!(
            backend
                .wiki_info(&game)
                .await
                .unwrap()
                .howlongtobeat
                .is_none()
        );
        assert!(!backend.hltb_times().hours.contains_key(&game.id().key()));
        assert!(!backend.hltb_times().minutes.contains_key(&game.id().key()));
    }
}

#[tokio::test]
async fn cached_compat_reads_disk_only_without_network() {
    let tmp = tempfile::tempdir().unwrap();
    irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
    let backend = crate::MetadataService::start_for_tests(|_, _| Vec::new()).unwrap();
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "12345-compat-backend-test".into(),
        title: "Hades".into(),
        ..Default::default()
    };
    wiki::forget(&backend.wiki_ids(&game)).await;
    assert_eq!(backend.cached_compat(&game).await, None);

    backend.set_steam_link(&game.id(), Some(wiki::STEAM_NONE.into()));
    wiki::forget(&backend.wiki_ids(&game)).await;
    assert_eq!(backend.cached_compat(&game).await, None);
    assert_eq!(backend.fetch_compat(&game).await, None);
    assert_eq!(backend.cached_compat(&game).await, Some(None));
    wiki::forget(&backend.wiki_ids(&game)).await;
}

struct StubStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
    extra: ExtraInfo,
}

#[irori_core::async_trait]
impl irori_core::Store<irori_settings_schema::GameSettings> for StubStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    fn user(&self) -> Option<irori_core::UserInfo> {
        Some(irori_core::UserInfo::default())
    }
    fn login_flow(&self) -> irori_core::LoginFlow {
        irori_core::LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<irori_core::UserInfo> {
        anyhow::bail!("stub")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        if app_name == "complete-game" {
            return Ok(ExtraInfo {
                description: Some("Complete native store description.".into()),
                release_date: Some("2022-05-01".into()),
                genres: vec!["Action".into()],
                developers: vec!["Native Studio".into()],
                screenshots: vec!["https://native/shot.jpg".into()],
                art_cover: Some("https://native/cover.jpg".into()),
                art_background: Some("https://native/bg.jpg".into()),
                ..Default::default()
            });
        }
        Ok(self.extra.clone())
    }
    async fn install_info(
        &self,
        _: &str,
        _: irori_core::InstallPlatform,
        _: &irori_core::InstallInfoQuery,
    ) -> Result<irori_core::InstallInfo> {
        anyhow::bail!("stub")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(
        &self,
        _: &str,
        _: &irori_core::InstallRequest,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::Outcome> {
        anyhow::bail!("stub")
    }
    async fn update(
        &self,
        _: &str,
        _: &irori_core::UpdateRequest,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::Outcome> {
        anyhow::bail!("stub")
    }
    async fn repair(
        &self,
        _: &str,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::Outcome> {
        anyhow::bail!("stub")
    }
    async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> Result<()> {
        Ok(())
    }
    async fn import(
        &self,
        _: &str,
        _: &std::path::Path,
        _: irori_core::InstallPlatform,
    ) -> Result<()> {
        anyhow::bail!("stub")
    }
    async fn set_install_path(&self, _: &str, _: &std::path::Path) -> Result<()> {
        anyhow::bail!("stub")
    }
    async fn launch(
        &self,
        _: &str,
        _: &irori_settings_schema::LaunchRequest,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::LaunchPlan> {
        anyhow::bail!("stub")
    }
}

#[test]
fn cascade_priority_short_circuit_and_personal_sgdb_gap_fill() {
    crate::tests::isolate_paths();
    let complete_game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "complete-game".into(),
        title: "Already Complete".into(),
        developer: Some("Native Studio".into()),
        genres: vec!["Action".into()],
        release_date: Some("2022-05-01".into()),
        art_cover: Some("https://native/cover.jpg".into()),
        art_background: Some("https://native/bg.jpg".into()),
        ..Default::default()
    };
    let sparse_game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "sparse-game".into(),
        title: "Celeste".into(),
        art_cover: Some("https://native/celeste-cover.jpg".into()),
        ..Default::default()
    };
    let wiki_only_game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "wiki-only-game".into(),
        title: "Obscure Classic".into(),
        ..Default::default()
    };

    let b = crate::MetadataService::start_for_tests(move |_, _| {
        vec![Arc::new(StubStore {
            runner: Runner::Sideload,
            games: vec![
                Arc::new(complete_game),
                Arc::new(sparse_game),
                Arc::new(wiki_only_game),
            ],
            extra: ExtraInfo {
                description: None,
                ..Default::default()
            },
        }) as irori_settings_schema::DynStore]
    })
    .unwrap();
    let _rt = b.runtime().enter();

    let gamedb_srv = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or("");
        match path {
            "/buckets/ce.json" => Resp::json(serde_json::json!({"101": {"name": "Celeste"}})),
            "/games/101.json" => Resp::json(serde_json::json!({
                "id": 101,
                "name": "Celeste",
                "summary": "GameDB mountain climb.",
                "first_release_date": 1516838400,
                "platforms": [{"id": 6, "name": "PC"}],
                "genres": [{"name": "Role-playing (RPG)"}],
                "themes": [{"name": "Survival"}],
                "collection": {"name": "Celeste Series"},
                "involved_companies": [{"developer": true, "publisher": true, "company": {"name": "Maddy Makes Games"}}],
                "cover": {"image_id": "co1234"},
                "artworks": [{"image_id": "ar5678"}],
                "screenshots": [{"image_id": "sc9012"}]
            })),
            "/buckets/ob.json" | "/buckets/al.json" => Resp::json(serde_json::json!({})),
            _ => Resp::status(404),
        }
    });

    let lutris_srv = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or("");
        match path {
            "/api/games" => Resp::json(serde_json::json!({"results": []})),
            "/api/games/celeste-lutris" => Resp::json(serde_json::json!({
                "slug": "celeste-lutris",
                "name": "Celeste",
                "year": 2018,
                "description": "Pinned Lutris description.",
                "genres": [{"name": "Platformer"}],
                "coverart": "https://lutris.net/media/celeste-cover.jpg",
                "banner_url": "https://lutris.net/media/celeste-bg.jpg"
            })),
            _ => Resp::status(404),
        }
    });

    let wiki_srv = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or("");
        match path {
            "/w/rest.php/v1/search/title" => Resp::json(serde_json::json!({
                "pages": [{
                    "key": "Obscure_Classic",
                    "title": "Obscure Classic",
                    "description": "1998 video game"
                }]
            })),
            "/api/rest_v1/page/summary/Obscure_Classic" => Resp::json(serde_json::json!({
                "type": "standard",
                "title": "Obscure Classic",
                "description": "1998 video game",
                "extract": "Wikipedia lead summary."
            })),
            _ => Resp::status(404),
        }
    });

    let sgdb_srv = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or("");
        if path.starts_with("/search/autocomplete/") {
            Resp::json(serde_json::json!({
                "success": true,
                "data": [{"id": 555, "name": "Celeste", "release_date": 1516838400}]
            }))
        } else if path == "/logos/game/555" {
            Resp::json(serde_json::json!({
                "success": true,
                "data": [{"id": 1, "url": "https://cdn2.steamgriddb.com/logo/celeste.png", "thumb": "https://cdn2.steamgriddb.com/logo/celeste-t.png", "width": 800, "height": 300}]
            }))
        } else if path.starts_with("/grids/game/555") {
            Resp::json(serde_json::json!({"success": true, "data": []}))
        } else {
            Resp::status(404)
        }
    });

    b.set_gamedb_endpoints(irori_extras::gamedb::Endpoints {
        base: gamedb_srv.base(),
        pace: std::time::Duration::ZERO,
    });
    b.set_lutris_endpoints(irori_extras::lutris::Endpoints {
        base: lutris_srv.base(),
        pace: std::time::Duration::ZERO,
    });
    b.set_wikipedia_endpoints(irori_extras::wikipedia::Endpoints {
        en_base: wiki_srv.base(),
        localized_base: None,
        pace: std::time::Duration::ZERO,
    });
    b.set_steamgrid_endpoints(irori_extras::steamgrid::Endpoints {
        base: sgdb_srv.base(),
    });
    b.rebuild_library();

    let rt = b.runtime();
    // 1. Add a FieldRule renaming "Role-playing (RPG)" -> "RPG" to prove
    // StoreFacts gap-fill applies strictly BEFORE FieldRules.
    b.userdata.set_field_rule(
        crate::field_rules::Field::Genre,
        "Role-playing (RPG)",
        Some("RPG"),
    );

    // 0. Complete game short-circuits with ZERO network calls across all fallbacks.
    b.set_test_steamgrid_key(None);
    let complete_id = GameId::new(Runner::Sideload, "complete-game");
    let complete_info = rt.block_on(b.extra_info(&complete_id)).unwrap();
    assert_eq!(
        complete_info.description.as_deref(),
        Some("Complete native store description.")
    );
    assert!(gamedb_srv.requests().is_empty());
    assert!(lutris_srv.requests().is_empty());
    assert!(wiki_srv.requests().is_empty());
    assert!(sgdb_srv.requests().is_empty());

    // 2. Without a personal SteamGridDB key, SGDB is never called.
    let sparse_id = GameId::new(Runner::Sideload, "sparse-game");
    let info = rt.block_on(b.extra_info(&sparse_id)).unwrap();
    assert_eq!(info.description.as_deref(), Some("GameDB mountain climb."));
    assert_eq!(info.series.as_deref(), Some("Celeste Series"));
    assert_eq!(info.themes, ["Survival"]);
    assert_eq!(info.details_from.as_deref(), Some("GameDB"));
    // Wikipedia must NOT be called because GameDB supplied a description.
    assert!(wiki_srv.requests().is_empty());
    // SteamGridDB must NOT be called without a personal key.
    assert!(sgdb_srv.requests().is_empty());

    // Library snapshot learned gap-fill fields, preserved native art_cover,
    // and normalized the learned genre via FieldRules.
    let lib_game = b.game(&sparse_id).unwrap();
    assert_eq!(
        lib_game.art_cover.as_deref(),
        Some("https://native/celeste-cover.jpg")
    );
    assert_eq!(
        lib_game.art_background.as_deref(),
        Some("https://images.igdb.com/igdb/image/upload/t_1080p/ar5678.jpg")
    );
    assert_eq!(lib_game.developer.as_deref(), Some("Maddy Makes Games"));
    assert_eq!(lib_game.genres, ["RPG"]);

    // 3. GameOverrides ALWAYS win over learned gap-fill.
    b.userdata.set_overrides(
        &sparse_id,
        irori_core::game::GameOverrides {
            art_background: Some("https://user/override-bg.jpg".into()),
            ..Default::default()
        },
    );
    b.rebuild_library();
    assert_eq!(
        b.game(&sparse_id).unwrap().art_background.as_deref(),
        Some("https://user/override-bg.jpg")
    );

    // 4. With a personal SteamGridDB key saved, only missing slots (logo) get filled.
    b.set_test_steamgrid_key(irori_extras::steamgrid::ApiKey::new("personal-sgdb-key"));
    let info2 = rt.block_on(b.extra_info(&sparse_id)).unwrap();
    assert_eq!(
        info2.art_logo.as_deref(),
        Some("https://cdn2.steamgriddb.com/logo/celeste.png")
    );
    assert_eq!(
        b.game(&sparse_id).unwrap().art_logo.as_deref(),
        Some("https://cdn2.steamgriddb.com/logo/celeste.png")
    );
    b.set_test_steamgrid_key(None);

    // 5. Wikipedia runs as description-only last resort when GameDB and Lutris miss.
    let wiki_id = GameId::new(Runner::Sideload, "wiki-only-game");
    let wiki_info = rt.block_on(b.extra_info(&wiki_id)).unwrap();
    assert_eq!(
        wiki_info.description.as_deref(),
        Some("Wikipedia lead summary.")
    );
    assert_eq!(wiki_info.details_from.as_deref(), Some("Wikipedia"));
    assert!(!wiki_srv.requests().is_empty());

    // 6. apply_fetched_metadata atomically commits overrides, StoreFacts, replaces
    // conflicting source pins, forgets stale caches, and survives the next extra_info load.
    b.set_gamedb_match(&sparse_id, Some("101".into()));
    rt.block_on(b.apply_fetched_metadata(
        &sparse_id,
        FetchedApply {
            title: Some("Celeste (Fixed)".into()),
            art_cover: Some("https://lutris.net/media/celeste-cover.jpg".into()),
            developer: Some("EXOK".into()),
            publisher: Some("EXOK".into()),
            genres: Some(vec!["Platformer".into()]),
            description: Some("User picked description.".into()),
            series: Some("Picked Series".into()),
            themes: Some(vec!["Sci-Fi".into()]),
            screenshots: Some(vec!["https://cdn/shot1.jpg".into()]),
            lutris_slug: Some("celeste-lutris".into()),
            ..Default::default()
        },
    ));
    // Old conflicting GameDB pin was cleared when Lutris pin was committed.
    assert!(b.settings.game(&sparse_id).gamedb_id.is_empty());
    assert_eq!(b.settings.game(&sparse_id).lutris_slug, "celeste-lutris");
    assert_eq!(b.learned_series_and_themes(&sparse_id), (true, true));
    let fixed_game = b.game(&sparse_id).unwrap();
    assert_eq!(fixed_game.title, "Celeste (Fixed)");
    assert_eq!(fixed_game.developer.as_deref(), Some("EXOK"));
    assert_eq!(fixed_game.genres, ["Platformer"]);
    // Next extra_info keeps user-applied fields and resolves pinned Lutris before unpinned GameDB.
    let after_apply = rt.block_on(b.extra_info(&sparse_id)).unwrap();
    assert_eq!(
        after_apply.description.as_deref(),
        Some("User picked description.")
    );
    assert_eq!(after_apply.series.as_deref(), Some("Picked Series"));
    assert_eq!(after_apply.themes, ["Sci-Fi"]);
    assert_eq!(after_apply.screenshots, ["https://cdn/shot1.jpg"]);

    // 7. Explicitly pinned Lutris beats unpinned GameDB even after clear_user_applied.
    b.store_facts.clear_user_applied(&sparse_id.key());
    let pinned_lutris = rt.block_on(b.extra_info(&sparse_id)).unwrap();
    assert_eq!(
        pinned_lutris.description.as_deref(),
        Some("Pinned Lutris description.")
    );
    assert!(
        pinned_lutris
            .details_from
            .as_deref()
            .is_some_and(|s| s.contains("Lutris"))
    );
}

#[test]
fn metadata_priority_manual_description_survives_automatic_screenshot_updates() {
    let svc = service();
    let key = "test:vndb";
    svc.learn_fetched(
        key.into(),
        &FetchedApply {
            description: Some("chosen".into()),
            vndb_id: Some("v12369".into()),
            ..Default::default()
        },
    );
    for image in ["a", "b"] {
        svc.learn_store_page(
            key.into(),
            &ExtraInfo {
                description: Some("store".into()),
                screenshots: vec![image.into()],
                ..Default::default()
            },
        );
    }
    let mut info = ExtraInfo::default();
    svc.fill_user_applied_gaps(key, &mut info);
    assert_eq!(info.description.as_deref(), Some("chosen"));
    assert_eq!(
        info.details_from.as_deref(),
        Some("https://vndb.org/v12369")
    );
    assert!(info.screenshots.is_empty());
    svc.fill_extra_gaps(key, &mut info);
    assert_eq!(info.screenshots, ["b"]);
}
#[test]
fn metadata_priority_legacy_choices_remain_protected() {
    let mut l = Learned {
        user_applied: true,
        description: Some("previous".into()),
        ..Default::default()
    };
    l.update_gaps_from_extra(&ExtraInfo {
        description: Some("new".into()),
        themes: vec!["one".into()],
        ..Default::default()
    });
    l.update_gaps_from_extra(&ExtraInfo {
        themes: vec!["two".into()],
        ..Default::default()
    });
    assert_eq!(l.description.as_deref(), Some("previous"));
    assert_eq!(l.themes, ["two"]);
}

#[test]
fn metadata_priority_orders_manual_and_automatic_sources() {
    crate::tests::isolate_paths();
    let id = GameId::new(Runner::Sideload, "priority-test");
    let b = crate::MetadataService::start_for_tests(|_, _| {
        vec![Arc::new(StubStore {
            runner: Runner::Sideload,
            games: vec![Arc::new(GameInfo {
                runner: Some(Runner::Sideload),
                app_name: "priority-test".into(),
                title: "Fate-Extra CCC".into(),
                ..Default::default()
            })],
            extra: ExtraInfo {
                description: Some("native".into()),
                ..Default::default()
            },
        }) as irori_settings_schema::DynStore]
    })
    .unwrap();
    let _rt = b.runtime().enter();
    let server = TestServer::start(|_| {
        Resp::json(
            serde_json::json!({"results":[{"id":"v12369","title":"Fate/EXTRA CCC","description":"novel"}]}),
        )
    });
    b.set_vndb_api(&server.url("/kana"));
    b.settings.update_app(|s| {
        s.vndb = false;
        s.wikipedia = false;
        s.lutris = false;
        s.gamedb = false;
        s.igdb = false;
        s.launchbox = false;
        s.metadata_order = vec![
            "VNDB".into(),
            "VNDB".into(),
            "unknown".into(),
            "Store".into(),
        ];
    });
    b.rebuild_library();
    let rt = b.runtime();
    let order = b.settings.app().ordered_sources();
    assert_eq!(&order[..2], &["VNDB", "Store"]);
    assert_eq!(order.len(), irori_settings_schema::METADATA_SOURCES.len());
    assert_eq!(
        rt.block_on(b.extra_info(&id))
            .unwrap()
            .description
            .as_deref(),
        Some("native")
    );
    assert!(server.requests().is_empty());
    b.settings.update_app(|s| s.vndb = true);
    assert!(server.requests().is_empty());
    assert_eq!(
        rt.block_on(b.extra_info(&id))
            .unwrap()
            .description
            .as_deref(),
        Some("novel")
    );
    b.settings
        .update_app(|s| s.metadata_order = vec!["Store".into()]);
    assert_eq!(
        rt.block_on(b.extra_info(&id))
            .unwrap()
            .description
            .as_deref(),
        Some("native")
    );
    rt.block_on(b.apply_fetched_metadata(
        &id,
        FetchedApply {
            description: Some("chosen".into()),
            vndb_id: Some("v12369".into()),
            ..Default::default()
        },
    ));
    assert_eq!(b.settings.game(&id).vndb_id, "v12369");
    assert_eq!(
        rt.block_on(b.extra_info(&id))
            .unwrap()
            .description
            .as_deref(),
        Some("chosen")
    );
}

#[test]
fn psn_metadata_uses_platform_skips_pc_fallbacks_and_keeps_manual_priority() {
    crate::tests::isolate_paths();
    let ps5_id = GameId::new(Runner::Psn, "PPSA01342_00");
    let pc_only_id = GameId::new(Runner::Psn, "PPSA99999_00");
    let ps5_game = GameInfo {
        runner: Some(Runner::Psn),
        app_name: "PPSA01342_00".into(),
        title: "Demon's Souls".into(),
        tags: vec!["PS5".into()],
        ..Default::default()
    };
    let pc_only_game = GameInfo {
        runner: Some(Runner::Psn),
        app_name: "PPSA99999_00".into(),
        title: "PC Only Title".into(),
        tags: vec!["PS4".into()],
        ..Default::default()
    };
    let untagged_game = GameInfo {
        runner: Some(Runner::Psn),
        app_name: "CUSA00001_00".into(),
        title: "Untagged PSN".into(),
        ..Default::default()
    };
    let b = crate::MetadataService::start_for_tests({
        let games = vec![
            Arc::new(ps5_game.clone()),
            Arc::new(pc_only_game.clone()),
            Arc::new(untagged_game.clone()),
        ];
        move |_, _| {
            vec![Arc::new(StubStore {
                runner: Runner::Psn,
                games: games.clone(),
                extra: ExtraInfo::default(),
            }) as irori_settings_schema::DynStore]
        }
    })
    .unwrap();
    let _rt = b.runtime().enter();

    // wiki_ids uses the PSN platform name and never defaults PSN to "PC".
    assert_eq!(
        b.wiki_ids(&ps5_game).platform.as_deref(),
        Some("PlayStation 5")
    );
    assert_eq!(
        b.wiki_ids(&pc_only_game).platform.as_deref(),
        Some("PlayStation 4")
    );
    assert_eq!(b.wiki_ids(&untagged_game).platform, None);

    // Pre-existing wiki Steam link is ignored and note_wiki_steam_app is a no-op for PSN.
    b.steam_links.note_wiki(&ps5_id.key(), Some(1593500));
    b.note_wiki_steam_app(&pc_only_game, Some("1593500"));
    assert_eq!(b.steam_link(&ps5_game), crate::SteamLink::Unknown);
    assert_eq!(b.steam_link(&pc_only_game), crate::SteamLink::Unknown);

    let igdb_server = TestServer::start(|req| match req.path.as_str() {
        "/token" => Resp::json(serde_json::json!({"access_token": "t", "expires_in": 3600})),
        "/v4/external_games" => {
            let body = String::from_utf8_lossy(&req.body);
            if body.contains("\"1593500\"") {
                Resp::json(serde_json::json!([{"game": 500}]))
            } else {
                Resp::json(serde_json::json!([]))
            }
        }
        "/v4/games" => {
            let body = String::from_utf8_lossy(&req.body);
            if body.contains("where id = 500;") {
                Resp::json(serde_json::json!([
                    {"id": 500, "name": "Linked Steam Game", "summary": "From manual Steam link", "platforms": [6]}
                ]))
            } else if body.contains("where id = 777;") {
                Resp::json(serde_json::json!([
                    {"id": 777, "name": "Manual IGDB Game", "summary": "From manual IGDB pin", "platforms": [6]}
                ]))
            } else if body.starts_with("search \"Demon's Souls\"")
                && body.contains("where platforms = (167);")
            {
                Resp::json(serde_json::json!([
                    {"id": 9, "name": "Demon's Souls", "summary": "PS3 original", "platforms": [9]},
                    {"id": 167, "name": "Demon's Souls", "summary": "PS5 remake", "platforms": [167]}
                ]))
            } else if body.starts_with("search \"PC Only Title\"") {
                Resp::json(serde_json::json!([
                    {"id": 60, "name": "PC Only Title", "summary": "Windows only", "platforms": [6]}
                ]))
            } else {
                Resp::json(serde_json::json!([]))
            }
        }
        _ => Resp::status(404),
    });
    let lutris_server = TestServer::start(|_| {
        Resp::json(serde_json::json!({
            "results": [{
                "slug": "pc-only-title",
                "name": "PC Only Title",
                "description": "Wrong Lutris fallback",
                "year": 2020
            }]
        }))
    });
    let steam_server = TestServer::start(|req| {
        if req.path.starts_with("/api/appdetails") {
            Resp::json(serde_json::json!({
                "1593500": {
                    "success": true,
                    "data": {
                        "name": "Linked Steam Game",
                        "short_description": "Steam store description",
                        "genres": [{"description": "Action"}],
                        "release_date": {"coming_soon": false, "date": "14 Jan, 2022"}
                    }
                }
            }))
        } else {
            Resp::status(404)
        }
    });

    b.set_igdb_endpoints(irori_extras::igdb::Endpoints {
        token: igdb_server.url("/token"),
        api: igdb_server.url("/v4"),
    });
    b.set_lutris_endpoints(irori_extras::lutris::Endpoints {
        base: lutris_server.url(""),
        pace: std::time::Duration::ZERO,
    });
    b.set_steam_link_endpoints(irori_steam_api::Endpoints {
        store: steam_server.url(""),
        api: steam_server.url(""),
        ..Default::default()
    });
    b.settings.update_app(|s| {
        s.igdb = true;
        s.lutris = true;
        s.gamedb = false;
        s.wikipedia = false;
        s.vndb = false;
        s.launchbox = false;
    });
    b.rebuild_library();
    let rt = b.runtime();
    let creds = irori_extras::igdb::Credentials::new("client", "secret").unwrap();
    rt.block_on(b.set_igdb_credentials(Some(creds))).unwrap();

    // PS5 game matches the PS5 IGDB release, ignoring the stale wiki Steam link.
    let ps5_info = rt.block_on(b.extra_info(&ps5_id)).unwrap();
    assert_eq!(ps5_info.description.as_deref(), Some("PS5 remake"));

    // PS4 game with only a PC match stays empty; unpinned Lutris is skipped for unlinked PSN.
    let pc_only_info = rt.block_on(b.extra_info(&pc_only_id)).unwrap();
    assert_eq!(pc_only_info.description, None);
    assert!(lutris_server.requests().is_empty());

    // Manual Steam link takes effect for PSN (fills from Steam and resolves IGDB via Steam ID).
    b.set_steam_link(&pc_only_id, Some("1593500".into()));
    assert_eq!(
        b.steam_link(&pc_only_game),
        crate::SteamLink::Chosen(1593500)
    );
    assert_eq!(
        b.wiki_ids(&pc_only_game).steam_link.as_deref(),
        Some("1593500")
    );
    let linked_info = rt.block_on(b.extra_info(&pc_only_id)).unwrap();
    assert_eq!(
        linked_info.description.as_deref(),
        Some("Steam store description")
    );

    // Manual IGDB pin keeps highest priority over both platform lookup and Steam link.
    b.set_steam_link(&ps5_id, Some("1593500".into()));
    b.set_igdb_match(&ps5_id, Some("777".into()));
    let pinned_igdb = rt.block_on(b.igdb_game(&ps5_game)).unwrap().unwrap();
    assert_eq!(pinned_igdb.id, 777);

    // Manual IGDB "none" suppresses IGDB even with a manual Steam link.
    b.set_igdb_match(&ps5_id, Some(irori_extras::igdb::IGDB_NONE.into()));
    assert_eq!(rt.block_on(b.igdb_game(&ps5_game)).unwrap(), None);
}
