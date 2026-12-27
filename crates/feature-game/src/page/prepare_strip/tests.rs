use irori_core::{ExtraInfo, GameInfo, InstallPlatform, Requirement, Runner};

use super::{can_install_in_windows_bottle, needs_mac_steam_bottle_cta};

fn steam_game() -> GameInfo {
    GameInfo {
        runner: Some(Runner::Steam),
        app_name: "1245620".into(),
        title: "ELDEN RING".into(),
        platforms: vec![InstallPlatform::Mac],
        ..Default::default()
    }
}

#[test]
fn shows_cta_only_for_windows_only_steam_games_on_macos_without_bottle() {
    let game = steam_game();
    let win_only = ExtraInfo {
        supported_platforms: vec![InstallPlatform::Windows],
        ..Default::default()
    };
    let mac_and_win = ExtraInfo {
        supported_platforms: vec![InstallPlatform::Windows, InstallPlatform::Mac],
        ..Default::default()
    };

    assert!(needs_mac_steam_bottle_cta(
        true,
        &game,
        Some(&win_only),
        false
    ));
    assert!(!needs_mac_steam_bottle_cta(
        false,
        &game,
        Some(&win_only),
        false
    ));
    assert!(!needs_mac_steam_bottle_cta(
        true,
        &game,
        Some(&win_only),
        true
    ));
    assert!(!needs_mac_steam_bottle_cta(
        true,
        &game,
        Some(&mac_and_win),
        false
    ));

    // Falls back to store requirements when supported_platforms is absent.
    let req_win_only = ExtraInfo {
        requirements: vec![Requirement {
            title: "Windows".into(),
            minimum: "Windows 10".into(),
            recommended: String::new(),
        }],
        ..Default::default()
    };
    assert!(needs_mac_steam_bottle_cta(
        true,
        &game,
        Some(&req_win_only),
        false
    ));

    // Non-Steam games never show the Steam bottle CTA.
    let gog = GameInfo {
        runner: Some(Runner::Gog),
        ..game
    };
    assert!(!needs_mac_steam_bottle_cta(
        true,
        &gog,
        Some(&win_only),
        false
    ));
}

#[test]
fn offers_secondary_bottle_install_only_for_dual_platform_uninstalled_steam_on_macos() {
    let game = steam_game();
    let mac_and_win = ExtraInfo {
        supported_platforms: vec![InstallPlatform::Windows, InstallPlatform::Mac],
        ..Default::default()
    };
    let mac_only = ExtraInfo {
        supported_platforms: vec![InstallPlatform::Mac],
        ..Default::default()
    };
    let win_only = ExtraInfo {
        supported_platforms: vec![InstallPlatform::Windows],
        ..Default::default()
    };
    let empty_extra = ExtraInfo::default();

    // Dual-platform Steam game on macOS with active bottle -> offered.
    assert!(can_install_in_windows_bottle(
        true,
        &game,
        Some(&mac_and_win),
        true
    ));

    // Requirements fallback when supported_platforms is absent.
    let req_mac_and_win = ExtraInfo {
        requirements: vec![
            Requirement {
                title: "Windows".into(),
                minimum: "Windows 10".into(),
                recommended: String::new(),
            },
            Requirement {
                title: "macOS".into(),
                minimum: "macOS 13".into(),
                recommended: String::new(),
            },
        ],
        ..Default::default()
    };
    assert!(can_install_in_windows_bottle(
        true,
        &game,
        Some(&req_mac_and_win),
        true
    ));

    // Mac-only, Windows-only, and unknown platform are excluded.
    assert!(!can_install_in_windows_bottle(
        true,
        &game,
        Some(&mac_only),
        true
    ));
    assert!(!can_install_in_windows_bottle(
        true,
        &game,
        Some(&win_only),
        true
    ));
    assert!(!can_install_in_windows_bottle(true, &game, None, true));
    assert!(!can_install_in_windows_bottle(
        true,
        &game,
        Some(&empty_extra),
        true
    ));
    let unknown_game = GameInfo {
        platforms: Vec::new(),
        ..game.clone()
    };
    assert!(!can_install_in_windows_bottle(
        true,
        &unknown_game,
        None,
        true
    ));

    // Non-macOS, bottle inactive, already installed, and non-Steam are excluded.
    assert!(!can_install_in_windows_bottle(
        false,
        &game,
        Some(&mac_and_win),
        true
    ));
    assert!(!can_install_in_windows_bottle(
        true,
        &game,
        Some(&mac_and_win),
        false
    ));
    let installed = GameInfo {
        is_installed: true,
        ..game.clone()
    };
    assert!(!can_install_in_windows_bottle(
        true,
        &installed,
        Some(&mac_and_win),
        true
    ));
    let gog = GameInfo {
        runner: Some(Runner::Gog),
        ..game
    };
    assert!(!can_install_in_windows_bottle(
        true,
        &gog,
        Some(&mac_and_win),
        true
    ));

    // Empty ExtraInfo falls back to game.platforms; Mac-only ExtraInfo overrides dual game.platforms.
    let dual_game = GameInfo {
        platforms: vec![InstallPlatform::Windows, InstallPlatform::Mac],
        ..steam_game()
    };
    assert!(can_install_in_windows_bottle(
        true,
        &dual_game,
        Some(&empty_extra),
        true
    ));
    assert!(!can_install_in_windows_bottle(
        true,
        &dual_game,
        Some(&mac_only),
        true
    ));
}
