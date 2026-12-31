use super::*;

const ANSWER: &str = r#"[{
    "id": 1942, "name": "The Witcher 3: Wild Hunt",
    "summary": "  RPG in a world at war.  ",
    "first_release_date": 1431993600,
    "genres": [{"id": 12, "name": "Role-playing (RPG)"}, {"id": 31, "name": "Adventure"}],
    "involved_companies": [
        {"id": 1, "company": {"id": 908, "name": "CD Projekt RED"}, "developer": true, "publisher": false},
        {"id": 2, "company": {"id": 909, "name": "CD Projekt"}, "developer": false, "publisher": true},
        {"id": 3, "company": {"id": 910, "name": "Bandai Namco"}, "developer": false, "publisher": true}
    ],
    "cover": {"id": 89386, "image_id": "coaarl"},
    "artworks": [{"id": 1, "image_id": "ar5x1"}, {"id": 2, "image_id": "../etc"}],
    "screenshots": [{"id": 3, "image_id": "em1y2ugcwy2myuhvb9db"}],
    "url": "https://www.igdb.com/games/the-witcher-3-wild-hunt",
    "rating": 93.2
}, {"id": 0}]"#;

#[test]
fn parses_an_answer() {
    let games = parse_games(ANSWER.as_bytes()).unwrap();
    assert_eq!(games.len(), 1);
    let g = &games[0];
    assert_eq!(g.summary.as_deref(), Some("RPG in a world at war."));
    assert_eq!(g.release_date.as_deref(), Some("2015-05-19"));
    assert_eq!(g.release_year(), Some(2015));
    assert_eq!(g.developers, ["CD Projekt RED"]);
    assert_eq!(g.publishers, ["CD Projekt", "Bandai Namco"]);
    assert_eq!(g.artworks, ["ar5x1"]);
    assert_eq!(
        g.cover_url(ImageSize::CoverBig).as_deref(),
        Some("https://images.igdb.com/igdb/image/upload/t_cover_big/coaarl.jpg")
    );
    let json = serde_json::to_value(g).unwrap();
    assert_eq!(serde_json::from_value::<IgdbGame>(json).unwrap(), *g);
}

#[test]
fn reads_age_ratings_and_an_editions_parents() {
    let answer = r#"[{
        "id": 1, "name": "Hades",
        "age_ratings": [
            {"id": 1, "organization": {"id": 2, "name": "PEGI"},
             "rating_category": {"id": 9, "rating": "Twelve"},
             "rating_content_descriptions": [{"id": 3, "description": "Violence"}]},
            {"id": 2, "organization": {"id": 1, "name": "ESRB"},
             "rating_category": {"id": 4, "rating": "T"}},
            {"id": 3, "organization": {"id": 6, "name": "CLASS_IND"},
             "rating_category": {"id": 30, "rating": "Fourteen"}},
            {"id": 4, "organization": {"id": 99, "name": "A board from later"},
             "rating_category": {"id": 99, "rating": "X"}}
        ]
    }, {
        "id": 2, "name": "Hades: Deluxe Edition",
        "version_parent": {"id": 1, "age_ratings": [
            {"organization": {"name": "USK"}, "rating_category": {"rating": "Sixteen"}}
        ]}
    }]"#;
    let games = parse_games(answer.as_bytes()).unwrap();
    let titles: Vec<String> = games[0].age_ratings.iter().map(AgeRating::title).collect();
    assert_eq!(titles, ["PEGI 12", "ESRB T", "ClassInd 14"]);
    assert_eq!(games[0].age_ratings[0].descriptors, ["Violence"]);
    assert_eq!(games[0].age_ratings[0].age, Some(12));
    let edition: Vec<String> = games[1].age_ratings.iter().map(AgeRating::title).collect();
    assert_eq!(edition, ["USK 16"]);

    // They fill a store page that names none and merge missing boards
    // without replacing boards the store already named.
    let mut info = ExtraInfo::default();
    assert!(fill_extra(&mut info, &games[1]));
    assert_eq!(info.age_ratings.len(), 1);
    assert_eq!(info.age_ratings[0].system, RatingSystem::Usk);
    assert!(fill_extra(&mut info, &games[0]));
    let merged: Vec<String> = info.age_ratings.iter().map(AgeRating::title).collect();
    assert_eq!(merged, ["USK 16", "PEGI 12", "ESRB T", "ClassInd 14"]);
    assert!(!fill_extra(&mut info, &games[0]));
}

#[test]
fn reads_records_with_unknown_and_missing_fields() {
    let g: IgdbGame =
        serde_json::from_str(r#"{"id": 5, "name": "X", "aNewerField": [1]}"#).unwrap();
    assert_eq!((g.id, g.name.as_str(), g.cover), (5, "X", None));
    let games = parse_games(br#"[{"id": 7, "storyline": "Story", "url": "http://x"}]"#).unwrap();
    assert_eq!(games[0].summary.as_deref(), Some("Story"));
    assert_eq!(games[0].url, None);
}

#[test]
fn image_ids_cannot_name_another_address() {
    assert_eq!(image_url("a/../b", ImageSize::HD), None);
    assert_eq!(image_url("", ImageSize::HD), None);
    assert_eq!(image_url("x?y", ImageSize::HD), None);
    assert!(image_url("sc6m-x_1", ImageSize::HD).is_some());
}

#[test]
fn escapes_search_text() {
    assert_eq!(
        search_query("Say \"Hi\"\\\n; fields *"),
        format!(
            "search \"Say \\\"Hi\\\"\\\\ ; fields *\"; fields {GAME_FIELDS}; limit {SEARCH_LIMIT};"
        )
    );
    assert_eq!(
        search_query_for_platforms("Demon's Souls", &[167]),
        format!(
            "search \"Demon's Souls\"; fields {GAME_FIELDS}; where platforms = (167); limit {SEARCH_LIMIT};"
        )
    );
    assert_eq!(
        search_query_for_platforms("Chrono Trigger", &[58, 19, 19]),
        format!(
            "search \"Chrono Trigger\"; fields {GAME_FIELDS}; where platforms = (19,58); limit {SEARCH_LIMIT};"
        )
    );
    assert_eq!(
        game_query(42),
        format!("fields {GAME_FIELDS}; where id = 42; limit 1;")
    );
}

#[test]
fn matches_only_the_same_title() {
    let game = |id, name: &str, date: Option<&str>| IgdbGame {
        id,
        name: name.into(),
        release_date: date.map(str::to_string),
        ..Default::default()
    };
    let found = [
        game(1, "Doom Eternal", None),
        game(2, "DOOM", Some("1993-12-10")),
        game(3, "Doom", Some("2016-05-13")),
    ];
    assert_eq!(best_match(&found, "Doom", Some(2016)).unwrap().id, 3);
    assert_eq!(best_match(&found, "doom", None).unwrap().id, 2);
    assert_eq!(best_match(&found, "Doom 3", None), None);
    assert_eq!(best_match(&found, "™", None), None);
    let sequel = [game(9, "Final Fantasy VII", None)];
    assert_eq!(best_match(&sequel, "Final Fantasy 7", None).unwrap().id, 9);
    // Subtitle and edition matches pass, while sequels, add-ons, and distant years are rejected.
    let witcher = [
        game(
            10,
            "The Witcher 3: Wild Hunt - Soundtrack",
            Some("2015-05-19"),
        ),
        game(11, "The Witcher 3: Wild Hunt", Some("2015-05-19")),
    ];
    assert_eq!(
        best_match(&witcher, "The Witcher 3", Some(2015))
            .unwrap()
            .id,
        11
    );
    assert_eq!(
        best_match(&witcher, "The Witcher 3", Some(2016))
            .unwrap()
            .id,
        11
    );
    assert_eq!(best_match(&witcher, "The Witcher 3", Some(2005)), None);
    assert_eq!(
        best_match(&[game(12, "Portal 2", Some("2011-04-19"))], "Portal", None),
        None
    );
    assert_eq!(
        best_match(
            &[game(13, "Hades: Demo", Some("2020-09-17"))],
            "Hades",
            None
        ),
        None
    );
}

#[test]
fn parses_and_filters_by_platform() {
    let raw = br#"[
        {"id": 10, "name": "Demon's Souls", "first_release_date": 1233792000, "platforms": [9]},
        {"id": 20, "name": "Demon's Souls", "first_release_date": 1605139200, "platforms": [167]},
        {"id": 30, "name": "PC Only Game", "first_release_date": 1600000000, "platforms": [6]}
    ]"#;
    let games = parse_games(raw).unwrap();
    assert_eq!(games[0].platforms, vec![9]);
    assert_eq!(games[1].platforms, vec![167]);

    // PS5 lookup picks the PS5 remake over the PS3 original without a release year.
    assert_eq!(
        best_match_for_platforms(&games, "Demon's Souls", None, &[167])
            .unwrap()
            .id,
        20
    );
    // PS3 lookup picks the PS3 original.
    assert_eq!(
        best_match_for_platforms(&games, "Demon's Souls", None, &[9])
            .unwrap()
            .id,
        10
    );
    // Wrong platform returns None so fields stay empty.
    assert_eq!(
        best_match_for_platforms(&games, "PC Only Game", None, &[167]),
        None
    );
    assert_eq!(
        best_match_for_platforms(&games, "Demon's Souls", None, &[48]),
        None
    );

    // Ambiguous undated same-platform ties return None; year resolves them.
    let tied = [
        IgdbGame {
            id: 100,
            name: "Resident Evil 4".into(),
            release_date: Some("2005-01-11".into()),
            platforms: vec![21, 8, 48],
            ..Default::default()
        },
        IgdbGame {
            id: 200,
            name: "Resident Evil 4".into(),
            release_date: Some("2023-03-24".into()),
            platforms: vec![6, 48, 167],
            ..Default::default()
        },
    ];
    assert_eq!(
        best_match_for_platforms(&tied, "Resident Evil 4", None, &[48]),
        None
    );
    assert_eq!(
        best_match_for_platforms(&tied, "Resident Evil 4", Some(2023), &[48])
            .unwrap()
            .id,
        200
    );
    // PS5 uniquely identifies the 2023 remake without a release year.
    assert_eq!(
        best_match_for_platforms(&tied, "Resident Evil 4", None, &[167])
            .unwrap()
            .id,
        200
    );

    // Emulated SNES matches Super Famicom/SNES record instead of PC port.
    let emu_hits = [
        IgdbGame {
            id: 300,
            name: "Chrono Trigger".into(),
            platforms: vec![6],
            ..Default::default()
        },
        IgdbGame {
            id: 301,
            name: "Chrono Trigger".into(),
            platforms: vec![19],
            ..Default::default()
        },
    ];
    assert_eq!(
        best_match_for_platforms(&emu_hits, "Chrono Trigger", None, &[19, 58])
            .unwrap()
            .id,
        301
    );
}

#[test]
fn fills_only_what_the_store_lacks() {
    let igdb = IgdbGame {
        summary: Some("From IGDB".into()),
        genres: vec!["Shooter".into()],
        release_date: Some("2016-05-13".into()),
        screenshots: vec!["sc1".into()],
        ..Default::default()
    };
    let mut store = ExtraInfo {
        description: Some("The store's own".into()),
        genres: vec!["Action".into()],
        ..Default::default()
    };
    assert!(fill_extra(&mut store, &igdb));
    assert_eq!(store.description.as_deref(), Some("The store's own"));
    assert_eq!(store.genres, ["Action"]);
    assert_eq!(store.release_date.as_deref(), Some("2016-05-13"));
    assert_eq!(
        store.screenshots,
        ["https://images.igdb.com/igdb/image/upload/t_1080p/sc1.jpg"]
    );
    assert_eq!(store.details_from.as_deref(), Some(SOURCE_NAME));

    let mut full = store.clone();
    full.details_from = None;
    assert!(!fill_extra(&mut full, &igdb));
    assert_eq!(full.details_from, None);

    let mut empty = ExtraInfo::default();
    assert!(fill_extra(&mut empty, &igdb));
    assert_eq!(empty.description.as_deref(), Some("From IGDB"));
}

#[test]
fn fill_extra_records_igdb_score_even_when_store_score_exists() {
    let igdb = IgdbGame {
        critic_rating: Some(88),
        ..Default::default()
    };
    let mut store = ExtraInfo {
        score: CriticScore::new("Metacritic", 92.0),
        ..Default::default()
    };
    fill_extra(&mut store, &igdb);
    // Existing Metacritic score stays intact while IGDB score is also recorded.
    assert_eq!(
        store.score,
        Some(CriticScore {
            source: "Metacritic".into(),
            score: 92,
        })
    );
    assert_eq!(store.scores.igdb, Some(88));
    assert_eq!(store.scores.metacritic, None);
}

#[test]
fn time_to_beat_query_parse_and_conversion() {
    assert_eq!(
        time_to_beat_query(1942),
        "fields hastily,normally,completely,count; where game_id = 1942; limit 1;"
    );

    let ttb = parse_time_to_beat(
        br#"[{"id": 1, "hastily": 1200, "normally": 91800, "completely": 180000, "count": 7}]"#,
    )
    .unwrap()
    .unwrap();
    let hltb = ttb.to_hltb().unwrap();
    assert_eq!(hltb.minutes, [20, 1530, 3000]);
    assert_eq!(
        (hltb.main_story, hltb.main_extra, hltb.completionist),
        (0, 26, 50)
    );
    assert_eq!(hltb.durations(), [20. / 60., 25.5, 50.]);
    assert_eq!(hltb.game_web_link, None);

    // Partial milestones preserve whichever categories are present.
    let partial = TimeToBeat {
        hastily: None,
        normally: Some(36000),
        completely: None,
        count: 1,
    };
    let hltb = partial.to_hltb().unwrap();
    assert_eq!(hltb.minutes, [0, 600, 0]);
    assert_eq!(hltb.durations(), [0., 10., 0.]);

    // Empty or all-zero payloads yield None.
    assert_eq!(parse_time_to_beat(b"[]").unwrap(), None);
    assert_eq!(
        parse_time_to_beat(br#"[{"hastily": 0, "normally": null, "completely": 0}]"#).unwrap(),
        None
    );
    assert_eq!(TimeToBeat::default().to_hltb(), None);
}
