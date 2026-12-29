use super::*;

#[test]
fn the_timer_waits_for_what_is_left_and_shows_once_due() {
    let t0 = Instant::now();
    let five = Some(Duration::from_secs(300));
    let at = |s| t0 + Duration::from_secs(s);
    assert_eq!(
        next(five, false, IdleScreen::Slideshow, t0, at(100)),
        Next::Wait(Duration::from_secs(200))
    );
    assert_eq!(next(five, false, IdleScreen::Dim, t0, at(300)), Next::Show);
    assert_eq!(
        next(five, true, IdleScreen::Slideshow, t0, at(400)),
        Next::Slide
    );
    assert_eq!(next(five, true, IdleScreen::Dim, t0, at(400)), Next::Stop);
    assert_eq!(
        next(None, false, IdleScreen::Dim, t0, at(999)),
        Next::Stop,
        "off"
    );
}

#[test]
fn slideshow_steps_wrap_in_both_directions() {
    assert_eq!(step_slide(0, 3, true), 1);
    assert_eq!(step_slide(2, 3, true), 0);
    assert_eq!(step_slide(0, 3, false), 2);
    assert_eq!(step_slide(5, 3, false), 1);
    assert_eq!(step_slide(0, 0, true), 0);
}

#[test]
fn suspending_idle_releases_the_slideshow_and_its_storage() {
    let mut idle = Idle::new();
    idle.showing = true;
    idle.slide = usize::MAX;
    assert!(idle.current().is_none());
    let game = Arc::new(GameInfo {
        title: "Aurora".into(),
        ..GameInfo::default()
    });
    let weak = Arc::downgrade(&game);
    idle.slides.push(game);
    assert_eq!(idle.current().map(|g| g.title.as_str()), Some("Aurora"));
    idle.suspend();
    assert!(!idle.showing);
    assert!(idle.current().is_none());
    assert!(weak.upgrade().is_none());
    assert_eq!(idle.slides.capacity(), 0);
}
