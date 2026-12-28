//! Big Picture core: fullscreen 10-foot library, Home shelves/layouts, Game
//! Page, launch splash, intro, and appearance editor.
//!
//! Shared 10-foot primitives live in `irori-ui-bigpicture`, while the in-game
//! overlay + Quick Access drawer (`irori-bp-overlay`), Performance Studio +
//! System Hub + Picker (`irori-bp-tuning`), and Mod Store + Media/Activity +
//! Transfer sheet (`irori-bp-store`) attach via `irori_ui_bigpicture::hooks`.

#![forbid(unsafe_code)]

mod view;

use gpui_kit::App;

#[doc(hidden)]
pub use irori_ui_bigpicture::enable_test_mode;
pub use irori_ui_bigpicture::{
    CATALOGS, CONTEXT, CloseSearch, FocusGrid, GridMove, SEARCH_CONTEXT, ToggleAmbientMute,
    bind_keys, exit_big_picture, nav_sound, register_catalogs, show_game, toggle_big_picture,
};
pub(crate) use irori_ui_bigpicture::{
    ShowGame, grid, layout, model, osk, session, take_shown_game, text, theme,
};
pub use view::BigPictureView;

/// Register translations, bind Big Picture's keys, and install navigation
/// sound playback. Satellite crates (`irori-bp-overlay`, `irori-bp-tuning`,
/// `irori-bp-store`) install their own hooks before or alongside this call.
pub fn init(cx: &mut App) {
    register_catalogs();
    bind_keys(cx);
    cx.set_global(irori_ui::pack_theme::ScreenSnapshot(
        irori_ui_bigpicture::appearance::capture,
    ));
    nav_sound::install(cx);
    if cx.has_global::<irori_ui::state::AppState>() {
        irori_ui_bigpicture::nav_sound_pack::install_teardown(&irori_ui::backend(cx).packs);
    }
}

#[cfg(test)]
mod catalog_tests;
