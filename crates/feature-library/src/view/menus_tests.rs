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
            GameCommand::DownloadMetadata,
            GameCommand::Music,
        ]
    );
    assert_eq!(
        layout.manage_shortcuts,
        vec![GameCommand::AddToSteam, GameCommand::RemoveFromSteam]
    );
    assert!(layout.manage_files.is_empty());
    assert!(layout.danger.is_empty());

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
fn every_game_offers_its_music_under_manage() {
    for state in [
        GameState::default(),
        GameState {
            installed: true,
            has_install_path: true,
            ..Default::default()
        },
        GameState {
            external: true,
            ..Default::default()
        },
    ] {
        let layout = layout_commands(&state);
        assert!(
            layout.manage_edit.contains(&GameCommand::Music),
            "{state:?}"
        );
    }
}
