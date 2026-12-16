//! Application-level operations that need crates the UI layer does not depend
//! on (the concrete store crates, or another feature). The shell installs them
//! at startup; feature crates call them.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::{AnyView, App, Global, Window};
use irori_core::{GameId, Runner};
use irori_services::LaunchParams;

use crate::BackendTask;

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

/// What a view shown inside another screen calls to close itself.
pub type CloseFn = Rc<dyn Fn(&mut Window, &mut App)>;

type ImportFn = Arc<dyn Fn(&mut App) -> BackendTask<Result<ImportSummary>>>;
type GamePanelFn = Arc<dyn Fn(GameId, GamePanel, &mut Window, &mut App) -> AnyView>;
type GameSettingsFn = Arc<dyn Fn(GameId, CloseFn, &mut Window, &mut App) -> AnyView>;
type LutrisFn = Arc<dyn Fn(&mut App) -> BackendTask<Result<LutrisSummary>>>;
type OpenFn = Arc<dyn Fn(&mut Window, &mut App)>;
type StorePageFn = Arc<dyn Fn(Runner, String, &mut Window, &mut App)>;
type UnlocksFn = Arc<dyn Fn(GameId, Vec<irori_core::Achievement>, &mut App) -> bool>;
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
type OpenNexusWindowFn = Arc<
    dyn Fn(
        String,
        Option<NexusModJob>,
        Option<NexusEventCallback>,
        &mut Window,
        &mut App,
    ) -> Option<WebViewPointerSink>,
>;

/// Snapshot of a Steam app's `localconfig.vdf` launch options and Steam client
/// running state (exposed via [`Hooks`] so UI crates stay decoupled from
/// `irori-steam`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamLaunchState {
    pub line: Option<String>,
    pub steam_running: bool,
    pub can_close_steam: bool,
}

type SteamLaunchStateFn = Arc<dyn Fn(String, &mut App) -> BackendTask<Result<SteamLaunchState>>>;
type ApplySteamLaunchFn =
    Arc<dyn Fn(String, Option<String>, bool, bool, &mut App) -> BackendTask<Result<()>>>;
type SteamCollectionsImportFn =
    Arc<dyn Fn(&mut App) -> BackendTask<Result<SteamCollectionsImportSummary>>>;

type GameFn = Arc<dyn Fn(GameId, &mut Window, &mut App)>;
type BeforeLaunchFn = Arc<dyn Fn(&GameId, &LaunchParams, &mut Window, &mut App) -> bool>;
type ResolveLaunchErrorFn =
    Arc<dyn Fn(&GameId, LaunchParams, &anyhow::Error, &mut Window, &mut App) -> bool>;
type GameViewFn = Arc<dyn Fn(GameId, &mut Window, &mut App) -> AnyView>;
type PathFn = Arc<dyn Fn(PathBuf, &mut Window, &mut App)>;
type ViewFn = Arc<dyn Fn(&mut Window, &mut App) -> AnyView>;
type ViewTabFn = Arc<dyn Fn(&AnyView, &str, &mut Window, &mut App)>;
type SectionViewFn = Arc<dyn Fn(&str, &mut Window, &mut App) -> AnyView>;
type EmulatedLibraryFn = Arc<dyn Fn(Option<String>, &mut App)>;
type AddEmulatedGameFn = Arc<dyn Fn(String, &mut Window, &mut App)>;
type RommConfiguredFn = Arc<dyn Fn(&App) -> bool>;
type SyncRommFn = Arc<dyn Fn(&mut App) -> BackendTask<Result<RommSyncSummary>>>;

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

#[derive(Clone, Default)]
pub struct Hooks {
    pub import_from_heroic: Option<ImportFn>,
    /// Open the "Set up emulation" guide (it lives in the management
    /// screens, which the library and Big Picture don't depend on).
    pub open_emulation_setup: Option<OpenFn>,
    /// Navigate to the Library screen with the Look popover already open.
    pub open_library_look: Option<OpenFn>,
    /// Open the "Getting started" checklist modal (lives in `irori-manage`,
    /// which `irori-settings` does not depend on).
    pub open_getting_started: Option<OpenFn>,
    pub import_from_lutris: Option<LutrisFn>,
    pub import_from_bottles: Option<LutrisFn>,
    pub import_from_faugus: Option<LutrisFn>,
    pub import_from_playnite: Option<LutrisFn>,
    /// Make a view of one game for the library's Focus view and drawer (the
    /// game page lives in the game feature, which the library doesn't
    /// depend on).
    pub game_panel: Option<GamePanelFn>,
    /// Make the settings of one game for a screen that shows them in place
    /// (Big Picture, which the settings feature doesn't depend on): its
    /// Back calls the given function instead of leaving the screen.
    pub game_settings: Option<GameSettingsFn>,
    /// Show a page of a store's website (opens in the default browser).
    pub open_store_page: Option<StorePageFn>,
    pub steam_library_hint: Option<SteamLibraryHint>,
    /// Show what a running game just unlocked over it (the notice window
    /// lives in Big Picture, beside the in-game overlay). Returns false when
    /// it can't, so they become a notice instead.
    pub show_unlocks: Option<UnlocksFn>,
    /// Ask to uninstall a game (the confirmation lives in the game
    /// feature, which the settings don't depend on).
    pub uninstall: Option<GameFn>,
    /// Make the Setup card of one game for its page: what its settings
    /// change, by section (the settings feature draws it).
    pub game_setup: Option<GameViewFn>,
    /// Make what the empty library shows: the game sources found on this
    /// computer (the management screens draw it, from stores the library
    /// doesn't know).
    pub found_sources: Option<ViewFn>,
    /// Make the Wine & Proton manager view shown inside Settings.
    pub wine_manager_view: Option<ViewFn>,
    /// Switch the active tab of the embedded Wine & Proton manager view.
    pub set_wine_manager_tab: Option<ViewTabFn>,
    /// Make the Emulators view shown inside Settings.
    pub emulators_view: Option<ViewFn>,
    /// Embedded desktop parity panels hosted inside Big Picture fullscreen.
    pub downloads_view: Option<ViewFn>,
    pub stores_view: Option<ViewFn>,
    pub stats_view: Option<ViewFn>,
    pub global_settings_view: Option<SectionViewFn>,
    /// Play one game (its copy) as the game page does: saves conflicts and
    /// missing files answered there (the game feature).
    pub play: Option<GameFn>,
    /// Intercept a launch before spawning (for example, a one-time first-run
    /// setup guide for a `self`-managed recompilation port).
    pub before_launch: Option<BeforeLaunchFn>,
    /// Handle store-specific typed launch errors (for example, Recomp BYOD
    /// ROM setup or executable picker modals) across every launch screen.
    pub resolve_launch_error: Option<ResolveLaunchErrorFn>,
    /// Install one game (its copy): the install sheet, or the store's own
    /// client for games Irori doesn't install (the game feature).
    pub install: Option<GameFn>,
    /// Open the unified Diagnostics sheet for one game (the game feature).
    pub open_diagnostics: Option<GameFn>,
    /// Run first-launch/prefix preparation for an installed Windows game.
    pub prepare_game: Option<GameFn>,
    /// Open the unified PC Mod Store pre-focused on one game (the manage feature).
    pub open_mod_store: Option<GameFn>,
    /// Open Irori's in-app `irori-sign-in --store` Nexus Mods companion window
    /// (with download & `nxm://` interception and controller virtual pointer IPC).
    pub open_nexus_window: Option<OpenNexusWindowFn>,
    /// Navigate directly to `Stores > Steam` (for example from a Windows-only
    /// Steam game's macOS bottle setup CTA).
    pub open_steam_store: Option<OpenFn>,
    /// Open the Aurelia QR login dialog directly (lives in `irori-manage`,
    /// which `irori-game` and `irori-ui` do not depend on).
    pub open_aurelia_login: Option<OpenFn>,
    /// Open the "Add game" dialog pre-filled for a local file or folder
    /// (lives in the library feature, which the manage feature doesn't depend on).
    pub add_to_library: Option<PathFn>,
    /// Navigate to the Library screen on the `Emulated` tab, optionally
    /// narrowed to one console/system id.
    pub open_emulated_library: Option<EmulatedLibraryFn>,
    /// Open the "Add game" dialog directly on the `Emulator` tab with
    /// `system_id` pre-selected.
    pub open_add_emulated_game: Option<AddEmulatedGameFn>,
    /// Whether RomM is enabled and connected. Reads memory only.
    pub romm_configured: Option<RommConfiguredFn>,
    /// Trigger an on-demand RomM library sync.
    pub sync_romm: Option<SyncRommFn>,
    /// Inspect a Steam app's `LaunchOptions` in `localconfig.vdf`.
    pub steam_launch_state: Option<SteamLaunchStateFn>,
    /// Apply `LaunchOptions` to a Steam app in `localconfig.vdf`, optionally
    /// closing Steam first and relaunching it silently (`-silent`).
    pub apply_steam_launch: Option<ApplySteamLaunchFn>,
    /// Import Steam favourites and manual collections from Steam's local data
    /// or client library into Irori.
    pub import_steam_collections: Option<SteamCollectionsImportFn>,
}

impl Global for Hooks {}

pub fn install(hooks: Hooks, cx: &mut App) {
    cx.set_global(hooks);
}

/// Import accounts, installs, settings and library data from Heroic.
pub fn import_from_heroic(cx: &mut App) -> BackendTask<Result<ImportSummary>> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_heroic.clone());
    match hook {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Open the "Set up emulation" guide; without the hook, the Emulators page.
pub fn open_emulation_setup(window: &mut Window, cx: &mut App) {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_emulation_setup.clone())
    {
        Some(open) => open(window, cx),
        None => crate::navigate(crate::Route::Emulators, cx),
    }
}

/// Navigate to the Library screen and open the Look popover; without the hook
/// (tests), navigate to the Library screen.
pub fn open_library_look(window: &mut Window, cx: &mut App) {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_library_look.clone())
    {
        Some(open) => open(window, cx),
        None => crate::navigate(crate::Route::Library, cx),
    }
}

/// Navigate to the Library screen on the `Emulated` tab, optionally filtered
/// to `system_id`; falls back to `Route::Library` when the hook is absent.
pub fn open_emulated_library(system_id: Option<String>, cx: &mut App) {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_emulated_library.clone())
    {
        Some(open) => open(system_id, cx),
        None => crate::navigate(crate::Route::Library, cx),
    }
}

/// Open the "Add game" dialog directly in `Emulator` mode with `system_id`
/// pre-selected.
pub fn open_add_emulated_game(system_id: String, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_add_emulated_game.clone())
    {
        open(system_id, window, cx);
    }
}

/// Open the "Getting started" checklist modal when the hook is installed.
pub fn open_getting_started(window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_getting_started.clone())
    {
        open(window, cx);
    }
}

/// The game sources found on this computer, for the empty library; `None`
/// without the hook (tests), where the library says it is empty instead.
pub fn found_sources(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.found_sources.clone())?;
    Some(hook(window, cx))
}

/// The Wine & Proton manager view embedded inside Settings; `None` without the hook (tests).
pub fn wine_manager_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.wine_manager_view.clone())?;
    Some(hook(window, cx))
}

/// Switch the active tab of the embedded Wine & Proton manager view (`"builds"`,
/// `"prefixes"`, `"settings"`). No-op when the hook is absent (tests).
pub fn set_wine_manager_tab(view: &AnyView, tab: &str, window: &mut Window, cx: &mut App) {
    if let Some(hook) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.set_wine_manager_tab.clone())
    {
        hook(view, tab, window, cx);
    }
}

/// The Emulators view embedded inside Settings; `None` without the hook (tests).
pub fn emulators_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.emulators_view.clone())?;
    Some(hook(window, cx))
}

/// Import games and library data from Lutris.
pub fn import_from_lutris(cx: &mut App) -> BackendTask<Result<LutrisSummary>> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_lutris.clone());
    match hook {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Import the programs set up in Bottles.
pub fn import_from_bottles(cx: &mut App) -> BackendTask<Result<LutrisSummary>> {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_bottles.clone())
    {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Import the games set up in Faugus Launcher.
pub fn import_from_faugus(cx: &mut App) -> BackendTask<Result<LutrisSummary>> {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_faugus.clone())
    {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Import the games of Playnite (Windows).
pub fn import_from_playnite(cx: &mut App) -> BackendTask<Result<LutrisSummary>> {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_from_playnite.clone())
    {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("import is not available"))),
    }
}

/// Whether Bottles has a bottles folder on this computer (native or
/// Flatpak). A custom bottles folder is found by the import itself.
pub fn bottles_detected() -> bool {
    irori_extras::launchers_detect::probe_launcher(
        irori_extras::launchers_detect::ExternalLauncherKind::Bottles,
        &irori_core::LauncherPaths::default(),
    )
    .detected
}

/// Whether Faugus Launcher has a game list on this computer.
pub fn faugus_detected() -> bool {
    irori_extras::launchers_detect::probe_launcher(
        irori_extras::launchers_detect::ExternalLauncherKind::Faugus,
        &irori_core::LauncherPaths::default(),
    )
    .detected
}

/// A view of `id` shaped as `panel`, or `None` without the hook (tests).
pub fn game_panel(
    id: GameId,
    panel: GamePanel,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyView> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.game_panel.clone())?;
    Some(hook(id, panel, window, cx))
}

/// The Setup card of `id` for its game page; `None` without the hook.
pub fn game_setup(id: GameId, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.game_setup.clone())?;
    Some(hook(id, window, cx))
}

/// The settings of `id` for a screen that shows them in place, closed with
/// `on_close`; `None` without the hook (tests).
pub fn game_settings(
    id: GameId,
    on_close: CloseFn,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyView> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.game_settings.clone())?;
    Some(hook(id, on_close, window, cx))
}

/// Show `unlocks` of the running game `id` over it; false without the hook
/// or when nothing can show over the game.
pub fn show_unlocks(id: GameId, unlocks: Vec<irori_core::Achievement>, cx: &mut App) -> bool {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.show_unlocks.clone())
    {
        Some(show) => show(id, unlocks, cx),
        None => false,
    }
}

/// Play `id`, as its page does; without the hook, open the page, where
/// Play is.
pub fn play_game(id: GameId, window: &mut Window, cx: &mut App) {
    match cx.try_global::<Hooks>().and_then(|h| h.play.clone()) {
        Some(play) => play(id, window, cx),
        None => crate::navigate(crate::Route::Game(id), cx),
    }
}

/// Install `id`, as its page does; without the hook, open the page, where
/// Install is.
pub fn install_game(id: GameId, window: &mut Window, cx: &mut App) {
    match cx.try_global::<Hooks>().and_then(|h| h.install.clone()) {
        Some(install) => install(id, window, cx),
        None => crate::navigate(crate::Route::Game(id), cx),
    }
}

/// Open the "Add game" dialog pre-filled with `path` (a downloaded file or folder).
pub fn add_to_library(path: PathBuf, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.add_to_library.clone())
    {
        open(path, window, cx);
    }
}

/// Ask to uninstall `id`, with the game feature's confirmation; without the
/// hook, open the game's page, where Uninstall is.
pub fn uninstall(id: GameId, window: &mut Window, cx: &mut App) {
    match cx.try_global::<Hooks>().and_then(|h| h.uninstall.clone()) {
        Some(open) => open(id, window, cx),
        None => crate::navigate(crate::Route::Game(id), cx),
    }
}

/// Open `url`, a page of `runner`'s website, via the registered hook or
/// directly in the default browser.
pub fn open_store_page(runner: Runner, url: String, window: &mut Window, cx: &mut App) {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_store_page.clone())
    {
        Some(open) => open(runner, url, window, cx),
        None => {
            if let Some(url) = crate::web_url(&url) {
                cx.open_url(&url);
            }
        }
    }
}

/// Whether the library should suggest reading the Steam library from the
/// Steam client; false without the hook.
pub fn steam_library_hint_shown(cx: &App) -> bool {
    cx.try_global::<Hooks>()
        .and_then(|h| h.steam_library_hint.as_ref())
        .is_some_and(|hint| (hint.shown)(cx))
}

/// Explain and offer reading the Steam library from the Steam client.
pub fn open_steam_library_hint(window: &mut Window, cx: &mut App) {
    if let Some(hint) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.steam_library_hint.clone())
    {
        (hint.open)(window, cx);
    }
}

/// Stop suggesting to read the Steam library from the Steam client.
pub fn dismiss_steam_library_hint(cx: &mut App) {
    if let Some(hint) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.steam_library_hint.clone())
    {
        (hint.dismiss)(cx);
    }
}

/// Open the unified Diagnostics sheet for `id`, when the game feature hook is installed.
pub fn open_diagnostics(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_diagnostics.clone())
    {
        open(id, window, cx);
    }
}

/// Run first-launch / prefix preparation for `id`, when the game feature hook is installed.
pub fn prepare_game(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(run) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.prepare_game.clone())
    {
        run(id, window, cx);
    }
}

/// Open the PC Mod Store pre-focused on `id`, when the manage feature hook is installed.
pub fn open_mod_store(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_mod_store.clone())
    {
        open(id, window, cx);
    } else {
        crate::navigate(crate::Route::Stores, cx);
    }
}

/// Navigate directly to `Stores > Steam` when the manage feature hook is
/// installed, falling back to `Route::Stores`.
pub fn open_steam_store(window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_steam_store.clone())
    {
        open(window, cx);
    } else {
        crate::navigate(crate::Route::Stores, cx);
    }
}

/// Open the Aurelia QR login dialog when installed, falling back to
/// `Stores > Steam`.
pub fn open_aurelia_login(window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_aurelia_login.clone())
    {
        open(window, cx);
    } else {
        open_steam_store(window, cx);
    }
}

/// Whether a Lutris library exists on this computer (native or Flatpak).
pub fn lutris_detected() -> bool {
    irori_extras::launchers_detect::probe_launcher(
        irori_extras::launchers_detect::ExternalLauncherKind::Lutris,
        &irori_core::LauncherPaths::default(),
    )
    .detected
}

/// Whether a Heroic installation with importable data exists.
pub fn heroic_detected() -> bool {
    irori_extras::launchers_detect::probe_launcher(
        irori_extras::launchers_detect::ExternalLauncherKind::Heroic,
        &irori_core::LauncherPaths::default(),
    )
    .detected
}

/// Intercept a launch before spawning when a feature registers a guided
/// pre-launch check (for example, a Recomp `self`-setup first-run dialog).
pub fn before_launch(
    id: &GameId,
    params: &LaunchParams,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    cx.try_global::<Hooks>()
        .and_then(|h| h.before_launch.clone())
        .is_some_and(|f| f(id, params, window, cx))
}

/// Ask the registered feature resolver to handle a typed launch error (such as
/// missing Recomp BYOD ROM files or missing executable) with a guided modal.
pub fn resolve_launch_error(
    id: &GameId,
    params: LaunchParams,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    cx.try_global::<Hooks>()
        .and_then(|h| h.resolve_launch_error.clone())
        .is_some_and(|f| f(id, params, error, window, cx))
}

/// Whether RomM is enabled and connected; false without the hook.
pub fn romm_configured(cx: &App) -> bool {
    cx.try_global::<Hooks>()
        .and_then(|h| h.romm_configured.as_ref())
        .is_some_and(|check| check(cx))
}

/// Trigger an on-demand RomM library sync; `None` without the hook (tests).
pub fn sync_romm(cx: &mut App) -> Option<BackendTask<Result<RommSyncSummary>>> {
    let hook = cx.try_global::<Hooks>().and_then(|h| h.sync_romm.clone())?;
    Some(hook(cx))
}

/// Build the full Downloads view for embedded hosting inside Big Picture.
pub fn downloads_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.downloads_view.clone())?;
    Some(f(window, cx))
}

/// Build the full Stores / Deals / News / Recomp view for embedded hosting.
pub fn stores_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.stores_view.clone())?;
    Some(f(window, cx))
}

/// Build the full Media & Stats view for embedded hosting inside Big Picture.
pub fn stats_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.stats_view.clone())?;
    Some(f(window, cx))
}

/// Build the full Global Settings view (starting at `section`) for embedded hosting.
pub fn global_settings_view(section: &str, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.global_settings_view.clone())?;
    Some(f(section, window, cx))
}

/// Open Irori's in-app `irori-sign-in --store --download-dir` Nexus Mods
/// companion window, returning a controller virtual-pointer sink while open.
pub fn open_nexus_window(
    url: String,
    job: Option<NexusModJob>,
    on_event: Option<NexusEventCallback>,
    window: &mut Window,
    cx: &mut App,
) -> Option<WebViewPointerSink> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_nexus_window.clone())?;
    f(url, job, on_event, window, cx)
}

/// Inspect a Steam app's `localconfig.vdf` launch options and Steam running state.
pub fn steam_launch_state(
    app_id: String,
    cx: &mut App,
) -> Option<BackendTask<Result<SteamLaunchState>>> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.steam_launch_state.clone())?;
    Some(f(app_id, cx))
}

/// Write `line` into a Steam app's `localconfig.vdf`, optionally closing Steam
/// first and relaunching it silently in the background (`-silent`).
pub fn apply_steam_launch(
    app_id: String,
    line: Option<String>,
    close_steam: bool,
    relaunch_silent: bool,
    cx: &mut App,
) -> Option<BackendTask<Result<()>>> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.apply_steam_launch.clone())?;
    Some(f(app_id, line, close_steam, relaunch_silent, cx))
}

/// Import Steam favourites and manual collections into Irori.
pub fn import_steam_collections(
    cx: &mut App,
) -> BackendTask<Result<SteamCollectionsImportSummary>> {
    let hook = cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_steam_collections.clone());
    match hook {
        Some(f) => f(cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("Steam import is not available"))),
    }
}
