//! Data types and callback signatures shared across [`super::Hooks`].

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::{AnyView, App, Entity, Window};
use irori_core::{GameId, Runner};
use irori_services::LaunchParams;
use irori_settings_schema::WineInstallation;

use super::manage::{
    CacheableTabHandle, DealsTabHandle, FriendsSourceKind, ModStoreTabHandle, OnAppDone,
    OnScummvmDone,
};
use super::tuning::{
    ActivatableViewHandle, ButtonMapMode, ControllerTestHandle, FrameGenHandle, HudPanelHandle,
    HudPanelScope, OpenFpsCapCb, OptiscalerHandle, RenodxHandle, ReshadeHandle, VkBasaltHandle,
    WindowCallback,
};
use crate::BackendTask;
use crate::store_ports::launchers::LauncherKind;

/// What a Heroic import brought over, for the confirmation message.
#[derive(Debug, Clone, Default)]
pub struct ImportSummary {
    pub stores: Vec<String>,
    pub games_with_settings: usize,
    pub favourites: usize,
    pub categories: usize,
}

/// A Lutris game that was not imported, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LutrisSkip {
    pub title: String,
    /// A stable reason id (`notInstalled`, `unknownRunner`, `fileMissing`,
    /// …) that the summary translates.
    pub reason: String,
    /// The runner, core, file or error the reason is about.
    pub detail: Option<String>,
}

/// What a Lutris, Bottles, Faugus Launcher or Playnite import did, for its
/// summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LutrisSummary {
    /// The launcher imported from, when it isn't Lutris ("Bottles").
    pub launcher: Option<String>,
    /// Games in Lutris's library.
    pub found: usize,
    /// Games added to Irori (apps and ROM library entries).
    pub imported: usize,
    /// Games Irori already had through its own stores or Steam; their
    /// favourites, categories and playtime were brought over.
    pub matched: usize,
    /// Store games Irori doesn't have yet, with the store to log in to.
    pub store_games: Vec<(String, String)>,
    pub skipped: Vec<LutrisSkip>,
    /// Games whose Wine build Irori doesn't have, with the build's name;
    /// they use the default build.
    pub wine_missing: Vec<(String, String)>,
    pub favourites: usize,
    pub categories: usize,
    pub playtime_games: usize,
    /// Lutris files that could not be read.
    pub warnings: Vec<String>,
}

/// Summary of an on-demand or automated import of Steam favourites and manual
/// collections.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamCollectionsImportSummary {
    /// True when Steam's local cloudstorage or client library collections were
    /// readable.
    pub known: bool,
    pub favourites_added: usize,
    pub collections_added: usize,
    pub collections_extended: usize,
    pub collections_skipped: usize,
    /// Favourites in Steam that are not currently in Irori's Steam library.
    pub unlisted_favourites: usize,
}

/// Summary of an on-demand RomM library sync, for notices and status updates.
#[derive(Debug, Clone, Default)]
pub struct RommSyncSummary {
    pub platforms: usize,
    pub games: usize,
    pub added: usize,
    pub removed: usize,
}

/// How the library shows a game without leaving the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamePanel {
    /// The whole game page beside the Focus view's column of covers. The
    /// library draws the game's backdrop behind both; the panel draws none.
    Focus,
    /// A summary of the game in the grid's side drawer.
    Drawer,
}

crate::theme_destinations! {
    GamePanel {
        Self::Focus => "panel.focus": Inherit;
        Self::Drawer => "panel.drawer": Inherit;
    }
}

/// What a view shown inside another screen calls to close itself.
pub type CloseFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// One Nexus Mods download job handed to Irori's in-app `irori-sign-in --store`
/// companion window (shared between Desktop and Big Picture).
#[derive(Debug, Clone)]
pub struct NexusModJob {
    pub game_id: GameId,
    pub domain: String,
    pub mod_id: u64,
    pub mod_name: String,
    pub version: Option<String>,
    pub author: Option<String>,
    pub summary: Option<String>,
}

/// Pointer / navigation command forwarded from a controller to the in-app
/// `irori-sign-in --store` WebView.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebViewPointerCmd {
    Move { dx: i32, dy: i32 },
    Scroll { dy: i32 },
    Click,
    Back,
    Forward,
    Close,
}

/// Lifecycle updates emitted by the in-app Nexus Mods companion window.
#[derive(Debug, Clone)]
pub enum NexusWindowEvent {
    Downloading { name: String, percent: u8 },
    Installed { name: String },
    Closed,
}

pub type WebViewPointerSink = Arc<dyn Fn(WebViewPointerCmd) + Send + Sync>;
pub type NexusEventCallback = Arc<dyn Fn(NexusWindowEvent, &mut Window, &mut App)>;

/// A retry after a successful write may only reopen Steam.
pub enum SteamLaunchAction {
    Apply {
        expected: Option<String>,
        line: Option<String>,
        restart: bool,
    },
    Reopen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SteamLaunchResult {
    Complete,
    SavedButClosed,
}

/// Snapshot of a Steam app's `localconfig.vdf` launch options and Steam client
/// running state (exposed via [`super::Hooks`] so UI crates stay decoupled from
/// `irori-steam`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamLaunchState {
    pub line: Option<String>,
    pub steam_running: bool,
    pub can_close_steam: bool,
}

/// The library's suggestion to read the Steam library from the Steam client
/// (the Steam store and its dialog live outside the UI layer).
#[derive(Clone)]
pub struct SteamLibraryHint {
    /// Whether the suggestion would help now. Reads memory only.
    pub shown: Arc<dyn Fn(&App) -> bool>,
    /// Explain and offer to read the library.
    pub open: OpenFn,
    /// Put the suggestion away for good.
    pub dismiss: Arc<dyn Fn(&mut App)>,
}

pub(super) type FolderImport = Arc<dyn Fn(Option<String>, &mut Window, &mut App)>;
pub(super) type InstallForImport = Arc<dyn Fn(irori_engines::EngineRef, bool, &mut App)>;
pub(super) type ImportFn = Arc<dyn Fn(&mut App) -> BackendTask<Result<ImportSummary>>>;
pub(super) type GamePanelFn = Arc<
    dyn Fn(
        GameId,
        GamePanel,
        Option<Entity<crate::art::LruImageCache>>,
        &mut Window,
        &mut App,
    ) -> AnyView,
>;
pub(super) type GameSettingsFn = Arc<dyn Fn(GameId, CloseFn, &mut Window, &mut App) -> AnyView>;
pub(super) type LutrisFn = Arc<dyn Fn(&mut App) -> BackendTask<Result<LutrisSummary>>>;
pub(super) type OpenFn = Arc<dyn Fn(&mut Window, &mut App)>;
pub(super) type StorePageFn = Arc<dyn Fn(Runner, String, &mut Window, &mut App)>;
pub(super) type UnlocksFn = Arc<dyn Fn(GameId, Vec<irori_core::Achievement>, &mut App) -> bool>;
pub(super) type OpenNexusWindowFn = Arc<
    dyn Fn(
        String,
        Option<NexusModJob>,
        Option<NexusEventCallback>,
        &mut Window,
        &mut App,
    ) -> Option<WebViewPointerSink>,
>;
pub(super) type SteamLaunchStateFn =
    Arc<dyn Fn(String, &mut App) -> BackendTask<Result<SteamLaunchState>>>;
pub(super) type ApplySteamLaunchFn =
    Arc<dyn Fn(String, SteamLaunchAction, &mut App) -> BackendTask<Result<SteamLaunchResult>>>;
pub(super) type SteamCollectionsImportFn =
    Arc<dyn Fn(&mut App) -> BackendTask<Result<SteamCollectionsImportSummary>>>;
pub(super) type GameFn = Arc<dyn Fn(GameId, &mut Window, &mut App)>;
pub(super) type GamesFn = Arc<dyn Fn(Vec<GameId>, &mut Window, &mut App)>;
pub(super) type BeforeLaunchFn = Arc<dyn Fn(&GameId, &LaunchParams, &mut Window, &mut App) -> bool>;
pub(super) type ResolveLaunchErrorFn =
    Arc<dyn Fn(&GameId, LaunchParams, &anyhow::Error, &mut Window, &mut App) -> bool>;
pub(super) type GameViewFn = Arc<dyn Fn(GameId, &mut Window, &mut App) -> AnyView>;
pub(super) type PathFn = Arc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub(super) type ViewFn = Arc<dyn Fn(&mut Window, &mut App) -> AnyView>;
pub(super) type ViewTabFn = Arc<dyn Fn(&AnyView, &str, &mut Window, &mut App)>;
pub(super) type SectionViewFn = Arc<dyn Fn(&str, &mut Window, &mut App) -> AnyView>;
pub(super) type EmulatedLibraryFn = Arc<dyn Fn(Option<String>, &mut App)>;
pub(super) type OpenLibraryWithStatusFn = Arc<dyn Fn(irori_services::EffectiveStatus, &mut App)>;
pub(super) type AddEmulatedGameFn = Arc<dyn Fn(String, &mut Window, &mut App)>;
pub(super) type RommConfiguredFn = Arc<dyn Fn(&App) -> bool>;
pub(super) type SyncRommFn = Arc<dyn Fn(&mut App) -> BackendTask<Result<RommSyncSummary>>>;
pub(super) type HudPanelFn =
    Arc<dyn Fn(HudPanelScope, bool, Option<OpenFpsCapCb>, &mut Window, &mut App) -> HudPanelHandle>;
pub(super) type ButtonMapPanelFn = Arc<dyn Fn(ButtonMapMode, &mut Window, &mut App) -> AnyView>;
pub(super) type ControllerTestPanelFn = Arc<dyn Fn(&mut Window, &mut App) -> ControllerTestHandle>;
pub(super) type ReplayPanelFn = Arc<dyn Fn(Option<GameId>, &mut Window, &mut App) -> AnyView>;
pub(super) type OptiscalerPanelFn = Arc<dyn Fn(GameId, &mut Window, &mut App) -> OptiscalerHandle>;
pub(super) type ReshadePanelFn =
    Arc<dyn Fn(GameId, WindowCallback, &mut Window, &mut App) -> ReshadeHandle>;
pub(super) type RenodxPanelFn =
    Arc<dyn Fn(GameId, WindowCallback, WindowCallback, &mut Window, &mut App) -> RenodxHandle>;
pub(super) type FrameGenPanelFn = Arc<
    dyn Fn(
        GameId,
        Option<OptiscalerHandle>,
        WindowCallback,
        &mut Window,
        &mut App,
    ) -> FrameGenHandle,
>;
pub(super) type VkBasaltPanelFn = Arc<dyn Fn(GameId, &mut Window, &mut App) -> VkBasaltHandle>;
pub(super) type ActivatablePanelFn =
    Arc<dyn Fn(GameId, &mut Window, &mut App) -> ActivatableViewHandle>;
pub(super) type DealsTabFn = Arc<dyn Fn(&mut Window, &mut App) -> DealsTabHandle>;
pub(super) type CacheableTabFn = Arc<dyn Fn(&mut Window, &mut App) -> CacheableTabHandle>;
pub(super) type ModStoreTabFn =
    Arc<dyn Fn(Option<GameId>, &mut Window, &mut App) -> ModStoreTabHandle>;
pub(super) type AppCallbackFn = Arc<dyn Fn(&mut App)>;
pub(super) type FriendsDialogFn = Arc<dyn Fn(FriendsSourceKind, &mut Window, &mut App)>;
pub(super) type ScummvmDialogFn =
    Arc<dyn Fn(irori_extras::scummvm_import::ScummvmPlan, OnScummvmDone, &mut Window, &mut App)>;
pub(super) type ScummvmToastFn = Arc<dyn Fn(OnAppDone, &mut Window, &mut App)>;
pub(super) type RunnerAppFn = Arc<dyn Fn(Runner, &mut App)>;
pub(super) type LauncherKindAppFn = Arc<dyn Fn(LauncherKind, &mut App)>;
pub(super) type StaticStrAppFn = Arc<dyn Fn(&'static str, &mut App)>;
pub(super) type RunnerWindowFn = Arc<dyn Fn(Runner, &mut Window, &mut App)>;
pub(super) type PrefixDetailViewFn = Arc<dyn Fn(PathBuf, &mut Window, &mut App) -> AnyView>;
pub(super) type AddGameInPrefixFn =
    Arc<dyn Fn(PathBuf, Option<WineInstallation>, bool, &mut Window, &mut App)>;
