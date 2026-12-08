use super::*;
use gpui_kit::{point, px, size};

#[test]
fn plays_only_while_drawn_on_screen() {
    let view = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.)));
    let stage = |y: f32| Bounds::new(point(px(100.), px(y)), size(px(400.), px(225.)));
    assert!(on_screen(stage(100.), view));
    // Scrolled partly out: still seen.
    assert!(on_screen(stage(-200.), view));
    assert!(!on_screen(stage(-300.), view));
    assert!(!on_screen(stage(700.), view));

    let now = Instant::now();
    assert!(!unseen(Some(now), now));
    assert!(!unseen(Some(now), now + Duration::from_millis(900)));
    assert!(unseen(Some(now), now + Duration::from_secs(2)));
    assert!(unseen(None, now));
}

#[test]
fn steps_through_trailers_around() {
    assert_eq!(step(0, 3, 1), 1);
    assert_eq!(step(2, 3, 1), 0);
    assert_eq!(step(0, 3, -1), 2);
    assert_eq!(step(0, 0, 1), 0);
    assert_eq!(step(0, 1, -1), 0);
}
