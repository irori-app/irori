//! Irori's shared UI layer. Feature crates depend on this crate for backend
//! access ([`state`]), observable models ([`mod@models`]), navigation ([`nav`]),
//! game art ([`art`]), theming ([`theme`]), motion ([`motion`]), desktop
//! notifications ([`system_notify`]) and domain components.

#![forbid(unsafe_code)]

mod actions;
pub mod ambient_media;
pub mod art;
pub mod categories;
pub mod components;
pub mod controller_hint;
mod formatters;
pub mod gamepad;
pub mod hooks;
pub mod i18n;
mod media;
pub mod models;
pub mod nav;
pub mod state;
pub mod store_ports;
pub mod theme;
pub mod theme_registry;
mod theming;
#[cfg(test)]
mod touch_tests;

pub use actions::{
    app_update, deals_steam_hooks, file_picker, game_mode, game_window, import_dialogs,
    library_folders, manage_common, prefix_backup, save_backups, save_backups_menu,
    settings_widgets, sign_in_helper, system_notify, toast, user_actions, wine_choice,
};
pub use formatters::{age_rating, dates, format, play_status};
pub use irori_engines as engines;
pub use irori_extensions as extensions;
pub use irori_packs::theme_destinations;
pub use irori_rich_text::web_url::{web_url, web_url_display};
pub use irori_ui_kit::native;
pub use irori_ui_kit::{
    ext_collections, focus_zones, middle_scroll, motion, panel_deck, pointer_activity, popovers,
    tooltip, treemap,
};
pub use media::{animated_backdrop, art_picker, audio, media_picker};
pub use models::{Models, models};
pub use nav::{Route, navigate};
pub use state::{BackendTask, backend, run};
pub use theme::UiColors;
pub use theming::{appearance, glass, pack_theme, style, surface};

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
    focus_zones::install(cx);
    nav::install(cx);
    models::install(cx);
    controller_hint::install(cx);
    theme::follow_wallpaper(cx);
    appearance::follow(cx);
}
