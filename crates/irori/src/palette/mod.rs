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

use gpui_kit::{
    App, AppContext as _, ParentElement as _, SharedString, Styled as _, WeakEntity, Window,
};
use irori_core::{GameId, GameInfo, Runner};
use irori_library::{Grouping, HiddenMode, InstallFilter};
use irori_services::PlayStatus;
use irori_settings_schema::settings::LibraryLayout;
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

/// The game whose page is open: the game, its play status, its own actions
/// with their place, and host/feature capabilities.
struct OpenGame {
    game: Arc<GameInfo>,
    status: Option<PlayStatus>,
    actions: Vec<(usize, irori_settings_schema::UserAction)>,
    caps: game::GameRowCaps,
}

/// What confirming a palette row does.
#[derive(Clone)]
pub(crate) enum PaletteTarget {
    Open(GameId),
    Play(GameId),
    CancelLaunch(GameId),
    BackToGame(GameId),
    Stop(GameId),
    /// Second-level list of actions for one game.
    GameActions(GameId),
    Back,
    StorePage(Runner, String),
    Favourite(GameId, bool),
    Hide(GameId, bool),
    OpenFolder(GameId),
    CapturesFolder(GameId),
    OpenGameSettings(GameId),
    OpenSetting(&'static str),
    ToggleSidebar,
    ToggleFullscreen,
    AddGame,
    #[cfg(feature = "feature-wine")]
    NewWinePrefix,
    ImportGogInstallers,
    ManageCategories,
    ManageViews,
    Route(Route),
    /// Open `Route::Stores` directly on a sub-tab (`"deals"`, `"deals/wishlist"`, `"news"`, `"recomp"`, `"mods"`).
    StoresTab(&'static str),
    Refresh,
    /// Second-level pool picker for choosing a random game.
    Random,
    RandomFrom(irori_library::RandomPool),
    #[cfg(feature = "feature-emulators")]
    SetUpEmulation,
    #[cfg(feature = "feature-emulators")]
    AddEmulator,
    #[cfg(feature = "feature-emulators")]
    OpenEngine(String, SharedString),
    OpenLauncher(irori_ui::store_ports::launchers::LauncherKind),
    LauncherShortcut(irori_ui::store_ports::launchers::LauncherKind),
    LauncherWine(irori_ui::store_ports::launchers::LauncherKind),
    Duplicates,
    GettingStarted,
    Tour,
    ExportCategories,
    ImportCategories,
    #[cfg(feature = "feature-emulators")]
    FindRoms,
    #[cfg(feature = "feature-discover")]
    SteamFriends,
    XboxOfflinePlay,
    #[cfg(feature = "feature-discover")]
    XboxFriends,
    WorkOffline(bool),
    ViewerMode(bool),
    OpenStore(Runner),
    LutrisScript,
    SteamClientLibrary,
    ImportSteamCollections,
    SteamSilentLaunch(bool),
    LaunchBox,
    PlayStatus(GameId, Option<PlayStatus>),
    GroupByStatus(bool),
    Install(InstallFilter),
    FavouritesOnly(bool),
    Hidden(HiddenMode),
    LockHidden,
    HiddenPin,
    GroupByMode(bool),
    GroupByGenre(bool),
    GroupByCategory(bool),
    GroupBy(Grouping),
    Category(irori_services::CategoryRef),
    NewSmartCategory,
    View(u64),
    SaveView,
    AddFolder,
    ManageFields,
    LibraryView(LibraryLayout),
    LibraryLook,
    SyncSaves(GameId),
    Trailer(GameId),
    RemovePicked,
    FindPickedArtwork,
    FindLibraryArtwork,
    RefreshPicked,
    EditPickedMetadata,
    EditMetadata(GameId),
    LinkPickedToSteam,
    BackUpSaves(GameId),
    SaveBackups(GameId),
    Troubleshoot(GameId),
    GraphicsMods(GameId),
    Optiscaler(GameId),
    /// Run a user-defined game action by index.
    UserAction(GameId, usize),
    EditActions(GameId),
    SteamLink(GameId),
    GameLinks(GameId),
    DetailRows(GameId),
    PinGame(GameId, bool),
    ManageMods(GameId),
    BrowseMods(GameId),
    MoveToPrefix(GameId),
    BackupPrefix(GameId),
    PrefixSnapshots(GameId),
    EditPlaytime(GameId),
    InstallCopy(GameId),
    PlayAsPcGame(GameId),
    AddToSteam(GameId),
    RemoveFromSteam(GameId),
    #[cfg(feature = "services-backups")]
    BackUp,
    #[cfg(feature = "services-backups")]
    Sync,
    SaveClip,
    Downloads(irori_downloads::DownloadCommand),
    InterfaceSize(SizeStep),
    Feedback(irori_settings::feedback::Feedback),
    LatestCrashReport(std::path::PathBuf),
    AppUpdate {
        ready: bool,
    },
    AppUpdateTerminal,
    OpenAddons,
    #[cfg(feature = "feature-extensions")]
    ExtensionCommand(irori_extensions_ui::slot_host::SidebarCommand),
    #[cfg(feature = "feature-extensions")]
    ExtensionSearchItem(irori_extensions_ui::slot_host::search_bridge::ValidatedSearchItem),
    #[cfg(feature = "feature-extensions")]
    ExtensionCollection(collection_presets::CollectionPreset),
    #[cfg(feature = "feature-extensions")]
    ToggleTrialCompare,
    #[cfg(feature = "feature-extensions")]
    DiscardTrial,
}

/// Library view state surfaced to palette command builders.
struct LibraryCommands<'a> {
    grouped: Option<bool>,
    grouped_by_mode: Option<bool>,
    grouped_by_genre: Option<bool>,
    grouped_by_category: Option<bool>,
    grouping: Option<Grouping>,
    categories: &'a [irori_ui::categories::CategoryEntry],
    views: &'a [(u64, SharedString)],
    layout: LibraryLayout,
    install: Option<InstallFilter>,
    favourites: Option<bool>,
    hidden: Option<HiddenMode>,
    /// `None` while hidden games are PIN-locked; `Some(pin_set)` when unlocked.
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
        irori_ui::native::dialog(window, cx, move |dialog, window, cx| {
            use gpui_kit::prelude::FluentBuilder as _;
            let (width, x, y) = desktop::geometry(window, cx);
            let open = open.clone();
            let view = view.clone();
            dialog
                .close_button(false)
                .p_0()
                .width(width)
                .ml(x)
                .when_some(y, |d, y| d.margin_top(y))
                .on_close(move |_, _, _| open.set(false))
                .content(move |content, _, _| content.child(view.clone()))
        });
    }
}

#[cfg(feature = "feature-extensions")]
mod collection_presets;
mod commands;
mod commands_rows;
pub(crate) mod desktop;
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
