use super::*;

#[test]
fn waits_for_the_backend_before_any_status_can_close_it() {
    assert_eq!(next_step(None, false), SplashStep::Stay);
    assert_eq!(next_step(Some(StatusKind::Done), false), SplashStep::Stay);
    assert_eq!(next_step(Some(StatusKind::Error), false), SplashStep::Stay);
}

#[test]
fn busy_steps_before_the_game_keep_it_up() {
    for kind in [
        StatusKind::Launching,
        StatusKind::SyncingSaves,
        StatusKind::Redist,
        StatusKind::Winetricks,
    ] {
        assert_eq!(next_step(Some(kind), true), SplashStep::Stay, "{kind:?}");
    }
}

#[test]
fn playing_keeps_it_up_for_the_game_window() {
    assert_eq!(
        next_step(Some(StatusKind::Playing), false),
        SplashStep::Playing
    );
    assert_eq!(
        next_step(Some(StatusKind::Playing), true),
        SplashStep::Playing
    );
}

#[test]
fn the_status_line_names_the_step_under_way() {
    let id = GameId::new(irori_core::Runner::Gog, "a");
    let launching = status_line(None);
    assert_eq!(
        launching,
        status_line(Some(&GameStatus::new(id.clone(), StatusKind::Playing))),
        "the wait for the game's window still reads as launching"
    );
    assert_eq!(
        launching,
        status_line(Some(&GameStatus::new(id.clone(), StatusKind::Error)))
    );
    let syncing = status_line(Some(&GameStatus::new(id.clone(), StatusKind::SyncingSaves)));
    assert_ne!(syncing, launching);
    let mut redist = GameStatus::new(id, StatusKind::Redist);
    let unknown = status_line(Some(&redist));
    redist.progress = Some(irori_core::InstallProgress {
        percent: Some(42.0),
        ..Default::default()
    });
    assert_ne!(status_line(Some(&redist)), unknown, "progress is shown");
}

#[test]
fn a_launch_that_ends_without_playing_closes_it_at_once() {
    assert_eq!(next_step(None, true), SplashStep::CloseNow);
    assert_eq!(
        next_step(Some(StatusKind::Canceled), true),
        SplashStep::CloseNow
    );
    assert_eq!(
        next_step(Some(StatusKind::Error), true),
        SplashStep::CloseNow
    );
}
