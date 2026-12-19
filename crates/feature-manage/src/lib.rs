//! Management screens of Irori: the download queue, the Wine/Proton manager,
//! store accounts (with the browser login flow), store websites (in the store
//! window or the browser) and deals, the first-run onboarding, Getting
//! started, and what the empty library found on this computer.
//!
//! The shell owns routing and mounts these views for [`irori_ui::Route::Downloads`],
//! [`irori_ui::Route::WineManager`], [`irori_ui::Route::Emulators`] and
//! [`irori_ui::Route::Stores`]. It shows [`OnboardingView`] instead of the
//! library while [`should_show_onboarding`] is true, and removes it on
//! [`OnboardingEvent::Finished`]. Call [`init`] once at startup to register
//! this crate's translations.

mod accounts;
mod common;
mod deals;
mod downloads;
mod emulators;
mod format;
mod friends;
mod i18n;
mod launcher_wine;
mod launchers;
mod login;
mod mod_store;
mod news;
mod onboarding;
mod popovers;
mod recomps;
mod scummvm_import;
mod steam_collections_popover;
mod steam_library;
mod store_window;
mod stores;
mod wine;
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
pub use deals::{clear_deals_cache, set_deals_shown};
pub use downloads::{
    DownloadCommand, DownloadsBadge, DownloadsMemory, DownloadsPanel, DownloadsPill, DownloadsView,
    any_download_busy, download_command_keywords, download_commands, keep_on,
    open_add_download_dialog, run_download_command,
};
pub use emulators::{
    EmulatorsView, InstallTarget, OpenableEngine, choice_name, has_active_engine_ops,
    open_custom_engine_dialog, open_emulation_setup, open_engine, open_engine_settings,
    open_rom_sources_dialog, openable_engines, start_install,
};
pub use friends::{
    FriendsSource, friends_available, install_steam_store, open_friends_dialog,
    open_steam_friends_dialog, steam_friends_available, xbox_friends_available,
};
pub use launcher_wine::open_launcher_wine_dialog;
pub use launchers::{
    install_launchers_store, known_launchers, launcher_shortcut, open_launcher, wine_launchers,
};
pub use login::{open_account_login_dialog, open_login_dialog};
pub use mod_store::open_nexus_companion;
pub use news::set_news_shown;
pub use onboarding::found::{FoundSourcesView, found_sources_view};
pub use onboarding::hub::{GettingStartedBadge, open_getting_started};
pub use onboarding::{
    OnboardingEvent, OnboardingView, mark_onboarding_done, should_show_onboarding,
};
pub use recomps::install_recomp_store;
pub use steam_library::{
    dismiss_steam_client_library_hint, import_steam_collections, install_steam_library_store,
    open_steam_library_dialog, steam_client_library_state, steam_collections_available,
    suggest_steam_client_library,
};
pub use store_window::{open_store_window, store_window_stores};
pub use stores::{
    StoresMemory, StoresView, open_store_in_browser, request_mod_store, request_store_runner,
    request_stores_tab,
};
pub use wine::WineManagerView;
#[cfg(target_os = "linux")]
pub use xbox::{BoxFuture, XboxAccountStore, install_xbox_store};
pub use xbox::{open_offline_play_dialog, xbox_offline_available};

pub use i18n::CATALOGS;

gpui_kit::actions!(
    manage,
    [
        /// Paste a link or magnet URI from the clipboard into the Add download dialog.
        PasteDownloadLink,
    ]
);

pub(crate) const DOWNLOADS_CONTEXT: &str = "Downloads";

struct KeysBound;
impl gpui_kit::Global for KeysBound {}

struct EmulationHandle(std::sync::Arc<irori_emulation::EmulationStore>);
impl gpui_kit::Global for EmulationHandle {}

/// Register the emulation store so management screens can read the latest
/// per-folder scan diagnostics without blocking the UI thread.
pub fn install_emulation_store(
    store: std::sync::Arc<irori_emulation::EmulationStore>,
    cx: &mut gpui_kit::App,
) {
    cx.set_global(EmulationHandle(store));
}

pub(crate) fn emulation_store(
    cx: &gpui_kit::App,
) -> Option<std::sync::Arc<irori_emulation::EmulationStore>> {
    cx.try_global::<EmulationHandle>().map(|h| h.0.clone())
}

/// Register this crate's translations (`manage.` keys) and key bindings.
/// Idempotent; the views also call it on construction.
pub fn init(cx: &mut gpui_kit::App) {
    i18n::register();
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    cx.bind_keys([
        gpui_kit::KeyBinding::new("ctrl-v", PasteDownloadLink, Some(DOWNLOADS_CONTEXT)),
        #[cfg(target_os = "macos")]
        gpui_kit::KeyBinding::new("cmd-v", PasteDownloadLink, Some(DOWNLOADS_CONTEXT)),
    ]);
}

#[cfg(test)]
mod pass2_ui_tests;
#[cfg(test)]
mod ui_tests;
