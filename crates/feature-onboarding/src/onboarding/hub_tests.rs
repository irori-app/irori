use super::*;

#[test]
fn steps_tick_from_the_library_and_settings() {
    let mut app = AppSettings::default();
    // A new Irori with an empty library.
    assert_eq!(progress(false, &app, HubState::default()), (0, 3));
    assert_eq!(progress(true, &app, HubState::default()), (1, 3));

    app.ui.density = irori_settings_schema::settings::Density::Compact;
    assert!(look_changed(&app.ui));
    assert_eq!(progress(true, &app, HubState::default()), (2, 3));

    app.exit_to_tray = true;
    assert!(play_switched(&app));
    assert_eq!(progress(true, &app, HubState::default()), (3, 3));
}

#[test]
fn saying_the_defaults_suit_counts_too() {
    let app = AppSettings::default();
    assert!(!look_changed(&app.ui));
    assert!(!play_switched(&app));
    let said = HubState {
        games: false,
        look: true,
        play: true,
        dismissed: false,
    };
    assert_eq!(progress(false, &app, said), (2, 3));
    assert_eq!(
        progress(
            false,
            &app,
            HubState {
                games: true,
                ..Default::default()
            }
        ),
        (1, 3)
    );
    let text = serde_json::to_string(&said).unwrap();
    assert_eq!(serde_json::from_str::<HubState>(&text).unwrap(), said);
    assert_eq!(
        serde_json::from_str::<HubState>("{}").unwrap(),
        HubState::default()
    );
}

#[test]
fn sidebar_shortcut_hides_when_unloaded_dismissed_or_complete() {
    let app = AppSettings::default();
    assert!(!sidebar_shortcut_visible(
        false,
        false,
        &app,
        HubState::default()
    ));
    assert!(sidebar_shortcut_visible(
        true,
        false,
        &app,
        HubState::default()
    ));
    assert!(!sidebar_shortcut_visible(
        true,
        false,
        &app,
        HubState {
            dismissed: true,
            ..Default::default()
        }
    ));
    assert!(!sidebar_shortcut_visible(
        true,
        true,
        &app,
        HubState {
            games: false,
            look: true,
            play: true,
            dismissed: false,
        }
    ));
}

#[test]
fn max_steps_height_grows_as_interface_size_shrinks() {
    use gpui_kit::px;

    let visible_h = px(1034.);
    let margin = px(16.);
    let h_100 = max_steps_height(visible_h, margin, px(18.));
    let h_88 = max_steps_height(visible_h, margin, px(15.75));
    let h_75 = max_steps_height(visible_h, margin, px(13.5));

    assert!(
        h_88 > h_100 && h_75 > h_88,
        "smaller interface size must grant more vertical space: 100%={h_100:?}, 88%={h_88:?}, 75%={h_75:?}"
    );

    let tiny = max_steps_height(px(300.), margin, px(18.));
    assert_eq!(tiny, px(180.));
}
