//! Command palette (Ctrl+K): find any game (with its cover, and a preview of
//! the highlighted row beside the list), play installed games, go back to a
//! running one, cancel a launch being prepared, pick a random one, set the
//! play status of the game whose page is open, group the library by play
//! status, show only installed games or favourites, turn the library
//! header's quick controls on or off, show or save a library view, switch
//! its view (grid, list, Focus), back up, sync, save a clip while the replay
//! buffer records, and run window commands, all from the keyboard.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, ParentElement as _, SharedString, Styled as _, WeakEntity, Window,
};
use irori_core::settings::LibraryLayout;
use irori_core::{GameId, GameInfo, Runner};
use irori_library::{Grouping, HiddenMode, InstallFilter};
use irori_services::PlayStatus;
use irori_ui::Route;
use irori_ui::i18n::t;
use irori_ui::theme::SizeStep;

pub(crate) use execute::run_target;
pub(crate) use view::{Host, PaletteView};

use crate::strings::english;
use commands_rows::command_rows;
#[cfg(test)]
use commands_rows::steam_silent_launch_entry;

/// Bilingual keyword pair for a `shell.` translation key.
fn kw(key: &'static str) -> [SharedString; 2] {
    [t(key), english(key).into()]
}

/// The game whose page is open: the game, its play status and its own
/// actions with their place.
type OpenGame = (
    Arc<GameInfo>,
    Option<PlayStatus>,
    Vec<(usize, irori_core::UserAction)>,
);

/// What confirming a palette row does.
#[derive(Clone)]
pub(crate) enum PaletteTarget {
    Open(GameId),
    Play(GameId),
    /// Cancel the launch being prepared.
    CancelLaunch(GameId),
    /// Bring the running game's window to the front.
    BackToGame(GameId),
    /// Stop a running game.
    Stop(GameId),
    /// List a game's actions (the palette's second level).
    GameActions(GameId),
    /// Leave a game's actions for the palette's first level.
    Back,
    /// Show a game's page on its store's website.
    StorePage(Runner, String),
    /// Add a game to the favourites (`true`) or take it out.
    Favourite(GameId, bool),
    /// Hide a game (`true`) or show it again.
    Hide(GameId, bool),
    /// Open a game's install folder in the file manager.
    OpenFolder(GameId),
    /// Open the folder of a game's screenshots and clips.
    CapturesFolder(GameId),
    /// Open a game's settings page directly.
    OpenGameSettings(GameId),
    /// Open Settings directly to one editable field (section, sub-tab, and highlight).
    OpenSetting(&'static str),
    /// Show or hide the main sidebar (`Ctrl+B`).
    ToggleSidebar,
    /// Toggle window fullscreen (`F11`).
    ToggleFullscreen,
    /// Add a single game or web app manually.
    AddGame,
    /// Open the manual and smart categories manager.
    ManageCategories,
    /// Open the saved library views manager.
    ManageViews,
    Route(Route),
    Refresh,
    /// Choose which games to pick a random one from (a palette level).
    Random,
    /// Pick a random game from these games.
    RandomFrom(irori_library::RandomPool),
    SetUpEmulation,
    /// Add an emulator of the user's own.
    AddEmulator,
    /// Start an emulator without a game (its id and name).
    OpenEngine(String, SharedString),
    /// Start a third-party launcher.
    OpenLauncher(irori_launchers::LauncherKind),
    /// Add desktop and menu shortcuts that open a third-party launcher.
    LauncherShortcut(irori_launchers::LauncherKind),
    /// A set-up launcher's Wine build and variables.
    LauncherWine(irori_launchers::LauncherKind),
    /// Review added games that are probably one game twice.
    Duplicates,
    /// The Getting started checklist.
    GettingStarted,
    /// The guided tour of the main window.
    Tour,
    /// Save the categories of both kinds to a file.
    ExportCategories,
    /// Merge the categories of a file.
    ImportCategories,
    /// The usual ROM folders found on this computer, to add.
    FindRoms,
    /// The Steam friends window.
    SteamFriends,
    XboxOfflinePlay,
    XboxFriends,
    /// Work offline (`true`) or follow the connection again.
    WorkOffline(bool),
    /// Turn Viewer mode on (`true`) or off (`false`).
    ViewerMode(bool),
    /// Show a store's website in the store window.
    OpenStore(Runner),
    LutrisScript,
    /// Read the Steam library from the Steam client.
    SteamClientLibrary,
    /// Import favourites and manual collections from Steam's local data.
    ImportSteamCollections,
    /// Start Steam silently in the tray (`true`) or show its window (`false`)
    /// when launching Steam games.
    SteamSilentLaunch(bool),
    /// Download LaunchBox's game list for the ROM library's box art.
    LaunchBox,
    /// Set (or with `None` clear) a game's play status.
    PlayStatus(GameId, Option<PlayStatus>),
    /// Group the library by play status (`true`) or stop, and show it.
    GroupByStatus(bool),
    /// Show the library's games by install state, and show it.
    Install(InstallFilter),
    /// Show only favourites (`true`) or every game, and show the library.
    FavouritesOnly(bool),
    /// Show, hide or show only hidden games in the library.
    Hidden(HiddenMode),
    /// Lock hidden games behind their PIN again.
    LockHidden,
    /// Set, change or remove the hidden games' PIN.
    HiddenPin,
    /// Group the library by game mode (`true`) or stop, and show it.
    GroupByMode(bool),
    /// Group the library by genre (`true`) or stop, and show it.
    GroupByGenre(bool),
    /// Group the library by category (`true`) or stop, and show it.
    GroupByCategory(bool),
    /// Group the library by one of a game's facts (store, year…), or stop
    /// with `Grouping::None`, and show it.
    GroupBy(Grouping),
    /// Show the library's games in one category of either kind.
    Category(irori_services::CategoryRef),
    /// Make a smart category.
    NewSmartCategory,
    /// Show a saved library view.
    View(u64),
    /// Save the library's current criteria as a view.
    SaveView,
    /// Pick a folder and add the games in it.
    AddFolder,
    /// Rename, merge or remove genres and companies across the library.
    ManageFields,
    /// Show the library as a grid, a list or in Focus view, and show it.
    LibraryView(LibraryLayout),
    /// Open the library's live Look popover.
    LibraryLook,
    /// Sync a game's cloud saves now.
    SyncSaves(GameId),
    /// Play or pause the trailer on a game's page.
    Trailer(GameId),
    /// Remove the games picked in the library from it, after asking.
    RemovePicked,
    /// Read the picked games' details again.
    RefreshPicked,
    /// Edit the developer, publisher and genres of the picked games.
    EditPickedMetadata,
    /// Edit the developer, publisher and genres of one game.
    EditMetadata(GameId),
    /// Link the picked games to Steam by their titles.
    LinkPickedToSteam,
    /// Back up a game's saves with Ludusavi now.
    BackUpSaves(GameId),
    /// Show a game's Ludusavi backups.
    SaveBackups(GameId),
    /// Check why a game's last run failed.
    Troubleshoot(GameId),
    /// Show a game's ReShade and RenoDX (its settings' Tools section).
    GraphicsMods(GameId),
    /// Show a game's OptiScaler (its settings' Performance section).
    Optiscaler(GameId),
    /// Run one of the actions the user added to a game, by its place.
    UserAction(GameId, usize),
    /// Edit the actions of a game.
    EditActions(GameId),
    /// Link a game of another store to its Steam app.
    SteamLink(GameId),
    /// Edit a game's own links.
    GameLinks(GameId),
    /// Choose which rows the game page's Details show.
    DetailRows,
    /// Set a game's time played by hand.
    EditPlaytime(GameId),
    /// Install one copy of a game's entry.
    InstallCopy(GameId),
    /// Turn a ROM library entry into an added PC game.
    PlayAsPcGame(GameId),
    /// Add a game to Steam as a non-Steam shortcut.
    AddToSteam(GameId),
    /// Remove Irori's Steam shortcut of a game.
    RemoveFromSteam(GameId),
    BackUp,
    Sync,
    /// Save a clip of the replay buffer.
    SaveClip,
    /// Pause or resume downloads, or choose what the computer does once
    /// they finish.
    Downloads(irori_manage::DownloadCommand),
    /// Make the interface larger, smaller or its default size.
    InterfaceSize(SizeStep),
    /// Report a problem, suggest an idea, ask a question or read the
    /// known issues, in the browser.
    Feedback(irori_settings::feedback::Feedback),
    /// Open the most recent saved crash report sheet.
    LatestCrashReport(std::path::PathBuf),
    /// Download Irori's update, or restart into it once it is ready.
    AppUpdate {
        ready: bool,
    },
    /// Open a system terminal running the package manager update command.
    AppUpdateTerminal,
}

/// The library's state that its palette commands change.
struct LibraryCommands<'a> {
    /// Whether the library groups by play status, while a library view
    /// exists.
    grouped: Option<bool>,
    /// Whether the library groups by game mode, while a library view exists.
    grouped_by_mode: Option<bool>,
    /// Whether the library groups by genre, while a library view exists.
    grouped_by_genre: Option<bool>,
    /// Whether the library groups by category, while a library view exists.
    grouped_by_category: Option<bool>,
    /// How the library groups its games, while a library view exists: the
    /// groupings by a game's facts are offered from it.
    grouping: Option<Grouping>,
    /// Every category of both kinds, to show one.
    categories: &'a [irori_ui::categories::CategoryEntry],
    /// The saved library views, to show one.
    views: &'a [(u64, SharedString)],
    /// How the library shows games; the other layouts are offered.
    layout: LibraryLayout,
    /// Which games it shows by install state, while a library view exists.
    install: Option<InstallFilter>,
    /// Whether it shows only favourites, while a library view exists.
    favourites: Option<bool>,
    /// How it treats hidden games, while a library view exists (`Hide` while
    /// locked behind a PIN).
    hidden: Option<HiddenMode>,
    /// While hidden games aren't locked: whether a PIN guards them (it can
    /// be locked again). `None` while locked: nothing about them is offered.
    hidden_pin: Option<bool>,
}

/// The palette the shell owns, shown as a dialog of the main window.
#[derive(Default)]
pub struct Palette {
    open: Rc<Cell<bool>>,
    view: Option<WeakEntity<PaletteView>>,
}

impl Palette {
    /// Open the palette as a dialog in `window`, or put the keyboard back
    /// in it when it is open.
    pub fn open(&mut self, window: &mut Window, cx: &mut App) {
        if self.open.get()
            && let Some(view) = self.view.as_ref().and_then(|v| v.upgrade())
        {
            PaletteView::focus(&view, window, cx);
            return;
        }
        self.open.set(true);
        let view = cx.new(|cx| PaletteView::new(Host::Dialog, window, cx));
        self.view = Some(view.downgrade());
        let open = self.open.clone();
        {
            let view = view.clone();
            window.defer(cx, move |window, cx| PaletteView::focus(&view, window, cx));
        }
        window.open_dialog(cx, move |dialog, window, _| {
            let open = open.clone();
            let view = view.clone();
            dialog
                .close_button(false)
                .p_0()
                .w(view::width(window))
                .on_close(move |_, _, _| open.set(false))
                .content(move |content, _, _| content.child(view.clone()))
        });
    }
}

mod commands;
mod commands_rows;
mod entry;
mod execute;
mod game;
mod library;
mod preview;
mod score;
mod search;
mod settings;
#[cfg(test)]
mod tests;
mod view;
mod viewer;
