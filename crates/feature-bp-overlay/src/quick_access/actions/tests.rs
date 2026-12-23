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
        ]
    );
    assert_eq!(
        build_system_rows(false, false, false),
        vec![
            QuickRow::OpenWifi,
            QuickRow::OpenBluetooth,
            QuickRow::OpenDisplay,
            QuickRow::OfflineMode,
        ]
    );
    assert_eq!(
        build_system_rows(true, true, true),
        vec![QuickRow::UnlockKeyring, QuickRow::OfflineMode]
    );
    assert_eq!(
        build_system_rows(false, true, true),
        vec![QuickRow::OfflineMode]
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
