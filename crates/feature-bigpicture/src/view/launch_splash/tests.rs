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
    let (words, percent) = status_line(Some(&redist));
    assert_ne!(words, unknown.0, "progress is shown");
    assert_eq!(percent, Some(42.0));
}

#[test]
fn the_label_and_rail_ignore_invalid_and_stale_progress_together() {
    let id = GameId::new(irori_core::Runner::Gog, "a");
    for kind in [StatusKind::Redist, StatusKind::Playing, StatusKind::Error] {
        let mut status = GameStatus::new(id.clone(), kind);
        let plain = status_line(Some(&status));
        assert_eq!(plain.1, None);
        for percent in [f32::NAN, f32::INFINITY, -1., 101., 100.] {
            status.progress = Some(irori_core::InstallProgress {
                percent: Some(percent),
                ..Default::default()
            });
            if kind == StatusKind::Redist && percent == 100. {
                assert_eq!(status_line(Some(&status)).1, Some(100.));
            } else {
                assert_eq!(status_line(Some(&status)), plain);
            }
        }
    }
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

#[gpui_kit::test]
fn window_hint_only_follows_uninterrupted_playing(cx: &mut gpui_kit::TestAppContext) {
    let (_window, view) = crate::view::tests::open(cx);
    let backend = cx.read(irori_ui::backend);
    let id = GameId::new(irori_core::Runner::Gog, "a");
    view.update(cx, |v, cx| {
        v.was_window_active = true;
        let game = v.find_game(&id).unwrap().clone();
        v.open_launch_splash(game, cx);
    });
    let update = |cx: &mut gpui_kit::TestAppContext, kind| {
        backend.statuses.set(&id, kind);
        view.update(cx, |v, cx| v.follow_launch_status(cx));
        cx.run_until_parked();
    };
    let waiting = |cx: &gpui_kit::TestAppContext| {
        cx.read(|cx| {
            view.read(cx)
                .launch_splash
                .as_ref()
                .unwrap()
                .waiting_for_window
        })
    };
    update(cx, StatusKind::Playing);
    cx.executor().advance_clock(WINDOW_HINT / 2);
    cx.run_until_parked();
    assert!(!waiting(cx));
    update(cx, StatusKind::SyncingSaves);
    cx.executor().advance_clock(WINDOW_HINT);
    cx.run_until_parked();
    assert!(!waiting(cx), "the previous wait must have been cancelled");
    update(cx, StatusKind::Playing);
    cx.executor()
        .advance_clock(WINDOW_HINT + Duration::from_millis(10));
    cx.run_until_parked();
    assert!(waiting(cx));
    update(cx, StatusKind::Launching);
    assert!(!waiting(cx));
    backend.statuses.clear(&id);
}
