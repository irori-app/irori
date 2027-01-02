use super::*;
use GameCommand::*;

#[test]
fn added_game_without_its_program_offers_locate_and_removal() {
    let gone = GameState {
        sideload: true,
        ..Default::default()
    };
    assert_eq!(primary(&gone), Some(Locate));
    let all = flat(&gone);
    assert!(all.contains(&Uninstall));
    assert!(!all.contains(&Settings) && !all.contains(&OpenFolder));
    let web = GameState {
        browser: true,
        ..gone
    };
    assert_eq!(primary(&web), None);
}

fn flat(state: &GameState) -> Vec<GameCommand> {
    menu(state).into_iter().flatten().collect()
}

#[test]
fn primary_follows_state() {
    let mut s = GameState {
        installable: true,
        ..Default::default()
    };
    assert_eq!(primary(&s), Some(Install));
    // An added game that isn't installed lost its program: Locate it.
    s.sideload = true;
    assert_eq!(primary(&s), Some(Locate));
    s.sideload = false;
    s.installed = true;
    assert_eq!(primary(&s), Some(Play));
    s.status = Some(StatusKind::Playing);
    assert_eq!(primary(&s), Some(Stop));
    s.status = Some(StatusKind::Updating);
    assert_eq!(primary(&s), None);
    s.status = Some(StatusKind::Queued);
    assert_eq!(primary(&s), None);
    s.status = None;
    s.launching = true;
    assert_eq!(primary(&s), None);
    s.launching = false;
    s.installable = false;
    s.installed = false;
    assert_eq!(primary(&s), None);
}

#[test]
fn menu_for_installed_game() {
    let s = GameState {
        installed: true,
        installable: true,
        has_update: true,
        has_install_path: true,
        ..Default::default()
    };
    let m = menu(&s);
    assert_eq!(m.len(), 4);
    assert_eq!(m[0], vec![Play, Update, OpenPage, Settings, Logs]);
    assert_eq!(m[3], vec![Uninstall]);
    assert!(flat(&s).contains(&Verify));
    assert!(flat(&s).contains(&OpenFolder));
    assert!(!flat(&s).contains(&RemoveFromRecent));
}

#[test]
fn busy_and_playing_games_cannot_be_uninstalled_or_verified() {
    let mut s = GameState {
        installed: true,
        status: Some(StatusKind::Playing),
        ..Default::default()
    };
    assert!(!flat(&s).contains(&Uninstall));
    assert!(!flat(&s).contains(&Verify));
    assert_eq!(flat(&s)[..2], [Stop, BackToGame]);
    s.status = None;
    s.external = true;
    s.has_install_path = true;
    let steam = flat(&s);
    assert_eq!(steam[0], Play);
    for gone in [
        Settings,
        Logs,
        AddToSteam,
        RemoveFromSteam,
        Verify,
        Uninstall,
    ] {
        assert!(!steam.contains(&gone), "{gone:?}");
    }
    assert!(steam.contains(&OpenFolder));
    // Steam itself verifies and removes its games, and Irori applies game
    // settings (Steam Play, launch options, save backups and art) to them.
    s.client = true;
    let steam = flat(&s);
    assert!(steam.contains(&Settings) && steam.contains(&Verify) && steam.contains(&Uninstall));
    assert!(!steam.contains(&Logs) && !steam.contains(&AddToSteam));
    s.client = false;
    s.status = Some(StatusKind::Playing);
    s.status = Some(StatusKind::Repairing);
    assert!(!flat(&s).contains(&Uninstall));
    s.status = Some(StatusKind::Queued);
    assert!(flat(&s).contains(&RemoveFromQueue));
    assert!(!flat(&s).contains(&Update));
}

#[test]
fn roms_can_be_played_as_pc_games() {
    crate::i18n::register();
    let mut s = GameState {
        installed: true,
        rom: true,
        ..Default::default()
    };
    assert!(flat(&s).contains(&PlayAsPcGame));
    assert_eq!(PlayAsPcGame.label(&s), "Play as a PC game…");
    s.status = Some(StatusKind::Playing);
    assert!(!flat(&s).contains(&PlayAsPcGame));
    let pc = GameState {
        installed: true,
        ..Default::default()
    };
    assert!(!flat(&pc).contains(&PlayAsPcGame));
}

#[test]
fn browser_and_sideload_apps() {
    crate::i18n::register();
    let s = GameState {
        installed: true,
        sideload: true,
        browser: true,
        has_update: true,
        in_recent: true,
        ..Default::default()
    };
    let all = flat(&s);
    assert!(!all.contains(&Settings));
    assert!(!all.contains(&Update));
    assert!(!all.contains(&Verify));
    assert!(!all.contains(&OpenFolder));
    assert!(all.contains(&RemoveFromRecent));
    assert_eq!(Uninstall.label(&s), "Remove from library…");
    assert_eq!(Edit.label(&s), "Edit app…");
}

#[test]
fn shortcut_items_follow_known_state() {
    let mut s = GameState {
        installed: true,
        ..Default::default()
    };
    let shortcut_items = |s: &GameState| -> Vec<GameCommand> {
        flat(s)
            .into_iter()
            .filter(|c| matches!(c, AddShortcut | RemoveShortcut))
            .collect()
    };
    assert_eq!(shortcut_items(&s), vec![AddShortcut, RemoveShortcut]);
    s.shortcut = Some(true);
    assert_eq!(shortcut_items(&s), vec![RemoveShortcut]);
    s.shortcut = Some(false);
    assert_eq!(shortcut_items(&s), vec![AddShortcut]);
    s.installed = false;
    assert!(shortcut_items(&s).is_empty());
}

#[test]
fn steam_shortcuts_need_no_install() {
    let mut s = GameState {
        installable: true,
        ..Default::default()
    };
    assert!(flat(&s).contains(&AddToSteam));
    assert!(flat(&s).contains(&RemoveFromSteam));
    s.installed = true;
    assert!(flat(&s).contains(&AddToSteam));
    assert!(flat(&s).contains(&RemoveFromSteam));
    s.browser = true;
    assert!(!flat(&s).contains(&AddToSteam));
    assert!(!flat(&s).contains(&RemoveFromSteam));
    let not_installable = GameState::default();
    assert!(!flat(&not_installable).contains(&AddToSteam));
}

#[test]
fn labels_reflect_toggles() {
    crate::i18n::register();
    let mut s = GameState::default();
    assert_eq!(ToggleFavourite.label(&s), "Add to Favorites");
    assert_eq!(ToggleHidden.label(&s), "Hide");
    s.favourite = true;
    s.hidden = true;
    assert_eq!(ToggleFavourite.label(&s), "Remove from Favorites");
    assert_eq!(ToggleHidden.label(&s), "Unhide");
    assert_eq!(Install.label(&s), "Install");
}

#[test]
fn viewer_mode_hides_launch_install_update_verify_uninstall_and_shortcuts() {
    let installed = GameState {
        installed: true,
        installable: true,
        has_update: true,
        has_install_path: true,
        rom: true,
        viewer_mode: true,
        ..Default::default()
    };
    assert_eq!(primary(&installed), None);
    let cmds = flat(&installed);
    for hidden in [
        Play,
        Install,
        Locate,
        Update,
        Verify,
        Uninstall,
        AddShortcut,
        RemoveShortcut,
        AddToSteam,
        RemoveFromSteam,
        PlayAsPcGame,
    ] {
        assert!(!cmds.contains(&hidden), "{hidden:?} should be hidden");
    }
    for kept in [
        OpenPage,
        Settings,
        Logs,
        ToggleFavourite,
        ToggleHidden,
        Edit,
        EditPlaytime,
        OpenFolder,
    ] {
        assert!(cmds.contains(&kept), "{kept:?} should stay available");
    }

    let uninstalled = GameState {
        installable: true,
        viewer_mode: true,
        ..Default::default()
    };
    assert_eq!(primary(&uninstalled), None);
    assert!(!flat(&uninstalled).contains(&Install));

    let sideload_missing = GameState {
        sideload: true,
        viewer_mode: true,
        ..Default::default()
    };
    assert_eq!(primary(&sideload_missing), None);
    assert!(!flat(&sideload_missing).contains(&Uninstall));

    let playing = GameState {
        installed: true,
        status: Some(StatusKind::Playing),
        viewer_mode: true,
        ..Default::default()
    };
    assert_eq!(primary(&playing), Some(Stop));
}

#[test]
fn romm_card_menu_offers_sync_when_configured_and_remove_from_library() {
    crate::i18n::register();
    let configured = GameState {
        installable: true,
        rom: true,
        romm: true,
        romm_configured: true,
        ..Default::default()
    };
    let cmds = flat(&configured);
    assert!(cmds.contains(&SyncRomm));
    assert!(cmds.contains(&RemoveFromLibrary));
    assert_eq!(SyncRomm.label(&configured), "Sync RomM");
    assert_eq!(RemoveFromLibrary.label(&configured), "Remove from library…");

    let unconfigured = GameState {
        romm_configured: false,
        ..configured.clone()
    };
    assert!(!flat(&unconfigured).contains(&SyncRomm));
    assert!(flat(&unconfigured).contains(&RemoveFromLibrary));

    let viewer = GameState {
        viewer_mode: true,
        ..configured.clone()
    };
    assert!(!flat(&viewer).contains(&SyncRomm));
    assert!(!flat(&viewer).contains(&RemoveFromLibrary));

    let local_rom = GameState {
        installed: true,
        rom: true,
        romm: false,
        romm_configured: true,
        ..Default::default()
    };
    assert!(!flat(&local_rom).contains(&SyncRomm));
    assert!(!flat(&local_rom).contains(&RemoveFromLibrary));
}

#[test]
fn a_store_game_offers_remove_from_library_only_while_not_installed() {
    crate::i18n::register();
    let owned = GameState {
        installable: true,
        ..Default::default()
    };
    assert!(flat(&owned).contains(&RemoveFromLibrary));

    let installed = GameState {
        installed: true,
        ..owned.clone()
    };
    assert!(!flat(&installed).contains(&RemoveFromLibrary));

    let viewer = GameState {
        viewer_mode: true,
        ..owned.clone()
    };
    assert!(!flat(&viewer).contains(&RemoveFromLibrary));

    // Added games are removed from their own menu entry.
    let added = GameState {
        sideload: true,
        ..owned
    };
    assert!(!flat(&added).contains(&RemoveFromLibrary));
}

#[test]
fn a_pc_game_from_romm_installs_and_leaves_like_a_store_game() {
    let listed = GameState {
        sideload: true,
        installable: true,
        romm: true,
        romm_configured: true,
        ..Default::default()
    };
    assert_eq!(primary(&listed), Some(Install));
    let all = flat(&listed);
    assert!(all.contains(&SyncRomm) && all.contains(&RemoveFromLibrary));
    assert!(!all.contains(&Locate) && !all.contains(&Uninstall));

    let installed = GameState {
        installed: true,
        ..listed
    };
    assert_eq!(primary(&installed), Some(Play));
    let all = flat(&installed);
    assert!(all.contains(&Uninstall) && !all.contains(&RemoveFromLibrary));
}
