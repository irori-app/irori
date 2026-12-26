//! Offline tests for Big Screen third-party Epic launcher install gating.

use irori_core::{GameInfo, Runner};

use super::commands::unsupported_third_party_launcher;
use crate::model::{GameAction, GameState, cover_action, main_action};

fn epic_game(app_name: &str, third_party: Option<&str>, is_ea: bool, is_ubisoft: bool) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Legendary),
        app_name: app_name.into(),
        title: app_name.into(),
        installable: true,
        is_ea_managed: is_ea,
        is_ubisoft_managed: is_ubisoft,
        third_party_managed_app: third_party.map(str::to_string),
        ..Default::default()
    }
}

#[test]
fn big_screen_allows_ubisoft_and_ea_and_blocks_unsupported_third_party() {
    let ubisoft = epic_game("FarCry2", Some("Ubisoft Connect"), false, true);
    assert_eq!(unsupported_third_party_launcher(&ubisoft, None), None);
    assert_eq!(
        unsupported_third_party_launcher(&ubisoft, Some("Ubisoft Connect")),
        None
    );

    let ea = epic_game("StarWars", Some("EA app"), true, false);
    assert_eq!(unsupported_third_party_launcher(&ea, None), None);
    assert_eq!(unsupported_third_party_launcher(&ea, Some("EA app")), None);

    let native = epic_game("Sugar", None, false, false);
    assert_eq!(unsupported_third_party_launcher(&native, None), None);
    assert_eq!(
        unsupported_third_party_launcher(&native, Some("Rockstar Games Launcher")),
        Some("Rockstar Games Launcher")
    );

    let unsupported = epic_game("Rdr2", Some("Rockstar Games Launcher"), false, false);
    assert_eq!(
        unsupported_third_party_launcher(&unsupported, None),
        Some("Rockstar Games Launcher")
    );
    assert_eq!(
        unsupported_third_party_launcher(&unsupported, Some("Rockstar Games Launcher")),
        Some("Rockstar Games Launcher")
    );
}

#[test]
fn uninstalled_ubisoft_epic_game_offers_install_in_big_screen() {
    let state = GameState {
        installed: false,
        installable: true,
        ..Default::default()
    };
    assert_eq!(main_action(state), GameAction::Install);
    assert_eq!(cover_action(state), Some(GameAction::Install));

    let installed = GameState {
        installed: true,
        installable: true,
        ..Default::default()
    };
    assert_eq!(main_action(installed), GameAction::Play);
    assert_eq!(cover_action(installed), Some(GameAction::Play));
}
