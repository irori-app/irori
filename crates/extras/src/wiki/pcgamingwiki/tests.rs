use super::*;

const WIKITEXT: &str = "{{Infobox game\n|steam appid  = 1091500\n|hltb         = 2127\n\
|direct3d versions      = 12, 11\n}}\n{{Infobox game/row/reception|Metacritic|cyberpunk-2077|86}}\n\
{{Infobox game/row/reception|OpenCritic|8525/cyberpunk-2077|89}}\n{{Infobox game/row/reception|IGDB|cyberpunk-2077|84}}\n\
{{Infobox game/row/taxonomy/genres | Action, RPG, Open world }}\n\
{{Infobox game/row/date|Windows|December 10, 2020}}\n{{Infobox game/row/date|OS X|TBA}}\n";

#[test]
fn automatic_scores_require_a_confident_match() {
    let mut page = parse_wikitext(7, WIKITEXT);
    assert!(!matches_score_page(&page, true, Some(123), None));
    assert!(matches_score_page(&page, false, Some(1091500), None));
    page.steam_id.clear();
    assert!(!matches_score_page(&page, false, None, None));
    assert!(!matches_score_page(&page, true, None, Some(1999)));
    assert!(matches_score_page(&page, true, None, Some(2020)));
}

#[test]
fn parses_wikitext() {
    let info = parse_wikitext(7, WIKITEXT);
    assert_eq!(info.steam_id, "1091500");
    assert_eq!(info.how_long_to_beat_id, "2127");
    assert_eq!(info.direct3d_versions, ["12", "11"]);
    assert_eq!(info.genres, ["Action", "RPG", "Open world"]);
    assert_eq!(
        info.metacritic,
        GameScore {
            score: "86".into(),
            url_id: "cyberpunk-2077".into()
        }
    );
    assert_eq!(info.opencritic.url_id, "8525/cyberpunk-2077");
    assert_eq!(info.igdb.score, "84");
    assert_eq!(
        info.release_dates,
        ["Windows: December 10, 2020", "OS X: TBA"]
    );
    assert!(info.page_url().ends_with("curid=7"));
}

/// Portal 2's infobox modes and multiplayer table, as its page has them.
const PORTAL_2: &str = "{{Infobox game/row/taxonomy/modes             | Singleplayer, Multiplayer}}\n\
{{Infobox game/row/taxonomy/genres            | Platform, Puzzle}}\n\
{{Network/Multiplayer\n\
|local play           = true\n\
|local play players   = 2\n\
|local play modes     = Co-op\n\
|local play notes     = Split-screen.\n\
|lan play             = limited\n\
|lan play players     = 2\n\
|lan play modes       = Co-op\n\
|online play          = true\n\
|online play players  = 2\n\
|online play modes    = Co-op\n\
|asynchronous         = false\n\
}}\n";

#[test]
fn reads_game_modes() {
    assert_eq!(
        parse_wikitext(1, PORTAL_2).game_modes,
        [
            GameMode::Single,
            GameMode::Coop,
            GameMode::Local,
            GameMode::Online
        ]
    );
    // Versus over the network only; local play is false.
    let versus = "{{Network/Multiplayer\n|local play           = false\n\
|local play modes     = Co-op\n|online play          = true\n|online play modes    = Versus\n}}";
    assert_eq!(game_modes(versus), [GameMode::Online]);
    let mmo = "{{Infobox game/row/taxonomy/genres | MMORPG, Fantasy }}";
    assert_eq!(game_modes(mmo), [GameMode::Online, GameMode::Mmo]);
    assert!(game_modes(WIKITEXT).is_empty());
}

/// Rows as pages have them, aligned, with notes and references.
const PC_FACTS: &str = "{{Infobox game/row/engine|Unreal Engine 4|ref=<ref>x</ref>}}\n\
{{Infobox game/row/engine|Unreal Engine 4}}\n{{Infobox game/row/engine|Havok}}\n\
{{Game data/saves|Windows|{{p|localappdata}}\\Hades\\Saved\\{{p|uid}}<ref>Checked.</ref>|{{p|game}}\\save}}\n\
{{Game data/saves|Steam|}}\n{{Game data/saves|OS X|{{p|osxhome}}/Library/Hades/}}\n\
{{Fixbox|description=Skip intro|ref=|fix=}}\n{{fixbox|description=FOV}}\n\
{{Video\n|ultrawidescreen           = hackable\n|ultrawidescreen notes     = {{Fixbox|description=Ultrawide}}\n\
|ultrawidescreen wsgf award = gold\n|4k ultra hd               = true\n|120 fps                   = limited\n\
|hdr                       = false\n|hdr notes                 = None.\n}}\n\
{{Input\n|controller support        = true\n|full controller           = false\n}}\n";

#[test]
fn reads_pc_facts() {
    let facts = parse_wikitext(1, PC_FACTS).pc;
    assert_eq!(facts.ultrawide, Some(Support::WithFix));
    assert_eq!(facts.uhd_4k, Some(Support::Full));
    assert_eq!(facts.high_fps, Some(Support::Limited));
    assert_eq!(facts.hdr, None, "false says nothing");
    assert_eq!(
        facts.controller,
        Some(Support::Limited),
        "not a full controller"
    );
    assert_eq!(facts.engines, ["Unreal Engine 4", "Havok"]);
    assert_eq!(facts.fixes, 3);
    assert_eq!(
        facts.saves,
        [
            SaveFolder {
                platform: "Windows".into(),
                path: "%LOCALAPPDATA%\\Hades\\Saved\\<user-id>".into()
            },
            SaveFolder {
                platform: "Windows".into(),
                path: "<path-to-game>\\save".into()
            },
            SaveFolder {
                platform: "OS X".into(),
                path: "~/Library/Hades/".into()
            },
        ]
    );
    let full = "{{Input\n|controller support = true\n|full controller = true\n}}";
    assert_eq!(pc_facts(full).controller, Some(Support::Full));
    assert!(pc_facts("nothing here").is_empty());
    assert_eq!(
        path_token("userprofile\\Documents"),
        "%USERPROFILE%\\Documents"
    );
    assert_eq!(path_token("odd"), "<odd>");
}

#[test]
fn empty_wikitext_gives_empty_lists() {
    let info = parse_wikitext(1, "nothing here");
    assert!(info.genres.is_empty());
    assert!(info.direct3d_versions.is_empty());
    assert_eq!(info.steam_id, "");
}

#[test]
fn search_hits_rank() {
    let json = serde_json::json!({"query": {"search": [
            {"pageid": 1, "title": "Doom Eternal"}, {"pageid": 2, "title": "DOOM"}]}});
    assert_eq!(pick_search_result(&json, "doom"), Some(2));
    assert_eq!(pick_search_result(&json, "Doom 3"), Some(1));
    assert_eq!(
        pick_search_result(&serde_json::json!({"query": {"search": []}}), "x"),
        None
    );
    assert_eq!(search_hits(&json), [1, 2]);
    let accents = serde_json::json!({"query": {"search": [
            {"pageid": 1, "title": "Pokémon Ranger"}, {"pageid": 2, "title": "Pokémon Mystery Dungeon"}]}});
    assert_eq!(
        pick_search_result(&accents, "Pokemon™ Mystery Dungeon"),
        Some(2)
    );
}

#[test]
fn a_gog_game_is_the_hit_listing_its_id() {
    let witcher = "{{Infobox game\n|gogcom id    = 1495134320\n\
|gogcom id side = 1207664663,1207664643\n|hltb = 1}}";
    assert!(names_gog_id(witcher, "1495134320"));
    assert!(names_gog_id(witcher, "1207664643"));
    assert!(!names_gog_id(witcher, "120766466"));
    assert!(!names_gog_id("|steam appid  = 1207664663", "1207664663"));

    let json = serde_json::json!({"query": {"pages": [
        {"pageid": 9, "title": "B", "revisions": [{"slots": {"main": {"content": "b"}}}]},
        {"pageid": 3, "title": "A", "revisions": [{"slots": {"main": {"content": witcher}}}]},
        {"pageid": 4, "title": "Missing", "missing": true}
    ]}});
    let pages = parse_revisions(&json, &[3, 9]);
    assert_eq!(pages.iter().map(|p| p.0).collect::<Vec<_>>(), [3, 9]);
    assert!(names_gog_id(&pages[0].1, "1207664663"));
}

#[tokio::test]
async fn blocked_wiki_uses_exact_store_bucket_and_rejects_wrong_entries() {
    use irori_depot::test_server::{Resp, TestServer};
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api?") {
            return Resp::status(403);
        }
        assert_eq!(req.path, "/826.json");
        Resp::json(serde_json::json!({
            "82658f23c037f3867225fa6a1e5525fb2135d5c78d0ebec35737518d05c8346a": {
                "page_id":200185, "steam_id":"3321460", "pc":{"hdr":"full"},
                "game_modes":["single"]
            }
        }))
    });
    let base = server.base();
    let api = format!("{base}/api");
    let cooldown = parking_lot::Mutex::new(None);
    let blocked = fetch_with_backoff(&api, "Localized title", None, None, &cooldown).await;
    assert!(blocked.is_err());
    assert!(cooldown.lock().is_some());
    let hit = snapshot::lookup_at(blocked, &base, "Localized title", None, Some("3321460"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(hit.pc.hdr, Some(Support::Full));
    assert_eq!(hit.game_modes, [GameMode::Single]);
    assert_eq!(hit.version, PARSE_VERSION);
    let wrong = TestServer::start(|_| {
        Resp::json(serde_json::json!({
            "82658f23c037f3867225fa6a1e5525fb2135d5c78d0ebec35737518d05c8346a": {
                "page_id":42, "steam_id":"42"
            }
        }))
    });
    assert!(
        snapshot::lookup_at(
            fetch_at(&api, "Game", None, None).await,
            &wrong.base(),
            "Game",
            None,
            Some("3321460")
        )
        .await
        .is_err()
    );
    let missing = TestServer::start(|_| Resp::json(serde_json::json!({})));
    assert!(
        snapshot::lookup_at(
            fetch_at(&api, "Game", None, None).await,
            &missing.base(),
            "Missing",
            None,
            None
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn live_wiki_hit_skips_snapshot() {
    use irori_depot::test_server::{Resp, TestServer};
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api?action=query") {
            return Resp::json(
                serde_json::json!({"query":{"search":[{"title":"Game","pageid":42}]}}),
            );
        }
        assert!(req.path.starts_with("/api?action=parse"));
        Resp::json(serde_json::json!({"parse":{"title":"Renamed game","wikitext":{"*":WIKITEXT}}}))
    });
    let base = server.base();
    let hit = snapshot::lookup_at(
        fetch_at(&format!("{base}/api"), "Game", None, None).await,
        &base,
        "Game",
        None,
        None,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(hit.page_id, 42);
    assert_eq!(hit.page_name.as_deref(), Some("Renamed game"));
    assert_eq!(hit.how_long_to_beat_id, "2127");
    let api = format!("{base}/api");
    let verified = fetch_at(&api, "Game", None, Some((Some(1091500), None)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(verified.page_name, hit.page_name);
    assert!(
        fetch_at(&api, "Game", None, Some((Some(123), None)))
            .await
            .unwrap()
            .is_none()
    );
}
