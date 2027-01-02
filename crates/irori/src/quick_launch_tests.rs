use super::*;

#[test]
fn the_launcher_sits_high_in_the_middle_of_its_screen() {
    let screen = Bounds::new(point(px(1920.), px(0.)), size(px(2560.), px(1440.)));
    let at = placement(screen);
    assert_eq!(at.size, size(px(WIDTH), px(HEIGHT)));
    assert_eq!(at.origin.x, px(1920. + (2560. - WIDTH) / 2.));
    assert_eq!(at.origin.y, px((1440. - HEIGHT) / 5.));
    // A small screen: 90% of it, never off it.
    let small = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(480.)));
    let at = placement(small);
    assert_eq!(at.size, size(px(720.), px(432.)));
    assert!(at.origin.y >= px(0.) && at.origin.y + at.size.height <= px(480.));
}
