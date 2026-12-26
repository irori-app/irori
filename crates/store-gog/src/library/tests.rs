use super::throttle::GAMESDB_MAX_PAUSE;
use super::*;
use tokio::time::Instant;

fn parse_release(v: &Value) -> GamesDbRelease {
    serde_json::from_slice(&serde_json::to_vec(v).unwrap()).unwrap()
}

fn cyberpunk() -> GamesDbRelease {
    parse_release(&serde_json::json!({
      "id": "51811581085313589", "external_id": "1423049311", "parent_id": null, "type": "game",
      "supported_operating_systems": [{"slug": "windows"}, {"slug": "osx"}],
      "title": {"*": "Cyberpunk 2077 "}, "summary": {"*": "RPG"},
      "first_release_date": "2020-12-10T00:00:00+0000",
      "unused_heavy_field": {"nested": [1, 2, 3]},
      "game": {
        "type": "game", "visible_in_library": true, "title": {"*": "x"},
        "aggregated_rating": 75.2381,
        "developers": [{"name": "CD Projekt RED"}], "publishers": [{"name": "CD PROJEKT"}],
        "genres": [{"name": {"*": "Role-playing (RPG)"}}],
        "background": {"url_format": "https://i/bg{formatter}.{ext}?namespace=gamesdb"},
        "vertical_cover": {"url_format": "https://i/vc{formatter}.{ext}"},
        "logo": {"url_format": "https://i/logo{formatter}.{ext}"},
        "square_icon": {"url_format": "https://i/sq{formatter}.{ext}"}
      }
    }))
}

#[test]
fn maps_gamesdb_game() {
    let m = gamesdb_to_game_info(&cyberpunk()).unwrap();
    let g = m.info;
    assert_eq!(g.app_name, "1423049311");
    assert_eq!(g.title, "Cyberpunk 2077");
    assert_eq!(g.developer.as_deref(), Some("CD Projekt RED"));
    assert_eq!(
        g.art_background.as_deref(),
        Some("https://i/bg.webp?namespace=gamesdb")
    );
    assert_eq!(g.art_cover.as_deref(), Some("https://i/vc.jpg"));
    assert_eq!(g.art_square.as_deref(), Some("https://i/logo.jpg"));
    assert_eq!(g.art_icon.as_deref(), Some("https://i/sq.jpg"));
    assert!(g.is_mac_native && !g.is_linux_native);
    assert_eq!(
        g.platforms,
        vec![InstallPlatform::Windows, InstallPlatform::Mac]
    );
    assert_eq!(g.genres, vec!["Role-playing (RPG)"]);
    assert_eq!(g.release_date.as_deref(), Some("2020-12-10"));
    assert_eq!(g.rating, Some(75));
    assert!(g.extra.is_none());
    assert!(!g.is_dlc && g.can_run_offline);
    assert_eq!(m.release_id, "51811581085313589");
}

#[test]
fn hidden_games_are_skipped_and_dlcs_linked() {
    let mut hidden = cyberpunk();
    hidden.game.as_mut().unwrap().visible_in_library = false;
    assert!(gamesdb_to_game_info(&hidden).is_none());

    let dlc = parse_release(&serde_json::json!({
        "id": "55889890102136005", "external_id": 1256837418, "parent_id": "51811581085313589",
        "supported_operating_systems": [{"slug": "windows"}, {"slug": "linux"}],
        "title": {"*": "Phantom Liberty"},
        "game": {"type": "dlc", "visible_in_library": false}
    }));
    let mut entries = vec![
        gamesdb_to_game_info(&cyberpunk()).unwrap(),
        gamesdb_to_game_info(&dlc).unwrap(),
    ];
    assert!(entries[1].info.is_dlc && entries[1].info.is_linux_native);
    link_dlcs(&mut entries);
    assert_eq!(entries[0].info.dlcs.len(), 1);
    assert_eq!(entries[0].info.dlcs[0].app_name, "1256837418");
    assert!(entries[0].info.dlcs[0].owned);
}

#[test]
fn games_whose_metadata_failed_stay_in_the_library() {
    let mut base = gamesdb_to_game_info(&cyberpunk()).unwrap().info;
    let dlc = GameInfo {
        app_name: "1256837418".into(),
        title: "Phantom Liberty".into(),
        is_dlc: true,
        ..Default::default()
    };
    let other = GameInfo {
        app_name: "2".into(),
        title: "Gone".into(),
        ..Default::default()
    };
    base.dlcs.push(DlcInfo {
        app_name: dlc.app_name.clone(),
        title: dlc.title.clone(),
        is_installed: false,
        owned: true,
    });
    let previous: HashMap<String, Arc<GameInfo>> = [base.clone(), dlc.clone(), other]
        .into_iter()
        .map(|g| (g.app_name.clone(), Arc::new(g)))
        .collect();

    // This refresh read the base game, but not its DLC; "2" is no longer
    // owned, and "3" failed without an earlier entry.
    let mut fresh = base.clone();
    fresh.dlcs.clear();
    let mut catalogue: HashMap<String, Arc<GameInfo>> =
        [(fresh.app_name.clone(), Arc::new(fresh))].into();
    keep_failed(
        &mut catalogue,
        &previous,
        &["1256837418".to_string(), "3".to_string()],
    );
    assert_eq!(catalogue.len(), 2);
    assert_eq!(catalogue["1256837418"].title, "Phantom Liberty");
    assert_eq!(catalogue["1423049311"].dlcs.len(), 1);

    // A failed base game is kept too.
    let mut catalogue = HashMap::new();
    keep_failed(&mut catalogue, &previous, &["1423049311".to_string()]);
    assert_eq!(catalogue["1423049311"].title, base.title);
}

#[test]
fn an_unreachable_gamesdb_falls_back_to_its_last_answer() {
    let cached = CachedGamesDb {
        etag: Some("\"e\"".into()),
        fetched_at: 0,
        data: Some(cyberpunk()),
    };
    let stale = cached_release(Some(&cached)).unwrap().unwrap();
    assert_eq!(stale.info.app_name, "1423049311");
    assert!(!stale.release_id.is_empty());
    assert!(cached_release(None).is_none());
    let empty = CachedGamesDb::default();
    assert!(cached_release(Some(&empty)).is_none());
    // Legacy raw cache files with extra unknown fields or null `data` still deserialize.
    let legacy_raw = br#"{"etag":"\"old\"","fetched_at":42,"data":{"id":99,"external_id":1423049311,"extra_blob":{"a":[1,2,3]},"game":{"type":"game","visible_in_library":true,"genres":null,"developers":null,"title":{"*":"Legacy"}}}}"#;
    let parsed_legacy: CachedGamesDb = serde_json::from_slice(legacy_raw).unwrap();
    assert_eq!(
        cached_release(Some(&parsed_legacy))
            .unwrap()
            .unwrap()
            .info
            .title,
        "Legacy"
    );
    let legacy_null: CachedGamesDb =
        serde_json::from_slice(br#"{"etag":null,"fetched_at":1,"data":null}"#).unwrap();
    assert!(cached_release(Some(&legacy_null)).is_none());

    // Without one, an unreachable product API keeps the game as owned
    // (`Lookup::Failed`); one that doesn't know it lets it go.
    let (found, failed) = product_release("1", Err(anyhow::anyhow!("offline")));
    assert!(found.is_none() && failed);
    let (found, failed) = product_release("1", Ok(None));
    assert!(found.is_none() && !failed);
    let (found, failed) = product_release("1", Ok(Some(serde_json::json!({"title": "X"}))));
    assert_eq!(found.unwrap().info.title, "X");
    assert!(!failed);
}

#[test]
fn a_cached_hidden_entry_stays_hidden() {
    let mut hidden = cyberpunk();
    hidden.game.as_mut().unwrap().visible_in_library = false;
    let cached = CachedGamesDb {
        data: Some(hidden),
        ..Default::default()
    };
    // An answer, not a missing one: the product API is not asked.
    assert!(matches!(cached_release(Some(&cached)), Some(None)));
}

#[tokio::test]
async fn rate_limit_pauses_grow_and_are_capped() {
    let left = |t: &Throttle| (*t.pause_until.lock()).unwrap() - Instant::now();
    let secs = Duration::from_secs;
    let throttle = Throttle::default();
    throttle.pause(1, None);
    assert!(left(&throttle) > secs(9) && left(&throttle) <= secs(10));
    // A lookup on an earlier attempt doesn't shorten the pause.
    throttle.pause(0, None);
    assert!(left(&throttle) > secs(9));
    throttle.pause(0, Some(secs(30)));
    assert!(left(&throttle) > secs(29));
    throttle.pause(0, Some(secs(3600)));
    assert!(left(&throttle) <= GAMESDB_MAX_PAUSE);
    // Once given up, nothing waits.
    throttle.exhausted.store(true, Ordering::Relaxed);
    let before = Instant::now();
    throttle.wait().await;
    assert!(before.elapsed() < secs(1));
}

#[test]
fn maps_product_api() {
    let p = serde_json::json!({
        "id": 1207658924, "title": " Unreal Gold ", "game_type": "game", "is_installable": true,
        "content_system_compatibility": {"windows": true, "osx": false, "linux": true},
        "images": {"logo": "//images/logo.jpg", "icon": "", "background": "//images/bg.jpg"},
        "description": {"lead": "Lead", "full": ""},
        "links": {"product_card": "https://www.gog.com/game/unreal_gold"}
    });
    let g = product_to_game_info(&p, "1207658924");
    assert_eq!(g.title, "Unreal Gold");
    assert_eq!(g.art_cover.as_deref(), Some("https://images/logo.jpg"));
    assert_eq!(g.art_square.as_deref(), Some("https://images/logo.jpg"));
    assert_eq!(g.description.as_deref(), Some("Lead"));
    assert!(g.is_linux_native && !g.is_dlc && g.installable);
    assert_eq!(
        g.platforms,
        vec![InstallPlatform::Windows, InstallPlatform::Linux]
    );
}

#[test]
fn redist_entry_is_hidden() {
    let g = redist_game_info(Path::new("/r"));
    assert!(g.is_dlc && g.is_installed);
    assert_eq!(g.app_name, REDIST_APP);
}

#[test]
fn galaxy_items_carry_the_date_they_joined_the_account() {
    let item: api::GalaxyItem = serde_json::from_value(serde_json::json!({
        "platform_id": "gog", "external_id": 1423049311, "date_created": "1590589063"
    }))
    .unwrap();
    assert_eq!(item.date_added().as_deref(), Some("2020-05-27T14:17:43Z"));
    let owned: api::GalaxyItem = serde_json::from_value(serde_json::json!({
        "platform_id": "gog", "external_id": "1", "owned_since": 1600000000, "date_created": 1
    }))
    .unwrap();
    assert_eq!(owned.date_added().as_deref(), Some("2020-09-13T12:26:40Z"));
    let none: api::GalaxyItem =
        serde_json::from_value(serde_json::json!({"platform_id": "gog", "external_id": "1"}))
            .unwrap();
    assert_eq!(none.date_added(), None);
}

#[test]
fn catalogue_digest_is_invariant_to_dlc_insertion_order() {
    let dlc_a = parse_release(&serde_json::json!({
        "id": "55889890102136001", "external_id": 1111111111, "parent_id": "51811581085313589",
        "supported_operating_systems": [{"slug": "windows"}],
        "title": {"*": "DLC Alpha"},
        "game": {"type": "dlc", "visible_in_library": false}
    }));
    let dlc_b = parse_release(&serde_json::json!({
        "id": "55889890102136002", "external_id": 2222222222_u64, "parent_id": "51811581085313589",
        "supported_operating_systems": [{"slug": "windows"}],
        "title": {"*": "DLC Beta"},
        "game": {"type": "dlc", "visible_in_library": false}
    }));
    let dlc_c = parse_release(&serde_json::json!({
        "id": "55889890102136003", "external_id": 3333333333_u64, "parent_id": "51811581085313589",
        "supported_operating_systems": [{"slug": "windows"}],
        "title": {"*": "DLC Gamma"},
        "game": {"type": "dlc", "visible_in_library": false}
    }));

    let to_catalogue = |mut entries: Vec<MappedRelease>| -> HashMap<String, Arc<GameInfo>> {
        link_dlcs(&mut entries);
        entries
            .into_iter()
            .map(|e| (e.info.app_name.clone(), Arc::new(e.info)))
            .collect()
    };

    let cat_abc = to_catalogue(vec![
        gamesdb_to_game_info(&cyberpunk()).expect("base game maps"),
        gamesdb_to_game_info(&dlc_a).expect("dlc a maps"),
        gamesdb_to_game_info(&dlc_b).expect("dlc b maps"),
        gamesdb_to_game_info(&dlc_c).expect("dlc c maps"),
    ]);
    let cat_cba = to_catalogue(vec![
        gamesdb_to_game_info(&dlc_c).expect("dlc c maps"),
        gamesdb_to_game_info(&dlc_a).expect("dlc a maps"),
        gamesdb_to_game_info(&cyberpunk()).expect("base game maps"),
        gamesdb_to_game_info(&dlc_b).expect("dlc b maps"),
    ]);

    fn dlc_ids(cat: &HashMap<String, Arc<GameInfo>>) -> Vec<&str> {
        cat["1423049311"]
            .dlcs
            .iter()
            .map(|d| d.app_name.as_str())
            .collect()
    }
    assert_eq!(
        dlc_ids(&cat_abc),
        ["1111111111", "2222222222", "3333333333"]
    );
    assert_eq!(
        dlc_ids(&cat_cba),
        ["1111111111", "2222222222", "3333333333"]
    );
    assert_eq!(catalogue_digest(&cat_abc), catalogue_digest(&cat_cba));

    // keep_failed also preserves canonical DLC order regardless of failure order.
    let mut fresh_base = gamesdb_to_game_info(&cyberpunk())
        .expect("base game maps")
        .info;
    fresh_base.dlcs.push(DlcInfo {
        app_name: "2222222222".into(),
        title: "DLC Beta".into(),
        is_installed: false,
        owned: true,
    });
    let mut cat_kept: HashMap<String, Arc<GameInfo>> = [
        (fresh_base.app_name.clone(), Arc::new(fresh_base)),
        ("2222222222".into(), Arc::clone(&cat_abc["2222222222"])),
    ]
    .into();
    keep_failed(
        &mut cat_kept,
        &cat_abc,
        &["3333333333".to_string(), "1111111111".to_string()],
    );
    assert_eq!(
        dlc_ids(&cat_kept),
        ["1111111111", "2222222222", "3333333333"]
    );
    assert_eq!(catalogue_digest(&cat_kept), catalogue_digest(&cat_abc));

    // When a base game itself fails metadata fetch while `previous` holds an
    // unsorted DLC list from an older cache file, keep_failed still
    // canonicalizes it so the resulting digest matches a fresh sorted fetch.
    let mut legacy_base = (*cat_abc["1423049311"]).clone();
    legacy_base.dlcs.reverse();
    assert_eq!(
        legacy_base
            .dlcs
            .iter()
            .map(|d| d.app_name.as_str())
            .collect::<Vec<_>>(),
        ["3333333333", "2222222222", "1111111111"]
    );
    let mut legacy_previous = cat_abc.clone();
    legacy_previous.insert("1423049311".into(), Arc::new(legacy_base));
    let mut cat_failed_base: HashMap<String, Arc<GameInfo>> = [
        ("1111111111".into(), Arc::clone(&cat_abc["1111111111"])),
        ("2222222222".into(), Arc::clone(&cat_abc["2222222222"])),
        ("3333333333".into(), Arc::clone(&cat_abc["3333333333"])),
    ]
    .into();
    keep_failed(
        &mut cat_failed_base,
        &legacy_previous,
        &["1423049311".to_string()],
    );
    assert_eq!(
        dlc_ids(&cat_failed_base),
        ["1111111111", "2222222222", "3333333333"]
    );
    assert_eq!(
        catalogue_digest(&cat_failed_base),
        catalogue_digest(&cat_abc)
    );
}
