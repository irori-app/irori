use super::*;

#[test]
fn alternate_edition_search_preserves_identity() {
    let title = "Hades - Deluxe Edition";
    assert_eq!(alternate_query(title), Some("Hades"));
    assert_eq!(alternate_query("Hades™ - Deluxe Edition®"), Some("Hades"));
    assert_eq!(alternate_query("Hades - Deluxe Edition©"), Some("Hades"));
    let items = parse_search(&serde_json::json!({"data":[{"game_id":1,"game_name":"Hades"}]}));
    assert!(best_match(&items, title, None).is_none());
}

#[test]
fn partial_times_and_console_matches() {
    let items = parse_search(&serde_json::json!({"data":[
        {"game_id":1,"game_name":"Bleach","profile_platform":"PC"},
        {"game_id":2,"game_name":"Bleach","profile_platform":"Nintendo DS, Wii","comp_main":1200}]}));
    assert!(best_match(&items, "Bleach", None).is_none());
    let hit = match_platform(&items, "Bleach", Some(2008), Some("Nintendo DS")).unwrap();
    assert_eq!(hit.game_id, Some(2));
    assert_eq!(hit.durations(), [20. / 60., 0., 0.]);
    assert!(match_platform(&items, "Bleach", None, Some("Xbox")).is_none());
    let html = r#"<span class="howlongtobeat-box__time"> 0.5 h </span><span class="howlongtobeat-box__name">Main</span><a target="_blank" href="https://howlongtobeat.com/game/1">HowLongToBeat</a>"#;
    assert_eq!(
        parse_gog_store_page(html, "test").unwrap().durations(),
        [0.5, 0., 0.]
    );
}

#[test]
fn hltb_page() {
    let html = r#"<html><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"game":{"data":{"game":[{"game_id":2127,"game_name":"Cyberpunk 2077","game_image":"x.jpg","comp_main":91800,"comp_plus":217000,"comp_100":0}]}}}}}</script></html>"#;
    let h = parse_hltb_page(html).unwrap();
    assert_eq!((h.main_story, h.main_extra, h.completionist), (26, 60, 0));
    assert_eq!(h.game_id, Some(2127));
    assert_eq!(
        h.game_image_url.as_deref(),
        Some("https://howlongtobeat.com/games/x.jpg")
    );
    assert_eq!(
        h.game_web_link.as_deref(),
        Some("https://howlongtobeat.com/game/2127")
    );
    assert!(parse_hltb_page("<html></html>").is_none());
}

#[test]
fn gog_store_page() {
    let html = r#"<span class="howlongtobeat-box__time">25.5 h</span><span class="howlongtobeat-box__name">Main</span>
<span class="howlongtobeat-box__time"> 60 h </span><span class="howlongtobeat-box__name">Main + Sides</span>
<span class="howlongtobeat-box__time">104 h</span><span class="howlongtobeat-box__name">Completionist</span>
<a target="_blank" href="https://howlongtobeat.com/game/2127">HowLongToBeat</a>"#;
    let h = parse_gog_store_page(html, "Cyberpunk").unwrap();
    assert_eq!((h.main_story, h.main_extra, h.completionist), (26, 60, 104));
    assert_eq!(h.game_name.as_deref(), Some("Cyberpunk"));
    assert!(parse_gog_store_page("<span></span>", "x").is_none());
}

#[test]
fn titles_match_across_accents_and_trademarks() {
    assert_eq!(
        fold("Pokémon™ Mystery Dungeon"),
        fold("Pokemon Mystery Dungeon")
    );
    assert_eq!(fold("Ōkami HD"), "okamihd");
    assert_eq!(fold("Ведьмак 3"), "ведьмак3");
    assert_eq!(fold("™"), "");
}

#[test]
fn sanitize_query_strips_trademark_and_copyright_marks() {
    assert_eq!(
        sanitize_query("Assassin's Creed® Origins™ ©"),
        "Assassin's Creed Origins"
    );
    assert_eq!(
        sanitize_query("Diablo®\u{a0}II: Resurrected™"),
        "Diablo II: Resurrected"
    );
    assert_eq!(sanitize_query("Star™Wars"), "StarWars");
    assert_eq!(sanitize_query("Game © 2024"), "Game 2024");
    assert_eq!(sanitize_query("® ™ ©"), "");
}

#[test]
fn search_results_and_safe_matches() {
    let json = serde_json::json!({"data": [
        {"game_id": 62941, "game_name": "Hades", "game_image": "62941_Hades.jpg",
         "comp_main": 84888, "comp_plus": 175294, "comp_100": 343112, "release_world": 2020},
        {"game_id": 118218, "game_name": "Hades II", "comp_main": 0, "release_world": 2025},
        {"game_id": 1, "game_name": "DOOM", "release_world": 1993},
        {"game_id": 2, "game_name": "DOOM", "release_world": 2016},
        {"game_name": "no id"}
    ]});
    let results = parse_search(&json);
    assert_eq!(results.len(), 4);
    assert_eq!(results[0].main_story, 24);
    assert_eq!(results[0].release_year, Some(2020));
    assert_eq!(
        results[0].game_web_link.as_deref(),
        Some("https://howlongtobeat.com/game/62941")
    );
    let id = |r: Option<&HowLongToBeat>| r.and_then(|r| r.game_id);
    assert_eq!(id(best_match(&results, "Hades", None)), Some(62941));
    assert_eq!(id(best_match(&results, "HADES 2", None)), Some(118218));
    assert_eq!(id(best_match(&results, "Doom", Some(2016))), Some(2));
    assert_eq!(id(best_match(&results, "Doom", None)), None);
    // Near misses are no match.
    assert_eq!(
        id(best_match(&results, "Hades: Battle out of Hell", None)),
        None
    );
    assert_eq!(id(best_match(&results, "", None)), None);
    assert!(parse_search(&serde_json::json!({})).is_empty());
}
