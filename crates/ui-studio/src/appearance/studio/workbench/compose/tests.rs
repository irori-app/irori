use super::*;
fn scene() -> (Scene, Selection) {
    let mut sel = Selection::default();
    let src = edit(None, &mut sel, Change::Start(false)).unwrap();
    (src, sel)
}

#[test]
fn blank_board_accepts_dragged_shelves_and_deletion_without_losing_cards() {
    let mut sel = Selection::default();
    let blank = edit(None, &mut sel, Change::Start(true)).unwrap();
    assert_eq!(model::nodes(&blank).len(), 1);
    let mut doc = edit(
        Some(&blank),
        &mut sel,
        Change::Add(Region::Feature, "cards".into()),
    )
    .unwrap();
    let feature = sel.node.clone();
    doc = edit(
        Some(&doc),
        &mut sel,
        Change::Add(Region::Favourites, feature.clone()),
    )
    .unwrap();
    let result = layout_at(&doc, 0).unwrap();
    assert_eq!(result.areas.len(), 3);
    assert_eq!(result.orbit.as_ref().unwrap().node, sel.node);
    assert!(result.areas[&feature][2] < 0.5);
    assert_eq!(
        doc.cards.as_ref().unwrap().definitions,
        blank.cards.as_ref().unwrap().definitions
    );
    let restored = edit(Some(&doc), &mut sel, Change::Delete).unwrap();
    assert!(layout_at(&restored, 0).unwrap().orbit.is_none());
    assert_eq!(model::nodes(&restored).len(), 2);
}
#[test]
fn every_rule_is_preserved_when_inserting_a_shelf() {
    let (doc, mut sel) = scene();
    let added = edit(
        Some(&doc),
        &mut sel,
        Change::Add(Region::Recent, "cards".into()),
    )
    .unwrap();
    for (i, l) in added.cards.as_ref().unwrap().layouts.iter().enumerate() {
        assert!(l.areas.contains_key(&sel.node));
        assert_eq!(l.orbit, layout_at(&doc, i).unwrap().orbit);
    }
    assert!(added.prepare("desktop.game").is_err());
}
#[test]
fn snapping_is_bounded_and_invalid_overlap_is_atomic() {
    let (doc, mut sel) = scene();
    let before = doc.clone();
    sel.node = "feature".into();
    sel.snap = true;
    let resized = edit(
        Some(&doc),
        &mut sel,
        Change::Point(PointKind::Size, [-0.009, 0.]),
    )
    .unwrap();
    assert_eq!(layout_at(&resized, 3).unwrap().areas["feature"][2], 0.25);
    assert!(
        edit(
            Some(&doc),
            &mut sel,
            Change::Point(PointKind::Move, [0.5, 0.])
        )
        .is_err()
    );
    assert_eq!(before, doc);
}
#[test]
fn contexts_clone_then_diverge_with_deterministic_priority() {
    let (src, mut sel) = scene();
    let scope = stage::Scope {
        category: Some("Indie".into()),
        ..Default::default()
    };
    let copy = edit(Some(&src), &mut sel, Change::Rule(scope.clone())).unwrap();
    assert_eq!(sel.index, 0);
    assert!(edit(Some(&copy), &mut sel, Change::Rule(scope)).is_err());
    let doc = edit(Some(&copy), &mut sel, Change::View(View::List)).unwrap();
    assert_eq!(layout_at(&doc, 4), layout_at(&src, 3));
    assert_eq!(layout_at(&doc, 0).unwrap().view, Some(View::List));
    let doc = edit(Some(&doc), &mut sel, Change::Priority(1)).unwrap();
    assert_eq!(sel.index, 1);
    let restored = edit(Some(&doc), &mut sel, Change::DeleteRule).unwrap();
    assert_eq!(restored, src);
}
#[test]
fn conditional_card_edit_preserves_badge_and_other_recipes() {
    let (doc, mut s) = scene();
    s.path = vec![3];
    let v = templates::Signal::Installed;
    let layer = edit(Some(&doc), &mut s, Change::Signal(v)).unwrap();
    let non = edit(Some(&layer), &mut s, Change::Signal(v)).unwrap();
    let back = edit(Some(&non), &mut s, Change::Signal(v)).unwrap();
    assert_eq!(doc, back);
    let next = edit(
        Some(&layer),
        &mut s,
        Change::Bind(Some(stage::Text::Minutes)),
    )
    .unwrap();
    let a = &next.cards.as_ref().unwrap().definitions["cinema"];
    let b = &doc.cards.as_ref().unwrap().definitions["cinema"];
    assert_eq!(a.provider, b.provider);
    assert_eq!(a.root.children[2], b.root.children[2]);
    assert_eq!(
        a.root.children[3].layer.as_ref().unwrap().bind,
        Some(stage::Text::Minutes)
    );
    assert_eq!(a.root.children[3].when.all, vec![v]);
    assert_eq!(a.root.children[3].layer.as_ref().unwrap().either.len(), 2);
}
#[test]
fn drag_bezier_and_pose_then_round_trip() {
    let (mut doc, mut s) = scene();
    for c in [
        Change::Point(PointKind::Path(2), [0.5, 0.25]),
        Change::Set(Value::Depth(2), 2.),
        Change::Point(PointKind::Ease(1), [0.5, 0.75]),
        Change::Set(Value::Turn, 57.),
        Change::AddStep,
        Change::State,
        Change::Initial,
    ] {
        doc = edit(Some(&doc), &mut s, c).unwrap();
    }
    let o = layout_at(&doc, 3).unwrap().orbit.as_ref().unwrap();
    assert_eq!(o.states[&o.initial].path[2], [0.5, 0.25, 2.]);
    assert_eq!(o.states[&o.initial].turn, 57.);
    assert_eq!(&o.steps[0].bezier[2..], &[0.5, 0.25]);
    assert_eq!(o.duration(), 405);
    assert_eq!(o.initial, s.pose);
    let fresh: Scene = serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
    assert_eq!(fresh, doc);
    assert!(edit(Some(&doc), &mut s, Change::Set(Value::Duration, 600.)).is_err());
    assert!(edit(Some(&doc), &mut s, Change::Set(Value::Depth(8), 1.)).is_err());
    assert!(edit(Some(&doc), &mut s, Change::Set(Value::End, 1.05)).is_err());
}
#[test]
fn adding_a_shelf_keeps_desktop_widgets_and_limits_their_destination() {
    use crate::host::settings::widgets::{Panel, Source, Tile};
    let (mut doc, mut sel) = scene();
    doc.widgets = Some(std::sync::Arc::new(Panel {
        tiles: vec![Tile::new(Source::Clock)],
        ..Default::default()
    }));
    let added = edit(
        Some(&doc),
        &mut sel,
        Change::Add(Region::Recent, "cards".into()),
    )
    .unwrap();
    assert_eq!(added.widgets, doc.widgets);
    assert!(added.prepare("desktop.library").is_ok());
    let standalone = Scene {
        widgets: doc.widgets,
        ..Default::default()
    };
    assert!(standalone.prepare("desktop.library").is_ok());
    assert!(standalone.prepare("desktop.game").is_err());
}
