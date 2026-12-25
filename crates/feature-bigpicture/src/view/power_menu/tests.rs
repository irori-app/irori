use irori_services::PowerAction;

use super::*;

#[test]
fn power_menu_orders_system_actions_then_irori_then_cancel() {
    let items = build_power_menu_items(&[
        PowerAction::Restart,
        PowerAction::PowerOff,
        PowerAction::Sleep,
    ]);
    assert_eq!(
        items,
        vec![
            PowerMenuItem::System(PowerAction::Sleep),
            PowerMenuItem::System(PowerAction::PowerOff),
            PowerMenuItem::System(PowerAction::Restart),
            PowerMenuItem::MinimizeIrori,
            PowerMenuItem::ExitBigPicture,
            PowerMenuItem::QuitIrori,
            PowerMenuItem::Cancel,
        ]
    );
}

#[test]
fn power_menu_still_offers_app_actions_and_cancel_without_os_power() {
    let items = build_power_menu_items(&[]);
    assert_eq!(
        items,
        vec![
            PowerMenuItem::MinimizeIrori,
            PowerMenuItem::ExitBigPicture,
            PowerMenuItem::QuitIrori,
            PowerMenuItem::Cancel,
        ]
    );
}

#[test]
fn power_menu_2d_navigation_switches_columns_and_reaches_cancel() {
    let items = build_power_menu_items(&[
        PowerAction::Sleep,
        PowerAction::PowerOff,
        PowerAction::Restart,
        PowerAction::LogOut,
    ]);
    // Sleep (0) -> Down -> PowerOff (1) -> Right -> ExitBigPicture (5)
    assert_eq!(step_power_focus(&items, 0, GamepadInput::Down), 1);
    assert_eq!(step_power_focus(&items, 1, GamepadInput::Right), 5);
    // ExitBigPicture (5) -> Left -> PowerOff (1)
    assert_eq!(step_power_focus(&items, 5, GamepadInput::Left), 1);
    // Bottom of either column steps Down to Cancel (7), Up returns to System bottom (3).
    assert_eq!(step_power_focus(&items, 3, GamepadInput::Down), 7);
    assert_eq!(step_power_focus(&items, 6, GamepadInput::Down), 7);
    assert_eq!(step_power_focus(&items, 7, GamepadInput::Up), 3);
}

#[test]
fn standalone_power_menu_hides_minimize_and_quit_when_log_out_available() {
    let items = build_power_menu_items_in(
        &[
            PowerAction::Sleep,
            PowerAction::PowerOff,
            PowerAction::Restart,
            PowerAction::LogOut,
        ],
        true,
        false,
    );
    assert!(!items.contains(&PowerMenuItem::MinimizeIrori));
    assert!(!items.contains(&PowerMenuItem::QuitIrori));
    assert!(items.contains(&PowerMenuItem::System(PowerAction::LogOut)));
    assert!(items.contains(&PowerMenuItem::ExitBigPicture));
    assert!(items.contains(&PowerMenuItem::Cancel));
}

#[test]
fn steam_game_mode_power_menu_hides_system_column_and_minimize() {
    let items = build_power_menu_items_in(
        &[
            PowerAction::Sleep,
            PowerAction::PowerOff,
            PowerAction::Restart,
            PowerAction::LogOut,
        ],
        false,
        true,
    );
    assert_eq!(
        items,
        vec![
            PowerMenuItem::ExitBigPicture,
            PowerMenuItem::QuitIrori,
            PowerMenuItem::Cancel,
        ]
    );
}
