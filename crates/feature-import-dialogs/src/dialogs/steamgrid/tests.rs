use super::*;

fn game(id: u64, name: &str) -> SgdbGame {
    SgdbGame {
        id,
        name: name.into(),
        release_date: None,
    }
}

#[test]
fn search_outcomes() {
    assert_eq!(search_outcome(Vec::new()), SearchOutcome::NoMatch);
    assert_eq!(
        search_outcome(vec![game(1, "Hades")]),
        SearchOutcome::Single(game(1, "Hades"))
    );
    assert_eq!(
        search_outcome(vec![game(1, "Hades"), game(2, "Hades II")]),
        SearchOutcome::Choose(vec![game(1, "Hades"), game(2, "Hades II")])
    );
}

#[test]
fn launchbox_boxes_are_captioned_by_region() {
    use irori_extras::launchbox::BoxArt;
    crate::i18n::register();
    let art = |file: &str, region: Option<&str>, reconstructed| BoxArt {
        file: file.into(),
        region: region.map(str::to_string),
        reconstructed,
    };
    let game = LaunchBoxGame {
        id: 7,
        name: "Mega Man".into(),
        alternate: Vec::new(),
        boxes: vec![
            art("eu.png", Some("Europe"), false),
            art("jp.png", Some("Japan"), true),
            art("x.png", None, false),
        ],
        logo: Some("logo.png".into()),
        logos: Vec::new(),
        fanart: Some("fanart.jpg".into()),
        media: Vec::new(),
    };
    let boxes = launchbox_images(ArtKind::Cover, &game);
    assert_eq!(boxes.len(), 3);
    let (first, caption) = &boxes[0];
    assert_eq!(first.source, ArtSource::LaunchBox);
    assert_eq!(first.image.url, "https://images.launchbox-app.com/eu.png");
    assert_eq!(first.image.thumb, first.image.url);
    assert_eq!(first.image.id, 7);
    assert_eq!(caption.as_ref(), "Europe");
    assert!(boxes[1].1.contains("Japan"));
    let logos = launchbox_images(ArtKind::Logo, &game);
    assert_eq!(logos.len(), 1);
    assert_eq!(
        logos[0].0.image.url,
        "https://images.launchbox-app.com/logo.png"
    );
    let fanart = launchbox_images(ArtKind::Background, &game);
    assert_eq!(fanart.len(), 1);
    assert_eq!(
        fanart[0].0.image.url,
        "https://images.launchbox-app.com/fanart.jpg"
    );
}

#[test]
fn igdb_offers_covers_and_backgrounds_only() {
    let game = IgdbGame {
        id: 7,
        cover: Some("co1".into()),
        artworks: vec!["ar1".into()],
        screenshots: vec!["sc1".into(), "bad/id".into()],
        ..Default::default()
    };
    let covers = igdb_images(ArtKind::Cover, &game);
    assert_eq!(covers.len(), 1);
    assert!(covers[0].url.ends_with("/t_original/co1.jpg"));
    assert!(covers[0].thumb.ends_with("/t_cover_big/co1.jpg"));
    let backgrounds: Vec<String> = igdb_images(ArtKind::Background, &game)
        .into_iter()
        .map(|i| i.url)
        .collect();
    assert_eq!(backgrounds.len(), 2);
    assert!(backgrounds[0].ends_with("/t_1080p/ar1.jpg"));
    assert!(igdb_images(ArtKind::Logo, &game).is_empty());
    assert!(igdb_images(ArtKind::Square, &game).is_empty());
}

fn found(source: ArtSource, id: u64) -> Found {
    Found {
        source,
        image: SgdbImage {
            id,
            url: format!("https://x/{id}.png"),
            thumb: String::new(),
            width: None,
            height: None,
            mime: None,
        },
    }
}

#[test]
fn a_merged_search_takes_the_game_named_like_it() {
    let games = [game(1, "Hades II"), game(2, "HADES"), game(3, "Hades")];
    assert_eq!(pick_game(&games, "hades").map(|g| g.id), Some(2));
    // Nothing named so: the source's own first answer.
    assert_eq!(pick_game(&games, "hades 2").map(|g| g.id), Some(1));
    assert_eq!(pick_game(&[], "hades"), None);
}

#[test]
fn the_cursor_moves_by_rows_and_leaves_up_to_the_search() {
    // 7 pictures, 3 to a row:
    //  0 1 2
    //  3 4 5
    //  6
    let mv = |c, s| step_cursor(c, 7, 3, s);
    assert_eq!(mv(None, Step::Down), Some(0));
    assert_eq!(mv(None, Step::Right), Some(0));
    assert_eq!(mv(None, Step::Up), None);
    assert_eq!(mv(Some(1), Step::Down), Some(4));
    assert_eq!(mv(Some(5), Step::Down), Some(6));
    assert_eq!(mv(Some(6), Step::Down), Some(6));
    assert_eq!(mv(Some(4), Step::Up), Some(1));
    assert_eq!(mv(Some(2), Step::Up), None);
    assert_eq!(mv(Some(0), Step::Left), Some(0));
    assert_eq!(mv(Some(2), Step::Right), Some(3));
    assert_eq!(mv(Some(6), Step::Right), Some(6));
    // A cursor past a shorter list (a filter) is clamped first.
    assert_eq!(step_cursor(Some(9), 2, 3, Step::Left), Some(0));
    assert_eq!(step_cursor(Some(0), 0, 3, Step::Down), None);
}

#[test]
fn shoulders_cycle_and_wrap() {
    let items = [None, Some(ArtSource::SteamGridDb), Some(ArtSource::Igdb)];
    assert_eq!(cycle(&items, &None, true), Some(ArtSource::SteamGridDb));
    assert_eq!(cycle(&items, &Some(ArtSource::Igdb), true), None);
    assert_eq!(cycle(&items, &None, false), Some(ArtSource::Igdb));
    assert_eq!(cycle(&items, &Some(ArtSource::All), true), None);
}

#[test]
fn source_pills_count_each_source_and_filter_to_it() {
    let one = [found(ArtSource::Igdb, 1), found(ArtSource::Igdb, 2)];
    assert!(source_counts(&one).is_empty());
    let both = [
        found(ArtSource::SteamGridDb, 1),
        found(ArtSource::SteamGridDb, 2),
        found(ArtSource::Igdb, 3),
    ];
    assert_eq!(
        source_counts(&both),
        vec![(ArtSource::SteamGridDb, 2), (ArtSource::Igdb, 1)]
    );
    let ids = |filter| shown(&both, filter).map(|f| f.image.id).collect::<Vec<_>>();
    assert_eq!(ids(None), vec![1, 2, 3]);
    assert_eq!(ids(Some(ArtSource::Igdb)), vec![3]);
}

#[test]
fn vndb_offers_its_cover_and_screenshots_only() {
    let image = |name: &str| irori_extras::vndb::VndbImage {
        url: format!("https://t.vndb.org/{name}.jpg"),
        thumbnail: format!("https://t.vndb.org/{name}.t.jpg"),
    };
    let novel = VndbNovel {
        id: "v17".into(),
        cover: Some(image("cv")),
        screenshots: vec![image("sf1"), image("sf2")],
        ..Default::default()
    };
    let covers = vndb_images(ArtKind::Cover, &novel);
    assert_eq!(covers.len(), 1);
    assert_eq!(covers[0].id, 17);
    assert_eq!(covers[0].thumb, "https://t.vndb.org/cv.t.jpg");
    assert_eq!(vndb_images(ArtKind::Background, &novel).len(), 2);
    assert!(vndb_images(ArtKind::Logo, &novel).is_empty());
    assert!(vndb_images(ArtKind::Square, &novel).is_empty());
    assert!(vndb_images(ArtKind::Icon, &novel).is_empty());
}

#[test]
fn filters_per_kind() {
    assert_eq!(
        ArtKind::Cover.filter().dimensions,
        vec!["600x900", "342x482", "660x930"]
    );
    assert_eq!(ArtKind::Square.filter().dimensions.len(), 2);
    assert_eq!(
        ArtKind::Wide.filter().dimensions,
        vec!["460x215", "920x430"]
    );
    assert_eq!(ArtKind::Background.filter(), ImageFilter::default());
    assert_eq!(ArtKind::Icon.filter(), ImageFilter::default());
}

#[test]
fn steam_source_offers_covers_wide_backgrounds_logo_and_icon() {
    let mut m = SteamArtMatch::from_app(570, "Dota 2".into());
    let covers = steam_images(ArtKind::Cover, &m);
    assert_eq!(covers.len(), 1);
    assert_eq!(covers[0].id, 570);
    assert!(covers[0].url.ends_with("/570/library_600x900_2x.jpg"));
    let wide = steam_images(ArtKind::Wide, &m);
    assert_eq!(wide.len(), 1);
    assert!(wide[0].url.ends_with("/570/header.jpg"));
    assert_eq!((wide[0].width, wide[0].height), (Some(460), Some(215)));
    let backgrounds = steam_images(ArtKind::Background, &m);
    assert_eq!(backgrounds.len(), 2);
    assert!(backgrounds[0].url.ends_with("/570/library_hero.jpg"));
    assert!(backgrounds[1].url.ends_with("/570/header.jpg"));
    assert!(steam_images(ArtKind::Square, &m).is_empty());
    let default_logos = steam_images(ArtKind::Logo, &m);
    assert_eq!(default_logos.len(), 1);
    assert!(default_logos[0].url.ends_with("/570/logo.png"));
    assert!(steam_images(ArtKind::Icon, &m).is_empty());

    m.logo_url = Some("https://cdn.example/570/custom-logo.png".into());
    m.icon_url = Some("https://cdn.example/570/icon.jpg".into());
    let logos = steam_images(ArtKind::Logo, &m);
    assert_eq!(logos.len(), 1);
    assert_eq!(logos[0].url, "https://cdn.example/570/custom-logo.png");
    let icons = steam_images(ArtKind::Icon, &m);
    assert_eq!(icons.len(), 1);
    assert_eq!(icons[0].url, "https://cdn.example/570/icon.jpg");
}

#[test]
fn web_search_query_appends_slot_hint_unless_present() {
    assert_eq!(
        web_search_query("Portal 2", ArtKind::Cover),
        "\"Portal 2\" game cover"
    );
    assert_eq!(
        web_search_query("Portal 2", ArtKind::Wide),
        "\"Portal 2\" game header banner"
    );
    assert_eq!(
        web_search_query("Portal 2", ArtKind::Logo),
        "\"Portal 2\" logo"
    );
    assert_eq!(
        web_search_query("Portal 2", ArtKind::Icon),
        "\"Portal 2\" game icon"
    );
    assert_eq!(
        web_search_query("Portal 2 wallpaper", ArtKind::Background),
        "Portal 2 wallpaper"
    );
}

#[test]
fn ellipsize_caption_caps_long_labels_without_clipping_short_ones() {
    assert_eq!(ellipsize_caption("Europe".into(), 14), "Europe");
    assert_eq!(
        ellipsize_caption("North America (reconstructed)".into(), 14),
        "North America…"
    );
}

#[test]
fn gamedb_lutris_and_launchbox_supply_expected_art_kinds() {
    use irori_extras::gamedb::GameDbGame;
    use irori_extras::launchbox::BoxArt;
    use irori_extras::lutris::LutrisGame;

    let gdb = GameDbGame {
        id: 42,
        name: "Celeste".into(),
        cover: Some("co1234".into()),
        artworks: vec!["ar5678".into()],
        screenshots: vec!["sc9012".into()],
        ..Default::default()
    };
    let gdb_covers = gamedb_images(ArtKind::Cover, &gdb);
    assert_eq!(gdb_covers.len(), 1);
    assert!(gdb_covers[0].url.contains("/t_cover_big/co1234.jpg"));
    let gdb_bgs = gamedb_images(ArtKind::Background, &gdb);
    assert_eq!(gdb_bgs.len(), 2);
    assert!(gdb_bgs[0].url.contains("/t_1080p/ar5678.jpg"));
    assert!(gamedb_images(ArtKind::Logo, &gdb).is_empty());

    let lutris = LutrisGame {
        slug: "celeste".into(),
        name: "Celeste".into(),
        cover_url: Some("https://lutris.net/media/cover.jpg".into()),
        background_url: Some("https://lutris.net/media/banner.jpg".into()),
        ..Default::default()
    };
    assert_eq!(lutris_images(ArtKind::Cover, 7, &lutris).len(), 1);
    assert_eq!(lutris_images(ArtKind::Background, 7, &lutris).len(), 1);
    assert!(lutris_images(ArtKind::Logo, 7, &lutris).is_empty());

    let lb = LaunchBoxGame {
        id: 99,
        name: "DOOM".into(),
        alternate: Vec::new(),
        boxes: vec![BoxArt {
            file: "box.png".into(),
            region: Some("North America".into()),
            reconstructed: false,
        }],
        logo: Some("logo.png".into()),
        logos: Vec::new(),
        fanart: Some("fanart.jpg".into()),
        media: Vec::new(),
    };
    assert_eq!(launchbox_images(ArtKind::Cover, &lb).len(), 1);
    assert_eq!(launchbox_images(ArtKind::Logo, &lb).len(), 1);
    assert_eq!(launchbox_images(ArtKind::Background, &lb).len(), 1);
    assert!(launchbox_images(ArtKind::Icon, &lb).is_empty());

    let regional_lb = LaunchBoxGame {
        logos: vec![
            irori_extras::launchbox::LogoArt {
                file: "us-logo.png".into(),
                region: Some("North America".into()),
            },
            irori_extras::launchbox::LogoArt {
                file: "jp-logo.png".into(),
                region: Some("Japan".into()),
            },
        ],
        ..lb
    };
    let regional_logos = launchbox_images(ArtKind::Logo, &regional_lb);
    assert_eq!(regional_logos.len(), 2);
    assert_eq!(regional_logos[0].1.as_ref(), "North America");
    assert_eq!(regional_logos[1].1.as_ref(), "Japan");
}

#[test]
fn art_animation_filter_emits_sgdb_types_and_filters_found_items() {
    assert_eq!(
        ArtAnimationFilter::All.sgdb_types(),
        vec!["static".to_string(), "animated".to_string()]
    );
    assert_eq!(
        ArtAnimationFilter::Static.sgdb_types(),
        vec!["static".to_string()]
    );
    assert_eq!(
        ArtAnimationFilter::Animated.sgdb_types(),
        vec!["animated".to_string()]
    );

    let static_sgdb = Found {
        source: ArtSource::SteamGridDb,
        image: SgdbImage {
            id: 1,
            url: "https://cdn2.steamgriddb.com/grid/1.png".into(),
            thumb: String::new(),
            width: Some(600),
            height: Some(900),
            mime: Some("image/png".into()),
        },
    };
    let animated_sgdb = Found {
        source: ArtSource::SteamGridDb,
        image: SgdbImage {
            id: 2,
            url: "https://cdn2.steamgriddb.com/grid/2.webp".into(),
            thumb: String::new(),
            width: Some(600),
            height: Some(900),
            mime: Some("image/webp".into()),
        },
    };
    assert!(ArtAnimationFilter::All.matches(&static_sgdb));
    assert!(ArtAnimationFilter::All.matches(&animated_sgdb));
    assert!(ArtAnimationFilter::Static.matches(&static_sgdb));
    assert!(!ArtAnimationFilter::Static.matches(&animated_sgdb));
    assert!(!ArtAnimationFilter::Animated.matches(&static_sgdb));
    assert!(ArtAnimationFilter::Animated.matches(&animated_sgdb));
}
