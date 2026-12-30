use super::*;
fn spec() -> Orbit {
    let scene: irori_packs::scenes::Scene =
        serde_json::from_str(include_str!("../../../packs/examples/prisma-library.json")).unwrap();
    scene
        .cards
        .unwrap()
        .layouts
        .last()
        .unwrap()
        .orbit
        .clone()
        .unwrap()
}

#[test]
fn projection_is_finite_sorted_and_bounded_for_sparse_shelves() {
    let spec = spec();
    for pose in spec.states.values() {
        for n in 0..=12 {
            for step in -4..=4 {
                for t in [0., 0.1, 0.6, 1., 1.05] {
                    let points = positions(pose, Some((pose, step, t)), n, 0, 2.5);
                    assert_eq!(points.len(), n.min(5));
                    assert_eq!(
                        points
                            .iter()
                            .map(|v| v.0)
                            .collect::<std::collections::BTreeSet<_>>()
                            .len(),
                        points.len()
                    );
                    assert!(
                        points
                            .iter()
                            .all(|(i, _, p)| *i < n && p.iter().all(|f| f.is_finite()))
                    );
                    if n > 0 {
                        assert_eq!(points.last().unwrap().1, 0);
                    }
                }
            }
        }
    }
}
#[test]
fn state_changes_wrap_and_reduced_motion_cancels_the_sequence() {
    let mut s = Cursor::default();
    let spec = spec();
    s.change(&spec, 5, Event::Previous, -1, true);
    assert_eq!(s.index, 4);
    assert!(s.start.is_some());
    s.change(&spec, 5, Event::Toggle, 0, true);
    assert_eq!(s.mode, "fan");
    s.change(&spec, 5, Event::Toggle, 0, false);
    assert_eq!(s.mode, "focus");
    assert!(s.start.is_none());
    s.change(&spec, 5, Event::Next, 1, false);
    assert_eq!(s.index, 0);
}
#[test]
fn bezier_sequence_reaches_each_endpoint_then_stops() {
    let spec = spec();
    assert!(spec.sample(0.) < 0.001);
    assert!((spec.sample(200.) - 1.05).abs() < 0.001);
    assert_eq!(spec.sample(285.), 1.);
    assert_eq!(spec.sample(900.), 1.);
    assert!(spec.sample(100.) > 0.6);
}

#[test]
fn orbit_rounds_the_outline_without_gaps_between_slices() {
    use gpui_kit::px;
    for count in [1, 32] {
        for i in 0..count {
            let c = slice_corners(i, count, px(8.));
            let left = if i == 0 { px(8.) } else { px(0.) };
            let right = if i + 1 == count { px(8.) } else { px(0.) };
            assert_eq!((c.top_left, c.bottom_left), (left, left));
            assert_eq!((c.top_right, c.bottom_right), (right, right));
        }
    }
}
