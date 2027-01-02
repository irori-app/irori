use super::*;

#[test]
fn title_cleaning() {
    assert_eq!(
        clean_title("Tom Clancy's: R6™ <Siege>!"),
        "Tom Clancys R6 Siege"
    );
    assert_eq!(clean_title("Game© 2024™ Edition®"), "Game 2024 Edition");
    assert_eq!(
        clean_title("S.T.A.L.K.E.R. - Shadow"),
        "S.T.A.L.K.E.R. - Shadow"
    );
}

#[test]
fn steam_id_preference() {
    let mut info = WikiInfo {
        pcgamingwiki: Some(PcGamingWikiInfo {
            steam_id: "2".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(info.steam_app_id(), Some("2"));
    info.gamesdb_steam_id = Some("1".into());
    assert_eq!(info.steam_app_id(), Some("1"));
    info.gamesdb_steam_id = Some(String::new());
    assert_eq!(info.steam_app_id(), Some("2"));
    // The user's link wins, and "none" means none.
    info.steam_link = Some("620".into());
    assert_eq!(info.steam_app_id(), Some("620"));
    assert_eq!(info.found_steam_app_id(), Some("2"));
    info.steam_link = Some(STEAM_NONE.into());
    assert_eq!(info.steam_app_id(), None);
}

#[test]
fn answers_read_before_pc_facts_are_asked_again() {
    let old: WikiInfo =
        serde_json::from_value(serde_json::json!({"pcgamingwiki": {"page_id": 1}})).unwrap();
    assert!(!is_current(&old));
    let new = WikiInfo {
        pcgamingwiki: Some(pcgamingwiki::parse_wikitext(1, "")),
        ..Default::default()
    };
    assert!(is_current(&new));
    assert!(is_current(&WikiInfo::default()), "no page at all");
}

#[test]
fn wiki_info_json_roundtrip() {
    let info = WikiInfo {
        steam: Some(SteamCompat {
            protondb: Some(ProtonDbTier::Gold),
            steam_deck: Some(SteamDeckCompat::Playable),
        }),
        umu_id: Some("umu-1".into()),
        ..Default::default()
    };
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["steam"]["protondb"], "gold");
    assert_eq!(json["steam"]["steam_deck"], "playable");
    assert_eq!(serde_json::from_value::<WikiInfo>(json).unwrap(), info);
}

#[test]
fn store_ids_from_game() {
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "1".into(),
        extra: Some(irori_core::ExtraInfo {
            store_url: Some("https://www.gog.com/game/x".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let ids = StoreIds::of(&game);
    assert_eq!(ids.store_url.as_deref(), Some("https://www.gog.com/game/x"));
    assert!(cache_file(&ids).ends_with("wiki/gog-1.json"));
    // Each choice reads its own answer.
    let linked = StoreIds {
        steam_link: Some("620".into()),
        ..ids.clone()
    };
    assert!(cache_file(&linked).ends_with("wiki/gog-1-steam620.json"));
    let guessed = StoreIds {
        steam_guess: Some("400".into()),
        ..ids
    };
    assert!(cache_file(&guessed).ends_with("wiki/gog-1-guess400.json"));
}

#[test]
fn steam_search_normalizes_windows_folder_separators() {
    assert_eq!(
        steam_search_query("Shambles - Sons of Apocalypse"),
        "Shambles Sons of Apocalypse"
    );
}

#[test]
fn strips_edition_and_key_suffixes() {
    assert_eq!(
        strip_edition_suffix("Fallout 4: Game of the Year Edition"),
        "Fallout 4"
    );
    assert_eq!(
        strip_edition_suffix("The Elder Scrolls III: Morrowind GOTY Edition"),
        "The Elder Scrolls III: Morrowind"
    );
    assert_eq!(
        strip_edition_suffix("Dwarven Realms (Steam) Key"),
        "Dwarven Realms"
    );
    assert_eq!(
        strip_edition_suffix("The Elder Scrolls V: Skyrim Special Edition"),
        "The Elder Scrolls V: Skyrim"
    );
    assert_eq!(
        strip_edition_suffix("The Elder Scrolls IV: Oblivion - Game of the Year Edition Deluxe"),
        "The Elder Scrolls IV: Oblivion"
    );
    assert_eq!(
        strip_edition_suffix("Heroes of Might and Magic 3: Complete"),
        "Heroes of Might and Magic 3"
    );
    assert_eq!(
        strip_edition_suffix("The Wardrobe - Complete Bundle"),
        "The Wardrobe"
    );
    assert_eq!(strip_edition_suffix("Fallout Franchise Bundle"), "Fallout");
}

#[test]
fn parses_steam_storesearch_and_builds_public_cdn_artwork_urls() {
    let payload = serde_json::json!({
        "total": 3,
        "items": [
            {"id": 570, "name": "Dota 2"},
            {"id": 570, "name": "Dota 2"},
            {"id": 1245620, "name": "  ELDEN RING  "},
            {"id": 999, "name": "   "},
            {"name": "Missing id"}
        ]
    });
    let matches = parse_steam_storesearch(&payload);
    assert_eq!(matches.len(), 2);
    assert_eq!(matches[0].app_id, 570);
    assert_eq!(matches[0].name, "Dota 2");
    assert_eq!(
        matches[0].cover_url,
        "https://cdn.cloudflare.steamstatic.com/steam/apps/570/library_600x900_2x.jpg"
    );
    assert_eq!(
        matches[0].hero_url,
        "https://cdn.cloudflare.steamstatic.com/steam/apps/570/library_hero.jpg"
    );
    assert_eq!(
        matches[0].header_url,
        "https://cdn.cloudflare.steamstatic.com/steam/apps/570/header.jpg"
    );
    assert_eq!(matches[1].app_id, 1245620);
    assert_eq!(matches[1].name, "ELDEN RING");
    assert!(parse_steam_storesearch(&serde_json::json!({})).is_empty());
}

#[test]
fn subtitle_prefix_and_base_candidates_handle_colons_before_cleaning() {
    assert_eq!(
        subtitle_prefix("AK-xolotl: Together").as_deref(),
        Some("AK-xolotl")
    );
    assert_eq!(
        subtitle_prefix("Shambles - Sons of Apocalypse").as_deref(),
        Some("Shambles")
    );
    // Too-short prefixes are ignored to avoid noisy matches.
    assert_eq!(subtitle_prefix("X: Rebirth"), None);
    assert_eq!(
        base_game_candidates("AK-xolotl: Together"),
        vec!["AK-xolotl".to_string()]
    );
    assert_eq!(
        base_game_candidates("Fallout 4: Game of the Year Edition"),
        vec!["Fallout 4".to_string()]
    );
}

#[test]
fn steam_search_match_avoids_false_positives_and_matches_subtitles() {
    let items = vec![
        serde_json::json!({"id": 999999, "name": "3"}),
        serde_json::json!({"id": 999998, "name": "3 out"}),
        serde_json::json!({"id": 888888, "name": "Fall"}),
        serde_json::json!({"id": 777777, "name": "Shalom"}),
        serde_json::json!({"id": 2594170, "name": "AK-xolotl Soundtrack"}),
        serde_json::json!({"id": 1479140, "name": "AK-xolotl"}),
    ];
    assert_eq!(pick_steam_search_match(&items, "3 out of 10"), None);
    assert_eq!(pick_steam_search_match(&items, "Fall Guys"), None);
    assert_eq!(pick_steam_search_match(&items, "Halo"), None);
    assert_eq!(
        pick_steam_search_match(&items, "AK-xolotl: Together").as_deref(),
        Some("1479140")
    );
    assert_eq!(
        pick_steam_search_match(&items, "AK-xolotl").as_deref(),
        Some("1479140")
    );
    // Steam returning the subtitled title when searching by base title.
    let subtitled = vec![
        serde_json::json!({"id": 2594170, "name": "AK-xolotl Soundtrack"}),
        serde_json::json!({"id": 1479140, "name": "AK-xolotl: Together"}),
    ];
    assert_eq!(
        pick_steam_search_match(&subtitled, "AK-xolotl").as_deref(),
        Some("1479140")
    );
    assert_eq!(
        pick_steam_search_match(&subtitled, "AK-xolotl: Together").as_deref(),
        Some("1479140")
    );
}

#[test]
fn negative_compat_cache_persists_when_steam_search_confirms_miss() {
    // Explicit STEAM_NONE always persists.
    assert!(should_cache_missing_steam_id(true, false));
    // Steam store search returned Ok(None) even if PCGamingWiki returned 403 -> persists.
    assert!(should_cache_missing_steam_id(false, true));
    // Steam store search itself failed transiently (offline/5xx) -> does not poison cache.
    assert!(!should_cache_missing_steam_id(false, false));
}

#[tokio::test]
async fn compat_cache_persists_positive_and_negative_results() {
    let tmp = tempfile::tempdir().unwrap();
    irori_core::Paths::init(irori_core::Paths::under(tmp.path()));

    let epic_excl = StoreIds {
        runner: Runner::Legendary,
        app_name: "three-out-of-ten-compat-test".into(),
        store_url: None,
        hltb_id: None,
        release_year: None,
        steam_link: Some(STEAM_NONE.into()),
        steam_guess: None,
        platform: None,
    };
    forget(&epic_excl).await;
    assert_eq!(cached_compat(&epic_excl).await, None);
    // Explicit STEAM_NONE resolves locally without network and writes negative cache.
    assert_eq!(fetch_compat("3 out of 10", &epic_excl).await, None);
    assert_eq!(cached_compat(&epic_excl).await, Some(None));
    assert!(compat_cache_file(&epic_excl).exists());
    forget(&epic_excl).await;

    // Plain StoreIds use `compat/{runner}-{app}.json` and read back cleanly.
    let plain = StoreIds {
        runner: Runner::Legendary,
        app_name: "ak-xolotl-compat-test".into(),
        store_url: None,
        hltb_id: None,
        release_year: None,
        steam_link: None,
        steam_guess: None,
        platform: None,
    };
    forget(&plain).await;
    assert!(compat_cache_file(&plain).ends_with("compat/legendary-ak-xolotl-compat-test.json"));
    let compat = SteamCompat {
        protondb: Some(ProtonDbTier::Platinum),
        steam_deck: Some(SteamDeckCompat::Verified),
    };
    util::cache_write(&compat_cache_file(&plain), &Some(compat.clone()))
        .await
        .unwrap();
    assert_eq!(cached_compat(&plain).await, Some(Some(compat.clone())));
    assert_eq!(
        fetch_compat("AK-xolotl: Together", &plain).await,
        Some(compat.clone())
    );

    // `forget` clears the dedicated compat cache file too.
    forget(&plain).await;
    assert_eq!(cached_compat(&plain).await, None);

    // Existing `wiki::cached` steam compat is picked up without touching `compat/`.
    let wiki = WikiInfo {
        steam: Some(compat.clone()),
        ..Default::default()
    };
    util::cache_write(&cache_file(&plain), &wiki).await.unwrap();
    assert_eq!(cached_compat(&plain).await, Some(Some(compat)));
    forget(&plain).await;
}

#[tokio::test]
async fn unlinked_psn_skips_pc_compat_and_invalidates_stale_pcgw_cache() {
    let tmp = tempfile::tempdir().unwrap();
    irori_core::Paths::init(irori_core::Paths::under(tmp.path()));

    let psn = StoreIds {
        runner: Runner::Psn,
        app_name: "PPSA08329_00".into(),
        store_url: None,
        hltb_id: Some(HLTB_NONE.into()),
        release_year: None,
        steam_link: None,
        steam_guess: None,
        platform: Some("PlayStation 5".into()),
    };

    // Unlinked PSN resolves locally with zero network calls and no compat badge.
    assert_eq!(cached_compat(&psn).await, Some(None));
    assert_eq!(fetch_compat("God of War", &psn).await, None);
    assert!(!compat_cache_file(&psn).exists());

    // Pre-fix cached WikiInfo containing PCGamingWiki data is invalidated for unlinked PSN.
    let stale = WikiInfo {
        pcgamingwiki: Some(PcGamingWikiInfo {
            page_id: 99,
            steam_id: "1593500".into(),
            version: pcgamingwiki::PARSE_VERSION,
            ..Default::default()
        }),
        steam: Some(SteamCompat {
            protondb: Some(ProtonDbTier::Gold),
            steam_deck: Some(SteamDeckCompat::Verified),
        }),
        ..Default::default()
    };
    util::cache_write(&cache_file(&psn), &stale).await.unwrap();
    assert_eq!(cached_compat(&psn).await, Some(None));

    let fresh = game_info_with_igdb("God of War", &psn, None).await.unwrap();
    assert!(fresh.pcgamingwiki.is_none());
    assert!(fresh.steam.is_none());
    assert!(fresh.howlongtobeat.is_none());
}

#[test]
fn known_steam_id_uses_explicit_link_or_native_steam_app_name() {
    let steam_native = StoreIds {
        runner: Runner::Steam,
        app_name: "1091500".into(),
        store_url: None,
        hltb_id: None,
        release_year: None,
        steam_link: None,
        steam_guess: None,
        platform: None,
    };
    assert_eq!(known_steam_id(&steam_native).as_deref(), Some("1091500"));

    let linked_gog = StoreIds {
        runner: Runner::Gog,
        app_name: "1207658924".into(),
        store_url: None,
        hltb_id: None,
        release_year: None,
        steam_link: Some("292030".into()),
        steam_guess: None,
        platform: None,
    };
    assert_eq!(known_steam_id(&linked_gog).as_deref(), Some("292030"));

    let explicit_none = StoreIds {
        steam_link: Some(STEAM_NONE.into()),
        ..steam_native.clone()
    };
    assert_eq!(known_steam_id(&explicit_none), None);

    let unlinked_gog = StoreIds {
        steam_link: None,
        ..linked_gog
    };
    assert_eq!(known_steam_id(&unlinked_gog), None);
}

#[test]
fn steam_locale_maps_ui_languages_to_store_language_and_country() {
    assert_eq!(steam_locale("zh_Hans"), ("schinese", "CN"));
    assert_eq!(steam_locale("zh-CN"), ("schinese", "CN"));
    assert_eq!(steam_locale("zh_Hant"), ("tchinese", "TW"));
    assert_eq!(steam_locale("ja"), ("japanese", "JP"));
    assert_eq!(steam_locale("ko"), ("koreana", "KR"));
    assert_eq!(steam_locale("pt_BR"), ("brazilian", "BR"));
    assert_eq!(steam_locale("en"), ("english", "US"));
    assert_eq!(steam_locale(""), ("english", "US"));
}

#[tokio::test]
async fn steam_artwork_search_uses_ui_locale_and_falls_back_to_english() {
    use irori_test_server::{Resp, TestServer};

    let server = TestServer::start(|req| {
        if !req.path.starts_with("/api/storesearch/?") {
            return Resp::status(404);
        }
        let query = req.path.split_once('?').map(|(_, q)| q).unwrap_or("");
        let params: std::collections::HashMap<_, _> =
            url::form_urlencoded::parse(query.as_bytes()).collect();
        let term = params.get("term").map(|s| s.as_ref()).unwrap_or("");
        let lang = params.get("l").map(|s| s.as_ref()).unwrap_or("");
        let cc = params.get("cc").map(|s| s.as_ref()).unwrap_or("");
        if term == "无限暖暖" && lang == "schinese" && cc == "CN" {
            Resp::json(serde_json::json!({
                "total": 1,
                "items": [{"id": 3164330, "name": "无限暖暖"}]
            }))
        } else if term == "Region Locked Game" && lang == "english" && cc == "US" {
            Resp::json(serde_json::json!({
                "total": 1,
                "items": [{"id": 424242, "name": "Region Locked Game"}]
            }))
        } else {
            Resp::json(serde_json::json!({"total": 0, "items": []}))
        }
    });

    let cn_matches = search_steam_artwork_at(&server.base(), "无限暖暖", "zh_Hans")
        .await
        .unwrap();
    assert_eq!(cn_matches.len(), 1);
    assert_eq!(cn_matches[0].app_id, 3164330);
    assert_eq!(cn_matches[0].name, "无限暖暖");

    // When localized storesearch returns empty, falls back to English/US.
    let fallback_matches = search_steam_artwork_at(&server.base(), "Region Locked Game", "zh_Hans")
        .await
        .unwrap();
    assert_eq!(fallback_matches.len(), 1);
    assert_eq!(fallback_matches[0].app_id, 424242);
}

#[tokio::test]
async fn resolve_steam_artwork_in_returns_localized_assets_and_handles_country_fallback() {
    use irori_test_server::{Resp, TestServer};

    let server = TestServer::start(|req| {
        if !req.path.starts_with("/IStoreBrowseService/GetItems/v1/?") {
            return Resp::status(404);
        }
        let query = req.path.split_once('?').map(|(_, q)| q).unwrap_or("");
        let input_str = url::form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == "input_json")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default();
        let input: serde_json::Value = serde_json::from_str(&input_str).unwrap();
        let appid = input["ids"][0]["appid"].as_u64().unwrap_or(0);
        let lang = input["context"]["language"].as_str().unwrap_or("");
        let cc = input["context"]["country_code"].as_str().unwrap_or("");

        if appid == 3164330 && lang == "schinese" && cc == "CN" {
            Resp::json(serde_json::json!({
                "response": {
                    "store_items": [{
                        "appid": 3164330,
                        "name": "无限暖暖",
                        "assets": {
                            "asset_url_format": "steam/apps/3164330/${FILENAME}?t=1",
                            "library_capsule_2x": "abc/library_capsule_schinese_2x.jpg",
                            "library_hero_2x": "def/library_hero_schinese_2x.jpg",
                            "header_2x": "ghi/header_schinese_2x.jpg"
                        }
                    }]
                }
            }))
        } else if appid == 777777 && lang == "schinese" && cc == "US" {
            // Hidden under CN, but localized assets still resolve under US.
            Resp::json(serde_json::json!({
                "response": {
                    "store_items": [{
                        "appid": 777777,
                        "name": "中文测试",
                        "assets": {
                            "asset_url_format": "steam/apps/777777/${FILENAME}",
                            "library_capsule": "c/library_capsule_schinese.jpg",
                            "library_hero": "h/library_hero_schinese.jpg",
                            "header": "e/header_schinese.jpg"
                        }
                    }]
                }
            }))
        } else {
            Resp::json(serde_json::json!({"response": {"store_items": []}}))
        }
    });

    let art = resolve_steam_artwork_at(&server.base(), 3164330, "zh_Hans").await;
    assert_eq!(art.name.as_deref(), Some("无限暖暖"));
    assert!(
        art.cover_url
            .ends_with("abc/library_capsule_schinese_2x.jpg?t=1")
    );
    assert!(
        art.hero_url
            .ends_with("def/library_hero_schinese_2x.jpg?t=1")
    );
    assert!(art.header_url.ends_with("ghi/header_schinese_2x.jpg?t=1"));

    let fallback = resolve_steam_artwork_at(&server.base(), 777777, "zh_Hans").await;
    assert_eq!(fallback.name.as_deref(), Some("中文测试"));
    assert!(
        fallback
            .cover_url
            .ends_with("c/library_capsule_schinese.jpg")
    );
    assert!(fallback.hero_url.ends_with("h/library_hero_schinese.jpg"));
    assert!(fallback.header_url.ends_with("e/header_schinese.jpg"));
}

#[test]
fn steam_search_match_treats_and_and_ampersand_as_equivalent() {
    let items = vec![
        serde_json::json!({"id": 1607680, "name": "Bread & Fred"}),
        serde_json::json!({"id": 261550, "name": "Mount & Blade II: Bannerlord"}),
    ];
    assert_eq!(
        pick_steam_search_match(&items, "Bread and Fred").as_deref(),
        Some("1607680")
    );
    assert_eq!(
        pick_steam_search_match(&items, "Mount and Blade II: Bannerlord").as_deref(),
        Some("261550")
    );
    assert_eq!(
        alternate_conjunction_title("Bread and Fred").as_deref(),
        Some("Bread & Fred")
    );
    assert_eq!(
        alternate_conjunction_title("Bread & Fred").as_deref(),
        Some("Bread and Fred")
    );
}

#[tokio::test]
async fn resolve_protondb_batch_marks_transient_errors_for_retry() {
    let items = vec![
        ProtonDbLookup {
            key: "steam-ok".into(),
            title: "Forza Horizon 5".into(),
            gog_id: None,
            steam_app_id: Some("1551360".into()),
        },
        ProtonDbLookup {
            key: "steam-rate-limited".into(),
            title: "Forza Horizon 5 Retry".into(),
            gog_id: None,
            steam_app_id: Some("999001".into()),
        },
        ProtonDbLookup {
            key: "steam-pending".into(),
            title: "NBA 2K27".into(),
            gog_id: None,
            steam_app_id: Some("999002".into()),
        },
    ];
    let res = resolve_protondb_batch_with(items, |id| async move {
        match id.as_str() {
            "1551360" => Ok(Some(ProtonDbTier::Gold)),
            "999001" => Err(anyhow::anyhow!("HTTP 429 rate limited")),
            _ => Ok(None),
        }
    })
    .await;
    assert_eq!(res.tiers.get("1551360"), Some(&ProtonDbTier::Gold));
    assert_eq!(res.retry_keys, vec!["steam-rate-limited"]);
    assert!(res.resolved_steam_ids.contains_key("steam-pending"));
    assert!(!res.tiers.contains_key("steam-pending"));
}

#[tokio::test]
async fn steam_store_hashed_art_extracts_logo_and_valid_community_icon() {
    use irori_test_server::{Resp, TestServer};

    let server = TestServer::start(|_| {
        Resp::json(serde_json::json!({
            "response": {
                "store_items": [{
                    "name": "Portal 2",
                    "assets": {
                        "asset_url_format": "steam/apps/620/${FILENAME}",
                        "library_capsule_2x": "capsule_2x.jpg",
                        "library_hero_2x": "hero_2x.jpg",
                        "header": "header.jpg",
                        "library_logo_2x": "logo_2x.png",
                        "community_icon": "a1b2c3d4e5f67890"
                    }
                }]
            }
        }))
    });
    let art = steam_store_hashed_art_at(&server.url(""), "620", "english", "US")
        .await
        .expect("resolved steam art");
    assert_eq!(art.name.as_deref(), Some("Portal 2"));
    assert_eq!(
        art.logo_url.as_deref(),
        Some("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/620/logo_2x.png")
    );
    assert_eq!(
        art.icon_url.as_deref(),
        Some(
            "https://shared.akamai.steamstatic.com/community_assets/images/apps/620/a1b2c3d4e5f67890.jpg"
        )
    );

    // Path-traversal or malformed community_icon hashes are rejected.
    let bad = TestServer::start(|_| {
        Resp::json(serde_json::json!({
            "response": {
                "store_items": [{
                    "name": "Portal 2",
                    "assets": {
                        "asset_url_format": "steam/apps/620/${FILENAME}",
                        "library_capsule": "capsule.jpg",
                        "community_icon": "../../evil"
                    }
                }]
            }
        }))
    });
    let art = steam_store_hashed_art_at(&bad.url(""), "620", "english", "US")
        .await
        .expect("resolved steam art");
    assert_eq!(art.icon_url, None);
    assert_eq!(art.logo_url, None);
}

#[test]
fn protondb_and_deck() {
    use super::sources::*;
    use serde_json::json;
    assert_eq!(
        parse_protondb(&json!({"tier": "platinum"})),
        Some(ProtonDbTier::Platinum)
    );
    assert_eq!(
        parse_protondb(&json!({"tier": "Gold"})),
        Some(ProtonDbTier::Gold)
    );
    assert_eq!(
        parse_protondb(&json!({"tier": "weird"})),
        Some(ProtonDbTier::Unknown)
    );
    assert_eq!(parse_protondb(&json!({})), None);
    assert_eq!(
        parse_deck(&json!({"success": 1, "results": {"resolved_category": 3}})),
        Some(SteamDeckCompat::Verified)
    );
    assert_eq!(parse_deck(&json!({"results": {}})), None);
}

#[test]
fn gamesdb_and_umu() {
    use super::sources::*;
    use serde_json::json;
    let j = json!({"game": {"releases": [
        {"platform_id": "gog", "external_id": "1"},
        {"platform_id": "steam", "external_id": "1091500"}]}});
    assert_eq!(parse_gamesdb(&j).as_deref(), Some("1091500"));
    assert_eq!(parse_gamesdb(&json!({"game": {"releases": []}})), None);
    assert_eq!(
        parse_umu(&json!([{"title": "x", "umu_id": "umu-1091500"}])).as_deref(),
        Some("umu-1091500")
    );
    assert_eq!(parse_umu(&json!([])), None);
    assert_eq!(gamesdb_store(&Runner::Sideload), None);
    assert_eq!(umu_store(&Runner::Legendary), Some("egs"));
    assert_eq!(umu_store(&Runner::BattleNet), Some("battlenet"));
}

#[tokio::test]
async fn resolve_hltb_with_igdb_falls_back_on_error_or_none_and_preserves_hltb_wins() {
    use irori_test_server::{Resp, TestServer};

    let server = TestServer::start(|req| match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/token") => Resp::json(serde_json::json!({
            "access_token": "tok-1",
            "expires_in": 5_000_000,
            "token_type": "bearer"
        })),
        ("POST", "/v4/games") => Resp::json(serde_json::json!([{
            "id": 1942,
            "name": "Hades"
        }])),
        ("POST", "/v4/game_time_to_beats") => {
            let body = String::from_utf8_lossy(&req.body);
            if body.contains("where game_id = 1942;") {
                Resp::json(serde_json::json!([{
                    "hastily": 72000,
                    "normally": 144000,
                    "completely": 324000,
                    "count": 15
                }]))
            } else {
                Resp::json(serde_json::json!([]))
            }
        }
        _ => Resp::status(404),
    });

    let igdb_client = crate::igdb::Client::with_endpoints(
        crate::igdb::Credentials::new("cid", "csec").unwrap(),
        crate::igdb::Endpoints {
            token: server.url("/token"),
            api: server.url("/v4"),
        },
        Duration::from_millis(1),
    );
    let dir = tempfile::tempdir().unwrap();
    let fb = IgdbFallback {
        client: &igdb_client,
        cache_dir: dir.path(),
        lookup: crate::igdb::Lookup {
            runner: Runner::Steam,
            app_name: "1145360".into(),
            title: "Hades".into(),
            release_year: None,
            platforms: Vec::new(),
            steam_app_id: None,
            chosen: None,
        },
    };

    // 1. Live HLTB result wins without calling IGDB.
    let live = HowLongToBeat {
        minutes: [600, 1200, 1800],
        main_story: 10,
        main_extra: 20,
        completionist: 30,
        ..Default::default()
    };
    let kept = resolve_hltb_with_igdb(Ok(Some(live.clone())), Some(&fb), None)
        .await
        .unwrap();
    assert_eq!(kept, Some(live));
    assert!(server.requests().is_empty());

    // 2. When HLTB errors (e.g. Fastly Client Challenge), IGDB fallback supplies times.
    let from_err = resolve_hltb_with_igdb(
        Err(anyhow::anyhow!("missing __NEXT_DATA__")),
        Some(&fb),
        None,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(from_err.minutes, [1200, 2400, 5400]);
    assert_eq!(
        (
            from_err.main_story,
            from_err.main_extra,
            from_err.completionist
        ),
        (20, 40, 90)
    );
    assert_eq!(from_err.game_web_link, None);

    // 3. When HLTB returns Ok(None), IGDB fallback also supplies times (from cache now).
    let reqs_before = server.requests().len();
    let from_none = resolve_hltb_with_igdb(Ok(None), Some(&fb), None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(from_none.minutes, [1200, 2400, 5400]);
    assert_eq!(server.requests().len(), reqs_before);

    // 4. When IGDB has no match/times and HLTB errored, the original HLTB Err is preserved
    // so callers never overwrite cached wiki times with None.
    let miss_fb = IgdbFallback {
        client: &igdb_client,
        cache_dir: dir.path(),
        lookup: crate::igdb::Lookup {
            runner: Runner::Steam,
            app_name: "99999".into(),
            title: "Unmatched Game".into(),
            release_year: None,
            platforms: Vec::new(),
            steam_app_id: None,
            chosen: Some(crate::igdb::IGDB_NONE.into()),
        },
    };
    assert!(
        resolve_hltb_with_igdb(
            Err(anyhow::anyhow!("missing __NEXT_DATA__")),
            Some(&miss_fb),
            None,
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn partial_times_survive_for_offline_reads_without_suppressing_wiki_retries() {
    let tmp = Box::leak(Box::new(tempfile::tempdir().unwrap()));
    irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
    let ids = StoreIds::of(&GameInfo {
        runner: Some(Runner::Steam),
        app_name: "partial-hltb-test".into(),
        ..Default::default()
    });
    let times = HowLongToBeat {
        minutes: [90, 120, 180],
        ..Default::default()
    };
    cache_partial_times(&ids, &times).await;
    cache_partial_times(&ids, &HowLongToBeat::default()).await;
    let offline = cached(&ids).await.unwrap();
    assert_eq!(offline.howlongtobeat.as_ref(), Some(&times));
    let retry = lookup_cache(&ids).await.unwrap();
    assert!(retry.partial);
    assert_eq!(retry.info.howlongtobeat.as_ref(), Some(&times));

    let other = StoreIds {
        hltb_id: Some(HLTB_NONE.into()),
        ..ids.clone()
    };
    assert!(cached(&other).await.is_none());

    // A complete entry in the original format ends the retry cycle.
    util::cache_write(&cache_file(&ids), &*offline)
        .await
        .unwrap();
    assert!(!lookup_cache(&ids).await.unwrap().partial);
    forget(&ids).await;
    assert!(cached(&ids).await.is_none());
}
