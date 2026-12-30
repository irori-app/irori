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
