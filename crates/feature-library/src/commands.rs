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
    fn meta(&self, state: &GameState) -> (Option<&'static str>, IconName) {
        use GameCommand::*;
        use IconName as I;
        match self {
            ToggleCategory(_) => (None, I::Tag),
            Play => (Some("library.command.play"), I::Play),
            Stop => (Some("library.command.stop"), I::CircleStop),
            BackToGame => (Some("library.command.back_to_game"), I::AppWindow),
            Install => (Some("library.command.install"), I::Download),
            Update => (Some("library.command.update"), I::CircleArrowDown),
            RemoveFromQueue => (Some("library.command.remove_from_queue"), I::X),
            OpenPage => (Some("library.command.open_page"), I::Gamepad2),
            Settings => (Some("library.command.settings"), I::Settings),
            Logs => (Some("library.command.logs"), I::ScrollText),
            ToggleFavourite if state.favourite => {
                (Some("library.command.remove_favourite"), I::StarOff)
            }
            ToggleFavourite => (Some("library.command.add_favourite"), I::Star),
            ToggleHidden if state.hidden => (Some("library.command.unhide"), I::Eye),
            ToggleHidden => (Some("library.command.hide"), I::EyeOff),
            NewCategory => (Some("library.command.new_category"), I::Plus),
            Edit if state.sideload => (Some("library.command.edit_app"), I::Pencil),
            Edit => (Some("library.command.edit_details"), I::Pencil),
            EditPlaytime => (Some("library.command.edit_playtime"), I::Timer),
            DownloadMetadata => (Some("library.command.download_metadata"), I::Sparkles),
            RemoveFromRecent => (Some("library.command.remove_from_recent"), I::Minus),
            AddShortcut => (Some("library.command.add_shortcut"), I::Link2),
            RemoveShortcut => (Some("library.command.remove_shortcut"), I::Link2Off),
            AddToSteam => (Some("library.command.add_to_steam"), I::Gamepad2),
            RemoveFromSteam => (Some("library.command.remove_from_steam"), I::CircleMinus),
            OpenFolder => (Some("library.command.open_folder"), I::FolderOpen),
            Verify => (Some("library.command.verify"), I::ShieldCheck),
            Uninstall if state.sideload || (state.recomp && !state.installed) => {
                (Some("library.command.remove_app"), I::Trash)
            }
            Uninstall => (Some("library.command.uninstall"), I::Trash),
            Locate => (Some("library.command.locate_program"), I::FolderSearch),
            PlayAsPcGame => (Some("library.command.play_as_pc_game"), I::Monitor),
            SyncRomm => (Some("library.menu.sync_romm"), I::RefreshCw),
            RemoveFromLibrary => (Some("library.command.remove_app"), I::ListX),
        }
    }

    /// Menu and button label. Labels of commands that open another surface
    /// for more input end with an ellipsis.
    pub fn label(&self, state: &GameState) -> String {
        match self {
            GameCommand::ToggleCategory(name) => name.clone(),
            _ => t(self.meta(state).0.unwrap_or_default()).to_string(),
        }
    }

    pub fn icon(&self, state: &GameState) -> IconName {
        self.meta(state).1
    }
}

#[cfg(test)]
mod tests;
