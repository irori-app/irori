use super::*;

fn hit(id: u32, name: &str) -> StoreHit {
    StoreHit {
        id,
        name: name.into(),
        image: None,
    }
}

fn game(runner: Runner, app: &str, title: &str) -> GameInfo {
    GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: title.into(),
        ..Default::default()
    }
}

#[test]
fn titles_fold_like_steam_spells_them() {
    assert_eq!(
        fold_title("DOOM II: Hell on Earth"),
        ["doom", "2", "hell", "on", "earth"]
    );
    assert_eq!(
        fold_title("Assassin’s Creed® & Co."),
        ["assassins", "creed", "and", "co"]
    );
}

#[test]
fn only_the_same_title_matches_edition_words_aside() {
    let hits = [
        hit(1, "Hades"),
        hit(2, "Hades II"),
        hit(3, "Hades: Battle Out of Hell"),
    ];
    assert_eq!(title_candidates("HADES", &hits), [1]);
    assert_eq!(title_candidates("Hades 2", &hits), [2]);
    // An edition of the game is the game…
    assert_eq!(title_candidates("Hades - Deluxe Edition", &hits), [1]);
    assert_eq!(title_candidates("Hades GOTY", &hits), [1]);
    assert_eq!(
        title_candidates("Hades Game of the Year Edition", &hits),
        [1]
    );
    // …but a similar title never is.
    assert!(title_candidates("Hades Battle", &hits).is_empty());
    assert!(title_candidates("Hadès Online", &hits).is_empty());
    assert!(title_candidates("", &hits).is_empty());
    // The exact edition wins over the plain game.
    let skyrim = [
        hit(72850, "The Elder Scrolls V: Skyrim"),
        hit(489830, "The Elder Scrolls V: Skyrim Special Edition"),
    ];
    assert_eq!(
        title_candidates("The Elder Scrolls V: Skyrim Special Edition", &skyrim),
        [489830]
    );
    // Another edition matches both: the year decides, or nothing does.
    assert_eq!(
        title_candidates("The Elder Scrolls V: Skyrim Anniversary Edition", &skyrim),
        [72850, 489830]
    );
    // "Edition" alone is a title, not an edition's name.
    assert_eq!(without_edition(&fold_title("Edition")), ["edition"]);
    // Subtitles match when the base title alone is missing, while add-ons stay out.
    let witcher = [
        hit(292030, "The Witcher 3: Wild Hunt"),
        hit(9991, "The Witcher 3: Wild Hunt - Soundtrack"),
        hit(9992, "The Witcher 3: Wild Hunt - Blood and Wine DLC"),
        hit(9993, "The Witcher 3: Demo"),
    ];
    assert_eq!(title_candidates("The Witcher 3", &witcher), [292030]);
    assert!(
        title_candidates(
            "Portal",
            &[hit(620, "Portal 2"), hit(374040, "Portal Knights")]
        )
        .is_empty()
    );
}

#[test]
fn the_release_year_tells_same_named_games_apart() {
    assert_eq!(pick_by_year(None, &[(1, None)]), Some(1));
    assert_eq!(pick_by_year(None, &[(1, None), (2, None)]), None);
    let remakes = [(1, Some(1998)), (2, Some(2023))];
    assert_eq!(pick_by_year(Some(2023), &remakes), Some(2));
    assert_eq!(pick_by_year(Some(1999), &remakes), Some(1));
    assert_eq!(pick_by_year(Some(2010), &remakes), None);
    assert_eq!(pick_by_year(Some(2010), &[(1, Some(2015))]), None);
    assert_eq!(pick_by_year(Some(2010), &[(1, None)]), Some(1));
}

#[test]
fn links_follow_the_user_then_the_wikis_then_the_title() {
    crate::tests::isolate_paths();
    let links = SteamLinkService::empty();
    let gog = game(Runner::Gog, "1207658930", "Portal 2");
    assert_eq!(links.linked(&gog), SteamLink::Unknown);
    assert_eq!(
        links.linked(&game(Runner::Steam, "620", "Portal 2")),
        SteamLink::Own(620)
    );

    assert!(links.note_title(&gog.id().key(), "Portal 2", Some(1), 5));
    assert_eq!(links.linked(&gog), SteamLink::Title(1));
    // A renamed game's search was for another title.
    let renamed = GameInfo {
        title: "Portal Two".into(),
        ..gog.clone()
    };
    assert_eq!(links.linked(&renamed), SteamLink::Unknown);

    assert!(links.note_wiki(&gog.id().key(), Some(620)));
    assert!(!links.note_wiki(&gog.id().key(), Some(620)));
    assert_eq!(links.linked(&gog), SteamLink::Wiki(620));

    assert!(links.note_choice(&gog.id().key(), "https://store.steampowered.com/app/400/"));
    assert_eq!(links.linked(&gog), SteamLink::Chosen(400));
    assert!(links.note_choice(&gog.id().key(), "none"));
    assert_eq!(links.linked(&gog), SteamLink::NoneChosen);
    assert!(links.note_choice(&gog.id().key(), ""));
    assert_eq!(links.linked(&gog), SteamLink::Wiki(620));
}

#[test]
fn background_rounds_skip_what_is_known() {
    crate::tests::isolate_paths();
    let links = SteamLinkService::empty();
    let now = 1_000_000_000;
    let games: Vec<Arc<GameInfo>> = [
        game(Runner::Steam, "620", "Portal 2"),
        game(Runner::Emulation, "rom", "Chrono Trigger"),
        game(Runner::Gog, "a", "Hades"),
        game(Runner::Gog, "b", "Celeste"),
        game(Runner::Gog, "c", "Inside"),
        game(Runner::Sideload, "d", "Tunic"),
    ]
    .into_iter()
    .map(Arc::new)
    .collect();
    links.note_choice("gog:b", "none");
    links.note_wiki("gog:c", Some(304430));
    links.note_title("sideload:d", "Tunic", None, now);
    let keys = |list: Vec<Arc<GameInfo>>| list.iter().map(|g| g.id().key()).collect::<Vec<_>>();
    assert_eq!(keys(links.wanting_title(&games, now)), ["gog:a"]);
    // A search that found nothing is asked again after a week.
    let later = now + TITLE_MISS_FRESH_FOR.as_secs();
    assert_eq!(
        keys(links.wanting_title(&games, later)),
        ["gog:a", "sideload:d"]
    );
}

#[test]
fn steam_pages_fill_only_gaps() {
    use irori_core::RatingSystem;

    let esrb = AgeRating::new(
        RatingSystem::Esrb,
        "m",
        vec!["Blood and Gore".into()],
        Some(17),
    )
    .unwrap();
    let pegi = AgeRating::new(RatingSystem::Pegi, "18", vec!["Violence".into()], Some(18)).unwrap();
    let steam_class_ind = AgeRating::new(
        RatingSystem::ClassInd,
        "16",
        vec!["From Steam".into()],
        Some(16),
    )
    .unwrap();
    let store_class_ind = AgeRating::new(
        RatingSystem::ClassInd,
        "18",
        vec!["Conteúdo Sexual".into()],
        Some(18),
    )
    .unwrap();
    let page = SteamPage {
        fetched: 1,
        description: "From Steam.".into(),
        genres: vec!["Puzzle".into()],
        release_date: "18 Apr, 2011".into(),
        screenshots: vec!["https://cdn.example/1.jpg".into()],
        videos: vec![Video {
            name: "Launch".into(),
            thumbnail: None,
            url: "https://cdn.example/l.m3u8".into(),
        }],
        metacritic: Some(88),
        age_ratings: vec![esrb, pegi, steam_class_ind],
    };
    let mut info = ExtraInfo {
        description: Some("The store's own.".into()),
        age_ratings: vec![store_class_ind.clone()],
        ..Default::default()
    };
    assert!(fill_extra(&mut info, &page));
    assert_eq!(info.description.as_deref(), Some("The store's own."));
    assert_eq!(info.genres, ["Puzzle"]);
    assert_eq!(info.screenshots, ["https://cdn.example/1.jpg"]);
    assert_eq!(info.details_from.as_deref(), Some("Steam"));
    assert_eq!(info.videos.len(), 1);
    assert_eq!(info.score.as_ref().map(|s| s.score), Some(88));
    let titles: Vec<String> = info.age_ratings.iter().map(AgeRating::title).collect();
    assert_eq!(titles, ["ClassInd 18", "ESRB M", "PEGI 18"]);
    assert_eq!(info.age_ratings[0], store_class_ind);
    assert!(!lacks_any(&info));
    assert!(!fill_extra(&mut info, &page), "nothing left to fill");

    // Adding only age ratings on an already-complete page doesn't mark it "from Steam".
    let mut complete = ExtraInfo {
        description: Some("Own".into()),
        genres: vec!["RPG".into()],
        release_date: Some("2020-12-10".into()),
        screenshots: vec!["https://gog/1.jpg".into()],
        videos: page.videos.clone(),
        score: irori_core::CriticScore::new("Metacritic", 86.0),
        age_ratings: vec![store_class_ind],
        ..Default::default()
    };
    assert!(!fill_extra(&mut complete, &page));
    assert_eq!(complete.details_from, None);
    let merged: Vec<String> = complete.age_ratings.iter().map(AgeRating::title).collect();
    assert_eq!(merged, ["ClassInd 18", "ESRB M", "PEGI 18"]);

    // Legacy cached files without `age_ratings` still deserialize cleanly.
    let legacy: SteamPage = serde_json::from_str(r#"{"fetched":1,"description":"Old"}"#).unwrap();
    assert!(legacy.age_ratings.is_empty());
}

#[test]
fn on_demand_title_match_handles_trademarks_and_caches_misses() {
    crate::tests::isolate_paths();
    let hits = vec![StoreHit {
        id: 2_344_520,
        name: "Diablo® IV".into(),
        image: None,
    }];
    assert_eq!(title_candidates("Diablo IV", &hits), vec![2_344_520]);
    assert_eq!(title_candidates("Diablo 4", &hits), vec![2_344_520]);

    let svc = SteamLinkService::empty();
    let now = 1_000_000;
    assert!(!svc.has_fresh_title_lookup("sideload:wow", "World of Warcraft", now));
    svc.note_title("sideload:wow", "World of Warcraft", None, now);
    assert!(svc.has_fresh_title_lookup(
        "sideload:wow",
        "World of Warcraft",
        now + TITLE_MISS_FRESH_FOR.as_secs() - 1
    ));
    assert!(!svc.has_fresh_title_lookup(
        "sideload:wow",
        "World of Warcraft",
        now + TITLE_MISS_FRESH_FOR.as_secs() + 1
    ));
    // Renaming the title invalidates the cached miss immediately.
    assert!(!svc.has_fresh_title_lookup("sideload:wow", "World of Warcraft Classic", now));
}

#[test]
fn psn_ignores_automatic_steam_links_and_honours_manual_choices() {
    crate::tests::isolate_paths();
    let svc = SteamLinkService::empty();
    let psn = game(Runner::Psn, "PPSA08329_00", "God of War");
    let key = psn.id().key();
    let now = 1_000_000_000;

    // Stale pre-fix wiki and title matches are ignored for PSN.
    assert!(svc.note_wiki(&key, Some(1593500)));
    assert!(svc.note_title(&key, "God of War", Some(1593500), now));
    assert_eq!(svc.linked(&psn), SteamLink::Unknown);

    // Background title search skips PSN games.
    let games = vec![
        Arc::new(psn.clone()),
        Arc::new(game(Runner::Gog, "gog-1", "Hades")),
    ];
    let wanting: Vec<String> = svc
        .wanting_title(&games, now)
        .iter()
        .map(|g| g.id().key())
        .collect();
    assert_eq!(wanting, ["gog:gog-1"]);

    // Manual Steam choices still have highest priority.
    assert!(svc.note_choice(&key, "1593500"));
    assert_eq!(svc.linked(&psn), SteamLink::Chosen(1593500));
    assert!(svc.note_choice(&key, STEAM_NONE));
    assert_eq!(svc.linked(&psn), SteamLink::NoneChosen);
    assert!(svc.note_choice(&key, ""));
    assert_eq!(svc.linked(&psn), SteamLink::Unknown);
}
