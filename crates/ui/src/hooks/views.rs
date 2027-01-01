//! View-factory and navigation hook wrappers.

use gpui_kit::{AnyView, App, Entity, Window};
use irori_core::{GameId, Runner};

use super::{CloseFn, GamePanel, get};
use crate::art::LruImageCache;

/// Only values overridden by the active tab. Unset fields use global settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveLibraryLook {
    pub focus_sidebar_mode: Option<irori_settings_schema::FocusSidebarMode>,
    pub list_icons: Option<bool>,
    pub grid_icons: Option<bool>,
    pub layout: Option<irori_settings_schema::LibraryLayout>,
    pub shape: Option<irori_settings_schema::CoverShape>,
}

pub fn active_library_look(cx: &mut App) -> Option<gpui_kit::Entity<ActiveLibraryLook>> {
    let read = get(cx, |h| h.active_library_look)?;
    Some(read(cx))
}

/// Navigate to the Library screen and open the Look popover; without the hook
/// (tests), navigate to the Library screen.
pub fn open_library_look(window: &mut Window, cx: &mut App) {
    match get(cx, |h| h.open_library_look.clone()) {
        Some(open) => open(window, cx),
        None => crate::navigate(crate::Route::Library, cx),
    }
}

/// Navigate to the Library screen on the `Emulated` tab, optionally filtered
/// to `system_id`; falls back to `Route::Library` when the hook is absent.
pub fn open_emulated_library(system_id: Option<String>, cx: &mut App) {
    match get(cx, |h| h.open_emulated_library.clone()) {
        Some(open) => open(system_id, cx),
        None => crate::navigate(crate::Route::Library, cx),
    }
}

/// Navigate to the Library screen filtered to a single play status; falls back
/// to `Route::Library` when the hook is absent.
pub fn open_library_with_status(status: irori_services::EffectiveStatus, cx: &mut App) {
    match get(cx, |h| h.open_library_with_status.clone()) {
        Some(open) => open(status, cx),
        None => crate::navigate(crate::Route::Library, cx),
    }
}

/// The game sources found on this computer, for the empty library; `None`
/// without the hook (tests), where the library says it is empty instead.
pub fn found_sources(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(get(cx, |h| h.found_sources.clone())?(window, cx))
}

/// The Wine & Proton manager view embedded inside Settings; `None` without the hook (tests).
pub fn wine_manager_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(get(cx, |h| h.wine_manager_view.clone())?(window, cx))
}

/// Detail page for a Wine/Proton prefix; `None` without the hook (tests).
pub fn prefix_detail_view(
    path: std::path::PathBuf,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyView> {
    Some(get(cx, |h| h.prefix_detail_view.clone())?(path, window, cx))
}

/// Switch the active tab of the embedded Wine & Proton manager view (`"builds"`,
/// `"prefixes"`, `"settings"`). No-op when the hook is absent (tests).
pub fn set_wine_manager_tab(view: &AnyView, tab: &str, window: &mut Window, cx: &mut App) {
    if let Some(hook) = get(cx, |h| h.set_wine_manager_tab.clone()) {
        hook(view, tab, window, cx);
    }
}

/// The Emulators view embedded inside Settings; `None` without the hook (tests).
pub fn emulators_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(get(cx, |h| h.emulators_view.clone())?(window, cx))
}

/// The unified Addons view embedded inside Settings; `None` without the hook (tests).
pub fn addons_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(get(cx, |h| h.addons_view.clone())?(window, cx))
}

/// A view of `id` shaped as `panel`, or `None` without the hook (tests).
pub fn game_panel(
    id: GameId,
    panel: GamePanel,
    image_cache: Option<Entity<LruImageCache>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyView> {
    Some(get(cx, |h| h.game_panel.clone())?(
        id,
        panel,
        image_cache,
        window,
        cx,
    ))
}

/// The Setup card of `id` for its game page; `None` without the hook.
pub fn game_setup(id: GameId, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(get(cx, |h| h.game_setup.clone())?(id, window, cx))
}

/// The settings of `id` for a screen that shows them in place, closed with
/// `on_close`; `None` without the hook (tests).
pub fn game_settings(
    id: GameId,
    on_close: CloseFn,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyView> {
    Some(get(cx, |h| h.game_settings.clone())?(
        id, on_close, window, cx,
    ))
}

/// Open `url`, a page of `runner`'s website, via the registered hook or
/// directly in the default browser.
pub fn open_store_page(runner: Runner, url: String, window: &mut Window, cx: &mut App) {
    match get(cx, |h| h.open_store_page.clone()) {
        Some(open) => open(runner, url, window, cx),
        None => {
            if let Some(url) = crate::web_url(&url) {
                cx.open_url(&url);
            }
        }
    }
}

/// Open the PC Mod Store pre-focused on `id`, when the manage feature hook is installed.
pub fn open_mod_store(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(open) = get(cx, |h| h.open_mod_store.clone()) {
        open(id, window, cx);
    } else {
        crate::navigate(crate::Route::Stores, cx);
    }
}

/// Navigate directly to `Stores > Steam` when the manage feature hook is
/// installed, falling back to `Route::Stores`.
pub fn open_steam_store(window: &mut Window, cx: &mut App) {
    if let Some(open) = get(cx, |h| h.open_steam_store.clone()) {
        open(window, cx);
    } else {
        crate::navigate(crate::Route::Stores, cx);
    }
}

/// Build the full Downloads view for embedded hosting inside Big Picture.
pub fn downloads_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(get(cx, |h| h.downloads_view.clone())?(window, cx))
}

/// Build the full Stores / Deals / News / Recomp view for embedded hosting.
pub fn stores_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(get(cx, |h| h.stores_view.clone())?(window, cx))
}

/// Build the full Media & Stats view for embedded hosting inside Big Picture.
pub fn stats_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(get(cx, |h| h.stats_view.clone())?(window, cx))
}

/// Build the full Global Settings view (starting at `section`) for embedded hosting.
pub fn global_settings_view(section: &str, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(get(cx, |h| h.global_settings_view.clone())?(
        section, window, cx,
    ))
}
