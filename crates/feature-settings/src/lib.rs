//! Irori's settings feature: the application settings page, the game
//! defaults form, per-game settings with visible inheritance, the launcher
//! log viewer and system information.
//!
//! Public seam:
//! - [`SettingsView`] renders `Route::Settings(section)`.
//! - [`GameSettingsView`] renders `Route::GameSettings(id, section)`.
//! - [`GameSettingsForm`] is the shared launch-settings form, bound either to
//!   the global defaults or to one game's sparse overrides.
//! - [`registry`] describes every editable field (label, keywords, section)
//!   and provides the search used by the settings search field.
//! - [`install_store_handles`] hands over the concrete Epic store for the
//!   EOS overlay and Epic Games Launcher sync panels, and the Steam store
//!   for the compatibility tool choice of Steam games.
//!
//! - [`init`] registers the translation catalogs ([`CATALOGS`]); call it
//!   once at startup, before the settings views are first rendered.
//!
//! Every write goes through `irori_services::SettingsService`
//! (`update_app` / `set_game_value`). Text fields commit on blur or Enter,
//! never per keystroke.

mod about_system;
mod advanced;
pub mod app_update;
mod appearance;
mod artwork;
mod artwork_backlog;
mod backup;
mod changed_defaults;
mod crash_report;
mod detail_rows_panel;
use irori_ui_dialogs::displays;
pub use irori_ui_dialogs::feedback;
mod form;
mod game_defaults;
mod game_view;
mod general_widgets;
mod how_it_starts;
mod i18n;
mod igdb;
mod launch_presets;
mod launch_programs;
mod launchbox;
mod layout;
mod library_folders;
mod logs;
mod overlay;
use irori_prefix_ui::prefix_profiles;
mod quick_launch;
pub mod registry;
mod removed_games;
mod restore_paths;
mod saves;
mod screenscraper;
pub mod search_catalog;
mod setup_card;
mod steam_launch;
mod steam_launch_bar;
mod storage;
mod store_sandbox;
mod stores;
mod sunshine;
mod sync;
use irori_ui::treemap;
mod umu;
mod user_actions;
pub mod value;
mod view;
mod web_debrid;
mod widgets;
mod windows_sandbox;
use irori_prefix_ui::winetricks;

pub use crash_report::open_crash_report_sheet;
pub use form::{FormTarget, GameSettingsForm, SettingsForm};
pub use game_view::{GameSection, GameSettingsView};
pub use i18n::CATALOGS;
pub use logs::{LogViewer, LogsHubView};
pub use setup_card::setup_card;
pub use stores::{BoxFuture, LaunchBoxStore, install_emulation_store, install_store_handles};
pub use view::{SettingsMemory, SettingsSection, SettingsView};
pub use winetricks::clear_catalog_cache as clear_winetricks_cache;

/// Register the settings feature's translations with `irori_ui::i18n`.
/// Safe to call more than once; only the first call registers.
pub fn init(cx: &mut gpui_kit::App) {
    irori_ui::theme_registry::register::<SettingsSection>(cx);
    irori_ui::theme_registry::register::<GameSection>(cx);

    i18n::register();
}

#[cfg(test)]
pub(crate) fn lock_test_settings() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod ui_tests;

#[cfg(test)]
mod pass2_ui_tests;
