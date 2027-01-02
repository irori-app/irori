use super::*;
#[test]
fn independent_anchors_do_not_drift() {
    let mut style = Style {
        x_percent: Some(75),
        ..Default::default()
    };
    assert_eq!(style.pinned_axis(false, 40., 8.), 24.);
    style.pivot_x = Some(100);
    style.offset_x = Some(-0.5);
    style.shift_x = Some(10);
    assert_eq!(style.pinned_axis(false, 40., 8.), 25.5);
    for _ in 0..20 {
        style = serde_json::from_str(&serde_json::to_string(&style).unwrap()).unwrap();
    }
    assert_eq!(style.pinned_axis(false, 40., 8.), 25.5);
}

#[test]
fn peer_is_local_and_cannot_escape_the_padded_parent() {
    let bounds = Rect {
        x: 2.,
        y: 3.,
        width: 50.,
        height: 40.,
    };
    let peer = Rect {
        x: 9.,
        y: 10.,
        width: 30.,
        height: 20.,
    };
    let item = Rect {
        width: 8.,
        height: 6.,
        ..bounds
    };
    let style = Style {
        x_percent: Some(100),
        pivot_x: Some(100),
        offset_x: Some(-0.5),
        offset_y: Some(-30.),
        ..Default::default()
    };
    let result = pin(style, item, bounds, peer);
    assert_eq!((result.x, result.y), (30.5, 3.));
}

#[test]
fn a_grid_loses_one_track_at_a_time() {
    assert_eq!(tracks(62., 1., 20., 3), 3);
    assert_eq!(tracks(61., 1., 20., 3), 2);
    assert_eq!(tracks(40., 1., 20., 3), 1);
    assert_eq!(tracks(12., 1., 20., 3), 1);
}
