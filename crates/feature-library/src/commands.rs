//! The game commands the library offers and the policy deciding which apply
//! to a game in its current state. Tiles, list rows, the "…" menu, the context
//! menu and keyboard shortcuts all read this one policy, so they cannot
//! disagree about what a game can do.

use gpui_kit::assets::IconName;
use irori_core::StatusKind;
use irori_ui::i18n::t;

/// A command on one game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameCommand {
    Play,
    Stop,
    /// Bring the running game's window to the front.
    BackToGame,
    /// Open the install sheet (owned by the game feature).
    Install,
    Update,
    RemoveFromQueue,
    OpenPage,
    Settings,
    Logs,
    ToggleFavourite,
    ToggleHidden,
    ToggleCategory(String),
    NewCategory,
    Edit,
    EditPlaytime,
    DownloadMetadata,
    RemoveFromRecent,
    AddShortcut,
    RemoveShortcut,
    /// Add a Steam shortcut, installed or not (Steam starts Irori, which
    /// offers to install a game that isn't installed yet).
    AddToSteam,
    /// Remove Irori's Steam shortcut of the game (other programs' stay).
    RemoveFromSteam,
    OpenFolder,
    Verify,
    /// Open the uninstall confirmation (owned by the game feature).
    Uninstall,
    /// Choose where an added game's program went (owned by the game
    /// feature).
    Locate,
    /// Turn a ROM library entry into an added PC game, keeping what the
    /// user keeps about it.
    PlayAsPcGame,
    /// Trigger an on-demand RomM library sync.
    SyncRomm,
    /// Remove a RomM entry from the library (`delete_files: false` -> excluded
    /// from future RomM syncs without deleting local or server files).
    RemoveFromLibrary,
}

/// Facts about a game that decide which commands apply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameState {
    pub installed: bool,
    pub installable: bool,
    pub sideload: bool,
    pub recomp: bool,
    /// A web app: no settings, logs or files.
    pub browser: bool,
    /// Another launcher installs and runs it: Play, page, library and folder
    /// commands only (plus settings, verify and uninstall when [`Self::client`]
    /// is set).
    pub external: bool,
    /// That launcher's client takes install, verify and uninstall requests
    /// (Steam) and has Irori game settings (Steam Play, launch options,
    /// backups and art).
    pub client: bool,
    pub status: Option<StatusKind>,
    pub has_update: bool,
    pub favourite: bool,
    pub hidden: bool,
    pub has_install_path: bool,
    /// The game is listed in "Continue playing".
    pub in_recent: bool,
    /// A launch request from this view is in flight.
    pub launching: bool,
    /// Whether a desktop or app-menu shortcut exists; `None` while unknown.
    pub shortcut: Option<bool>,
    /// Installed, but its files were not found.
    pub unavailable: bool,
    /// An entry of the ROM library.
    pub rom: bool,
    /// A RomM-backed ROM entry (`Runner::Emulation` + `romm:` prefix).
    pub romm: bool,
    /// Whether RomM is enabled and connected.
    pub romm_configured: bool,
    /// Viewer mode is active: launch, install, update, verify, uninstall, and
    /// shortcut commands are hidden.
    pub viewer_mode: bool,
}

impl GameState {
    pub fn is_playing(&self) -> bool {
        self.status == Some(StatusKind::Playing)
    }

    pub fn is_queued(&self) -> bool {
        self.status == Some(StatusKind::Queued)
    }

    /// An operation (install, update, launch, verify…) other than playing or
    /// waiting in the queue is running.
    pub fn is_busy(&self) -> bool {
        self.launching
            || self.status.is_some_and(|s| {
                s.is_busy() && !matches!(s, StatusKind::Playing | StatusKind::Queued)
            })
    }
}

/// The one-click action of a tile, if any. Busy games show their status
/// instead of an action.
pub fn primary(state: &GameState) -> Option<GameCommand> {
    if state.is_playing() {
        return Some(GameCommand::Stop);
    }
    if state.viewer_mode || state.is_busy() || state.is_queued() {
        return None;
    }
    if state.installed {
        Some(GameCommand::Play)
    } else if state.sideload && !state.browser {
        Some(GameCommand::Locate)
    } else if state.installable && !state.sideload {
        Some(GameCommand::Install)
    } else {
        None
    }
}

/// Every command for a game, grouped for menus (groups are separated). The
/// categories submenu is rendered after [`GameCommand::NewCategory`]'s group
/// by the menu builder.
pub fn menu(state: &GameState) -> Vec<Vec<GameCommand>> {
    use GameCommand::*;
    let busy = state.is_busy();
    let playing = state.is_playing();
    let mut main = Vec::new();
    if let Some(p) = primary(state) {
        main.push(p);
    }
    if playing {
        main.push(BackToGame);
    }
    if !state.viewer_mode
        && state.installed
        && state.has_update
        && !busy
        && !state.is_queued()
        && !state.sideload
    {
        main.push(Update);
    }
    if state.is_queued() {
        main.push(RemoveFromQueue);
    }
    let managed = !state.external || state.client;
    main.push(OpenPage);
    if state.installed && !state.browser {
        if managed {
            main.push(Settings);
        }
        if !state.external {
            main.push(Logs);
        }
    }
    if !state.viewer_mode && state.romm && state.romm_configured {
        main.push(SyncRomm);
    }

    let mut library = vec![ToggleFavourite, ToggleHidden, Edit, EditPlaytime];
    if !state.viewer_mode {
        library.push(DownloadMetadata);
    }
    if !state.viewer_mode && state.rom && !busy && !playing {
        library.push(PlayAsPcGame);
    }
    if state.in_recent {
        library.push(RemoveFromRecent);
    }

    let mut files = Vec::new();
    if !state.viewer_mode && state.installed {
        match state.shortcut {
            Some(true) => files.push(RemoveShortcut),
            Some(false) => files.push(AddShortcut),
            None => files.extend([AddShortcut, RemoveShortcut]),
        }
    }
    if !state.viewer_mode
        && !state.browser
        && !state.external
        && (state.installed || state.installable)
    {
        files.extend([AddToSteam, RemoveFromSteam]);
    }
    if state.installed && state.has_install_path && !state.browser {
        files.push(OpenFolder);
    }
    if !state.viewer_mode && state.installed && !state.sideload && managed && !busy && !playing {
        files.push(Verify);
    }

    let mut danger = Vec::new();
    // An added or kept Recomp game whose files are gone can still be removed.
    let removable = state.installed || state.sideload || state.recomp;
    if !state.viewer_mode && removable && managed && !busy && !playing {
        danger.push(Uninstall);
    }
    // A store game leaves the library only while it is not installed.
    let store_game = !state.sideload && !state.rom && !state.recomp;
    if !state.viewer_mode && (state.romm || store_game && !state.installed) && !busy && !playing {
        danger.push(RemoveFromLibrary);
    }

    [main, library, files, danger]
        .into_iter()
        .filter(|g| !g.is_empty())
        .collect()
}

impl GameCommand {
    /// Menu and button label. Labels of commands that open another surface
    /// for more input end with an ellipsis.
    pub fn label(&self, state: &GameState) -> String {
        use GameCommand::*;
        let key = match self {
            ToggleCategory(name) => return name.clone(),
            Play => "library.command.play",
            Stop => "library.command.stop",
            BackToGame => "library.command.back_to_game",
            Install => "library.command.install",
            Update => "library.command.update",
            RemoveFromQueue => "library.command.remove_from_queue",
            OpenPage => "library.command.open_page",
            Settings => "library.command.settings",
            Logs => "library.command.logs",
            ToggleFavourite if state.favourite => "library.command.remove_favourite",
            ToggleFavourite => "library.command.add_favourite",
            ToggleHidden if state.hidden => "library.command.unhide",
            ToggleHidden => "library.command.hide",
            NewCategory => "library.command.new_category",
            Edit if state.sideload => "library.command.edit_app",
            Edit => "library.command.edit_details",
            EditPlaytime => "library.command.edit_playtime",
            DownloadMetadata => "library.command.download_metadata",
            RemoveFromRecent => "library.command.remove_from_recent",
            AddShortcut => "library.command.add_shortcut",
            RemoveShortcut => "library.command.remove_shortcut",
            AddToSteam => "library.command.add_to_steam",
            RemoveFromSteam => "library.command.remove_from_steam",
            OpenFolder => "library.command.open_folder",
            Verify => "library.command.verify",
            Uninstall if state.sideload || (state.recomp && !state.installed) => {
                "library.command.remove_app"
            }
            Uninstall => "library.command.uninstall",
            Locate => "library.command.locate_program",
            PlayAsPcGame => "library.command.play_as_pc_game",
            SyncRomm => "library.menu.sync_romm",
            RemoveFromLibrary => "library.command.remove_app",
        };
        t(key).to_string()
    }

    pub fn icon(&self, state: &GameState) -> IconName {
        use GameCommand::*;
        match self {
            Play => IconName::Play,
            Stop => IconName::CircleStop,
            BackToGame => IconName::AppWindow,
            Install => IconName::Download,
            Update => IconName::CircleArrowDown,
            RemoveFromQueue => IconName::X,
            OpenPage => IconName::Gamepad2,
            Settings => IconName::Settings,
            Logs => IconName::ScrollText,
            ToggleFavourite if state.favourite => IconName::StarOff,
            ToggleFavourite => IconName::Star,
            ToggleHidden if state.hidden => IconName::Eye,
            ToggleHidden => IconName::EyeOff,
            ToggleCategory(_) => IconName::Tag,
            NewCategory => IconName::Plus,
            Edit => IconName::Pencil,
            EditPlaytime => IconName::Timer,
            DownloadMetadata => IconName::Sparkles,
            RemoveFromRecent => IconName::Minus,
            AddShortcut => IconName::Link2,
            RemoveShortcut => IconName::Link2Off,
            AddToSteam => IconName::Gamepad2,
            RemoveFromSteam => IconName::CircleMinus,
            OpenFolder => IconName::FolderOpen,
            Verify => IconName::ShieldCheck,
            Uninstall => IconName::Trash,
            Locate => IconName::FolderSearch,
            PlayAsPcGame => IconName::Monitor,
            SyncRomm => IconName::RefreshCw,
            RemoveFromLibrary => IconName::ListX,
        }
    }
}

#[cfg(test)]
mod tests {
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
}
