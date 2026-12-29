//! Irori's shared UI layer. Feature crates depend on this crate for backend
//! access ([`state`]), observable models ([`mod@models`]), navigation ([`nav`]),
//! game art ([`art`]), theming ([`theme`]), motion ([`motion`]), desktop
//! notifications ([`system_notify`]) and domain components.

pub mod age_rating;
pub mod ambient_media;
pub mod animated_backdrop;
pub mod app_update;
pub mod appearance;
pub mod art;
pub mod art_picker;
pub mod art_slots;
pub mod audio;
pub mod aurelia_auth_problem;
pub mod categories;
pub mod components;
pub mod controller_hint;
pub mod controller_ui;
pub mod copies;
mod cosmic;
pub mod dates;
pub mod deals_steam_hooks;
pub mod default_prefix_switch;
mod desktop_accent;
mod desktop_theme;
pub mod displays;
mod engine_problem;
pub mod exe_picker;
pub use irori_ui_kit::ext_collections;
pub mod feedback;
pub mod file_picker;
pub mod fix;
pub mod format;
pub mod game_log;
pub mod game_mode;
pub mod game_window;
pub mod gamepad;
pub mod glass;
pub mod hidden_lock;
pub mod hooks;
pub mod i18n;
pub mod import_dialogs;
pub mod journal;
mod kde;
mod launcher_problem;
pub mod library_folders;
pub mod log_viewer;
pub mod lutris_summary;
pub mod manage_common;
pub mod media_picker;
mod missing_files;
pub mod models;
pub mod nav;
#[cfg(target_os = "linux")]
pub mod next_hud;
mod omarchy;
pub mod pack_theme;
pub use irori_ui_kit::panel_deck;
pub mod perf;
pub mod play_status;
pub mod prefix_backup;
pub mod rich_text;
mod rosetta_problem;
mod sandbox_problem;
pub mod save_backups;
pub mod save_backups_menu;
pub mod save_conflict;
pub mod settings_transfer;
pub mod settings_widgets;
pub mod sign_in_helper;
pub mod state;
pub mod steam_switch_problem;
pub mod store_cards;
pub mod store_ports;
pub mod style;
pub mod surface;
pub mod system_notify;
mod text_scale;
pub mod theme;
pub mod theme_registry;
pub mod toast;
#[cfg(test)]
mod touch_tests;
pub mod tour;
pub mod trailer;
pub mod user_actions;
mod wallpaper;
pub mod wine_choice;
pub mod wine_installs;
mod xbox_problem;

pub use irori_packs::theme_destinations;
pub use irori_rich_text::web_url::{web_url, web_url_display};
pub use irori_ui_kit::{
    focus_zones, middle_scroll, motion, native, pointer_activity, popovers, tooltip, treemap,
};
pub use models::{Models, models};
pub use nav::{Route, navigate};
pub use state::{BackendTask, backend, run};
pub use theme::UiColors;

use gpui_kit::App;
use irori_services::Backend;

/// Install backend access, models, navigation, art and themes. Call after
/// `gpui_kit::init` and before opening windows.
pub fn init(backend: Backend, cx: &mut App) {
    crate::theme_registry::register::<Route>(cx);
    crate::theme_registry::register::<hooks::GamePanel>(cx);
    crate::theme_registry::register::<theme_registry::Host>(cx);

    i18n::register(i18n::CATALOGS);
    i18n::set_language(&backend.settings.app().ui_language);
    state::AppState::install(backend, cx);
    theme::install(cx);
    theme::follow_desktop(cx);
    theme::follow_text_scale(cx);
    art::install(cx);
    animated_backdrop::install(cx);
    surface::install(cx);
    rich_text::install(cx);
    focus_zones::install(cx);
    nav::install(cx);
    models::install(cx);
    controller_hint::install(cx);
    theme::follow_wallpaper(cx);
    appearance::follow(cx);
}
