//! Store accounts, browser/helper sign-in, third-party Windows launchers,
//! Steam client library integration, and the Stores & Accounts hub
//! ([`irori_ui::Route::Stores`]).
//!
//! Management satellites (`irori-downloads`, `irori-onboarding`,
//! `irori-feature-mods`, `irori-discover`, `irori-emulators`, `irori-wine`)
//! mount independently via [`irori_ui::hooks`] and [`irori_ui::store_ports`].
//! Call [`init`] once at startup to register this crate's `manage.` translations.

mod accounts;
mod common;
mod format;
mod i18n;
mod launcher_wine;
mod launchers;
mod login;
mod steam_collections_popover;
mod steam_library;
mod store_window;
mod stores;
#[cfg(target_os = "linux")]
mod xbox;
/// Microsoft Store games play on Linux only; elsewhere there is no offline PC
/// to show.
#[cfg(not(target_os = "linux"))]
mod xbox {
    use gpui_kit::{App, Window};

    /// Always false: the Xbox store exists on Linux only.
    pub fn xbox_offline_available(_cx: &App) -> bool {
        false
    }

    /// Does nothing: the Xbox store exists on Linux only.
    pub fn open_offline_play_dialog(_window: &mut Window, _cx: &mut App) {}
}

#[cfg(test)]
pub(crate) use accounts::AccountsView;
pub use accounts::epic_tools::install_epic_store;
pub use accounts::open_aurelia_login_dialog;
pub use i18n::CATALOGS;
pub use launcher_wine::open_launcher_wine_dialog;
pub use launchers::{
    install_launchers_store, known_launchers, launcher_shortcut, open_launcher, wine_launchers,
};
pub use login::{
    OnSignedIn, open_account_login_dialog, open_battlenet_services_login_dialog_then,
    open_login_dialog,
};
pub use steam_library::{
    dismiss_steam_client_library_hint, import_steam_collections, install_steam_library_store,
    open_steam_library_dialog, steam_client_library_state, steam_collections_available,
    suggest_steam_client_library,
};
pub use store_window::{open_store_window, store_window_stores};
pub use stores::{
    StoresMemory, StoresTabsAvailable, StoresView, open_mod_configs, open_mod_store,
    open_mod_store_collection, open_store_in_browser, request_mod_store,
    request_mod_store_collection, request_store_launcher, request_store_runner,
    request_store_xbox_app, request_stores_tab, stores_tabs_available,
};
#[cfg(target_os = "linux")]
pub use xbox::{BoxFuture, XboxAccountStore, install_xbox_store};
pub use xbox::{open_offline_play_dialog, xbox_offline_available};

/// Register the emulation port so management screens can read per-folder scan
/// diagnostics, RomM status, ScummVM imports, and RetroAchievements sign-in.
pub fn install_emulation_store(
    store: std::sync::Arc<dyn irori_ui::store_ports::emulation::EmulationPort>,
    cx: &mut gpui_kit::App,
) {
    irori_ui::store_ports::install_emulation_port(Some(store), cx);
}

pub(crate) fn emulation_store(
    cx: &gpui_kit::App,
) -> Option<std::sync::Arc<dyn irori_ui::store_ports::emulation::EmulationPort>> {
    irori_ui::store_ports::emulation_port(cx)
}

/// Register this crate's translations (`manage.` keys).
/// Idempotent; the views also call it on construction.
pub fn init(_cx: &mut gpui_kit::App) {
    i18n::register();
}

#[cfg(test)]
mod pass2_ui_tests;
#[cfg(test)]
mod test_ports;
#[cfg(test)]
mod ui_tests;
