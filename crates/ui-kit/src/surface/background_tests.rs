use super::*;

#[test]
fn only_a_mapped_inactive_window_can_release_its_surface() {
    for enabled in [false, true] {
        for active in [false, true] {
            for visible in [false, true] {
                assert_eq!(
                    BackgroundSurface::eligible(enabled, active, visible),
                    (enabled, active, visible) == (true, false, true)
                );
            }
        }
    }
}

#[test]
fn background_surface_cancels_on_return_and_rearms_on_the_next_blur() {
    let mut surface = BackgroundSurface::default();
    assert!(surface.arm(true));
    surface.pending = Some(Task::ready(()));
    assert!(!surface.arm(true));
    assert!(!surface.arm(false));
    assert!(surface.pending.is_none());
    assert!(surface.arm(true));
    surface.trimmed = true;
    assert!(!surface.arm(true));
    assert!(!surface.arm(false));
    assert!(!surface.trimmed);
    assert!(surface.arm(true));
}

#[test]
fn background_redraw_rearms_once_and_busy_frames_extend_the_quiet_period() {
    let mut surface = BackgroundSurface {
        trimmed: true,
        ..Default::default()
    };
    assert!(surface.frame());
    assert!(surface.arm(true));
    surface.pending = Some(Task::ready(()));
    assert!(!surface.frame());
    let tick = surface.last_frame.unwrap();
    assert_eq!(
        surface.remaining(tick + BACKGROUND_QUIET / 2),
        Some(BACKGROUND_QUIET / 2)
    );
    assert_eq!(surface.remaining(tick + BACKGROUND_QUIET), None);
    assert!(!surface.arm(false));
    assert_eq!(surface.remaining(tick), None);
    assert!(!surface.frame());
}
