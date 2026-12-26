use super::*;

#[test]
fn steam_style_menu_layout_keeps_top_level_concise_and_preserves_every_command() {
    let uninstalled = GameState {
        installable: true,
        ..Default::default()
    };
    let layout = layout_commands(&uninstalled);
    assert_eq!(
        layout.primary,
        vec![GameCommand::Install, GameCommand::OpenPage]
    );
    assert_eq!(layout.favourite, Some(GameCommand::ToggleFavourite));
    assert_eq!(
        layout.manage_edit,
        vec![
            GameCommand::ToggleHidden,
            GameCommand::Edit,
            GameCommand::EditPlaytime,
            GameCommand::DownloadMetadata,
        ]
    );
    assert_eq!(
        layout.manage_shortcuts,
        vec![GameCommand::AddToSteam, GameCommand::RemoveFromSteam]
    );
    assert!(layout.manage_files.is_empty());
    // A store game that is not installed can go on the removed list.
    assert_eq!(layout.danger, vec![GameCommand::RemoveFromLibrary]);

    let installed = GameState {
        installed: true,
        has_install_path: true,
        ..Default::default()
    };
    let layout = layout_commands(&installed);
    assert_eq!(
        layout.primary,
        vec![
            GameCommand::Play,
            GameCommand::OpenPage,
            GameCommand::Settings,
        ]
    );
    assert_eq!(
        layout.manage_files,
        vec![
            GameCommand::Logs,
            GameCommand::OpenFolder,
            GameCommand::Verify,
        ]
    );
    assert_eq!(layout.danger, vec![GameCommand::Uninstall]);

    let romm = GameState {
        installable: true,
        rom: true,
        romm: true,
        romm_configured: true,
        ..Default::default()
    };
    let layout = layout_commands(&romm);
    assert!(layout.primary.contains(&GameCommand::SyncRomm));
    assert_eq!(layout.danger, vec![GameCommand::RemoveFromLibrary]);
}

#[test]
fn prepare_prefix_menu_item_is_hidden_on_windows_and_non_wine_builds() {
    use irori_core::{HostPlatform, InstallPlatform, InstalledInfo, Runner};

    let installed_state = GameState {
        installed: true,
        ..Default::default()
    };
    let make_game = |runner: Runner, platform: Option<InstallPlatform>| GameInfo {
        runner: Some(runner),
        app_name: "demo".into(),
        title: "Demo".into(),
        is_installed: true,
        install: platform.map(|p| InstalledInfo {
            platform: p,
            ..Default::default()
        }),
        ..Default::default()
    };

    // Windows hosts never have Wine prefixes, even for sideloaded or store Windows games.
    for runner in [
        Runner::Sideload,
        Runner::Gog,
        Runner::Legendary,
        Runner::Nile,
        Runner::Itch,
        Runner::GameJolt,
        Runner::Zoom,
        Runner::Recomp,
    ] {
        for platform in [Some(InstallPlatform::Windows), None] {
            let game = make_game(runner.clone(), platform);
            assert!(
                !super::super::menu_header::can_prepare_prefix_on(
                    &game,
                    &installed_state,
                    HostPlatform::Windows,
                ),
                "Windows host must not show prefix prep for {runner:?} ({platform:?})"
            );
            assert!(
                super::super::menu_header::can_prepare_prefix_on(
                    &game,
                    &installed_state,
                    HostPlatform::Linux,
                ),
                "Linux host should show prefix prep for Windows build of {runner:?} ({platform:?})"
            );
            assert!(
                super::super::menu_header::can_prepare_prefix_on(
                    &game,
                    &installed_state,
                    HostPlatform::Mac,
                ),
                "macOS host should show prefix prep for Windows build of {runner:?} ({platform:?})"
            );
        }
    }

    // Native Linux/macOS builds, emulated/external games, browser apps, and viewer/busy states.
    assert!(!super::super::menu_header::can_prepare_prefix_on(
        &make_game(Runner::Gog, Some(InstallPlatform::Linux)),
        &installed_state,
        HostPlatform::Linux,
    ));
    assert!(!super::super::menu_header::can_prepare_prefix_on(
        &make_game(Runner::Gog, Some(InstallPlatform::Mac)),
        &installed_state,
        HostPlatform::Mac,
    ));
    assert!(!super::super::menu_header::can_prepare_prefix_on(
        &make_game(Runner::Emulation, Some(InstallPlatform::Windows)),
        &installed_state,
        HostPlatform::Linux,
    ));
    assert!(!super::super::menu_header::can_prepare_prefix_on(
        &make_game(Runner::Steam, Some(InstallPlatform::Windows)),
        &installed_state,
        HostPlatform::Linux,
    ));
    assert!(!super::super::menu_header::can_prepare_prefix_on(
        &make_game(Runner::Sideload, Some(InstallPlatform::Windows)),
        &GameState {
            installed: true,
            browser: true,
            ..Default::default()
        },
        HostPlatform::Linux,
    ));
    assert!(!super::super::menu_header::can_prepare_prefix_on(
        &make_game(Runner::Sideload, Some(InstallPlatform::Windows)),
        &GameState {
            installed: true,
            viewer_mode: true,
            ..Default::default()
        },
        HostPlatform::Linux,
    ));
}

#[test]
fn kept_uninstalled_recomp_offers_install_and_remove_from_library() {
    crate::i18n::register();
    let kept = GameState {
        installed: false,
        installable: true,
        recomp: true,
        ..Default::default()
    };
    assert_eq!(commands::primary(&kept), Some(GameCommand::Install));
    let layout = layout_commands(&kept);
    assert_eq!(layout.danger, vec![GameCommand::Uninstall]);
    assert_eq!(GameCommand::Uninstall.label(&kept), "Remove from library…");

    let installed = GameState {
        installed: true,
        ..kept
    };
    assert_eq!(GameCommand::Uninstall.label(&installed), "Uninstall…");
}
