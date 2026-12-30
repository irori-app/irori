use super::*;
use reqwest::header::HeaderValue;

#[test]
fn rate_limit_triggers_on_429_or_zero_quota_and_respects_retry_after() {
    let mut h = HeaderMap::new();
    assert_eq!(parse_rate_limit_delay(StatusCode::OK, &h), None);

    h.insert("x-rl-hourly-remaining", HeaderValue::from_static("100"));
    assert_eq!(parse_rate_limit_delay(StatusCode::OK, &h), None);

    h.insert("x-rl-hourly-remaining", HeaderValue::from_static("0"));
    assert_eq!(
        parse_rate_limit_delay(StatusCode::OK, &h),
        Some(DEFAULT_COOLDOWN_SECS)
    );

    let mut h2 = HeaderMap::new();
    h2.insert("retry-after", HeaderValue::from_static("120"));
    assert_eq!(
        parse_rate_limit_delay(StatusCode::TOO_MANY_REQUESTS, &h2),
        Some(120)
    );

    let mut h3 = HeaderMap::new();
    h3.insert("x-rl-daily-remaining", HeaderValue::from_static("0"));
    h3.insert("retry-after", HeaderValue::from_static("99999"));
    assert_eq!(
        parse_rate_limit_delay(StatusCode::OK, &h3),
        Some(MAX_COOLDOWN_SECS)
    );
}

#[test]
fn parses_nexus_game_domain_and_avoids_sequel_mismatch() {
    let v = serde_json::json!({
        "data": {
            "games": {
                "nodes": [
                    { "name": "Final Fantasy VII Remake", "domainName": "finalfantasy7remake" },
                    { "name": "Dead Island", "domainName": "deadisland" }
                ]
            }
        }
    });
    assert_eq!(
        parse_game_domain(&v, "Final Fantasy VII Remake").as_deref(),
        Some("finalfantasy7remake")
    );
    assert_eq!(parse_game_domain(&v, "Dead Island 2"), None);
}

#[test]
fn a_series_prefix_is_dropped_when_looking_up_the_nexus_game() {
    let c = super::domain_candidates("The Elder Scrolls V: Skyrim Special Edition");
    assert!(c.iter().any(|x| x == "Skyrim Special Edition"), "{c:?}");
    assert_eq!(c[0], "The Elder Scrolls V: Skyrim Special Edition");
    let c = super::domain_candidates("Starfield");
    assert_eq!(c, ["Starfield"]);
}

#[test]
fn homm4_complete_never_emits_bare_edition_or_matches_wrong_nexus_game() {
    for title in [
        "Heroes of Might and Magic® 4: Complete",
        "Heroes of Might and Magic 4: Complete",
        "Heroes of Might and Magic IV: Complete",
        "Heroes of Might and Magic IV: Complete Edition",
    ] {
        let c = super::domain_candidates(title);
        assert!(
            !c.iter().any(|x| x.eq_ignore_ascii_case("complete")
                || x.eq_ignore_ascii_case("complete edition")),
            "bare edition candidate leaked for {title}: {c:?}"
        );
        assert!(
            c.iter().any(|x| x == "Heroes of Might and Magic 4"),
            "missing Arabic candidate for {title}: {c:?}"
        );
        assert!(
            c.iter().any(|x| x == "Heroes of Might and Magic IV"),
            "missing Roman candidate for {title}: {c:?}"
        );
        assert!(
            c.iter()
                .any(|x| x == "Heroes of Might & Magic 4" || x == "Heroes of Might & Magic IV"),
            "missing ampersand candidate for {title}: {c:?}"
        );
    }

    let wrong_games = serde_json::json!({
        "data": {
            "games": {
                "nodes": [
                    { "name": "A Completely Fictional Story About a...", "domainName": "acompletelyfictionalstory" },
                    { "name": "LEGO Star Wars: The Complete Saga", "domainName": "legostarwarsthecompletesaga" },
                    { "name": "Heroes of Might and Magic", "domainName": "heroesofmightandmagic" },
                    { "name": "Heroes of Might and Magic III", "domainName": "heroesofmightandmagic3" },
                    { "name": "Heroes of Might and Magic V", "domainName": "heroesofmightandmagic5" },
                    { "name": "Heroes of Might and Magic: Olden Era", "domainName": "hommoldenera" },
                    { "name": "Might and Magic", "domainName": "mightandmagic" },
                    { "name": "Heroes", "domainName": "heroes" }
                ]
            }
        }
    });
    for title in [
        "Heroes of Might and Magic® 4: Complete",
        "Heroes of Might and Magic 4: Complete",
        "Heroes of Might and Magic IV: Complete",
        "Heroes of Might and Magic IV",
        "Heroes of Might and Magic 4",
        "Heroes of Might & Magic IV",
    ] {
        assert_eq!(
            parse_game_domain(&wrong_games, title),
            None,
            "{title} must not match an unrelated game or another HoMM installment"
        );
    }

    // When HoMM4 IS present under any Roman/Arabic/ampersand variant, match it cleanly.
    for (node_name, domain) in [
        ("Heroes of Might and Magic IV", "heroesofmightandmagic4"),
        ("Heroes of Might and Magic 4", "heroesofmightandmagic4"),
        ("Heroes of Might & Magic IV", "heroesofmightandmagic4"),
        ("Heroes of Might & Magic 4", "heroesofmightandmagic4"),
    ] {
        let found = serde_json::json!({
            "data": {
                "games": {
                    "nodes": [
                        { "name": "Heroes of Might and Magic", "domainName": "heroesofmightandmagic" },
                        { "name": node_name, "domainName": domain }
                    ]
                }
            }
        });
        assert_eq!(
            parse_game_domain(&found, "Heroes of Might and Magic® 4: Complete").as_deref(),
            Some(domain),
            "expected match against {node_name}"
        );
        assert_eq!(
            parse_game_domain(&found, "Heroes of Might and Magic IV").as_deref(),
            Some(domain),
            "expected match against {node_name}"
        );
    }
}

#[test]
fn franchise_regression_matrix_preserves_editions_subtitles_and_installments() {
    let nodes = |entries: &[(&str, &str)]| {
        serde_json::json!({
            "data": {
                "games": {
                    "nodes": entries
                        .iter()
                        .map(|(name, domain)| serde_json::json!({
                            "name": name,
                            "domainName": domain,
                        }))
                        .collect::<Vec<_>>()
                }
            }
        })
    };

    // Final Fantasy VII vs Remake vs Rebirth vs Intergrade
    let ff = nodes(&[
        ("Final Fantasy VI", "finalfantasy6"),
        ("Final Fantasy VII", "finalfantasy7"),
        ("Final Fantasy VII Remake", "finalfantasy7remake"),
        ("Final Fantasy VII Rebirth", "finalfantasy7rebirth"),
    ]);
    assert_eq!(
        parse_game_domain(&ff, "FINAL FANTASY VII REMAKE INTERGRADE").as_deref(),
        Some("finalfantasy7remake")
    );
    assert_eq!(
        parse_game_domain(&ff, "Final Fantasy VII Remake").as_deref(),
        Some("finalfantasy7remake")
    );
    assert_eq!(
        parse_game_domain(&ff, "Final Fantasy VII").as_deref(),
        Some("finalfantasy7")
    );
    let ff_only_remake = nodes(&[("Final Fantasy VII Remake", "finalfantasy7remake")]);
    assert_eq!(
        parse_game_domain(&ff_only_remake, "Final Fantasy VII"),
        None
    );
    let ff_only_orig = nodes(&[("Final Fantasy VII", "finalfantasy7")]);
    assert_eq!(
        parse_game_domain(&ff_only_orig, "Final Fantasy VII Remake"),
        None
    );

    // Skyrim Special Edition beats base Skyrim even when base Skyrim appears first.
    let skyrim = nodes(&[
        ("Skyrim", "skyrim"),
        ("Skyrim Special Edition", "skyrimspecialedition"),
    ]);
    assert_eq!(
        parse_game_domain(&skyrim, "The Elder Scrolls V: Skyrim Special Edition").as_deref(),
        Some("skyrimspecialedition")
    );

    // The Witcher 3: Wild Hunt (+ Complete Edition) -> witcher3, beats hypothetical "Wild Hunt".
    let witcher = nodes(&[
        ("Wild Hunt", "wildhunt"),
        ("The Witcher", "witcher"),
        ("The Witcher 2", "witcher2"),
        ("The Witcher 3", "witcher3"),
    ]);
    assert_eq!(
        parse_game_domain(&witcher, "The Witcher 3: Wild Hunt").as_deref(),
        Some("witcher3")
    );
    assert_eq!(
        parse_game_domain(&witcher, "The Witcher 3: Wild Hunt - Complete Edition").as_deref(),
        Some("witcher3")
    );

    // Persona 5 Royal must not fall back to Persona 5.
    let persona_only_base = nodes(&[("Persona 5", "persona5")]);
    assert_eq!(
        parse_game_domain(&persona_only_base, "Persona 5 Royal"),
        None
    );
    let persona_both = nodes(&[
        ("Persona 5", "persona5"),
        ("Persona 5 Royal", "persona5royal"),
    ]);
    assert_eq!(
        parse_game_domain(&persona_both, "Persona 5 Royal").as_deref(),
        Some("persona5royal")
    );

    // Dark Souls II / III / Scholar of the First Sin
    let ds_only_1_and_3 = nodes(&[
        ("Dark Souls", "darksouls"),
        ("Dark Souls III", "darksouls3"),
    ]);
    assert_eq!(parse_game_domain(&ds_only_1_and_3, "Dark Souls II"), None);
    let ds_only_2 = nodes(&[("Dark Souls 2", "darksouls2")]);
    assert_eq!(parse_game_domain(&ds_only_2, "Dark Souls III"), None);
    assert_eq!(
        parse_game_domain(&ds_only_2, "Dark Souls II").as_deref(),
        Some("darksouls2")
    );
    assert_eq!(
        parse_game_domain(&ds_only_2, "Dark Souls II: Scholar of the First Sin").as_deref(),
        Some("darksouls2")
    );

    // Grand Theft Auto IV: The Complete Edition
    let gta = nodes(&[
        (
            "A Completely Fictional Story About a...",
            "acompletelyfictionalstory",
        ),
        ("Grand Theft Auto", "gta"),
        ("Grand Theft Auto V", "gta5"),
        ("Grand Theft Auto IV", "gta4"),
    ]);
    assert_eq!(
        parse_game_domain(&gta, "Grand Theft Auto IV: The Complete Edition").as_deref(),
        Some("gta4")
    );
    let gta_cands = super::domain_candidates("Grand Theft Auto IV: The Complete Edition");
    assert!(
        !gta_cands
            .iter()
            .any(|x| x.eq_ignore_ascii_case("the complete edition")
                || x.eq_ignore_ascii_case("complete edition")),
        "{gta_cands:?}"
    );

    // Civilization VI (with or without "Sid Meier's")
    let civ = nodes(&[
        ("Civilization V", "civilization5"),
        ("Civilization VI", "civilization6"),
        ("Civilization VII", "civilization7"),
    ]);
    assert_eq!(
        parse_game_domain(&civ, "Sid Meier's Civilization VI").as_deref(),
        Some("civilization6")
    );
    assert_eq!(
        parse_game_domain(&civ, "Civilization VI").as_deref(),
        Some("civilization6")
    );
    let civ_only_5 = nodes(&[("Civilization V", "civilization5")]);
    assert_eq!(parse_game_domain(&civ_only_5, "Civilization VI"), None);

    // Fallout: New Vegas vs Fallout / Fallout 4
    let fallout_nv = nodes(&[
        ("Fallout", "fallout"),
        ("Fallout 4", "fallout4"),
        ("Fallout New Vegas", "newvegas"),
    ]);
    assert_eq!(
        parse_game_domain(&fallout_nv, "Fallout: New Vegas").as_deref(),
        Some("newvegas")
    );
    assert_eq!(
        parse_game_domain(&fallout_nv, "Fallout").as_deref(),
        Some("fallout")
    );
    let fallout_only_1 = nodes(&[("Fallout", "fallout")]);
    assert_eq!(
        parse_game_domain(&fallout_only_1, "Fallout: New Vegas"),
        None
    );
    let fallout_only_nv = nodes(&[("Fallout New Vegas", "newvegas")]);
    assert_eq!(parse_game_domain(&fallout_only_nv, "Fallout"), None);
}

#[tokio::test]
async fn resolve_game_domain_rejects_unrelated_complete_games_and_finds_variant() {
    use irori_test_server::{Resp, TestServer};

    // Case 1: HoMM4 does not exist on Nexus; unrelated "Complete" and other HoMM games are returned.
    let miss_server = TestServer::start(|req| {
        let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        let name = body["variables"]["name"].as_str().unwrap_or_default();
        assert!(
            !name.eq_ignore_ascii_case("complete"),
            "must never query Nexus with bare 'Complete'"
        );
        Resp::json(serde_json::json!({
            "data": {
                "games": {
                    "nodes": [
                        { "name": "A Completely Fictional Story About a...", "domainName": "acompletelyfictionalstory" },
                        { "name": "Heroes of Might and Magic", "domainName": "heroesofmightandmagic" },
                        { "name": "Heroes of Might and Magic III", "domainName": "heroesofmightandmagic3" },
                        { "name": "Heroes of Might and Magic V", "domainName": "heroesofmightandmagic5" }
                    ]
                }
            }
        }))
    });
    let res = resolve_game_domain(
        &miss_server.base(),
        "Heroes of Might and Magic® 4: Complete",
    )
    .await
    .unwrap();
    assert_eq!(res, None);

    // Case 2: Nexus only returns HoMM4 when queried with Roman numeral + ampersand.
    let hit_server = TestServer::start(|req| {
        let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        let name = body["variables"]["name"].as_str().unwrap_or_default();
        if name == "Heroes of Might & Magic IV" {
            Resp::json(serde_json::json!({
                "data": {
                    "games": {
                        "nodes": [
                            { "name": "Heroes of Might & Magic IV", "domainName": "heroesofmightandmagic4" }
                        ]
                    }
                }
            }))
        } else {
            Resp::json(serde_json::json!({ "data": { "games": { "nodes": [] } } }))
        }
    });
    let res = resolve_game_domain(&hit_server.base(), "Heroes of Might and Magic® 4: Complete")
        .await
        .unwrap();
    assert_eq!(res.as_deref(), Some("heroesofmightandmagic4"));
}
