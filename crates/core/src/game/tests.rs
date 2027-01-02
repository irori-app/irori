use super::*;

#[test]
fn backdrop_art_differs_from_the_banner_when_other_art_exists() {
    let mut game = GameInfo {
        art_cover: Some("cover".into()),
        art_wide: Some("wide".into()),
        art_background: Some("hero".into()),
        ..Default::default()
    };
    assert_eq!(game.hero_art(), Some("hero"));
    assert_eq!(game.backdrop_art(), Some("wide"));
    // Only a hero and a cover: the cover, not the banner again.
    game.art_wide = Some("hero".into());
    assert_eq!(game.backdrop_art(), Some("cover"));
    // The cover is the banner too when it is the only art.
    game.art_background = None;
    game.art_wide = None;
    assert_eq!(game.hero_art(), Some("cover"));
    assert_eq!(game.backdrop_art(), Some("cover"));
}

#[test]
fn wide_cover_art_prefers_wide_then_background_then_fallbacks() {
    let mut game = GameInfo {
        art_cover: Some("cover".into()),
        art_square: Some("square".into()),
        art_wide: Some("wide".into()),
        art_background: Some("bg".into()),
        ..Default::default()
    };
    assert_eq!(game.wide_cover_art(), Some("wide"));
    assert_eq!(game.hero_art(), Some("bg"));
    game.art_wide = Some(String::new());
    assert_eq!(game.wide_cover_art(), Some("bg"));
    game.art_background = None;
    assert_eq!(game.wide_cover_art(), Some("square"));
    game.art_square = None;
    assert_eq!(game.wide_cover_art(), Some("cover"));
    // A game with only wide art still shows it in portrait tiles.
    let wide_only = GameInfo {
        art_wide: Some("wide".into()),
        ..Default::default()
    };
    assert_eq!(wide_only.cover_art(), Some("wide"));
    assert_eq!(wide_only.hero_art(), Some("wide"));
}

#[test]
fn notes_each_source_once_in_order() {
    let mut info = ExtraInfo::default();
    assert!(!info.filled_by("IGDB"));
    info.note_source("IGDB");
    info.note_source("VNDB");
    info.note_source("IGDB");
    assert_eq!(info.details_from.as_deref(), Some("IGDB, VNDB"));
    assert!(info.filled_by("VNDB") && info.filled_by("IGDB"));
    assert!(!info.filled_by("VND"));
}

#[test]
fn titles_sort_in_natural_order() {
    let mut titles = vec![
        "Game 10",
        "The Game 2",
        "Final Fantasy X",
        "Final Fantasy IX",
        "Final Fantasy VII",
        "Final Fantasy XIII-2",
        "Half-Life 2",
        "Half-Life",
        "Game 02",
        "V Rising",
        "Mega Man X",
        "Mega Man 2",
    ];
    titles.sort_by_key(|t| sort_key(t));
    assert_eq!(
        titles,
        [
            "Final Fantasy VII",
            "Final Fantasy IX",
            "Final Fantasy X",
            "Final Fantasy XIII-2",
            "The Game 2",
            "Game 02",
            "Game 10",
            "Half-Life",
            "Half-Life 2",
            "Mega Man 2",
            "Mega Man X",
            "V Rising",
        ]
    );
    // Words aren't numbers, a leading lone letter or "I" stays a word.
    assert_eq!(sort_key("Civilization VI"), sort_key("Civilization 6"));
    assert_eq!(sort_key("X-Men"), "x-men");
    assert_eq!(sort_key("Rayman I"), "rayman i");
    assert_eq!(sort_key("Mix Tape"), "mix tape");
    assert_eq!(sort_key("Some Game"), "some game");
}

#[test]
fn metadata_edits_set_keep_or_give_back_each_detail() {
    let mut o = GameOverrides {
        publisher: Some("Old".into()),
        ..Default::default()
    };
    MetadataEdit {
        developer: Some(Some(" Supergiant ".into())),
        genres: Some(Some(vec![
            "Roguelike".into(),
            "roguelike".into(),
            " ".into(),
        ])),
        ..Default::default()
    }
    .apply(&mut o);
    assert_eq!(o.developer.as_deref(), Some("Supergiant"));
    assert_eq!(o.publisher.as_deref(), Some("Old"), "left as it was");
    assert_eq!(o.genres, Some(vec!["Roguelike".to_string()]));
    MetadataEdit {
        developer: Some(None),
        publisher: Some(Some("  ".into())),
        ..Default::default()
    }
    .apply(&mut o);
    assert!(o.developer.is_none() && o.publisher.is_none());

    let mut game = GameInfo {
        developer: Some("Store".into()),
        genres: vec!["Action".into()],
        ..Default::default()
    };
    o.apply_metadata(&mut game);
    assert_eq!(game.developer.as_deref(), Some("Store"));
    assert_eq!(game.genres, ["Roguelike"]);
}

#[test]
fn links_take_web_addresses_only() {
    let link = GameLink::new(" Wiki ", " https://hades.fandom.com/wiki ").unwrap();
    assert_eq!(link.url, "https://hades.fandom.com/wiki");
    assert_eq!(link.label(), "Wiki");
    let bare = GameLink::new("", "www.nexusmods.com/hades").unwrap();
    assert_eq!(bare.url, "https://www.nexusmods.com/hades");
    assert_eq!(bare.label(), "nexusmods.com");
    assert!(GameLink::new("", "http://example.org").is_some());
    for bad in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "steam://run/1",
        "",
        "notahost",
        "https://a b.com",
    ] {
        assert!(GameLink::new("x", bad).is_none(), "{bad}");
    }
}

#[test]
fn art_icon_override_changes_display_and_round_trips() {
    let mut game = GameInfo {
        art_icon: Some("https://store/icon.png".into()),
        ..Default::default()
    };
    let o = GameOverrides {
        art_icon: Some("https://cdn2.steamgriddb.com/icon/1.png".into()),
        ..Default::default()
    };
    assert!(!o.is_empty());
    assert!(o.would_change_display(&game));
    game.art_icon = o.art_icon.clone();
    assert!(
        o.would_change_display(&game),
        "custom_art_icon must still flip when matching URL becomes explicit override"
    );
    game.custom_art_icon = true;
    assert!(!o.would_change_display(&game));

    let json = serde_json::to_string(&o).unwrap();
    let back: GameOverrides = serde_json::from_str(&json).unwrap();
    assert_eq!(back, o);
    assert!(
        !serde_json::to_string(&GameOverrides::default())
            .unwrap()
            .contains("art_icon")
    );
}

#[test]
fn art_media_override_changes_display_and_round_trips() {
    let mut game = GameInfo {
        art_media: vec!["https://images.launchbox-app.com/cart.png".into()],
        ..Default::default()
    };
    let hide = GameOverrides {
        art_media: Some(String::new()),
        ..Default::default()
    };
    assert!(!hide.is_empty());
    assert!(hide.would_change_display(&game));
    game.art_media.clear();
    assert!(!hide.would_change_display(&game));

    let custom = GameOverrides {
        art_media: Some("https://example.org/custom-cart.png".into()),
        ..Default::default()
    };
    assert!(custom.would_change_display(&game));
    game.art_media = vec!["https://example.org/custom-cart.png".into()];
    assert!(!custom.would_change_display(&game));

    let json = serde_json::to_string(&custom).unwrap();
    let back: GameOverrides = serde_json::from_str(&json).unwrap();
    assert_eq!(back, custom);
    assert!(
        !serde_json::to_string(&GameOverrides::default())
            .unwrap()
            .contains("art_media")
    );

    let info_json = serde_json::to_string(&game).unwrap();
    let info_back: GameInfo = serde_json::from_str(&info_json).unwrap();
    assert_eq!(info_back.art_media, game.art_media);
    let legacy_info: GameInfo = serde_json::from_str("{}").unwrap();
    assert!(legacy_info.art_media.is_empty());
}

#[test]
fn achievement_metadata_defaults_and_round_trips() {
    let legacy: Achievement = serde_json::from_str(r#"{"id":"1","name":"First"}"#).unwrap();
    assert_eq!(legacy.kind, None);
    assert_eq!(legacy.true_points, 0);
    assert_eq!(legacy.source, None);

    for (kind, expected_kind) in [
        (AchievementKind::Progression, "progression"),
        (AchievementKind::WinCondition, "win_condition"),
        (AchievementKind::Missable, "missable"),
    ] {
        for (source, expected_source) in [
            (AchievementSource::Steam, "steam"),
            (AchievementSource::Gog, "gog"),
            (AchievementSource::Epic, "epic"),
            (AchievementSource::Xbox, "xbox"),
            (AchievementSource::RetroAchievements, "retro_achievements"),
            (AchievementSource::Psn, "psn"),
            (AchievementSource::LocalFile, "local_file"),
        ] {
            let a = Achievement {
                id: "42".into(),
                name: "Boss".into(),
                kind: Some(kind),
                true_points: 125,
                source: Some(source),
                ..Default::default()
            };
            let val = serde_json::to_value(&a).unwrap();
            assert_eq!(val["kind"], expected_kind);
            assert_eq!(val["true_points"], 125);
            assert_eq!(val["source"], expected_source);
            let back: Achievement = serde_json::from_value(val).unwrap();
            assert_eq!(back, a);
        }
    }
}

#[test]
fn cleared_art_tombstones_round_trip_and_affect_is_empty() {
    let mut o = GameOverrides::default();
    assert!(o.is_empty());
    assert!(!o.is_art_cleared(ArtSlotKind::Icon));
    assert!(!serde_json::to_string(&o).unwrap().contains("cleared_art"));

    o.cleared_art.insert(ArtSlotKind::Icon);
    o.cleared_art.insert(ArtSlotKind::Logo);
    assert!(!o.is_empty());
    assert!(o.is_art_cleared(ArtSlotKind::Icon));
    assert!(o.is_art_cleared(ArtSlotKind::Logo));
    assert!(!o.is_art_cleared(ArtSlotKind::Cover));

    let json = serde_json::to_string(&o).unwrap();
    let back: GameOverrides = serde_json::from_str(&json).unwrap();
    assert_eq!(back, o);
}

#[test]
fn preview_audio_main_track_round_trips_sanitizes_and_clears_on_audio_change() {
    let mut o = GameOverrides::default();
    assert!(o.is_empty());
    assert!(
        !serde_json::to_string(&o)
            .unwrap()
            .contains("preview_audio_main_track")
    );

    o.set_preview_audio(Some("/music/ost".into()));
    o.set_preview_audio_main_track(Some("  01_Title.mp3  "));
    assert_eq!(o.preview_audio_main_track.as_deref(), Some("01_Title.mp3"));
    assert!(!o.is_empty());

    let json = serde_json::to_string(&o).unwrap();
    let back: GameOverrides = serde_json::from_str(&json).unwrap();
    assert_eq!(back, o);

    // Reject path traversal, path separators, dot entries, and NUL bytes.
    for bad in ["", "   ", ".", "..", "a/b.mp3", r"a\b.mp3", "bad\0.mp3"] {
        assert_eq!(valid_track_filename(bad), None, "rejected {bad:?}");
    }

    // Setting the exact same folder keeps the main track; changing or clearing clears it.
    o.set_preview_audio(Some(" /music/ost ".into()));
    assert_eq!(o.preview_audio_main_track.as_deref(), Some("01_Title.mp3"));

    o.set_preview_audio(Some("/music/other".into()));
    assert_eq!(o.preview_audio_main_track, None);

    o.set_preview_audio_main_track(Some("02_Boss.ogg"));
    o.set_preview_audio(None);
    assert_eq!(o.preview_audio, None);
    assert_eq!(o.preview_audio_main_track, None);
}

#[test]
fn manual_path_round_trips_and_omits_when_none() {
    let mut o = GameOverrides::default();
    assert!(!serde_json::to_string(&o).unwrap().contains("manual_path"));
    o.manual_path = Some("/games/doom/manual.pdf".into());
    assert!(!o.is_empty());
    let json = serde_json::to_string(&o).unwrap();
    let back: GameOverrides = serde_json::from_str(&json).unwrap();
    assert_eq!(back, o);

    let mut extra = ExtraInfo::default();
    assert!(
        !serde_json::to_string(&extra)
            .unwrap()
            .contains("manual_path")
    );
    extra.manual_path = Some("/exo/Manuals/DOOM.pdf".into());
    let ejson = serde_json::to_string(&extra).unwrap();
    let eback: ExtraInfo = serde_json::from_str(&ejson).unwrap();
    assert_eq!(eback, extra);
}

#[test]
fn partial_list_checks_every_entry() {
    assert!(!Achievement::partial_list(&[]));
    let complete = vec![Achievement::default(), Achievement::default()];
    assert!(!Achievement::partial_list(&complete));
    let mixed = vec![
        Achievement::default(),
        Achievement {
            partial_catalogue: true,
            ..Default::default()
        },
    ];
    assert!(Achievement::partial_list(&mixed));
}
