//! Opaque tab handles and cross-feature hook wrappers decoupling
//! `feature-manage` from the six Phase 3 management satellites
//! (`feature-downloads`, `feature-onboarding`, `feature-mods`,
//! `feature-discover`, `feature-emulators`, `feature-wine`).

use std::{rc::Rc, sync::Arc};

use gpui_kit::{AnyElement, AnyView, App, Window};
use irori_core::{GameId, GameInfo, Runner};
use irori_extras::scummvm_import::ScummvmPlan;

use super::tuning::{ObserveAppFn, WindowCallback};
use super::{Hooks, get};
use crate::store_ports::emulation::ScummvmUpsertReport;
use crate::store_ports::launchers::LauncherKind;

/// Callback taking a [`GameId`] plus mutable window and app context.
pub type GameWindowCallback = Rc<dyn Fn(GameId, &mut Window, &mut App)>;

/// Callback returning header actions for an embedded `StoresView` sub-tab.
pub type RenderHubActionsFn = Rc<dyn Fn(&Window, &App) -> Vec<AnyElement>>;

/// Result callback when the ScummVM picker closes: `Some(report)` when the user
/// confirmed an import/update, `None` when cancelled or closed without changes.
pub type OnScummvmDone = Box<dyn FnOnce(Option<ScummvmUpsertReport>, &mut Window, &mut App)>;

/// One-shot callback invoked when an async management dialog finishes.
pub type OnAppDone = Box<dyn FnOnce(&mut App)>;

/// Friend list source offered by `feature-discover`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FriendsSourceKind {
    /// Show only Steam friends whose current app matches this game page.
    SteamGame(u32),
    All,
    Steam,
    Xbox,
    BattleNet,
}

/// Both game pages use the same account-scoped presence from Discover.
pub trait GameFriendView {
    fn app_id(&self, cx: &App) -> Option<u32>;
    fn view(&self, focus: Option<gpui_kit::Hsla>, cx: &App) -> Option<AnyElement>;
    fn open(&self, window: &mut Window, cx: &mut App);
}

pub type GameFriends = Box<dyn GameFriendView>;
pub type GameFriendsFn =
    fn(irori_services::SteamLink, gpui_kit::EntityId, &mut App) -> Option<GameFriends>;

pub fn game_friends<V: 'static>(
    link: irori_services::SteamLink,
    cx: &mut gpui_kit::Context<V>,
) -> Option<GameFriends> {
    get(cx, |h| h.game_friends)?(link, cx.entity_id(), cx)
}

/// Opaque handle to an embedded Deals sub-tab inside `StoresView`.
#[derive(Clone)]
pub struct DealsTabHandle {
    pub view: AnyView,
    pub open_wishlist: WindowCallback,
    pub clear_image_cache: WindowCallback,
    pub render_hub_actions: RenderHubActionsFn,
}

/// Opaque handle to an embedded cache-clearing sub-tab inside `StoresView`
/// (`NewsSection`, `RecompsSection`).
#[derive(Clone)]
pub struct CacheableTabHandle {
    pub view: AnyView,
    pub clear_image_cache: WindowCallback,
    pub render_hub_actions: RenderHubActionsFn,
}

pub type ModCollectionRef = (String, String, Option<u32>);
pub type ModPanelFn = Arc<dyn Fn(Arc<GameInfo>, &mut Window, &mut App) -> AnyView>;
pub type ModConfigTarget = (GameId, Option<std::path::PathBuf>);
pub type ModConfigFn = Arc<dyn Fn(ModConfigTarget, &mut Window, &mut App)>;
pub type ModConfigCallback = Rc<dyn Fn(ModConfigTarget, &mut Window, &mut App)>;
pub type ModCollectionsFn = Rc<dyn Fn(GameId, &mut Window, &mut App) -> AnyView>;
pub type ModSheetFn = Arc<dyn Fn(Arc<GameInfo>, &mut Window, &mut App)>;
pub type ModColFn = Arc<dyn Fn(ModCollectionRef, &mut Window, &mut App)>;
pub type ModToolsFn = Arc<dyn Fn(GameId, String, &mut Window, &mut App)>;
pub type ModColCb = Rc<dyn Fn(ModCollectionRef, &mut Window, &mut App)>;
#[derive(Clone, Default)]
pub struct ModHooks {
    pub panel: Option<ModPanelFn>,
    pub collections: Option<ModCollectionsFn>,
    pub open_configs: Option<ModConfigFn>,
    pub sheet: Option<ModSheetFn>,
    pub open_collection: Option<ModColFn>,
    pub open_tools: Option<ModToolsFn>,
}
#[derive(Clone)]
pub struct ModStoreTabHandle {
    pub view: AnyView,
    pub select_game: GameWindowCallback,
    pub open_configs: ModConfigCallback,
    pub open_collection: ModColCb,
    pub clear_image_cache: WindowCallback,
    pub observe: ObserveAppFn,
    pub render_hub_actions: RenderHubActionsFn,
}

pub fn deals_tab(window: &mut Window, cx: &mut App) -> Option<DealsTabHandle> {
    let f = get(cx, |h| h.deals_tab.clone())?;
    Some(f(window, cx))
}

/// Clear the in-memory Deals cache when `feature-discover` is registered.
pub fn clear_deals_cache(cx: &mut App) {
    if let Some(f) = get(cx, |h| h.clear_deals_cache.clone()) {
        f(cx);
    }
}

/// Build the embedded News tab when `feature-discover` is registered.
pub fn news_tab(window: &mut Window, cx: &mut App) -> Option<CacheableTabHandle> {
    let f = get(cx, |h| h.news_tab.clone())?;
    Some(f(window, cx))
}

/// Build the embedded Recomps tab when `feature-emulators` is registered.
pub fn recomps_tab(window: &mut Window, cx: &mut App) -> Option<CacheableTabHandle> {
    let f = get(cx, |h| h.recomps_tab.clone())?;
    Some(f(window, cx))
}

/// Build the embedded PC Mod Store tab when `feature-mods` is registered.
pub fn mod_store_tab(
    game: Option<GameId>,
    window: &mut Window,
    cx: &mut App,
) -> Option<ModStoreTabHandle> {
    let f = get(cx, |h| h.mod_store_tab.clone())?;
    Some(f(game, window, cx))
}

/// Whether `feature-discover` (Deals/News) is wired in this build.
pub fn has_discover(cx: &App) -> bool {
    cx.try_global::<Hooks>()
        .is_some_and(|h| h.deals_tab.is_some())
}

/// Whether `feature-emulators` (Recomps) is wired in this build.
pub fn has_recomps(cx: &App) -> bool {
    cx.try_global::<Hooks>()
        .is_some_and(|h| h.recomps_tab.is_some())
}

/// Whether `feature-mods` (Mod Store) is wired in this build.
pub fn has_mod_store(cx: &App) -> bool {
    cx.try_global::<Hooks>()
        .is_some_and(|h| h.mod_store_tab.is_some())
}

pub fn mod_hooks(cx: &App) -> ModHooks {
    cx.try_global::<Hooks>()
        .map_or_else(Default::default, |h| h.mods.clone())
}

/// Whether this build can present the shared Friends surface.
pub fn friends_hub_available(cx: &App) -> bool {
    cx.try_global::<Hooks>()
        .is_some_and(|h| h.open_friends_dialog.is_some())
}

/// Show all connected networks in the current window.
pub fn open_friends_hub(window: &mut Window, cx: &mut App) {
    open_friends_dialog(FriendsSourceKind::All, window, cx);
}

/// Open Friends on a particular network.
pub fn open_friends_dialog(source: FriendsSourceKind, window: &mut Window, cx: &mut App) {
    if let Some(f) = get(cx, |h| h.open_friends_dialog.clone()) {
        f(source, window, cx);
    }
}

/// Open the ROM sources dialog when `feature-emulators` is registered.
pub fn open_rom_sources_dialog(window: &mut Window, cx: &mut App) {
    if let Some(f) = get(cx, |h| h.open_rom_sources_dialog.clone()) {
        f(window, cx);
    }
}

/// Open the ScummVM import dialog when `feature-emulators` is registered.
pub fn open_scummvm_import_dialog(
    plan: ScummvmPlan,
    on_done: OnScummvmDone,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(f) = get(cx, |h| h.open_scummvm_import_dialog.clone()) {
        f(plan, on_done, window, cx);
    } else {
        on_done(None, window, cx);
    }
}

/// Start a ScummVM import directly with toast feedback when `feature-emulators` is registered.
pub fn start_scummvm_import_with_toast(on_finish: OnAppDone, window: &mut Window, cx: &mut App) {
    if let Some(f) = get(cx, |h| h.start_scummvm_import_with_toast.clone()) {
        f(on_finish, window, cx);
    } else {
        on_finish(cx);
    }
}

/// Open `Route::Stores` focused on a specific store runner.
pub fn request_store_runner(runner: Runner, cx: &mut App) {
    if let Some(f) = get(cx, |h| h.request_store_runner.clone()) {
        f(runner, cx);
    }
}

/// Open `Route::Stores` focused on a specific third-party Windows launcher.
pub fn request_store_launcher(kind: LauncherKind, cx: &mut App) {
    if let Some(f) = get(cx, |h| h.request_store_launcher.clone()) {
        f(kind, cx);
    }
}

/// Open `Route::Stores` focused on the Xbox App card.
pub fn request_store_xbox_app(cx: &mut App) {
    if let Some(f) = get(cx, |h| h.request_store_xbox_app.clone()) {
        f(cx);
    }
}

/// Open `Route::Stores` on a specific tab (`"stores"`, `"deals"`, `"news"`, etc.).
pub fn request_stores_tab(tab: &'static str, cx: &mut App) {
    if let Some(f) = get(cx, |h| h.request_stores_tab.clone()) {
        f(tab, cx);
    }
}

/// Open the Steam client library dialog when `feature-manage` is registered.
pub fn open_steam_library_dialog(window: &mut Window, cx: &mut App) {
    if let Some(f) = get(cx, |h| h.open_steam_library_dialog.clone()) {
        f(window, cx);
    }
}

/// Open the login dialog for `runner` when `feature-manage` is registered.
pub fn open_login_dialog(runner: Runner, window: &mut Window, cx: &mut App) {
    if let Some(f) = get(cx, |h| h.open_login_dialog.clone()) {
        f(runner, window, cx);
    }
}
