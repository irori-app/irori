use super::*;

#[test]
fn tag_terms_match_steam_tags_loosely() {
    let q = ParsedQuery::new("hades TAG:rogue-like tag:co_op,Open-World");
    assert_eq!(q.text, "hades");
    assert_eq!(
        q.tags,
        [
            vec!["roguelike".to_owned()],
            vec!["coop".into(), "openworld".into()]
        ]
    );
    let tags = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(q.tags_match(&tags(&["Roguelike", "Open World"])));
    assert!(!q.tags_match(&tags(&["Roguelike"])));
    assert!(ParsedQuery::new("portal").tags_match::<&str>(&[]));
    // A bare incomplete operator is ignored while typing instead of searching for "tag".
    assert_eq!(ParsedQuery::new("tag:").text, "");
    assert_eq!(ParsedQuery::new("tag: x").text, "x");
    assert_eq!(ParsedQuery::new("-tag: x").text, "x");
}

#[test]
fn excluded_tags_genres_and_exo_terms_match() {
    let q = ParsedQuery::new("doom tag:rpg -tag:early-access,vr -exo:exodos");
    assert_eq!(q.text, "doom");
    assert_eq!(q.tags, [vec!["rpg".to_owned()]]);
    assert_eq!(
        q.excluded_tags,
        [vec!["earlyaccess".to_owned(), "vr".to_owned()]]
    );
    assert_eq!(q.excluded_exo, [vec!["exodos".to_owned()]]);

    let no_tags: &[&str] = &[];
    assert!(q.tags_match_with_genres(no_tags, &["RPG".into()]));
    assert!(!q.tags_match_with_genres(&["Early Access"], &["RPG".into()]));
    assert!(!q.tags_match_with_genres(no_tags, &["RPG".into(), "VR".into()]));

    assert!(q.exo_match(None));
    assert!(q.exo_match(Some("eXoDemoscene")));
    assert!(!q.exo_match(Some("eXoDOS")));

    let only_exo = ParsedQuery::new("exo:exodos,exowin9x");
    assert!(only_exo.exo_match(Some("eXoDOS")));
    assert!(only_exo.exo_match(Some("eXoWin9x")));
    assert!(!only_exo.exo_match(Some("eXoDemoscene")));
    assert!(!only_exo.exo_match(None));

    // Prefix matching lets `tag:rp`, `-tag:early`, and `exo:exodo` filter live while typing.
    let prefix_q = ParsedQuery::new("tag:rp -tag:early exo:exodo");
    assert!(prefix_q.tags_match_with_genres(no_tags, &["RPG".into()]));
    assert!(!prefix_q.tags_match_with_genres(&["Early Access"], &["RPG".into()]));
    assert!(prefix_q.exo_match(Some("eXoDOS")));
    assert!(!prefix_q.exo_match(Some("eXoDemoscene")));
}

#[test]
fn category_terms_name_categories_loosely() {
    let mut user = crate::UserData::default();
    user.categories
        .insert("Story games".into(), ["gog:1".to_string()].into());
    user.categories
        .insert("Story".into(), ["gog:2".to_string()].into());
    user.categories
        .insert("Later".into(), ["gog:3".to_string()].into());
    user.smart_categories.insert(
        "s-1".into(),
        crate::SmartCategory::new("Unplayed", crate::Match::All, vec![], vec![]),
    );
    let keys = |k: &str| vec![k.to_string()];
    let q = ParsedQuery::new("CATEGORY:story-games witcher");
    assert_eq!(q.text, "witcher");
    assert_eq!(q.categories, [vec!["storygames".to_string()]]);
    assert!(q.categories_match(&user, &keys("gog:1")));
    assert!(!q.categories_match(&user, &keys("gog:2")));
    // A whole name wins over names it starts.
    let q = ParsedQuery::new("category:story");
    assert!(q.categories_match(&user, &keys("gog:2")));
    assert!(!q.categories_match(&user, &keys("gog:1")));
    // Else a name's start, and any of several; every term must hold.
    let q = ParsedQuery::new("category:lat,storyg");
    assert!(q.categories_match(&user, &keys("gog:3")));
    assert!(q.categories_match(&user, &keys("gog:1")));
    let q = ParsedQuery::new("category:later category:story");
    assert!(!q.categories_match(&user, &keys("gog:3")));
    assert!(q.categories_match(&user, &["gog:3".into(), "steam:9".into(), "gog:2".into()]));
    // A name no category has matches nothing; no term matches all.
    assert!(!ParsedQuery::new("category:nope").categories_match(&user, &keys("gog:1")));
    assert!(ParsedQuery::new("hades").categories_match(&user, &keys("gog:1")));
    // Smart categories by name, to their ids.
    let q = ParsedQuery::new("smart:unplay smart:gone");
    assert_eq!(q.smart_ids(&user), [vec!["s-1".to_string()], vec![]]);
    // Unified `collection:` and `-collection:` match both smart and legacy manual categories.
    let col_q = ParsedQuery::new("collection:unplay,story -collection:later");
    assert_eq!(
        col_q.collection_targets(&user),
        [(vec!["s-1".to_string()], vec!["Story".to_string()])]
    );
    assert_eq!(
        col_q.excluded_collection_targets(&user),
        [(Vec::<String>::new(), vec!["Later".to_string()])]
    );
    assert_eq!(ParsedQuery::new("collection: -collection:").text, "");
    // Bare incomplete operators are ignored while typing.
    assert_eq!(ParsedQuery::new("category: smart:").text, "");
}

#[test]
fn mode_terms_split_from_the_text() {
    let q = ParsedQuery::new("  portal  MODE:co-op mode:local,online ");
    assert_eq!(q.text, "portal");
    assert_eq!(
        q.modes,
        [
            vec![GameMode::Coop],
            vec![GameMode::Local, GameMode::Online]
        ]
    );
    let both = [GameMode::Coop, GameMode::Online];
    assert!(q.modes_match(&both));
    assert!(!q.modes_match(&[GameMode::Coop]));
    assert!(!q.modes_match(&[]));
    // Something that isn't a mode stays text; a bare incomplete `mode:` is ignored.
    let q = ParsedQuery::new("mode:racing mode:");
    assert_eq!(q.text, "mode:racing");
    assert!(q.modes.is_empty());
    assert!(q.modes_match(&[]));
    let q = ParsedQuery::new("mode:multiplayer");
    assert!(q.text.is_empty());
    assert!(q.modes_match(&[GameMode::Mmo]));
    assert!(!q.modes_match(&[GameMode::Single]));
}

fn game(title: &str) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            app_name: title.into(),
            title: title.into(),
            ..Default::default()
        }
        .finalize(),
    )
}

fn rank(games: &[Arc<GameInfo>], q: &str) -> Vec<String> {
    let index = SearchIndex::build(games);
    let query = Query::new(q).unwrap();
    let mut hits: Vec<(i64, &Arc<GameInfo>)> = games
        .iter()
        .enumerate()
        .filter_map(|(ix, g)| Some((index.score(ix, &query, g)?, g)))
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.sort_title.cmp(&b.1.sort_title)));
    hits.into_iter().map(|(_, g)| g.title.clone()).collect()
}

#[test]
fn folds_case_accents_and_punctuation() {
    assert_eq!(
        fold("Pokémon: Légendes — Arceus!"),
        "pokemon legendes arceus"
    );
    assert_eq!(fold("Assassin’s Creed"), "assassins creed");
    assert_eq!(fold("Ratchet & Clank"), "ratchet and clank");
    assert_eq!(fold("  ..  "), "");
    // Trademark signs don't split a word; Greek accents fold too.
    assert_eq!(fold("Pokémon™Ranger"), "pokemonranger");
    assert_eq!(fold("Οδύσσεια"), "οδυσσεια");
}

#[test]
fn ranks_exact_then_prefix_then_word_then_fuzzy() {
    let games = vec![
        game("Portal Knights"),
        game("Portal"),
        game("Portal 2"),
        game("Lost Portal Saga"),
        game("Pirtal Wars"),
        game("Hades"),
    ];
    assert_eq!(
        rank(&games, "portal"),
        [
            "Portal",
            "Portal 2",
            "Portal Knights",
            "Lost Portal Saga",
            "Pirtal Wars"
        ]
    );
}

#[test]
fn forgives_typos_swaps_and_partial_words() {
    let games = vec![
        game("The Witcher 3: Wild Hunt"),
        game("Hollow Knight"),
        game("Cyberpunk 2077"),
    ];
    assert_eq!(rank(&games, "wticher"), ["The Witcher 3: Wild Hunt"]);
    assert_eq!(rank(&games, "holow knight"), ["Hollow Knight"]);
    assert_eq!(rank(&games, "cyberpnuk"), ["Cyberpunk 2077"]);
    assert_eq!(rank(&games, "wtch"), ["The Witcher 3: Wild Hunt"]);
    assert!(rank(&games, "zzzz").is_empty());
    // Short words must be typed right: they are prefixes while typing.
    assert!(rank(&games, "hpl").is_empty());
}

#[test]
fn reads_numerals_and_initials() {
    let games = vec![
        game("Final Fantasy VII"),
        game("Grand Theft Auto V"),
        game("Red Dead Redemption 2"),
        game("Gravity Rush"),
    ];
    assert_eq!(rank(&games, "final fantasy 7"), ["Final Fantasy VII"]);
    assert_eq!(rank(&games, "gta"), ["Grand Theft Auto V"]);
    assert_eq!(rank(&games, "gta5"), ["Grand Theft Auto V"]);
    assert_eq!(rank(&games, "rdr2"), ["Red Dead Redemption 2"]);
    assert_eq!(
        rank(&games, "red dead redemption ii"),
        ["Red Dead Redemption 2"]
    );
}

#[test]
fn searches_alternative_titles_folders_and_people_below_titles() {
    let renamed = Arc::new(
        GameInfo {
            app_name: "a".into(),
            title: "My favourite".into(),
            alt_titles: vec!["Disco Elysium".into()],
            ..Default::default()
        }
        .finalize(),
    );
    let folder = Arc::new(
        GameInfo {
            app_name: "b".into(),
            title: "Unknown app".into(),
            folder_name: Some("StardewValley".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let by_studio = Arc::new(
        GameInfo {
            app_name: "c".into(),
            title: "Hades".into(),
            developer: Some("Supergiant Games".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let games = vec![renamed, folder, by_studio, game("Supergiant Story")];
    assert_eq!(rank(&games, "disco"), ["My favourite"]);
    assert_eq!(rank(&games, "stardew"), ["Unknown app"]);
    assert_eq!(rank(&games, "supergiant"), ["Supergiant Story", "Hades"]);
    assert_eq!(rank(&games, "supregiant"), ["Supergiant Story", "Hades"]);
}

#[test]
fn scores_ten_thousand_games_quickly() {
    let words = [
        "dark", "star", "legend", "knight", "dragon", "city", "racing", "space", "quest", "tales",
        "battle", "shadow",
    ];
    let games: Vec<Arc<GameInfo>> = (0..10_000)
        .map(|i| {
            let title = format!(
                "{} {} {}",
                words[i % words.len()],
                words[(i / 12) % words.len()],
                i
            );
            Arc::new(
                GameInfo {
                    app_name: i.to_string(),
                    title,
                    developer: Some(format!("Studio {}", i % 97)),
                    ..Default::default()
                }
                .finalize(),
            )
        })
        .collect();
    let built = std::time::Instant::now();
    let index = SearchIndex::build(&games);
    let build_time = built.elapsed();
    let query = Query::new("dragn quets").unwrap();
    let started = std::time::Instant::now();
    let hits = games
        .iter()
        .enumerate()
        .filter(|(ix, g)| index.score(*ix, &query, g).is_some())
        .count();
    let elapsed = started.elapsed();
    assert!(hits > 0);
    // Generous for unoptimized CI builds; release builds take a few
    // milliseconds.
    assert!(elapsed.as_millis() < 1500, "search took {elapsed:?}");
    assert!(build_time.as_millis() < 3000, "index took {build_time:?}");
}

#[test]
fn folded_field_matches_accents_words_typos_and_substrings() {
    let field = FoldedField::new("Aparência e acessibilidade").unwrap();
    assert_eq!(
        field.matches(&Query::new("aparencia").unwrap()),
        Some((MatchTier::Prefix, 0))
    );
    assert_eq!(
        field.matches(&Query::new("acessibilidade aparencia").unwrap()),
        Some((MatchTier::Word, 0))
    );
    assert!(matches!(
        field.matches(&Query::new("aparencai").unwrap()),
        Some((MatchTier::Fuzzy, 1))
    ));

    let hud = FoldedField::new("MangoHud").unwrap();
    assert_eq!(hud.matches(&Query::new("hud").unwrap()), None);
    assert!(hud.contains_all_words(&Query::new("hud").unwrap()));
}

#[test]
fn handles_non_ascii_smart_case_and_two_typo_queries() {
    let games = vec![
        game("Pokémon: Légendes — Arceus"),
        game("ファイナルファンタジーVII"),
        game("ゼルダの伝説"),
        game("The Witcher 3: Wild Hunt"),
        game("Supergiant Chronicles"),
    ];

    // Non-ASCII accented Latin and CJK titles & queries (must bypass ASCII-only
    // pre-filter and fall through cleanly to SkimMatcherV2 / Unicode folding).
    assert_eq!(rank(&games, "légendes"), ["Pokémon: Légendes — Arceus"]);
    assert_eq!(rank(&games, "pokemon"), ["Pokémon: Légendes — Arceus"]);
    assert_eq!(rank(&games, "ファイナル"), ["ファイナルファンタジーVII"]);
    assert_eq!(rank(&games, "ゼルダ"), ["ゼルダの伝説"]);
    // Non-ASCII subsequence via SkimMatcherV2 fallthrough.
    assert_eq!(rank(&games, "ゼの伝"), ["ゼルダの伝説"]);

    // Smart-case uppercase queries must match identically to lowercase.
    assert_eq!(rank(&games, "WITCHER"), ["The Witcher 3: Wild Hunt"]);
    assert_eq!(rank(&games, "WTCH"), ["The Witcher 3: Wild Hunt"]);
    assert_eq!(rank(&games, "Pokémon"), ["Pokémon: Légendes — Arceus"]);

    // 1-typo (4-7 chars) and 2-typo (8+ chars) queries must not be rejected
    // by the ASCII bitmask pre-filter.
    assert_eq!(rank(&games, "witcehr"), ["The Witcher 3: Wild Hunt"]);
    assert_eq!(rank(&games, "chornicels"), ["Supergiant Chronicles"]);
    assert_eq!(rank(&games, "supregiant"), ["Supergiant Chronicles"]);
}

#[test]
fn deduplicates_identical_developer_and_publisher_without_changing_score() {
    let g = Arc::new(
        GameInfo {
            app_name: "hades".into(),
            title: "Hades".into(),
            developer: Some("Supergiant Games".into()),
            publisher: Some("Supergiant Games".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let idx = SearchIndex::build(std::slice::from_ref(&g));
    let q = Query::new("supergiant").unwrap();
    assert_eq!(idx.score(0, &q, &g), Some(3000));
}

#[test]
fn steam_folded_title_matches_agrees_with_fold_words() {
    for raw in [
        "Final Fantasy VII",
        "Assassin's Creed IV: Black Flag",
        "Ratchet & Clank",
        "Grand Theft Auto V",
        "XIII",
        "V Rising",
        "  ...  ",
        "Pokémon™",
    ] {
        let expected = irori_extras::title_match::fold_words(raw).join(" ");
        assert!(steam_folded_title_matches(raw, &expected), "{raw}");
        assert!(!steam_folded_title_matches(raw, "unrelated title"), "{raw}");
    }
    // Malformed whitespace in `expected` must never match normalized output.
    assert!(!steam_folded_title_matches("A B", "a  b"));
    assert!(!steam_folded_title_matches("   ", " "));
    assert!(!steam_folded_title_matches("A", " a"));
    assert!(!steam_folded_title_matches("A", "a "));
}

#[test]
fn compact_search_index_sizes_and_sequel_codes() {
    assert_eq!(std::mem::size_of::<WordSpan>(), 8);
    assert!(std::mem::size_of::<FoldedField>() <= 80);
    assert!(std::mem::size_of::<Entry>() <= 112);

    let g = Arc::new(
        GameInfo {
            app_name: "ff7".into(),
            title: "Final Fantasy VII".into(),
            developer: Some("Square Enix".into()),
            ..Default::default()
        }
        .finalize(),
    );
    let idx = SearchIndex::build(std::slice::from_ref(&g));
    assert!(
        idx.score(0, &Query::new("final fantasy 7").unwrap(), &g)
            .is_some()
    );
    assert!(idx.score(0, &Query::new("ff7").unwrap(), &g).is_some());
    assert!(idx.score(0, &Query::new("square").unwrap(), &g).is_some());
}
