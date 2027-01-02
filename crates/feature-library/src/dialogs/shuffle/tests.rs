use super::*;

#[test]
fn delays_decelerate_and_stay_bounded() {
    let delays = shuffle_delays_ms(SHUFFLE_STEPS);
    assert_eq!(delays.len(), SHUFFLE_STEPS);
    for pair in delays.windows(2) {
        assert!(pair[1] >= pair[0], "must decelerate: {delays:?}");
        assert!(pair[1] <= MAX_DELAY_MS);
    }
    assert!(*delays.last().unwrap() > delays[0]);
}

#[test]
fn build_reel_samples_across_collection_varies_by_seed_and_skips_winner() {
    let make_pool = |n: usize| -> Vec<Arc<GameInfo>> {
        (0..n)
            .map(|i| {
                Arc::new(GameInfo {
                    runner: Some(Runner::Steam),
                    app_name: format!("app-{i}"),
                    title: format!("Game {i}"),
                    ..Default::default()
                })
            })
            .collect()
    };

    // Large collection: every frame is distinct, spans past the start, skips winner,
    // and different seeds yield different sequences.
    let pool = make_pool(200);
    let winner = &pool[42];
    let reel_a = build_reel(&pool, winner, SHUFFLE_STEPS, 11);
    let reel_b = build_reel(&pool, winner, SHUFFLE_STEPS, 999_983);
    assert_eq!(reel_a.len(), SHUFFLE_STEPS);
    assert_eq!(reel_b.len(), SHUFFLE_STEPS);
    assert!(!reel_a.contains(&42));
    assert_eq!(
        reel_a.iter().copied().collect::<HashSet<_>>().len(),
        SHUFFLE_STEPS
    );
    assert_ne!(reel_a, reel_b);
    assert!(reel_a.iter().any(|&ix| ix >= 50));

    // Small collection: chains random permutations without consecutive repeats.
    let small = make_pool(5);
    let small_reel = build_reel(&small, &small[0], 20, 77);
    assert_eq!(small_reel.len(), 20);
    assert!(!small_reel.contains(&0));
    for pair in small_reel.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }

    // Single-game pool safely stays at index 0.
    let one = make_pool(1);
    assert_eq!(build_reel(&one, &one[0], 4, 1), vec![0, 0, 0, 0]);
}

#[test]
fn primary_action_respects_installation_missing_files_and_installability() {
    let store_game = |installed: bool, installable: bool| GameInfo {
        runner: Some(Runner::Legendary),
        app_name: "112".into(),
        is_installed: installed,
        installable,
        ..Default::default()
    };
    assert_eq!(
        shuffle_primary_action(&store_game(true, true), false),
        Some(ShufflePrimary::Play)
    );
    // Installed record whose files went missing on disk -> Install, never Play.
    assert_eq!(
        shuffle_primary_action(&store_game(true, true), true),
        Some(ShufflePrimary::Install)
    );
    // Uninstalled store game -> Install.
    assert_eq!(
        shuffle_primary_action(&store_game(false, true), false),
        Some(ShufflePrimary::Install)
    );
    // Non-installable (e.g. third-party) and not ready -> no Play/Install button.
    assert_eq!(
        shuffle_primary_action(&store_game(false, false), false),
        None
    );
    assert_eq!(shuffle_primary_action(&store_game(true, false), true), None);

    // Sideloaded app whose program is missing cannot be installed via store.
    let sideload = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "custom".into(),
        is_installed: true,
        installable: false,
        ..Default::default()
    };
    assert_eq!(
        shuffle_primary_action(&sideload, false),
        Some(ShufflePrimary::Play)
    );
    assert_eq!(shuffle_primary_action(&sideload, true), None);
    // A PC game from RomM can be downloaded.
    let romm_pc = GameInfo {
        app_name: "romm:7".into(),
        is_installed: false,
        installable: true,
        ..sideload.clone()
    };
    assert_eq!(
        shuffle_primary_action(&romm_pc, false),
        Some(ShufflePrimary::Install)
    );

    // Browser web apps remain playable even if `missing` were flagged.
    let web = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "web".into(),
        is_installed: true,
        browser_url: Some("https://example.com".into()),
        ..Default::default()
    };
    assert_eq!(
        shuffle_primary_action(&web, true),
        Some(ShufflePrimary::Play)
    );
}

#[test]
fn twenty_kicker_variations_cover_all_ten_themes_and_ten_hearth_lines() {
    let all_keys: HashSet<&str> = THEMATIC_KICKERS
        .iter()
        .map(|(k, _)| *k)
        .chain(HEARTH_KICKERS)
        .collect();
    assert_eq!(all_keys.len(), 20);

    let sample_tags = [
        ("Souls-like", "library.shuffle.kicker.souls"),
        ("Psychological Horror", "library.shuffle.kicker.horror"),
        ("Online Co-Op", "library.shuffle.kicker.coop"),
        ("Pixel Graphics", "library.shuffle.kicker.retro"),
        ("Cyberpunk", "library.shuffle.kicker.scifi"),
        ("JRPG", "library.shuffle.kicker.rpg"),
        ("Turn-Based Strategy", "library.shuffle.kicker.strategy"),
        ("Cozy", "library.shuffle.kicker.indie_cozy"),
        ("Action", "library.shuffle.kicker.action"),
        ("Story Rich", "library.shuffle.kicker.adventure"),
    ];
    for (tag, expected) in sample_tags {
        let game = GameInfo {
            store_tags: vec![tag.into()],
            ..Default::default()
        };
        assert_eq!(
            pick_kicker_key(&game, None, 0),
            expected,
            "tag {tag} should match {expected}"
        );
    }

    // Emulated ROMs match Retro even without tags.
    let rom = GameInfo {
        system: Some("snes".into()),
        ..Default::default()
    };
    assert_eq!(
        pick_kicker_key(&rom, None, 0),
        "library.shuffle.kicker.retro"
    );

    // Untagged games cycle through all 10 warm hearth lines.
    let plain = GameInfo::default();
    let fallback_seen: HashSet<&str> = (0..10)
        .map(|seed| pick_kicker_key(&plain, None, seed))
        .collect();
    assert_eq!(fallback_seen.len(), 10);
    for key in HEARTH_KICKERS {
        assert!(fallback_seen.contains(key));
    }
}

#[test]
fn clean_synopsis_strips_html_bbcode_markdown_entities_and_truncates_cleanly() {
    let html = "<p><strong>Explore</strong> a <em>shattered</em> realm&mdash;fight &amp; survive!<br/>[b]Now with co-op[/b] and [url=https://example.com]secrets[/url].</p><script>alert(1)</script>";
    let cleaned = clean_synopsis(html).unwrap();
    assert_eq!(
        cleaned,
        "Explore a shattered realm—fight & survive! Now with co-op and secrets."
    );

    let md = "## Welcome\nPlay **boldly** with [friends](https://example.com) &amp; win&#39;s!";
    assert_eq!(
        clean_synopsis(md).unwrap(),
        "Welcome Play boldly with friends & win's!"
    );

    assert_eq!(clean_synopsis("   <br/>  "), None);

    // Long descriptions truncate at a word boundary with an ellipsis.
    let long = "adventure ".repeat(40);
    let clipped = clean_synopsis(&long).unwrap();
    assert!(clipped.ends_with('…'));
    assert!(clipped.chars().count() <= MAX_SYNOPSIS_CHARS + 1);
}

#[test]
fn extract_year_and_collect_tags_deduplicate_and_cap_at_five() {
    assert_eq!(extract_year("2022-02-25").as_deref(), Some("2022"));
    assert_eq!(extract_year("Feb 25, 2022").as_deref(), Some("2022"));
    assert_eq!(extract_year("Coming soon"), None);
    assert_eq!(extract_year("12345"), None);

    let game = GameInfo {
        store_tags: vec![
            "RPG".into(),
            "Souls-like".into(),
            "Dark Fantasy".into(),
            "rpg".into(),
        ],
        genres: vec![
            "Action".into(),
            "RPG".into(),
            "Adventure".into(),
            "Indie".into(),
        ],
        ..Default::default()
    };
    assert_eq!(
        collect_tag_pills(&game, None),
        vec!["RPG", "Souls-like", "Dark Fantasy", "Action", "Adventure"]
    );
}
