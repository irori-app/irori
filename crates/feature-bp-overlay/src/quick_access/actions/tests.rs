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
        false,
    );
    assert_eq!(desktop[0], QuickRow::ResumeGame(game.clone()));
    assert_eq!(desktop[1], QuickRow::ConfigureGame(game.clone()));
    assert_eq!(desktop[2], QuickRow::NavHome);
    assert!(desktop.contains(&QuickRow::OpenGameOsk));
    assert!(desktop.ends_with(&[QuickRow::StopGame(game.clone()), QuickRow::OpenPower]));
    assert!(!desktop.contains(&QuickRow::SaveClip));
    assert!(!desktop.contains(&QuickRow::MarkMoment));

    let deck = build_menu_rows(
        std::slice::from_ref(&game),
        &[],
        &empty_pids,
        &[],
        false,
        true,
    );
    assert_eq!(deck[0], QuickRow::ResumeGame(game.clone()));
    assert_eq!(deck[1], QuickRow::ConfigureGame(game.clone()));
    assert_eq!(deck[2], QuickRow::NavHome);
    assert!(deck.windows(3).any(|rows| rows
        == [
            QuickRow::OpenGameOsk,
            QuickRow::SaveClip,
            QuickRow::MarkMoment
        ]));
    assert!(deck.ends_with(&[QuickRow::StopGame(game), QuickRow::OpenPower]));
}

#[test]
fn system_rows_filter_steam_owned_controls_and_missing_brightness() {
    assert_eq!(
        build_system_rows(true, true, false),
        vec![
            QuickRow::UnlockKeyring,
            QuickRow::Brightness,
            QuickRow::OpenDisplay,
            QuickRow::OpenBluetooth,
            QuickRow::OpenWifi,
            QuickRow::OfflineMode,
            QuickRow::ObserveSteam,
            QuickRow::ObservePrograms,
        ]
    );
    assert_eq!(
        build_system_rows(false, false, false),
        vec![
            QuickRow::OpenDisplay,
            QuickRow::OpenBluetooth,
            QuickRow::OpenWifi,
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
            let main = d.rows_now(cx);
            let customize = main.iter().position(|r| *r == QuickRow::Customize).expect("Customize");
            assert!(!main.contains(&QuickRow::AmbientScope));
            d.handle_input(customize, GamepadInput::Confirm, window, cx);
            assert!(d.customizing);
            assert!(d.rows_now(cx).contains(&QuickRow::AmbientScope));
            d.handle_input(0, GamepadInput::Back, window, cx);
            assert!(!d.customizing);
            assert_eq!(d.focus_anchor, Some((QuickTab::Menu, customize, QuickRow::Customize)));
            d.handle_input(customize, GamepadInput::NextPage, window, cx);
            let audio = d.rows_now(cx);
            assert!(audio.starts_with(&[QuickRow::AudioOutput, QuickRow::SystemVolume]));
            assert!(!audio.contains(&QuickRow::AmbientScope));
            assert!(d.volume.value.is_none());
            d.handle_input(1, GamepadInput::Confirm, window, cx);
            assert!(d.volume.value.is_none());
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

#[test]
fn menu_focus_follows_game_or_download_changes_without_selecting_a_neighbour() {
    let a = GameId::new(Runner::Steam, "1");
    let b = GameId::new(Runner::Gog, "2");
    let menu =
        |running: &[GameId], dl| build_menu_rows(running, &[], &HashSet::new(), &[], dl, false);
    let rows = menu(&[a.clone(), b.clone()], true);
    assert!(rows.starts_with(&[
        QuickRow::ResumeGame(a.clone()),
        QuickRow::ResumeGame(b.clone()),
        QuickRow::ConfigureGame(a.clone()),
        QuickRow::ConfigureGame(b.clone())
    ]));
    assert!(rows.ends_with(&[
        QuickRow::StopGame(a.clone()),
        QuickRow::StopGame(b.clone()),
        QuickRow::OpenPower
    ]));
    let mut drawer = QuickAccessDrawer::new(irori_ui_bigpicture::hooks::BpHost::noop());
    let raw = rows
        .iter()
        .position(|row| *row == QuickRow::NavMediaActivity)
        .unwrap();
    drawer.focus_anchor = Some((QuickTab::Menu, raw, QuickRow::NavMediaActivity));
    let changed = menu(std::slice::from_ref(&a), false);
    assert_eq!(
        drawer
            .resolve_focus(raw, &changed)
            .and_then(|i| changed.get(i)),
        Some(&QuickRow::NavMediaActivity)
    );
    drawer.focus_anchor = Some((QuickTab::Menu, 1, QuickRow::ResumeGame(b)));
    assert!(drawer.resolve_focus(1, &changed).is_none());
}

#[test]
fn menu_navigation_and_appearance_are_separate() {
    let mut rows = build_menu_rows(&[], &[], &HashSet::new(), &[], false, false);
    assert_eq!(
        rows,
        vec![
            QuickRow::NavHome,
            QuickRow::NavLibrary,
            QuickRow::NavMods,
            QuickRow::NavMediaActivity,
            QuickRow::Customize,
            QuickRow::OpenPower
        ]
    );
    rows.insert(0, QuickRow::ToggleDownloads);
    assert_eq!(
        rows,
        build_menu_rows(&[], &[], &HashSet::new(), &[], true, false)
    );
    assert!(QuickRow::MediaPlayPause.has_value());
    assert!(QuickRow::AmbientPreviewVolume.has_value());
    assert!(QuickRow::AmbientMusicVolume.has_value());
    assert!(QuickRow::BackgroundFps.has_value());
    assert!(!QuickRow::BackgroundMute.has_value());
    assert!(!QuickRow::AudioOutput.has_value());
}
