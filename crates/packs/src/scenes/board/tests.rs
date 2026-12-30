use super::*;
const LIB: &str = "desktop.library";
fn blank() -> Scene {
    Preset::Blank.scene(Template::Library)
}
fn add(s: &Scene, r: Region) -> (Scene, String) {
    s.edited(LIB, "cards", Edit::AddRegion(r)).unwrap()
}
fn layout(p: &Prepared, w: f32, h: f32, s: Sources) -> Option<Plan<'_>> {
    p.board(
        Viewport::content(w, 1.),
        h,
        Facts::default(),
        &Choices::default(),
        s,
    )
}
#[test]
fn split_moves_below_and_back_without_copying_the_collection() {
    let (s, id) = add(&blank(), Region::Details);
    let p = s.prepare(LIB).unwrap();
    for width in [80., 48.1, 47.9, 34., 80.] {
        let plan = layout(&p, width, 48., Sources::SAMPLE).unwrap();
        let cards = plan.get("cards").unwrap().rect;
        let panel = plan.get(&id).unwrap().rect;
        assert_eq!(
            plan.nodes.iter().filter(|n| n.kind == Kind::Cards).count(),
            1
        );
        if width < 48. {
            assert!((panel.width - width).abs() < 0.01);
            assert!(
                panel.y >= cards.y + cards.height - 0.01,
                "{width} {panel:?} {cards:?}"
            );
        } else {
            assert!(
                panel.x >= cards.x + cards.width - 0.01,
                "{width} {panel:?} {cards:?}"
            );
        }
        assert!(panel.y + panel.height <= 48.01 && cards.y + cards.height <= 48.01);
    }
    let original = s
        .composition
        .as_ref()
        .unwrap()
        .root
        .parent_of(&id)
        .unwrap()
        .id
        .clone();
    let (flat, _) = s.edited(LIB, &original, Edit::Ungroup).unwrap();
    let p = flat.prepare(LIB).unwrap();
    assert!(
        layout(&p, 80., 48., Sources::SAMPLE)
            .unwrap()
            .get(&id)
            .unwrap()
            .rect
            .y
            > 0.
    );
    assert!(s.edited(LIB, "root", Edit::Ungroup).is_err());
}
#[test]
fn shelf_sources_collapse_and_reappear_without_stale_space() {
    let mut scene = blank();
    for r in [
        Region::Favourites,
        Region::Recent,
        Region::Installed,
        Region::Feature,
    ] {
        scene = add(&scene, r).0;
    }
    let p = scene.prepare(LIB).unwrap();
    assert_eq!(p.wanted_shelves(), [true; 3]);
    for bits in 0..16 {
        let data = Sources {
            recent: bits & 1 != 0,
            installed: bits & 2 != 0,
            favourites: bits & 4 != 0,
            selection: bits & 8 != 0,
        };
        let plan = layout(&p, 76., 60., data).unwrap();
        let mut bottom = 0.;
        for n in plan.nodes.iter().filter(|n| !n.kind.container()) {
            assert!(n.rect.y + 0.01 >= bottom);
            bottom = n.rect.y + n.rect.height;
            if let Some(region) = n.style.region {
                assert!(data.visible(region));
            }
        }
        assert!((bottom - 60.).abs() < 0.01);
        assert_eq!(
            plan.nodes.iter().filter(|p| p.kind == Kind::Widget).count(),
            (bits as u32).count_ones() as usize
        );
    }
    assert!(layout(&p, 76., 18., Sources::SAMPLE).is_none());
    assert!(layout(&p, 76., f32::NAN, Sources::SAMPLE).is_none());
    assert!(layout(&p, 10., 60., Sources::SAMPLE).is_none());
}
#[test]
fn native_library_is_unchanged_and_desktop_fields_do_not_cross_surfaces() {
    let s = blank();
    let before = serde_json::to_value(&s).unwrap();
    assert!(!s.prepare(LIB).unwrap().board_enabled());
    for r in [
        Region::Recent,
        Region::Details,
        Region::Favourites,
        Region::Installed,
        Region::Space,
        Region::Feature,
    ] {
        let (new, id) = add(&s, r);
        assert!(new.prepare("screen.library").is_err());
        assert!(
            s.edited("screen.library", "cards", Edit::AddRegion(r))
                .is_err()
        );
        let copy: Scene = serde_json::from_value(serde_json::to_value(&new).unwrap()).unwrap();
        let p = copy.prepare(LIB).unwrap();
        let plan = layout(&p, 80., 40., Sources::SAMPLE).unwrap();
        assert_eq!(plan.get(&id).unwrap().style.region, Some(r));
    }
    assert_eq!(serde_json::to_value(s).unwrap(), before);
}
#[test]
fn responsive_caption_alone_activates_the_board() {
    let mut s = blank();
    let node = s
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut("cards")
        .unwrap();
    node.variants.push(Variant {
        name: "small".into(),
        when: Conditions {
            below_rem: Some(48),
            ..Default::default()
        },
        style: Style {
            legend: Some(Legend::Above),
            picture: Some(Picture::Square),
            ..Default::default()
        },
    });
    let p = s.prepare(LIB).unwrap();
    for w in [36., 80., 36.] {
        let plan = layout(&p, w, 40., Sources::SAMPLE).unwrap();
        let style = plan.get("cards").unwrap().style;
        assert_eq!(style.legend, (w < 48.).then_some(Legend::Above));
        assert_eq!(style.picture, (w < 48.).then_some(Picture::Square));
    }
}
#[test]
fn duplicated_shelf_can_be_moved_but_collection_is_unique() {
    let (s, id) = add(&blank(), Region::Favourites);
    let (s, second) = s.edited(LIB, &id, Edit::Duplicate).unwrap();
    assert_ne!(id, second);
    let (s, _) = s.edited(LIB, &second, Edit::After("cards".into())).unwrap();
    let p = s.prepare(LIB).unwrap();
    let plan = layout(&p, 80., 49., Sources::SAMPLE).unwrap();
    let c = plan.get("cards").unwrap().rect;
    assert!(plan.get(&id).unwrap().rect.y < c.y);
    assert!(plan.get(&second).unwrap().rect.y >= c.y + c.height - 0.01);
    assert!(s.edited(LIB, "cards", Edit::Duplicate).is_err());
}

#[test]
fn gallery_can_switch_to_a_list_with_feature_on_the_right() {
    let (s, id) = add(&blank(), Region::Feature);
    let (s, rail) = add(&s, Region::Favourites);
    let (s, group) = s.edited(LIB, "cards", Edit::Wrap(Kind::Row)).unwrap();
    let (s, _) = s.edited(LIB, &id, Edit::Into(group)).unwrap();
    let (s, _) = s
        .edited(
            LIB,
            "cards",
            Edit::Appearance {
                style: Style {
                    deck: Some(Deck::List),
                    ..Default::default()
                },
                portable: false,
                shared: false,
            },
        )
        .unwrap();
    let p = s.prepare(LIB).unwrap();
    let plan = layout(&p, 80., 48., Sources::SAMPLE).unwrap();
    let c = plan.get("cards").unwrap();
    assert_eq!(c.style.deck, Some(Deck::List));
    assert!(plan.get(&id).unwrap().rect.x >= c.rect.x + c.rect.width);
    assert!(plan.get(&rail).unwrap().rect.y < c.rect.y);
}
#[test]
fn linked_group_updates_all_shelves_and_detaches_independently() {
    let (s, id) = add(&blank(), Region::Favourites);
    let (s, group) = s.edited(LIB, &id, Edit::Wrap(Kind::Column)).unwrap();
    let (s, _) = s
        .edited(
            LIB,
            &group,
            Edit::Link {
                name: "Saved".into(),
                license: "Project".into(),
                credits: "Studio".into(),
            },
        )
        .unwrap();
    let (s, copy) = s.edited(LIB, &group, Edit::Duplicate).unwrap();
    let change = |inset| Edit::Appearance {
        style: Style {
            inset: Some(inset),
            ..Default::default()
        },
        portable: false,
        shared: true,
    };
    let (s, _) = s.edited(LIB, &group, change(0.5)).unwrap();
    let (s, _) = s.edited(LIB, &copy, Edit::Unlink).unwrap();
    let (s, _) = s.edited(LIB, &group, change(1.)).unwrap();
    let p = s.prepare(LIB).unwrap();
    let plan = layout(&p, 80., 55., Sources::SAMPLE).unwrap();
    assert_eq!(plan.get(&group).unwrap().style.inset, Some(1.));
    assert_eq!(plan.get(&copy).unwrap().style.inset, Some(0.5));
}
