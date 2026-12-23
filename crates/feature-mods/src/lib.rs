//! Irori PC Mod Store feature: browsing Nexus Mods and Modrinth catalogs,
//! dependency management, and the in-app Nexus Mods companion window.

use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Window};
use irori_core::GameId;
use irori_ui::hooks::ModStoreTabHandle;

pub mod fomod_dialog;
mod i18n;
mod mod_store;
#[cfg(test)]
mod ui_tests;

pub(crate) use irori_ui::manage_common as common;

pub use fomod_dialog::{open_fomod_dialog, open_fomod_dialog_any};
pub use mod_store::open_nexus_companion;

/// Register `manage.` translations for the PC Mod Store.
pub fn init(_cx: &mut App) {
    i18n::register();
}

/// Build an opaque [`ModStoreTabHandle`] for embedding inside `StoresView`.
pub fn mod_store_tab_handle(
    game: Option<GameId>,
    window: &mut Window,
    cx: &mut App,
) -> ModStoreTabHandle {
    let entity = cx.new(|cx| mod_store::ModStoreSection::new(game, window, cx));
    let view = entity.clone().into();
    let e_select = entity.clone();
    let e_clear = entity.clone();
    let e_obs = entity.clone();
    let e_actions = entity;
    ModStoreTabHandle {
        view,
        select_game: Rc::new(move |gid, window, cx| {
            e_select.update(cx, |m, cx| m.select_game(gid, window, cx));
        }),
        clear_image_cache: Rc::new(move |window, cx| {
            e_clear.update(cx, |m, cx| m.clear_image_cache(window, cx));
        }),
        observe: Rc::new(move |on_change, cx| cx.observe(&e_obs, move |_, cx| on_change(cx))),
        render_hub_actions: Rc::new(move |_window, cx| {
            mod_store::ModStoreSection::render_hub_actions(&e_actions, cx)
        }),
    }
}
