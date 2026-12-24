use irori_core::Runner;

use super::*;

#[test]
fn launch_hold_stays_until_game_was_busy_and_finished_or_errored() {
    let mut hold = LaunchHold {
        id: GameId::new(Runner::Steam, "620"),
        seen_busy: false,
    };
    // Stale statuses from a previous run do not release the hold.
    assert!(!launch_over(&mut hold, Some(StatusKind::Done)));
    assert!(!launch_over(&mut hold, None));
    assert!(!launch_over(&mut hold, Some(StatusKind::Launching)));
    assert!(hold.seen_busy);
    assert!(!launch_over(&mut hold, Some(StatusKind::Playing)));
    assert!(launch_over(&mut hold, Some(StatusKind::Done)));

    let mut failed = LaunchHold {
        id: GameId::new(Runner::Steam, "620"),
        seen_busy: false,
    };
    assert!(launch_over(&mut failed, Some(StatusKind::Error)));
}
