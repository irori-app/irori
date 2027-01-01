use super::*;
use irori_packs::share::studio::editing::snapped_percent as snapped;

#[test]
fn vertical_preview_and_local_magnets_are_bounded() {
    let a = Axis::Height {
        initial: 5.,
        scale: 8.,
    };
    assert_eq!(a.value(9.), 6.25);
    assert_eq!(a.value(-500.), 1.);
    assert_eq!(a.value(9999.), 120.);
    let m = Move {
        guides: true,
        siblings: vec![geometry::Rect {
            x: 10.,
            y: 4.,
            width: 6.,
            height: 4.,
        }],
        x: 0.,
        y: 0.,
        width: 20.,
        height: 12.,
        item_w: 2.,
        item_h: 2.,
        scale: 10.,
        shift: (None, None),
    };
    assert_eq!(m.align_sibling(11.75, 18., false), Some(12.));
    assert_eq!(m.align_sibling(8.1, 10., true), Some(8.));
    assert_eq!(m.align_sibling(9., 18., false), None);
    assert_eq!(m.align_sibling(16.2, 14., false), None);
}

#[test]
fn free_drag_round_trips_in_parent_space() {
    for width in [12., 45., 80., 160.] {
        for pivot in [None, Some(0), Some(50), Some(100)] {
            for pixel in 0..=((width - 5.) * 16.) as usize {
                let x = pixel as f32 / 16.;
                let (anchor, p, delta) = axis_pin(x, width, 5., pivot);
                let style = Style {
                    x_percent: Some(anchor),
                    pivot_x: Some(p),
                    offset_x: Some(delta),
                    ..Default::default()
                };
                assert!((style.pinned_axis(false, width, 5.) - x).abs() < 0.001);
            }
        }
    }
}

#[test]
fn rail_drag_uses_target_rem_and_stops_at_native_bounds() {
    let rail = scenes::Rail::NAVIGATION;
    for px_per_rem in [4., 8., 16.] {
        let axis = Axis::Rail {
            rail,
            initial: 14.,
            px_per_rem,
            available: 80.,
        };
        assert_eq!(axis.value(px_per_rem * 1.5), 15.5);
        assert_eq!(axis.value(-500.), rail.min);
        assert_eq!(axis.value(500.), rail.max);
    }
}

#[test]
fn resizing_snaps_in_preview_pixels_and_stays_in_bounds() {
    assert_eq!(snapped(25, 96., 400.), 50);
    assert_eq!(snapped(25, 48., 200.), 50);
    assert_eq!(snapped(30, -300., 370.), 5);
    assert_eq!(snapped(90, 700., 375.), 100);
    assert_eq!(snapped(75, -40., 400.), 67);
}
