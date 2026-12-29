use super::*;

fn game(app: &str, title: &str, f: impl FnOnce(&mut GameInfo)) -> Arc<GameInfo> {
    let mut g = GameInfo {
        app_name: app.into(),
        title: title.into(),
        ..Default::default()
    };
    f(&mut g);
    Arc::new(g.finalize())
}

fn library(games: Vec<Arc<GameInfo>>) -> LibrarySnapshot {
    let mut s = LibrarySnapshot::default();
    s.games = games;
    s
}

#[test]
fn series_stems() {
    assert_eq!(
        series_stem("The Witcher 3: Wild Hunt").as_deref(),
        Some("witcher")
    );
    assert_eq!(series_stem("The Witcher 2").as_deref(), Some("witcher"));
    assert_eq!(series_stem("Dark Souls III").as_deref(), Some("dark souls"));
    assert_eq!(
        series_stem("Dark Souls: Remastered").as_deref(),
        Some("dark souls")
    );
    assert_eq!(series_stem("Half-Life 2").as_deref(), Some("half life"));
    assert_eq!(
        series_stem("Mass Effect Legendary Edition").as_deref(),
        Some("mass effect legendary")
    );
    assert_eq!(series_stem("Ys"), None);
    assert!(same_series("doom", "doom eternal"));
    assert!(!same_series("dark", "darksiders"));
}

#[test]
fn edition_key_collapses_goty_and_remastered_variants() {
    assert_eq!(
        edition_key("Middle-earth™: Shadow of Mordor™"),
        edition_key("Middle-earth™: Shadow of Mordor™ Game of the Year Edition")
    );
    assert_ne!(
        edition_key("Middle-earth™: Shadow of Mordor™"),
        edition_key("Middle-earth™: Shadow of War™")
    );
}

#[test]
fn ranks_series_then_studio_then_genres() {
    let me = game("w3", "The Witcher 3: Wild Hunt", |g| {
        g.developer = Some("CD PROJEKT RED".into());
        g.publisher = Some("CD PROJEKT S.A.".into());
        g.genres = vec!["RPG".into(), "Open world".into(), "Action".into()];
    });
    let games = vec![
        me.clone(),
        game("w2", "The Witcher 2: Assassins of Kings", |_| {}),
        game("cp", "Cyberpunk 2077", |g| {
            g.developer = Some("CD Projekt Red".into());
            g.publisher = Some("CD Projekt SA".into());
        }),
        game("gw", "Gwent", |g| {
            g.publisher = Some("CD PROJEKT S.A.".into())
        }),
        game("sk", "Skyrim", |g| {
            g.genres = vec!["RPG".into(), "Open World".into()];
        }),
        // One shared broad genre is not enough.
        game("dm", "Doom", |g| {
            g.genres = vec!["Action".into(), "Shooter".into()]
        }),
        game("hidden", "The Witcher Enhanced Edition", |_| {}),
    ];
    let lib = library(games);
    let mut user = UserData::default();
    user.hidden.insert(
        GameInfo {
            app_name: "hidden".into(),
            ..Default::default()
        }
        .id()
        .key(),
    );
    let related = related_games(&me, &[], &lib, &user, 10);
    let titles: Vec<&str> = related.iter().map(|r| r.game.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "The Witcher 2: Assassins of Kings",
            "Cyberpunk 2077",
            "Skyrim",
            "Gwent"
        ]
    );
    assert_eq!(related[0].reason, RelatedReason::Series);
    assert_eq!(
        related[1].reason,
        RelatedReason::Developer("CD PROJEKT RED".into())
    );
    assert_eq!(
        related[2].reason,
        RelatedReason::Genres(vec!["RPG".into(), "Open world".into()])
    );
    assert_eq!(
        related[3].reason,
        RelatedReason::Publisher("CD PROJEKT S.A.".into())
    );
    // The page's richer genres take over the entry's.
    let more = related_games(&me, &["Shooter".into(), "Action".into()], &lib, &user, 10);
    assert!(more.iter().any(|r| r.game.title == "Doom"));
}

#[test]
fn rejects_broad_action_adventure_noise_and_deduplicates_editions() {
    let me = game("sow", "Middle-earth™: Shadow of War™", |g| {
        g.genres = vec!["Action".into(), "Adventure".into()];
        g.store_tags = vec![
            "Open World".into(),
            "Stealth".into(),
            "Dark Fantasy".into(),
            "Action".into(),
        ];
    });
    let games = vec![
        me.clone(),
        game("som1", "Middle-earth™: Shadow of Mordor™", |g| {
            g.is_installed = false;
        }),
        game(
            "som2",
            "Middle-earth™: Shadow of Mordor™ Game of the Year Edition",
            |g| {
                g.is_installed = true;
            },
        ),
        game(
            "som_dlc",
            "Middle-earth™: Shadow of War™ Season Pass",
            |g| {
                g.is_dlc = true;
            },
        ),
        // Broad-only Action + Adventure noise must NOT match.
        game("gunk", "The Gunk", |g| {
            g.genres = vec!["Action".into(), "Adventure".into()];
            g.store_tags = vec!["Action".into(), "Adventure".into(), "Indie".into()];
        }),
        // Genuine specific tag match MUST rank cleanly.
        game("ac", "Assassin's Creed Origins", |g| {
            g.genres = vec!["Action".into(), "Adventure".into()];
            g.store_tags = vec!["Open World".into(), "Stealth".into(), "Parkour".into()];
        }),
    ];
    let lib = library(games);
    let user = UserData::default();
    let related = related_games(&me, &[], &lib, &user, 4);
    let titles: Vec<&str> = related.iter().map(|r| r.game.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Middle-earth™: Shadow of Mordor™ Game of the Year Edition",
            "Assassin's Creed Origins"
        ]
    );
    assert_eq!(related[0].reason, RelatedReason::Series);
    assert!(matches!(related[1].reason, RelatedReason::Tags(_)));
}

#[test]
fn matches_gameplay_families_across_stores_and_rejects_mood_only_horror() {
    let me = game("dawn", "20 Minutes Till Dawn", |g| {
        g.genres = vec!["Action".into(), "Casual".into()];
        g.store_tags = vec![
            "Action Roguelike".into(),
            "Bullet Hell".into(),
            "Survival".into(),
            "Roguelite".into(),
            "Shoot 'Em Up".into(),
            "Top-Down Shooter".into(),
            // Low-ranked noisy community tags past Top 6 MUST be ignored:
            "Lovecraftian".into(),
            "Horror".into(),
            "RPG".into(),
            "Strategy".into(),
            "Combat".into(),
        ];
    });
    let games = vec![
        me.clone(),
        // Cross-family Top-6 tag match: Roguelite + Bullet Heaven.
        game("vs", "Vampire Survivors", |g| {
            g.store_tags = vec![
                "Roguelite".into(),
                "Bullet Heaven".into(),
                "Pixel Graphics".into(),
            ];
        }),
        // Cross-store genre-only match (no cached store_tags at all!).
        game("brotato", "Brotato", |g| {
            g.genres = vec!["Action".into(), "Roguelite".into(), "Arena Shooter".into()];
        }),
        // Mood-only overlap (Survival + Horror) MUST be rejected.
        game("hio", "Hell is Others", |g| {
            g.store_tags = vec![
                "Survival".into(),
                "Horror".into(),
                "Extraction Shooter".into(),
                "Dark".into(),
            ];
        }),
        // Umbrella RPG + Strategy games MUST NOT leak via tags #9/#10.
        game("bg3", "Baldur's Gate", |g| {
            g.store_tags = vec!["RPG".into(), "Strategy".into(), "Story Rich".into()];
        }),
        // Single loose Roguelite tag on a hex deckbuilder MUST NOT match.
        game("maho", "Mahokenshi", |g| {
            g.store_tags = vec![
                "Deckbuilding".into(),
                "Turn-Based Strategy".into(),
                "Roguelite".into(),
                "Fantasy".into(),
            ];
        }),
    ];
    let lib = library(games);
    let user = UserData::default();
    let related = related_games(&me, &[], &lib, &user, 12);
    let titles: Vec<&str> = related.iter().map(|r| r.game.title.as_str()).collect();
    assert!(titles.contains(&"Vampire Survivors"), "{titles:?}");
    assert!(titles.contains(&"Brotato"), "{titles:?}");
    assert!(!titles.contains(&"Hell is Others"), "{titles:?}");
    assert!(!titles.contains(&"Baldur's Gate"), "{titles:?}");
    assert!(!titles.contains(&"Mahokenshi"), "{titles:?}");
}

#[test]
fn rejects_open_world_platformer_or_puzzle_noise_for_action_rpg() {
    let me = game("cd", "Crimson Desert Enhanced", |g| {
        g.extra = Some(irori_core::ExtraInfo {
            developers: vec!["Pearl Abyss".into()],
            ..Default::default()
        });
        g.store_tags = vec![
            "Open World".into(),
            "Singleplayer".into(),
            "Action".into(),
            "Exploration".into(),
            "Adventure".into(),
            "Combat".into(),
            "Action RPG".into(),
            "Fantasy".into(),
            "Medieval".into(),
        ];
    });
    let games = vec![
        me.clone(),
        // Installed 3D comedy platformer sharing Open World + Exploration MUST NOT match.
        game("bob", "Bang-On Balls: Chronicles", |g| {
            g.is_installed = true;
            g.store_tags = vec![
                "3D Platformer".into(),
                "Action".into(),
                "Comedy".into(),
                "Co-op".into(),
                "Open World".into(),
                "Sandbox".into(),
                "Exploration".into(),
            ];
        }),
        // Cozy puzzle game sharing Open World + Exploration MUST NOT match.
        game("eg", "Evergarden", |g| {
            g.store_tags = vec![
                "Puzzle".into(),
                "Exploration".into(),
                "Open World".into(),
                "Cozy".into(),
            ];
        }),
        // Top-down shooter sharing Open World + Sandbox MUST NOT match.
        game("wwg", "Wizard with a Gun", |g| {
            g.store_tags = vec![
                "Twin Stick Shooter".into(),
                "Sandbox".into(),
                "Open World".into(),
                "Exploration".into(),
            ];
        }),
        // Same developer (Pearl Abyss) via extra.developers MUST rank #1.
        game("bd", "Black Desert", |g| {
            g.developer = Some("Pearl Abyss".into());
            g.store_tags = vec![
                "MMORPG".into(),
                "Open World".into(),
                "Action RPG".into(),
                "Fantasy".into(),
            ];
        }),
        // Genuine medieval open-world Action RPG MUST match.
        game("acv", "Assassin's Creed Valhalla", |g| {
            g.store_tags = vec![
                "Open World".into(),
                "Action RPG".into(),
                "Medieval".into(),
                "Exploration".into(),
                "Combat".into(),
            ];
        }),
    ];
    let lib = library(games);
    let user = UserData::default();
    let related = related_games(&me, &[], &lib, &user, 6);
    let titles: Vec<&str> = related.iter().map(|r| r.game.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Black Desert", "Assassin's Creed Valhalla"],
        "{titles:?}"
    );
    assert_eq!(
        related[0].reason,
        RelatedReason::Developer("Pearl Abyss".into())
    );
}

#[test]
fn matches_open_world_rpgs_when_source_tags_are_umbrella_heavy_without_comedy_leak() {
    // Real Steam top-12 tags for Crimson Desert (no "Action RPG" tag;
    // "RPG" at #8 and "Action-Adventure" at #10).
    let me = game("cd", "Crimson Desert Enhanced", |g| {
        g.store_tags = vec![
            "Open World".into(),
            "Singleplayer".into(),
            "Action".into(),
            "Exploration".into(),
            "Adventure".into(),
            "Combat".into(),
            "Fantasy".into(),
            "RPG".into(),
            "Medieval".into(),
            "Action-Adventure".into(),
            "Third Person".into(),
            "Dragons".into(),
        ];
    });
    let games = vec![
        me.clone(),
        game("bob", "Bang-On Balls: Chronicles", |g| {
            g.is_installed = true;
            g.store_tags = vec![
                "Combat".into(),
                "Co-op".into(),
                "Open World".into(),
                "Local Co-Op".into(),
                "Sandbox".into(),
                "Singleplayer".into(),
                "Adventure".into(),
                "Split Screen".into(),
                "Online Co-Op".into(),
                "Action".into(),
                "Exploration".into(),
                "Funny".into(),
            ];
        }),
        game("w3", "The Witcher 3: Wild Hunt", |g| {
            g.store_tags = vec![
                "Open World".into(),
                "RPG".into(),
                "Story Rich".into(),
                "Atmospheric".into(),
                "Fantasy".into(),
                "Adventure".into(),
                "Singleplayer".into(),
                "Medieval".into(),
            ];
        }),
        game("er", "ELDEN RING", |g| {
            g.store_tags = vec![
                "Souls-like".into(),
                "Open World".into(),
                "Dark Fantasy".into(),
                "RPG".into(),
                "Difficult".into(),
                "Action RPG".into(),
                "Fantasy".into(),
            ];
        }),
        game("acv", "Assassin's Creed Valhalla", |g| {
            g.store_tags = vec![
                "Open World".into(),
                "Action-Adventure".into(),
                "Vikings".into(),
                "RPG".into(),
                "Naval".into(),
                "Exploration".into(),
            ];
        }),
    ];
    let lib = library(games);
    let user = UserData::default();
    let related = related_games(&me, &[], &lib, &user, 6);
    let titles: Vec<&str> = related.iter().map(|r| r.game.title.as_str()).collect();
    assert!(titles.contains(&"The Witcher 3: Wild Hunt"), "{titles:?}");
    assert!(titles.contains(&"ELDEN RING"), "{titles:?}");
    assert!(titles.contains(&"Assassin's Creed Valhalla"), "{titles:?}");
    assert!(!titles.contains(&"Bang-On Balls: Chronicles"), "{titles:?}");

    // Conversely, a co-op sandbox platformer whose first 10 raw Steam tags are
    // dominated by broad/co-op labels MUST still reach its real subgenres
    // ("Physics", "Collectathon", "3D Platformer") and match comedy/sandbox peers.
    let bob = game("bob", "Bang-On Balls: Chronicles", |g| {
        g.store_tags = vec![
            "Combat".into(),
            "Co-op".into(),
            "Open World".into(),
            "Local Co-Op".into(),
            "Sandbox".into(),
            "Singleplayer".into(),
            "Adventure".into(),
            "Split Screen".into(),
            "Online Co-Op".into(),
            "Action".into(),
            "Exploration".into(),
            "Funny".into(),
            "Multiplayer".into(),
            "Physics".into(),
            "Collectathon".into(),
            "3D Platformer".into(),
            "Comedy".into(),
        ];
    });
    let bob_lib = library(vec![
        bob.clone(),
        me.clone(),
        game("dt", "Demon Turf", |g| {
            g.store_tags = vec![
                "Cute".into(),
                "Exploration".into(),
                "Funny".into(),
                "3D Platformer".into(),
                "Collectathon".into(),
            ];
        }),
        game("gs", "Goat Simulator", |g| {
            g.store_tags = vec![
                "Simulation".into(),
                "Funny".into(),
                "Comedy".into(),
                "Open World".into(),
                "Sandbox".into(),
                "Physics".into(),
            ];
        }),
    ]);
    let bob_related = related_games(&bob, &[], &bob_lib, &user, 6);
    let bob_titles: Vec<&str> = bob_related.iter().map(|r| r.game.title.as_str()).collect();
    assert!(bob_titles.contains(&"Demon Turf"), "{bob_titles:?}");
    assert!(bob_titles.contains(&"Goat Simulator"), "{bob_titles:?}");
    assert!(
        !bob_titles.contains(&"Crimson Desert Enhanced"),
        "{bob_titles:?}"
    );
}
