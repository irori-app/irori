use irori_core::Runner;

use super::*;

#[test]
fn menu_rows_order_now_playing_and_gate_game_mode_actions() {
    let game = GameId::new(Runner::Gog, "123");
    let empty_pids = HashSet::new();
    let desktop = build_menu_rows(
        std::slice::from_ref(&game),
        &[],
        &empty_pids,
        &[],
        false,
        Vec::new(),
        false,
    );
    assert_eq!(desktop[0], QuickRow::ResumeGame(game.clone()));
    assert_eq!(desktop[1], QuickRow::OpenGameOsk);
    assert_eq!(desktop[2], QuickRow::StopGame(game.clone()));
    assert!(!desktop.contains(&QuickRow::SaveClip));
    assert!(!desktop.contains(&QuickRow::MarkMoment));

    let deck = build_menu_rows(
        std::slice::from_ref(&game),
        &[],
        &empty_pids,
        &[],
        false,
        Vec::new(),
        true,
    );
    assert_eq!(deck[0], QuickRow::ResumeGame(game.clone()));
    assert_eq!(deck[1], QuickRow::OpenGameOsk);
    assert_eq!(deck[2], QuickRow::SaveClip);
    assert_eq!(deck[3], QuickRow::MarkMoment);
    assert_eq!(deck[4], QuickRow::StopGame(game));
}

#[test]
fn system_rows_filter_steam_owned_controls_and_missing_brightness() {
    assert_eq!(
        build_system_rows(true, true, false),
        vec![
            QuickRow::UnlockKeyring,
            QuickRow::Brightness,
            QuickRow::OpenWifi,
            QuickRow::OpenBluetooth,
            QuickRow::OpenDisplay,
            QuickRow::OfflineMode,
            QuickRow::ObserveSteam,
            QuickRow::ObservePrograms,
        ]
    );
    assert_eq!(
        build_system_rows(false, false, false),
        vec![
            QuickRow::OpenWifi,
            QuickRow::OpenBluetooth,
            QuickRow::OpenDisplay,
            QuickRow::OfflineMode,
            QuickRow::ObserveSteam,
            QuickRow::ObservePrograms,
        ]
    );
    assert_eq!(
        build_system_rows(true, true, true),
        vec![
            QuickRow::UnlockKeyring,
            QuickRow::OfflineMode,
            QuickRow::ObserveSteam,
            QuickRow::ObservePrograms
        ]
    );
    assert_eq!(
        build_system_rows(false, true, true),
        vec![
            QuickRow::OfflineMode,
            QuickRow::ObserveSteam,
            QuickRow::ObservePrograms
        ]
    );
}

#[test]
fn picker_backed_quick_rows_fall_back_to_inline_step_without_tuning_satellite() {
    for row in [
        QuickRow::AudioNavSounds,
        QuickRow::AudioStartupIntro,
        QuickRow::LaunchSplash,
        QuickRow::GlyphStyle,
        QuickRow::ConfirmButton,
        QuickRow::GameRemapProfile,
        QuickRow::AudioOutput,
        QuickRow::MediaVolume,
    ] {
        assert!(
            falls_back_to_inline_step_without_tuning(&row),
            "{row:?} must fall back to inline stepping when feature-bp-tuning is disabled"
        );
    }
    assert!(!falls_back_to_inline_step_without_tuning(
        &QuickRow::NavHome
    ));
    assert!(!falls_back_to_inline_step_without_tuning(
        &QuickRow::OfflineMode
    ));
}

#[gpui_kit::test]
fn quick_access_skips_empty_performance_tab_without_tuning_satellite(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext as _;
    use irori_ui::gamepad::GamepadInput;
    use irori_ui_bigpicture::hooks::BpHost;

    // `irori_ui::init` attaches real Tokio and `notify-rs` watcher threads
    // (`appearance::follow` / `wallpaper::Watch`) that wake GPUI tasks off the
    // test thread, so allow parking and keep the `Paths` root process-wide.
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
    });

    let drawer = cx.new(|_| QuickAccessDrawer::new(BpHost::noop()));
    let (window, _) = cx
        .update(|cx| {
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| gpui_kit::Empty)
            })
        })
        .expect("test window opens");

    // Stepping NextPage from Menu when `has_bp_tuning == false` must skip the
    // empty Performance tab and land directly on Audio.
    cx.update_window(window, |_, window, cx| {
        drawer.update(cx, |d, cx| {
            d.open_quick_access(QuickTab::Menu, cx);
            d.handle_input(0, GamepadInput::NextPage, window, cx);
            assert_eq!(
                d.tab,
                QuickTab::Audio,
                "NextPage from Menu must skip empty Performance tab when feature-bp-tuning is disabled"
            );
            // Opening Performance directly without tuning must normalize to Menu.
            d.open_quick_access(QuickTab::Performance, cx);
            assert_eq!(
                d.tab,
                QuickTab::Menu,
                "open_quick_access(Performance) must fall back to Menu when Performance has no supported rows"
            );
        });
    })
    .expect("drawer assertions");
}
