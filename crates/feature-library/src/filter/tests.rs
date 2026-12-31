use super::*;

pub(crate) fn game(runner: Runner, app: &str, title: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: title.into(),
            is_installed: installed,
            ..Default::default()
        }
        .finalize(),
    )
}

pub(crate) fn snapshot(games: Vec<Arc<GameInfo>>) -> LibrarySnapshot {
    // LibrarySnapshot's index is private; a snapshot built through Default
    // and filled with games is enough for filtering, which only iterates.
    let mut s = LibrarySnapshot::default();
    s.revision = 1;
    s.games = games;
    s
}

fn sample() -> LibrarySnapshot {
    snapshot(vec![
        game(Runner::Gog, "1", "The Witcher 3", true),
        game(Runner::Legendary, "a", "Alan Wake", false),
        game(Runner::Legendary, "b", "Hades", true),
        game(Runner::Sideload, "x", "Itch game", true),
    ])
}

fn titles(v: &[Arc<GameInfo>]) -> Vec<&str> {
    v.iter().map(|g| g.title.as_str()).collect()
}

#[test]
fn counts_and_resets_filters() {
    let mut f = ViewFilter {
        query: "hades".into(),
        store: StoreFilter::Store(Runner::Gog),
        platform: Some(InstallPlatform::Linux),
        install: InstallFilter::Installed,
        favourites_only: true,
        hidden: HiddenMode::Only,
        sort: LibrarySort::Playtime,
        descending: true,
        categories: [CategoryFilter::Uncategorized].into(),
        hide_unavailable: true,
        ..Default::default()
    };
    assert_eq!(f.active_count(), 7);
    assert!(f.is_narrowed());
    f.reset_filters();
    assert_eq!(f.active_count(), 0);
    // Reset keeps search and sorting, clears store/account, and never turns hidden games on.
    assert_eq!(f.query, "hades");
    assert_eq!(f.store, StoreFilter::All);
    assert_eq!(f.account, None);
    assert_eq!(f.sort, LibrarySort::Playtime);
    assert!(f.descending);
    assert_eq!(f.hidden, HiddenMode::Hide);
    f.clear_all();
    assert!(!f.is_narrowed());
}

fn of_genres(app: &str, title: &str, genres: &[&str]) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: app.into(),
            title: title.into(),
            genres: genres.iter().map(|g| g.to_string()).collect(),
            ..Default::default()
        }
        .finalize(),
    )
}

#[test]
fn filters_by_steam_tags_and_offers_the_common_ones() {
    let tagged = |app: &str, title: &str, tags: &[&str]| {
        let mut g = (*of_genres(app, title, &[])).clone();
        g.store_tags = tags.iter().map(|t| Arc::from(*t)).collect();
        Arc::new(g)
    };
    let library = snapshot(vec![
        tagged("1", "Portal 2", &["Puzzle", "Co-op"]),
        tagged("2", "Hades", &["Roguelike", "Co-op"]),
        tagged("3", "Celeste", &["Platformer"]),
        of_genres("4", "Control", &["Action"]),
    ]);
    let user = Arc::new(UserData::default());
    let none = Arc::new(HashSet::new());
    let offered: Vec<String> = present_tags(&library).into_iter().map(|(_, n)| n).collect();
    assert_eq!(
        offered,
        ["Action", "Co-op", "Platformer", "Puzzle", "Roguelike"]
    );
    let f = ViewFilter {
        tags: ["co-op".to_string()].into(),
        ..Default::default()
    };
    let shown = apply(&f, &[], &library, &user, &none, &none);
    let mut shown = titles(&shown);
    shown.sort_unstable();
    assert_eq!(shown, ["Hades", "Portal 2"]);
    assert_eq!(f.active_count(), 1);
    let genre_via_tag = ViewFilter {
        tags: ["action".to_string()].into(),
        ..Default::default()
    };
    assert_eq!(
        titles(&apply(&genre_via_tag, &[], &library, &user, &none, &none)),
        ["Control"]
    );
    // Saved views from before tags existed still read.
    let old: ViewFilter = serde_json::from_str(r#"{"genres":["Action"]}"#).unwrap();
    assert!(old.tags.is_empty());
}

#[test]
fn multi_store_toggle_keeps_single_store_compatible_and_filters_multiple() {
    let library = snapshot(vec![
        game(Runner::Steam, "1", "Hades", true),
        game(Runner::Legendary, "2", "Alan Wake", true),
        game(Runner::Gog, "3", "Witcher", true),
    ]);
    let user = Arc::new(UserData::default());
    let none = Arc::new(HashSet::new());
    let stores = [Runner::Steam, Runner::Legendary, Runner::Gog];

    let mut f = ViewFilter::default();
    f.toggle_store(Runner::Steam);
    assert_eq!(f.store, StoreFilter::Store(Runner::Steam));
    assert!(f.stores.is_empty());

    f.toggle_store(Runner::Gog);
    assert_eq!(f.store, StoreFilter::All);
    assert_eq!(f.selected_stores().len(), 2);
    assert_eq!(f.active_count(), 1);
    let matched = apply(&f, &stores, &library, &user, &none, &none);
    let mut shown = titles(&matched);
    shown.sort_unstable();
    assert_eq!(shown, ["Hades", "Witcher"]);

    f.toggle_store(Runner::Steam);
    assert_eq!(f.store, StoreFilter::Store(Runner::Gog));
    assert!(f.stores.is_empty());

    f.toggle_store(Runner::Gog);
    assert_eq!(f.store, StoreFilter::All);
    assert!(f.stores.is_empty());
    assert_eq!(f.active_count(), 0);
}

fn made_by(app: &str, title: &str, developer: &str, publisher: &str) -> Arc<GameInfo> {
    let mut g = (*of_genres(app, title, &[])).clone();
    g.developer = (!developer.is_empty()).then(|| developer.to_string());
    g.publisher = (!publisher.is_empty()).then(|| publisher.to_string());
    Arc::new(g)
}

#[test]
fn filters_by_developer_and_publisher() {
    let library = snapshot(vec![
        made_by("1", "Portal 2", "Valve", "Valve"),
        made_by("2", "Half-Life", "VALVE ", "Sierra"),
        made_by("3", "Hades", "Supergiant Games", "Supergiant Games"),
        made_by("4", "Mystery", "", ""),
    ]);
    let user = Arc::new(UserData::default());
    let none = Arc::new(HashSet::new());
    let f = ViewFilter {
        developers: ["valve".to_string()].into(),
        ..Default::default()
    };
    let shown = apply(&f, &[], &library, &user, &none, &none);
    let mut shown = titles(&shown);
    shown.sort_unstable();
    assert_eq!(shown, ["Half-Life", "Portal 2"]);
    assert_eq!(f.active_count(), 1);
    assert_eq!(f.describe(&UserData::default()).len(), 1);
    // Both facets narrow together.
    let f = ViewFilter {
        developers: ["Valve".to_string()].into(),
        publishers: ["Sierra".to_string()].into(),
        ..Default::default()
    };
    let shown = apply(&f, &[], &library, &user, &none, &none);
    assert_eq!(titles(&shown), ["Half-Life"]);
    let mut reset = f.clone();
    reset.reset_filters();
    assert!(reset.developers.is_empty() && reset.publishers.is_empty());
    // Views saved before these facets read as before.
    let old: ViewFilter = serde_json::from_str(r#"{"genres":["Action"]}"#).unwrap();
    assert!(old.developers.is_empty() && old.unknown.is_empty());
}

#[test]
fn filters_and_groups_by_genre() {
    let library = snapshot(vec![
        of_genres("1", "Celeste", &["Platformer", "Indie"]),
        of_genres("2", "Hades", &["Action", "Roguelike"]),
        of_genres("3", "Doom", &["action ", "Shooter"]),
        of_genres("4", "Mystery", &[]),
        of_genres("5", "Dead Cells", &["Roguelike", "Action"]),
    ]);
    let user = Arc::new(UserData::default());
    let none = Arc::new(HashSet::new());
    // One genre spelled two ways is one genre, named as first seen.
    assert_eq!(
        present_genres(&library)
            .into_iter()
            .map(|(_, name)| name)
            .collect::<Vec<_>>(),
        ["Action", "Indie", "Platformer", "Roguelike", "Shooter"]
    );
    let f = ViewFilter {
        genres: ["ACTION".to_string()].into(),
        ..Default::default()
    };
    let shown = apply(&f, &[], &library, &user, &none, &none);
    let mut shown = titles(&shown);
    shown.sort_unstable();
    assert_eq!(shown, ["Dead Cells", "Doom", "Hades"]);
    assert_eq!(f.active_count(), 1);
    assert_eq!(f.describe(&UserData::default()), ["ACTION"]);

    // Each game once, in its first genre's section; no genre last.
    let mut cache = FilteredGames::default();
    let f = ViewFilter {
        group: Grouping::Genre,
        ..Default::default()
    };
    let games = cache.get(&f, &[], &library, &user, &none, &none);
    assert_eq!(
        titles(&games),
        ["Hades", "Doom", "Celeste", "Dead Cells", "Mystery"]
    );
    let sections: Vec<_> = cache
        .groups()
        .iter()
        .map(|g| (g.kind.clone(), g.range.clone()))
        .collect();
    let genre = |name: &str| GroupKind::Genre(Some(Arc::from(name)));
    assert_eq!(
        sections,
        [
            (genre("Action"), 0..2),
            (genre("Platformer"), 2..3),
            (genre("Roguelike"), 3..4),
            (GroupKind::Genre(None), 4..5),
        ]
    );
}

fn played(app: &str, title: &str, modes: &[GameMode]) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: app.into(),
            title: title.into(),
            game_modes: modes.to_vec(),
            ..Default::default()
        }
        .finalize(),
    )
}

#[test]
fn filters_and_groups_by_game_mode() {
    use GameMode::*;
    let library = snapshot(vec![
        played("1", "Celeste", &[Single]),
        played("2", "Portal 2", &[Single, Coop, Local, Online]),
        played("3", "Deep Rock Galactic", &[Single, Coop, Online]),
        played("4", "Guild Wars 2", &[Online, Mmo, Coop]),
        played("5", "Mystery", &[]),
        played("6", "Rocket League", &[Local, Online]),
    ]);
    let user = Arc::new(UserData::default());
    let none = Arc::new(HashSet::new());
    let f = ViewFilter {
        modes: [Local, Mmo].into(),
        ..Default::default()
    };
    // Any of the chosen modes.
    let shown = apply(&f, &[], &library, &user, &none, &none);
    let mut shown = titles(&shown);
    shown.sort_unstable();
    assert_eq!(shown, ["Guild Wars 2", "Portal 2", "Rocket League"]);
    assert_eq!(f.active_count(), 1);
    assert_eq!(f.describe(&UserData::default()).len(), 1);
    let mut reset = f.clone();
    reset.reset_filters();
    assert!(reset.modes.is_empty());

    let mut cache = FilteredGames::default();
    let f = ViewFilter {
        group: Grouping::Mode,
        ..Default::default()
    };
    let games = cache.get(&f, &[], &library, &user, &none, &none);
    assert_eq!(
        titles(&games),
        [
            "Portal 2",
            "Rocket League",
            "Deep Rock Galactic",
            "Guild Wars 2",
            "Celeste",
            "Mystery"
        ]
    );
    let sections: Vec<_> = cache
        .groups()
        .iter()
        .map(|g| (g.kind.clone(), g.range.clone()))
        .collect();
    assert_eq!(
        sections,
        [
            (GroupKind::Mode(Some(Local)), 0..2),
            (GroupKind::Mode(Some(Coop)), 2..3),
            (GroupKind::Mode(Some(Mmo)), 3..4),
            (GroupKind::Mode(Some(Single)), 4..5),
            (GroupKind::Mode(None), 5..6),
        ]
    );
}

#[test]
fn keeps_criteria_it_does_not_know() {
    // A view a newer Irori saved: a facet and a mode this one doesn't
    // know, and a grouping it doesn't have.
    let json = r#"{"favourites_only": true, "modes": ["coop", "vr"],
        "group": "decade", "sort": "Metacritic", "price": {"max": 10},
        "moods": ["cozy"]}"#;
    let f: ViewFilter = serde_json::from_str(json).unwrap();
    assert!(f.favourites_only);
    assert_eq!(f.sort, LibrarySort::Title);
    let times: ViewFilter = serde_json::from_str(r#"{"sort": "TimesPlayed"}"#).unwrap();
    assert_eq!(times.sort, LibrarySort::TimesPlayed);
    assert_eq!(f.modes, [GameMode::Coop].into());
    assert_eq!(f.group, Grouping::None);
    assert_eq!(f.unknown.len(), 2);
    // Writing it again keeps the unknown facets as they were.
    let written = serde_json::to_value(&f).unwrap();
    assert_eq!(written["price"], serde_json::json!({"max": 10}));
    assert_eq!(written["moods"], serde_json::json!(["cozy"]));
    assert_eq!(written["modes"], serde_json::json!(["coop"]));
    let back: ViewFilter = serde_json::from_value(written).unwrap();
    assert_eq!(back, f);
    // Files without them read as before.
    let plain: ViewFilter = serde_json::from_str(r#"{"group": "mode"}"#).unwrap();
    assert_eq!(plain.group, Grouping::Mode);
    assert!(plain.unknown.is_empty() && plain.modes.is_empty());
}

#[test]
fn filters_by_the_strictest_age_rating() {
    use irori_core::{AgeRating, RatingSystem};
    let rated = |app: &str, title: &str, ratings: &[(RatingSystem, &str)]| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Steam),
                app_name: app.into(),
                title: title.into(),
                age_ratings: ratings
                    .iter()
                    .map(|(s, r)| AgeRating::new(*s, r, Vec::new(), None).unwrap())
                    .collect(),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let library = snapshot(vec![
        rated(
            "1",
            "Cars",
            &[(RatingSystem::Pegi, "3"), (RatingSystem::Esrb, "e")],
        ),
        rated(
            "2",
            "Knights",
            &[(RatingSystem::Pegi, "7"), (RatingSystem::Esrb, "e10")],
        ),
        rated("3", "Shooter", &[(RatingSystem::Esrb, "m")]),
        rated("4", "Pending", &[(RatingSystem::Esrb, "rp")]),
        rated("5", "Unrated", &[]),
    ]);
    let user = UserData::default();
    let none = HashSet::new();
    let shown = |max_age: Option<u8>, include_unrated: bool| {
        let f = ViewFilter {
            max_age,
            include_unrated,
            ..Default::default()
        };
        titles(&apply(&f, &[], &library, &user, &none, &none))
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(None, false).len(), 5);
    // ESRB's E is for ages 6 and up, so PEGI 3 alone doesn't let it in.
    assert!(shown(Some(3), false).is_empty());
    assert_eq!(shown(Some(7), false), ["Cars"]);
    // E10+ asks for 10: the strictest board decides.
    assert_eq!(shown(Some(12), false), ["Cars", "Knights"]);
    assert_eq!(
        shown(Some(16), true),
        ["Cars", "Knights", "Pending", "Unrated"]
    );

    let f = ViewFilter {
        max_age: Some(12),
        ..Default::default()
    };
    assert_eq!(f.active_count(), 1);
    // Saved views and the persisted view keep the limit.
    let json = serde_json::to_string(&f).unwrap();
    assert_eq!(serde_json::from_str::<ViewFilter>(&json).unwrap(), f);
    let old: ViewFilter = serde_json::from_str(r#"{"favourites_only": true}"#).unwrap();
    assert_eq!((old.max_age, old.include_unrated), (None, false));
    let mut f = f;
    f.reset_filters();
    assert_eq!(f.max_age, None);
}

#[test]
fn filters_by_play_status_counting_untouched_games_as_not_played() {
    use irori_services::PlayStatus;
    let library = sample();
    let mut user = UserData::default();
    user.play_status.insert(
        "legendary:b".into(),
        irori_services::PlayStatusRecord {
            status: PlayStatus::Beaten,
            since: "2026-10-01T10:00:00Z".into(),
        },
    );
    user.playtime.insert(
        "gog:1".into(),
        irori_core::game::PlaytimeRecord {
            total_minutes: 90,
            ..Default::default()
        },
    );
    let shown = |statuses: &[EffectiveStatus]| {
        let f = ViewFilter {
            statuses: statuses.iter().copied().collect(),
            ..Default::default()
        };
        assert_eq!(f.active_count(), usize::from(!statuses.is_empty()));
        let games = apply(&f, &[], &library, &user, &HashSet::new(), &HashSet::new());
        titles(&games)
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&[EffectiveStatus::Beaten]), ["Hades"]);
    assert_eq!(shown(&[EffectiveStatus::Played]), ["The Witcher 3"]);
    assert_eq!(
        shown(&[EffectiveStatus::NotPlayed, EffectiveStatus::Beaten]),
        ["Alan Wake", "Hades", "Itch game"]
    );
    assert_eq!(shown(&[]).len(), 4);
}

#[test]
fn query_is_not_persisted() {
    let f = ViewFilter {
        query: "secret".into(),
        install: InstallFilter::NotInstalled,
        categories: [
            CategoryFilter::Named("RPG".into()),
            CategoryFilter::Uncategorized,
        ]
        .into(),
        ..Default::default()
    };
    let json = serde_json::to_string(&f).unwrap();
    assert!(!json.contains("secret"));
    let back: ViewFilter = serde_json::from_str(&json).unwrap();
    assert_eq!(back.install, InstallFilter::NotInstalled);
    assert_eq!(back.categories, f.categories);
    assert!(back.query.is_empty());
    // Unknown or partial files fall back to defaults field by field.
    let partial: ViewFilter = serde_json::from_str(r#"{"favourites_only":true}"#).unwrap();
    assert!(partial.favourites_only);
}

#[test]
fn reads_single_category_files() {
    let read = |json: &str| serde_json::from_str::<ViewFilter>(json).unwrap().categories;
    assert!(read(r#"{"category":"all"}"#).is_empty());
    assert_eq!(
        read(r#"{"category":"uncategorized"}"#),
        [CategoryFilter::Uncategorized].into()
    );
    assert_eq!(
        read(r#"{"category":{"named":"RPG"}}"#),
        [CategoryFilter::Named("RPG".into())].into()
    );
    assert_eq!(
        read(r#"{"categories":["uncategorized",{"named":"RPG"}]}"#).len(),
        2
    );
}

#[test]
fn category_selection_follows_renames_and_deletes() {
    crate::i18n::register();
    let mut f = ViewFilter::default();
    f.toggle_category(CategoryFilter::Named("RPG".into()));
    f.toggle_category(CategoryFilter::Uncategorized);
    assert_eq!(
        f.category_heading(&UserData::default()),
        "Uncategorized, RPG"
    );
    f.rename_category("RPG", "Role-playing");
    assert!(
        f.categories
            .contains(&CategoryFilter::Named("Role-playing".into()))
    );
    f.toggle_category(CategoryFilter::Uncategorized);
    f.forget_category("Role-playing");
    assert!(f.categories.is_empty());
    for n in ["a", "b", "c", "d"] {
        f.toggle_category(CategoryFilter::Named(n.into()));
    }
    assert_eq!(f.category_heading(&UserData::default()), "4 categories");
}

#[test]
fn unavailable_store_falls_back_to_all() {
    let f = ViewFilter {
        store: StoreFilter::Store(Runner::Nile),
        ..Default::default()
    };
    assert_eq!(f.to_library_filter(&[Runner::Gog]).store, StoreFilter::All);
    assert_eq!(
        f.to_library_filter(&[Runner::Nile]).store,
        StoreFilter::Store(Runner::Nile)
    );
}

#[test]
fn uncategorized_and_named_categories() {
    // `sample()` is in snapshot (display) order; filters keep it.
    let lib = sample();
    let mut user = UserData::default();
    user.categories
        .entry("RPG".into())
        .or_default()
        .insert("gog:1".into());
    user.categories
        .entry("Roguelike".into())
        .or_default()
        .insert("legendary:b".into());
    let none = HashSet::new();
    let stores = Runner::ALL.to_vec();
    let with = |c: Vec<CategoryFilter>| ViewFilter {
        categories: c.into_iter().collect(),
        ..Default::default()
    };

    let f = with(vec![CategoryFilter::Uncategorized]);
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &none)),
        vec!["Alan Wake", "Itch game"]
    );
    let f = with(vec![CategoryFilter::Named("RPG".into())]);
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &none)),
        vec!["The Witcher 3"]
    );
    // Several categories show the union.
    let f = with(vec![
        CategoryFilter::Named("RPG".into()),
        CategoryFilter::Named("Roguelike".into()),
    ]);
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &none)),
        vec!["The Witcher 3", "Hades"]
    );
    let f = with(vec![
        CategoryFilter::Named("RPG".into()),
        CategoryFilter::Uncategorized,
    ]);
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &none)),
        vec!["The Witcher 3", "Alan Wake", "Itch game"]
    );
}

#[test]
fn categories_left_out_win_over_what_picks_their_games() {
    let lib = sample();
    let mut user = UserData::default();
    user.categories
        .entry("RPG".into())
        .or_default()
        .insert("gog:1".into());
    user.categories
        .entry("Played".into())
        .or_default()
        .extend(["gog:1".to_string(), "legendary:b".to_string()]);
    let none = HashSet::new();
    let stores = Runner::ALL.to_vec();
    let rpg = CategoryRef::Manual("RPG".into());

    let mut f = ViewFilter::default();
    f.toggle_excluded(&rpg);
    assert!(f.excludes_category(&rpg));
    assert_eq!(f.active_count(), 1);
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &none)),
        vec!["Alan Wake", "Hades", "Itch game"]
    );
    // Picked and left out at once: what is left out wins.
    f.toggle(&CategoryRef::Manual("Played".into()));
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &none)),
        vec!["Hades"]
    );
    // Picking a left-out category stops leaving it out, and back.
    f.toggle(&rpg);
    assert!(!f.excludes_category(&rpg) && f.shows_category(&rpg));
    f.toggle_excluded(&rpg);
    assert!(f.excludes_category(&rpg) && !f.shows_category(&rpg));
    // Renames and deletes follow, and the file keeps the choice.
    f.rename_category("RPG", "Role-playing");
    assert!(f.excludes_category(&CategoryRef::Manual("Role-playing".into())));
    let back: ViewFilter = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
    assert_eq!(back, f);
    f.forget_category("Role-playing");
    assert!(f.excluded_categories.is_empty());
    f.toggle_excluded(&CategoryRef::Smart("s-1".into()));
    f.forget_missing_smart(&user);
    assert!(!f.has_excluded_categories());
    // Nothing left out writes no key.
    let text = serde_json::to_string(&ViewFilter::default()).unwrap();
    assert!(!text.contains("excluded"));
}

#[test]
fn the_controller_filter_keeps_games_a_controller_plays() {
    use irori_core::ControllerSupport;
    let mut lib = sample();
    let mut games: Vec<GameInfo> = lib.games.iter().map(|g| (**g).clone()).collect();
    games[0].controller_support = Some(ControllerSupport::Full);
    games[2].controller_support = Some(ControllerSupport::Partial);
    lib.games = games.into_iter().map(Arc::new).collect();
    let (user, none, stores) = (UserData::default(), HashSet::new(), Runner::ALL.to_vec());
    let mut f = ViewFilter {
        controller: Some(ControllerSupport::Partial),
        ..Default::default()
    };
    assert_eq!(apply(&f, &stores, &lib, &user, &none, &none).len(), 2);
    f.controller = Some(ControllerSupport::Full);
    assert_eq!(apply(&f, &stores, &lib, &user, &none, &none).len(), 1);
    assert_eq!(f.active_count(), 1);
    let back: ViewFilter = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
    assert_eq!(back.controller, Some(ControllerSupport::Full));
    let unknown: ViewFilter = serde_json::from_str(r#"{"controller": "gyro"}"#).unwrap();
    assert_eq!(unknown.controller, None);
}

#[test]
fn shows_one_accounts_games_while_its_store_is_shown() {
    let mut lib = sample();
    let id = |app: &str| GameId::new(Runner::Legendary, app);
    lib.owners = [
        (id("a"), vec!["alice".to_string(), "bob".to_string()]),
        (id("b"), vec!["alice".to_string()]),
    ]
    .into();
    let user = UserData::default();
    let none = HashSet::new();
    let stores = Runner::ALL.to_vec();
    let mut f = ViewFilter {
        store: StoreFilter::Store(Runner::Legendary),
        account: Some(AccountFilter {
            runner: Runner::Legendary,
            account_id: "bob".into(),
        }),
        ..Default::default()
    };
    assert!(f.is_narrowed());
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &none)),
        vec!["Alan Wake"]
    );
    // Another store shown: the account does not apply.
    f.store = StoreFilter::All;
    assert_eq!(apply(&f, &stores, &lib, &user, &none, &none).len(), 4);
    // The only store offered counts as shown.
    assert_eq!(
        titles(&apply(&f, &[Runner::Legendary], &lib, &user, &none, &none)),
        vec!["Alan Wake"]
    );
    // The store no longer has several accounts: nothing to narrow by.
    lib.owners.clear();
    f.store = StoreFilter::Store(Runner::Legendary);
    assert_eq!(apply(&f, &stores, &lib, &user, &none, &none).len(), 2);
    f.clear_all();
    assert_eq!(f.account, None);
}

#[test]
fn hides_games_with_missing_files() {
    let lib = sample();
    let user = UserData::default();
    let none = HashSet::new();
    let stores = Runner::ALL.to_vec();
    let missing: HashSet<GameId> = [GameId::new(Runner::Legendary, "b")].into();
    let mut f = ViewFilter::default();
    assert_eq!(apply(&f, &stores, &lib, &user, &none, &missing).len(), 4);
    f.hide_unavailable = true;
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &missing)),
        vec!["The Witcher 3", "Alan Wake", "Itch game"]
    );
}

#[test]
fn offered_stores_include_logged_in_and_non_empty() {
    let lib = sample();
    let mut with_games = PerRevision::default();
    let stores = offered_stores(with_games.get(&lib, stores_with_games), &|r| {
        r == Runner::Zoom
    });
    assert_eq!(
        stores,
        vec![
            Runner::Legendary,
            Runner::Gog,
            Runner::Zoom,
            Runner::Sideload
        ]
    );
    let stores = offered_stores(with_games.get(&lib, stores_with_games), &|r| {
        r != Runner::Gog
    });
    assert!(stores.contains(&Runner::Legendary));
    assert!(stores.contains(&Runner::Nile));
    assert!(stores.contains(&Runner::Gog));
    // Asked every frame, the library is read once per revision.
    assert_eq!(with_games.computes(), 1);
}

#[test]
fn cache_recomputes_only_when_inputs_change() {
    let _guard = crate::ui_tests::UI_TEST_LOCK.lock();
    let lib = sample();
    let user = Arc::new(UserData::default());
    let updates = Arc::new(HashSet::new());
    let missing = Arc::new(HashSet::new());
    let stores = Runner::ALL.to_vec();
    let mut cache = FilteredGames::default();
    let mut f = ViewFilter::default();

    let a = cache.get(&f, &stores, &lib, &user, &updates, &missing);
    let b = cache.get(&f, &stores, &lib, &user, &updates, &missing);
    assert_eq!(cache.recomputes(), 1);
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(
        cache.position(&GameId::new(Runner::Legendary, "b")),
        Some(2)
    );

    // A new user-data snapshot (even with equal content) is a new input.
    let user2 = Arc::new(UserData::default());
    cache.get(&f, &stores, &lib, &user2, &updates, &missing);
    assert_eq!(cache.recomputes(), 2);

    f.install = InstallFilter::Installed;
    let c = cache.get(&f, &stores, &lib, &user2, &updates, &missing);
    assert_eq!(cache.recomputes(), 3);

    // New availability results are a new input.
    let missing2 = Arc::new(HashSet::new());
    cache.get(&f, &stores, &lib, &user2, &updates, &missing2);
    assert_eq!(cache.recomputes(), 4);
    assert_eq!(c.len(), 3);
    assert_eq!(cache.position(&GameId::new(Runner::Legendary, "a")), None);
}

#[test]
fn groups_by_play_status_keeping_the_order_within_each() {
    let _guard = crate::ui_tests::UI_TEST_LOCK.lock();
    use irori_services::{PlayStatus, PlayStatusRecord};
    let lib = snapshot(vec![
        game(Runner::Gog, "1", "Alan Wake", true),
        game(Runner::Gog, "2", "Celeste", true),
        game(Runner::Gog, "3", "Hades", true),
        game(Runner::Gog, "4", "Inside", false),
        game(Runner::Gog, "5", "Outer Wilds", true),
        game(Runner::Gog, "6", "Tunic", true),
    ]);
    let mut user = UserData::default();
    let mut set = |app: &str, status| {
        user.play_status.insert(
            format!("gog:{app}"),
            PlayStatusRecord {
                status,
                since: "2026-10-01T10:00:00Z".into(),
            },
        );
    };
    set("6", PlayStatus::Playing);
    set("2", PlayStatus::Playing);
    set("3", PlayStatus::Beaten);
    set("5", PlayStatus::PlanToPlay);
    user.playtime.insert(
        "gog:4".into(),
        irori_core::game::PlaytimeRecord {
            total_minutes: 30,
            ..Default::default()
        },
    );
    let user = Arc::new(user);
    let none = Arc::new(HashSet::new());
    let mut cache = FilteredGames::default();
    let mut f = ViewFilter {
        group: Grouping::Status,
        ..Default::default()
    };

    let games = cache.get(&f, &[], &lib, &user, &none, &none);
    // Playing, then Plan to play, Played and Not played, finished last;
    // titles stay A–Z inside each section and empty sections are left out.
    assert_eq!(
        titles(&games),
        [
            "Celeste",
            "Tunic",
            "Outer Wilds",
            "Inside",
            "Alan Wake",
            "Hades"
        ]
    );
    let sections: Vec<_> = cache
        .groups()
        .iter()
        .map(|g| (g.kind.clone(), g.range.clone()))
        .collect();
    let status = GroupKind::Status;
    assert_eq!(
        sections,
        [
            (status(EffectiveStatus::Playing), 0..2),
            (status(EffectiveStatus::PlanToPlay), 2..3),
            (status(EffectiveStatus::Played), 3..4),
            (status(EffectiveStatus::NotPlayed), 4..5),
            (status(EffectiveStatus::Beaten), 5..6),
        ]
    );
    // Focus follows the grouped order.
    assert_eq!(cache.position(&GameId::new(Runner::Gog, "6")), Some(1));
    assert_eq!(cache.position(&GameId::new(Runner::Gog, "3")), Some(5));

    // Grouping is derived with the list: drawing again changes nothing.
    cache.get(&f, &[], &lib, &user, &none, &none);
    assert_eq!(cache.recomputes(), 1);

    // Reversing reverses inside each section, not the sections.
    f.descending = true;
    let games = cache.get(&f, &[], &lib, &user, &none, &none);
    assert_eq!(
        titles(&games),
        [
            "Tunic",
            "Celeste",
            "Outer Wilds",
            "Inside",
            "Alan Wake",
            "Hades"
        ]
    );

    // Filters narrow the sections; resetting them keeps the grouping.
    f.install = InstallFilter::Installed;
    f.reset_filters();
    assert_eq!(f.group, Grouping::Status);
    assert_eq!(f.active_count(), 0);
    f.statuses = [EffectiveStatus::Beaten].into();
    cache.get(&f, &[], &lib, &user, &none, &none);
    assert_eq!(cache.groups().len(), 1);

    // Ungrouped lists have no sections.
    f.group = Grouping::None;
    f.statuses.clear();
    cache.get(&f, &[], &lib, &user, &none, &none);
    assert!(cache.groups().is_empty());
}

#[test]
fn release_windows_count_calendar_years() {
    let (any, this, five, older) = (
        ReleaseWindow::Any,
        ReleaseWindow::ThisYear,
        ReleaseWindow::LastFiveYears,
        ReleaseWindow::Older,
    );
    assert!(any.contains(None, 2026));
    assert!(!this.contains(None, 2026));
    assert!(this.contains(Some("2026-03-01"), 2026));
    assert!(!this.contains(Some("2025-12-31"), 2026));
    assert!(five.contains(Some("2022-01-01T00:00:00+0000"), 2026));
    assert!(!five.contains(Some("2021-12-31"), 2026));
    assert!(older.contains(Some("2021-12-31"), 2026));
    assert!(!older.contains(Some("2022-01-01"), 2026));
    assert!(!older.contains(Some("garbage"), 2026));
}

#[test]
fn view_filter_persists_score_provider_and_keeps_it_on_reset() {
    let mut filter = ViewFilter {
        sort: LibrarySort::Score,
        score_provider: ScoreProvider::OpenCritic,
        favourites_only: true,
        ..Default::default()
    };
    let json = serde_json::to_value(&filter).unwrap();
    assert_eq!(json["score_provider"], serde_json::json!("openCritic"));
    let back: ViewFilter = serde_json::from_value(json).unwrap();
    assert_eq!(back.score_provider, ScoreProvider::OpenCritic);

    let default_json = serde_json::to_value(ViewFilter::default()).unwrap();
    assert!(default_json.get("score_provider").is_none());

    filter.reset_filters();
    assert!(!filter.favourites_only);
    assert_eq!(filter.sort, LibrarySort::Score);
    assert_eq!(filter.score_provider, ScoreProvider::OpenCritic);
}

#[test]
fn exo_collections_filter_combines_with_systems_and_converts_to_smart_category() {
    let mut plain_dos = (*game(Runner::Emulation, "1", "Quake", true)).clone();
    plain_dos.system = Some("dos".into());
    let mut exodos = (*game(Runner::Emulation, "2", "Commander Keen", true)).clone();
    exodos.system = Some("dos".into());
    exodos.exo_collection = Some("eXoDOS".into());
    let mut snes = (*game(Runner::Emulation, "3", "Chrono Trigger", true)).clone();
    snes.system = Some("snes".into());

    let lib = snapshot(vec![Arc::new(plain_dos), Arc::new(exodos), Arc::new(snes)]);
    let user = UserData::default();
    let none = HashSet::new();
    let stores = Runner::ALL.to_vec();

    assert_eq!(present_exo_collections(&lib), vec![("eXoDOS".into(), 1)]);

    let mut f = ViewFilter::default();
    f.exo_collections.insert("eXoDOS".into());
    assert_eq!(f.active_count(), 1);
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &none)),
        vec!["Commander Keen"]
    );

    // Combining a system and an eXo collection inside the System drill-down is a union.
    f.systems.insert("snes".into());
    assert_eq!(
        titles(&apply(&f, &stores, &lib, &user, &none, &none)),
        vec!["Commander Keen", "Chrono Trigger"]
    );

    let (smart, rest) = crate::categories::smart_from_view("Retro", &f);
    assert!(rest.exo_collections.is_empty());
    assert!(smart.rules.iter().any(|c| matches!(
        &c.rule,
        Some(irori_services::Rule::ExoCollection { collections }) if collections.contains("eXoDOS")
    )));

    f.reset_filters();
    assert!(f.exo_collections.is_empty());
}

#[test]
fn achievement_filters_narrow_games_and_convert_to_smart_category() {
    let g_mastered = game(Runner::Emulation, "1", "Super Metroid", true);
    let g_progress = game(Runner::Steam, "2", "Hades", true);
    let g_not_started = game(Runner::Gog, "3", "Hollow Knight", true);
    let g_none = game(Runner::Sideload, "4", "Notepad", true);

    let lib = snapshot(vec![g_mastered, g_progress, g_not_started, g_none]);
    let user = UserData::default();
    let cats = CategoryIndex::default();
    let none = HashSet::new();
    let stores = Runner::ALL.to_vec();

    let mut ach = AchievementIndex::default();
    ach.games.insert(
        "emulation:1".into(),
        irori_services::GameAchievements {
            total: 20,
            unlocked: 20,
            hardcore: 20,
            mastered: true,
            ..Default::default()
        },
    );
    ach.games.insert(
        "steam:2".into(),
        irori_services::GameAchievements {
            total: 40,
            unlocked: 12,
            ..Default::default()
        },
    );
    ach.games.insert(
        "gog:3".into(),
        irori_services::GameAchievements {
            total: 30,
            unlocked: 0,
            ..Default::default()
        },
    );

    let mut f = ViewFilter {
        has_achievements_only: true,
        ..Default::default()
    };
    assert_eq!(f.active_count(), 1);
    let games = apply_in_with_achievements(&f, &stores, &lib, &user, &cats, &none, &none, &ach);
    let mut got = titles(&games);
    got.sort();
    assert_eq!(got, vec!["Hades", "Hollow Knight", "Super Metroid"]);

    f.achievement_statuses.insert(AchievementStatus::Mastered);
    assert_eq!(f.active_count(), 2);
    assert_eq!(
        titles(&apply_in_with_achievements(
            &f, &stores, &lib, &user, &cats, &none, &none, &ach
        )),
        vec!["Super Metroid"]
    );

    f.has_achievements_only = false;
    f.achievement_statuses.clear();
    f.achievement_statuses.insert(AchievementStatus::InProgress);
    f.achievement_statuses.insert(AchievementStatus::NotStarted);
    assert_eq!(
        titles(&apply_in_with_achievements(
            &f, &stores, &lib, &user, &cats, &none, &none, &ach
        )),
        vec!["Hades", "Hollow Knight"]
    );

    let (smart, rest) = crate::categories::smart_from_view("Hunting", &f);
    assert!(rest.achievement_statuses.is_empty());
    assert!(smart.rules.iter().any(|c| matches!(
        &c.rule,
        Some(irori_services::Rule::AchievementStatus { statuses })
            if statuses.contains(&AchievementStatus::InProgress)
    )));
}

#[test]
fn prefix_grouping_filtering_and_tool_hiding_work_deterministically() {
    use irori_services_prefixes::LibraryPrefixIndex;
    use irori_services_prefixes::grouping::OWN_PREFIX_KEY;

    let g1 = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "skyrim".into(),
            title: "Skyrim".into(),
            is_installed: true,
            ..Default::default()
        }
        .finalize(),
    );
    let g2 = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "fallout".into(),
            title: "Fallout".into(),
            is_installed: true,
            ..Default::default()
        }
        .finalize(),
    );
    let tool = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "mo2".into(),
            title: "Mod Organizer 2".into(),
            is_installed: true,
            ..Default::default()
        }
        .finalize(),
    );
    let solo = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "solo".into(),
            title: "Solo Indie".into(),
            is_installed: true,
            ..Default::default()
        }
        .finalize(),
    );
    let (id1, id2, tool_id, solo_id) = (g1.id(), g2.id(), tool.id(), solo.id());
    let lib = snapshot(vec![g2, tool, g1, solo]);
    let user = Arc::new(UserData::default());
    let cats = Arc::new(CategoryIndex::default());
    let none = Arc::new(HashSet::new());
    let ach = Arc::new(AchievementIndex::default());

    let mut index = LibraryPrefixIndex::default();
    index.game_section.insert(id1.clone(), "bethesda".into());
    index.game_section.insert(id2.clone(), "bethesda".into());
    index
        .game_section
        .insert(solo_id.clone(), OWN_PREFIX_KEY.into());
    index
        .section_names
        .insert("bethesda".into(), "Bethesda".into());
    let mut keys = HashMap::new();
    keys.insert(id1, vec!["bethesda".into(), "/prefixes/bethesda".into()]);
    keys.insert(id2, vec!["bethesda".into(), "/prefixes/bethesda".into()]);
    keys.insert(solo_id, vec!["/prefixes/solo".into()]);
    index.game_prefix_keys = Arc::new(keys);
    index.hidden_tools.insert(tool_id);
    let index = Arc::new(index);

    // Grouping::Prefix places Bethesda games together, collapses single unmanaged
    // prefix into Own prefix, and hides !show_in_library prefix tools.
    let mut cache = FilteredGames::default();
    let f = ViewFilter {
        group: Grouping::Prefix,
        ..Default::default()
    };
    let games = cache.get_in_with_prefixes(
        &f,
        &[],
        &lib,
        &user,
        &cats,
        PrefixFilterExtras {
            updates: &none,
            missing: &none,
            achievements: &ach,
            prefixes: Some(&index),
        },
    );
    assert_eq!(titles(&games), vec!["Fallout", "Skyrim", "Solo Indie"]);
    let groups: Vec<_> = cache
        .groups()
        .iter()
        .map(|g| (g.kind.clone(), g.range.clone()))
        .collect();
    assert_eq!(
        groups,
        vec![
            (
                GroupKind::Prefix("bethesda".into(), Some(Arc::from("Bethesda"))),
                0..2
            ),
            (GroupKind::Prefix(OWN_PREFIX_KEY.into(), None), 2..3),
        ]
    );

    // ViewFilter::prefix narrows strictly to games in that prefix, counts as 1
    // active filter, round-trips JSON, and clears on reset_filters().
    let mut filtered = ViewFilter {
        prefix: Some("bethesda".into()),
        ..Default::default()
    };
    assert_eq!(filtered.active_count(), 1);
    let json = serde_json::to_string(&filtered).unwrap();
    assert_eq!(serde_json::from_str::<ViewFilter>(&json).unwrap(), filtered);
    let narrowed = cache.get_in_with_prefixes(
        &filtered,
        &[],
        &lib,
        &user,
        &cats,
        PrefixFilterExtras {
            updates: &none,
            missing: &none,
            achievements: &ach,
            prefixes: Some(&index),
        },
    );
    assert_eq!(titles(&narrowed), vec!["Fallout", "Skyrim"]);
    filtered.reset_filters();
    assert!(filtered.prefix.is_none());
}

#[test]
fn cnc_ddraw_only_filters_1990_to_2003_classics_and_round_trips_json() {
    let mut ra2 = (*game(Runner::Gog, "ra2", "Command & Conquer: Red Alert 2", true)).clone();
    ra2.release_date = Some("2000-10-23".into());
    let mut aoe2_de = (*game(
        Runner::Steam,
        "aoe2de",
        "Age of Empires II: Definitive Edition",
        true,
    ))
    .clone();
    aoe2_de.release_date = Some("2019-11-14".into());
    let mut modern = (*game(Runner::Steam, "hades", "Hades", false)).clone();
    modern.release_date = Some("2020-09-17".into());

    let lib = snapshot(vec![Arc::new(ra2), Arc::new(aoe2_de), Arc::new(modern)]);
    let user = UserData::default();
    let none = HashSet::new();

    let default_json = serde_json::to_string(&ViewFilter::default()).unwrap();
    assert!(!default_json.contains("cnc_ddraw_only"));

    let mut f = ViewFilter {
        cnc_ddraw_only: true,
        ..Default::default()
    };
    assert_eq!(f.active_count(), 1);
    let raw = serde_json::to_string(&f).unwrap();
    assert_eq!(serde_json::from_str::<ViewFilter>(&raw).unwrap(), f);

    let shown = apply(&f, &[], &lib, &user, &none, &none);
    assert_eq!(titles(&shown), vec!["Command & Conquer: Red Alert 2"]);

    f.reset_filters();
    assert!(!f.cnc_ddraw_only);
}
