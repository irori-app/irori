use super::*;
#[test]
fn panning_keeps_edges_in_view() {
    assert_eq!(pan_limit(px(800.), px(1600.), px(-500.)), px(-400.));
    assert_eq!(pan_limit(px(800.), px(300.), px(150.)), px(0.));
}
