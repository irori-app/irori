use super::*;
fn games(n: usize) -> Vec<Arc<GameInfo>> {
    (0..n)
        .map(|i| {
            Arc::new(GameInfo {
                app_name: i.to_string(),
                ..GameInfo::default()
            })
        })
        .collect()
}
fn panel() -> Panel {
    let mut p = Panel::default();
    p.desk.shelf.recipe = Recipe::Panel;
    p
}
fn pin(i: usize, cell: u16) -> Place {
    Place {
        item: Item::Game(format!("sideload:{i}")),
        cell,
        ..Place::default()
    }
}
#[test]
fn large_collection_roundtrips_without_overlap() {
    let mut p = panel();
    for i in 0..12 {
        let mut t = Tile::new(Source::Clock);
        t.layout.cell = Some(1);
        t.span = i % 3 + 1;
        t.layout.height = 1 + (i + 1) % 3;
        p.tiles.push(t)
    }
    let layout = Arrangement {
        panel: vec![
            Place {
                size: 3,
                ..pin(2, 4)
            },
            pin(0, 1),
            Place::default(),
        ],
        ..Arrangement::default()
    };
    for n in [0, 12, 300, 1000] {
        let games = games(n);
        for cols in [1, 2, 3, 4, 5, 6] {
            for editing in [false, true] {
                let map = plan::build(&p, &games, &UserData::default(), &layout, "", cols, editing);
                let mut seen = vec![];
                for (i, page) in map.pages.iter().enumerate() {
                    let mut taken = std::collections::HashSet::new();
                    for c in page {
                        let (x, y) = c.origin(cols);
                        assert_eq!(c.cell / (cols * 3), i);
                        assert!(x + c.w <= cols && y + c.h <= 3);
                        for x in x..x + c.w {
                            for y in y..y + c.h {
                                assert!(taken.insert((x, y)));
                            }
                        }
                        if let Kind::Game(g, _) = c.kind {
                            seen.push(g)
                        }
                    }
                    if editing {
                        assert_eq!(taken.len(), 3 * cols)
                    }
                }
                seen.sort_unstable();
                assert_eq!(seen, (0..n).collect::<Vec<_>>())
            }
        }
    }
    assert_eq!(layout.panel[0].cell, 4)
}
#[test]
fn reserved_first_page_does_not_swallow_games() {
    let a = Arrangement {
        panel: (0..18)
            .map(|cell| Place {
                cell,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let m = plan::build(&panel(), &games(2), &UserData::default(), &a, "", 6, false);
    assert_eq!(m.pages.len(), 2);
    assert_eq!(m.pages[1][0].kind, Kind::Game(0, None));
}
#[test]
fn filtered_private_links_and_folders() {
    let mut user = UserData::default();
    user.hidden.insert("sideload:0".into());
    user.favourites.insert("sideload:1".into());
    let a = Arrangement {
        panel: vec![
            pin(0, 0),
            Place {
                folder: "A".into(),
                ..pin(1, 1)
            },
            Place {
                item: Item::Folder("A".into()),
                ..Place::default()
            },
        ],
        ..Default::default()
    };
    let m = plan::build(&panel(), &games(3), &user, &a, "", 6, false);
    assert!(!m.targets.contains_key("sideload:0"));
    assert_eq!(m.pages[0].len(), 2);
    assert_eq!(m.pages[0][1].kind, Kind::Game(2, None));
    let inside = plan::build(&panel(), &games(3), &user, &a, "A", 6, false);
    assert_eq!(inside.pages[0].len(), 1);
    assert_eq!(inside.pages[0][0].kind, Kind::Game(1, None));
}
#[test]
fn selection_prefers_overlapping_edges() {
    let a = Card {
        cell: 0,
        w: 2,
        h: 2,
        kind: Kind::Empty,
        saved: None,
    };
    let b = Card {
        cell: 8,
        w: 1,
        h: 1,
        ..a
    };
    let c = Card { cell: 14, ..b };
    assert!(a.direction(b, 6, (1, 0)) < a.direction(c, 6, (1, 0)));
    assert!(a.direction(b, 6, (-1, 0)).is_none());
}
#[test]
fn snapshots_and_legacy_defaults_are_portable() {
    let old = r#"{"version":1,"rows":1,"tiles":[]}"#;
    let mut p: Panel = serde_json::from_str(old).unwrap();
    assert_eq!(p.desk.shelf.recipe, Recipe::Classic);
    assert!(!serde_json::to_string(&p).unwrap().contains("shelf"));
    p.desk.shelf.recipe = Recipe::Panel;
    p.desk.shelf.effect = Effect::Glow;
    p.snapshots.push(p.snapshot());
    let json = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<Panel>(&json).unwrap(), p);
    assert!(serde_json::from_str::<Panel>(&json.replace("\"gap\":2", "\"gap\":5")).is_err());
    assert!(serde_json::from_str::<Panel>(&json.replace("\"effect\"", "\"target\"")).is_err());
}
#[test]
fn invalid_media_key_cannot_escape() {
    let a = Arrangement {
        panel: vec![Place {
            item: Item::Media,
            art: "../private-image".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(!a.valid())
}
#[test]
fn playback_modes() {
    for focus in [true, false] {
        for hover in [true, false] {
            assert!(!art::allows(Playback::Still, focus, hover));
            assert_eq!(art::allows(Playback::Hover, focus, hover), hover);
            assert_eq!(art::allows(Playback::Focus, focus, hover), focus);
            assert!(art::allows(Playback::Visible, focus, hover));
        }
    }
}

#[test]
fn shelf_art_follows_the_inner_edge_of_the_card_border() {
    use gpui_kit::px;

    for (outer, inner) in [(0., 0.), (1., 0.), (13., 11.), (26., 24.)] {
        for fit in [ObjectFit::Contain, ObjectFit::Cover] {
            let mut pic = art::picture(img("sample.webp"), fit, px(outer));
            let corners = &pic.style().corner_radii;
            for radius in [
                corners.top_left,
                corners.top_right,
                corners.bottom_left,
                corners.bottom_right,
            ] {
                assert_eq!(radius, Some(px(inner).into()));
            }
        }
    }
}

fn game_card((w, h): (usize, usize)) -> Card {
    Card {
        kind: Kind::Game(0, None),
        saved: None,
        cell: 0,
        w,
        h,
    }
}

#[test]
fn inherited_cover_survives_static_icons_banners_and_square_art() {
    let mut game = GameInfo {
        art_cover: Some("https://cdn.invalid/portrait.GiF?size=2#pic".into()),
        art_icon: Some("/local/icon.webp".into()),
        art_wide: Some("/local/banner.png".into()),
        art_square: Some("/local/square.jpg".into()),
        ..Default::default()
    };
    for size in plan::SIZES {
        assert_eq!(
            art::inherited(&game, game_card(size), None),
            game.art_cover.as_deref()
        );
    }
    game.art_icon = Some("file:///games/icon.gif".into());
    game.art_wide = Some("/local/wide.gif".into());
    game.art_square = Some("/local/square.gif".into());
    for (size, want) in [
        ((1, 1), &game.art_icon),
        ((2, 1), &game.art_wide),
        ((1, 2), &game.art_cover),
        ((2, 2), &game.art_square),
        ((3, 2), &game.art_wide),
    ] {
        assert_eq!(
            art::inherited(&game, game_card(size), None),
            want.as_deref()
        );
    }
}

#[test]
fn personal_art_wins_until_restored_and_never_copies_the_metadata_path() {
    let mut game = GameInfo {
        art_cover: Some("/local/first.gif".into()),
        ..Default::default()
    };
    let c = game_card((1, 1));
    for recipe in [Recipe::Icons, Recipe::Panel] {
        let mut layout = Arrangement::default();
        let mut place = pin(0, 0);
        place.art = "0000000000000001".into();
        place.play = Playback::Focus;
        place.crop = true;
        assert_eq!(art::inherited(&game, c, Some(&place)), None);
        place.art.clear();
        layout.edit(recipe).push(place);
        assert!(layout.valid());
        let json = serde_json::to_string(&layout).unwrap();
        assert!(!json.contains("/local/"));
        let saved: Arrangement = serde_json::from_str(&json).unwrap();
        let entry = saved.sheet(recipe).first();
        assert!(entry.is_some_and(|p| p.play == Playback::Focus && p.crop));
        for path in ["/local/first.gif", "/local/changed.WeBp"] {
            game.art_cover = Some(path.into());
            assert_eq!(art::inherited(&game, c, entry), Some(path));
        }
        game.art_cover = None;
        assert!(art::inherited(&game, c, entry).is_none());
    }
}

#[test]
fn static_metadata_and_queries_do_not_trigger_animation_probes() {
    for path in [
        "",
        "/a.png",
        "/a.gif.jpg",
        "/a.gif/cover",
        "https://cdn.invalid/img?name=a.gif",
        "https://cdn.invalid/art.jpg#img.webp",
    ] {
        let game = GameInfo {
            art_cover: Some(path.into()),
            ..Default::default()
        };
        assert!(art::inherited(&game, game_card((1, 1)), None).is_none());
    }
}

#[test]
fn games_first_preserves_hidden_games_and_manual_positions_even_without_art() {
    let mut p = panel();
    p.desk.stage = Some(Box::new(
        serde_json::from_str(r#"{"presentation":"console"}"#).unwrap(),
    ));
    p.desk.shelf.highlights = true;
    p.tiles.push(Tile::new(Source::Clock));
    p.tiles.push(Tile::new(Source::Activity));
    let games = games(6);
    let mut user = UserData::default();
    user.hidden.insert("sideload:0".into());
    for cols in 1..=6 {
        let map = plan::build(&p, &games, &user, &Arrangement::default(), "", cols, false);
        let first = map.pages[0][0];
        assert_eq!(first.kind, Kind::Game(1, None));
        assert_eq!((first.w, first.h), (cols.min(3), 2));
        assert!(
            !map.pages
                .iter()
                .flatten()
                .any(|v| matches!(v.kind, Kind::Game(0, _) | Kind::Widget(1)))
        );
    }
    user.favourites.insert("sideload:3".into());
    let layout = Arrangement {
        panel: vec![pin(2, 0)],
        ..Default::default()
    };
    let map = plan::build(&p, &games, &user, &layout, "", 6, true);
    assert_eq!(map.pages[0][0].kind, Kind::Game(2, None));
    assert_eq!(map.pages[0][1].kind, Kind::Game(3, Some(Source::Pin)));
    assert!(
        map.pages
            .iter()
            .flatten()
            .any(|c| c.kind == Kind::Widget(1))
    );
}

#[test]
fn card_designer_sizes_do_not_lose_games_at_page_boundaries() {
    for format in [
        CardFormat::Round,
        CardFormat::Wide,
        CardFormat::Portrait,
        CardFormat::Large,
        CardFormat::Hero,
    ] {
        let mut p = panel();
        p.desk.shelf.format = format;
        p.desk.shelf.highlights = false;
        for cols in 1..=6 {
            let m = plan::build(
                &p,
                &games(35),
                &UserData::default(),
                &Arrangement::default(),
                "",
                cols,
                false,
            );
            let cards = m.pages.iter().flatten().collect::<Vec<_>>();
            assert_eq!(cards.len(), 35);
            assert!(
                cards
                    .iter()
                    .all(|c| c.w == format.cells().0.min(cols) && c.h == format.cells().1)
            );
        }
    }
}

#[test]
fn live_tools_roundtrip_as_sources_without_personal_data() {
    let mut p = panel();
    for source in [Source::Music, Source::Friends] {
        let tile = Tile::new(source);
        assert!(tile.parts[0].value.is_empty());
        p.tiles.push(tile);
    }
    assert!(p.valid());
    let json = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<Panel>(&json).unwrap(), p);
    let m = plan::build(
        &p,
        &[],
        &UserData::default(),
        &Arrangement::default(),
        "",
        4,
        false,
    );
    assert_eq!(m.pages[0].len(), 2);
}
#[test]
fn library_templates_pair_widgets_around_a_game_row() {
    let mut p = Panel::default();
    p.desk.shelf.recipe = Recipe::Panel;
    p.desk.shelf.highlights = false;
    for c in [0, 3, 12, 15] {
        let mut tile = Tile::new(Source::Clock);
        tile.layout.cell = Some(c);
        tile.span = 3;
        p.tiles.push(tile);
    }
    for cols in 1..=6 {
        let m = plan::build(
            &p,
            &games(16),
            &UserData::default(),
            &Arrangement::default(),
            "",
            cols,
            false,
        );
        let mut cells = std::collections::HashSet::new();
        for card in m.pages.iter().flatten() {
            for x in card.cell..card.cell + card.w {
                assert!(cells.insert(x));
            }
            if cols > 1 && matches!(card.kind, plan::Kind::Widget(_)) {
                assert!(card.cell < cols || (2 * cols..3 * cols).contains(&card.cell));
            }
        }
        if cols > 1 {
            assert_eq!(m.pages[0].len(), cols + 4);
        }
    }
}
#[test]
fn console_header_and_banner_keep_all_games_reachable() {
    let mut p = panel();
    p.desk.shelf.highlights = false;
    p.desk.shelf.console = Some(ConsoleStyle {
        social_header: true,
        banner_span: 3,
        ..Default::default()
    });
    for (src, n) in [
        (Source::Resume, 0),
        (Source::Music, 3),
        (Source::Selection, 12),
        (Source::Friends, 15),
    ] {
        let mut t = Tile::new(src);
        t.span = 3;
        t.layout.cell = Some(n);
        p.tiles.push(t);
    }
    for editing in [false, true] {
        for cols in 2..=4 {
            let m = plan::build(
                &p,
                &games(99),
                &UserData::default(),
                &Arrangement::default(),
                "",
                cols,
                editing,
            );
            assert!(
                !m.pages
                    .iter()
                    .flatten()
                    .any(|c| c.kind == plan::Kind::Widget(3))
            );
            if cols == 4 {
                assert!(
                    m.pages[0]
                        .iter()
                        .any(|c| c.cell == 11 && c.kind == plan::Kind::Empty)
                );
                assert_eq!(
                    m.pages[0]
                        .iter()
                        .filter(|c| matches!(c.kind, plan::Kind::Game(..)))
                        .count(),
                    4
                );
            }
            assert_eq!(
                m.pages[0]
                    .iter()
                    .find(|c| c.kind == plan::Kind::Widget(2))
                    .unwrap()
                    .w,
                cols.min(3)
            );
            assert_eq!(
                m.pages
                    .iter()
                    .flatten()
                    .filter(|c| matches!(c.kind, plan::Kind::Game(..)))
                    .count(),
                99
            );
        }
    }
}
