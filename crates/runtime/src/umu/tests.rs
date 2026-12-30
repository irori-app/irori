use super::*;

const CSV: &str = "TITLE,STORE,CODENAME,UMU_ID,COMMON ACRONYM (Optional),NOTE (Optional)\n\
Age of Wonders,gog,1207658883,umu-61500,aow,\n\
Age of Wonders,humble,ageofwonders,umu-61500,aow,\n\
\"Warhammer 40,000: Space Marine\",egs,abc,umu-55150,,\n\
\"The \"\"Quoted\"\" Game\",none,none,umu-1,,\n\
Twin,gog,1,umu-2,,\n\
Twin,egs,2,umu-3,,\n\
Broken,gog,1,,,\n";

#[test]
fn reads_the_published_database() {
    let rows = parse_database(CSV);
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[2].title, "Warhammer 40,000: Space Marine");
    assert_eq!(rows[2].umu_id, "umu-55150");
    assert_eq!(rows[3].title, "The \"Quoted\" Game");
    assert!(parse_database("nothing,here\n1,2").is_empty());
}

#[test]
fn titles_match_only_when_the_database_agrees() {
    let rows = parse_database(CSV);
    assert_eq!(
        id_for_title(&rows, "age of wonders").as_deref(),
        Some("umu-61500")
    );
    assert_eq!(
        id_for_title(&rows, "Warhammer 40000 Space Marine").as_deref(),
        Some("umu-55150")
    );
    // Two entries of one title with different ids: no guess.
    assert_eq!(id_for_title(&rows, "Twin"), None);
    assert_eq!(id_for_title(&rows, "Age of"), None);
    assert_eq!(id_for_title(&rows, "  "), None);
}

#[test]
fn suggests_titles_by_their_words() {
    let rows = parse_database(CSV);
    let found = suggestions(&rows, "wonders", 5);
    assert_eq!(found.len(), 1, "one per id");
    assert_eq!(found[0].umu_id, "umu-61500");
    let found = suggestions(&rows, "space marine", 5);
    assert_eq!(found[0].title, "Warhammer 40,000: Space Marine");
    assert!(suggestions(&rows, "", 5).is_empty());
    assert_eq!(suggestions(&rows, "twin", 1).len(), 1);
}

#[test]
fn the_users_choice_wins_then_the_store_then_steam_then_the_title() {
    let rows = parse_database(CSV);
    let rows = Some(rows.as_slice());
    let pick = |setting, store: Option<&str>, steam, title| {
        pick(setting, store.map(str::to_string), steam, title, rows)
    };
    assert_eq!(
        pick(" 1091500 ", Some("umu-9"), "7", "Age of Wonders"),
        Some(UmuMatch {
            id: "umu-1091500".into(),
            source: UmuSource::Setting
        })
    );
    assert_eq!(
        pick("", Some("umu-9"), "7", "Age of Wonders")
            .unwrap()
            .source,
        UmuSource::Store
    );
    assert_eq!(
        pick("", None, "7", "Age of Wonders"),
        Some(UmuMatch {
            id: "umu-7".into(),
            source: UmuSource::SteamApp
        })
    );
    assert_eq!(
        pick("", None, "", "Age of Wonders"),
        Some(UmuMatch {
            id: "umu-61500".into(),
            source: UmuSource::Title
        })
    );
    assert_eq!(pick("", None, "x", "Unknown"), None);
    assert_eq!(normalize_id("umu-abc").as_deref(), Some("umu-abc"));
    assert_eq!(normalize_id("two words"), None);
}

#[test]
fn the_database_is_kept_a_week() {
    let now = SystemTime::now();
    assert!(is_fresh(now - Duration::from_secs(3600), now));
    assert!(!is_fresh(now - Duration::from_secs(8 * 24 * 3600), now));
    // A clock set back keeps the copy.
    assert!(is_fresh(now + Duration::from_secs(60), now));
}

#[tokio::test]
async fn a_cached_database_is_read_without_the_network() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("umu-database.csv");
    std::fs::write(&file, CSV).unwrap();
    let (_, rows) = read_cached(&file, true).await.unwrap();
    assert_eq!(rows.len(), 6);
    clear_cache();
    assert!(DATABASE.lock().is_none());
    let (_, reloaded) = read_cached(&file, true).await.unwrap();
    assert_eq!(reloaded.len(), 6);
    assert!(
        read_cached(&dir.path().join("none.csv"), false)
            .await
            .is_none()
    );
}

#[test]
fn battlenet_fallback_maps_product_codes_and_rejects_invalid() {
    assert_eq!(battlenet_fallback_id("hsb").as_deref(), Some("umu-hsb"));
    assert_eq!(battlenet_fallback_id("  HSB  ").as_deref(), Some("umu-hsb"));
    assert_eq!(
        battlenet_fallback_id("fenris").as_deref(),
        Some("umu-fenris")
    );
    assert_eq!(battlenet_fallback_id("wow").as_deref(), Some("umu-wow"));
    assert_eq!(
        battlenet_fallback_id("wow_classic").as_deref(),
        Some("umu-wow_classic")
    );
    assert_eq!(
        battlenet_fallback_id("foo-bar").as_deref(),
        Some("umu-foo-bar")
    );
    assert_eq!(battlenet_fallback_id("d2lod").as_deref(), Some("umu-d2"));
    assert_eq!(battlenet_fallback_id(" D2LoD ").as_deref(), Some("umu-d2"));

    for invalid in [
        "",
        "   ",
        "wow classic",
        "../wow",
        "a/b",
        "a\\b",
        "hsb:1",
        "café",
    ] {
        assert_eq!(
            battlenet_fallback_id(invalid),
            None,
            "invalid code {invalid:?} must be rejected"
        );
    }
}

#[tokio::test]
async fn resolve_applies_battlenet_fallback_after_higher_precedence_sources() {
    let rows = Arc::new(parse_database(CSV));
    let empty = irori_settings_schema::GameSettings::default();

    // Fallback applies for Battle.net games when all 4 higher sources return None.
    for (app_name, expected) in [
        ("hsb", "umu-hsb"),
        ("fenris", "umu-fenris"),
        ("d2lod", "umu-d2"),
    ] {
        let id = GameId::new(Runner::BattleNet, app_name);
        let matched = resolve_with_sources(
            &id,
            "Unmatched Battle.net Game",
            &empty,
            || async { None },
            || async { Some(Arc::clone(&rows)) },
        )
        .await;
        assert_eq!(
            matched,
            Some(UmuMatch {
                id: expected.to_string(),
                source: UmuSource::Store,
            })
        );
    }

    // Non-Battle.net runners do not get the Battle.net fallback.
    let gog_id = GameId::new(Runner::Gog, "hsb");
    let gog_matched = resolve_with_sources(
        &gog_id,
        "Unmatched GOG Game",
        &empty,
        || async { None },
        || async { Some(Arc::clone(&rows)) },
    )
    .await;
    assert_eq!(gog_matched, None);

    // 1. User iroriUmuId takes precedence over everything including fallback.
    let bnet_hsb = GameId::new(Runner::BattleNet, "hsb");
    let user_settings = irori_settings_schema::GameSettings {
        umu_id: "umu-999999".to_string(),
        steam_app_id: "777".to_string(),
        ..Default::default()
    };
    let by_user = resolve_with_sources(
        &bnet_hsb,
        "Age of Wonders",
        &user_settings,
        || async { Some("umu-hook".to_string()) },
        || async { Some(Arc::clone(&rows)) },
    )
    .await;
    assert_eq!(
        by_user,
        Some(UmuMatch {
            id: "umu-999999".to_string(),
            source: UmuSource::Setting,
        })
    );

    // 2. Store hook (umu_api.php) beats steam_app_id, CSV title, and fallback.
    let steam_settings = irori_settings_schema::GameSettings {
        steam_app_id: "777".to_string(),
        ..Default::default()
    };
    let by_hook = resolve_with_sources(
        &bnet_hsb,
        "Age of Wonders",
        &steam_settings,
        || async { Some("umu-hook".to_string()) },
        || async { Some(Arc::clone(&rows)) },
    )
    .await;
    assert_eq!(
        by_hook,
        Some(UmuMatch {
            id: "umu-hook".to_string(),
            source: UmuSource::Store,
        })
    );

    // 3. Steam app id beats CSV title and fallback.
    let by_steam = resolve_with_sources(
        &bnet_hsb,
        "Age of Wonders",
        &steam_settings,
        || async { None },
        || async { Some(Arc::clone(&rows)) },
    )
    .await;
    assert_eq!(
        by_steam,
        Some(UmuMatch {
            id: "umu-777".to_string(),
            source: UmuSource::SteamApp,
        })
    );

    // 4. Unique title match in umu-database.csv beats Battle.net fallback.
    let by_csv = resolve_with_sources(
        &bnet_hsb,
        "Age of Wonders",
        &empty,
        || async { None },
        || async { Some(Arc::clone(&rows)) },
    )
    .await;
    assert_eq!(
        by_csv,
        Some(UmuMatch {
            id: "umu-61500".to_string(),
            source: UmuSource::Title,
        })
    );
}
