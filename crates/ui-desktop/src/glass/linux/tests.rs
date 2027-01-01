use super::*;
use gpui_kit::{px, size};

#[test]
fn the_frame_leaves_out_the_shadow_margin() {
    let frame = visible_frame(size(px(1440.), px(900.)), Edges::all(px(20.)));
    assert_eq!(frame, [20, 20, 1400, 860]);
}

#[test]
fn a_maximized_window_is_all_frame() {
    let frame = visible_frame(size(px(1920.), px(1080.)), Edges::all(px(0.)));
    assert_eq!(frame, [0, 0, 1920, 1080]);
}

#[test]
fn a_tiled_edge_has_no_margin() {
    let paddings = Edges {
        top: px(0.),
        right: px(20.),
        bottom: px(0.),
        left: px(0.),
    };
    let frame = visible_frame(size(px(960.), px(1080.)), paddings);
    assert_eq!(frame, [0, 0, 940, 1080]);
}

#[test]
fn only_kwin_measures_from_the_window_geometry() {
    let frame = [20, 20, 1400, 860];
    assert_eq!(surface_region(frame, false), frame);
    assert_eq!(surface_region(frame, true), [0, 0, 1400, 860]);
}

#[test]
fn x11_regions_are_scaled_to_device_pixels() {
    assert_eq!(device_frame([20, 20, 1400, 860], 1.5), [30, 30, 2100, 1290]);
}
