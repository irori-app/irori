//! Irori PC Mod Store, Nexus Mods collections, and per-game Mods management.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Window};
use irori_core::GameId;
use irori_services_mods::CollectionRef;
use irori_ui::hooks::manage::ModColFn;
use irori_ui::hooks::{Hooks, ModHooks, ModStoreTabHandle};

mod collection_manage;
pub mod collection_modal;
mod collection_tile;
pub mod fomod_dialog;
pub mod game_mods;
mod i18n;
mod mod_store;
pub mod mod_tools_modal;
mod recomp;
#[cfg(test)]
mod ui_tests;
mod wabbajack;

pub(crate) use irori_ui::manage_common as common;

pub use collection_modal::{CollectionModalStart, open_collection_modal};
pub use fomod_dialog::{open_fomod_dialog, open_fomod_dialog_any};
pub use game_mods::{ModsPanel, open_mods_sheet, open_nxm_dialog, open_thunderstore_link_dialog};
pub use mod_store::open_nexus_companion;
pub use mod_tools_modal::open_mod_tools_modal;

/// Register `manage.` translations for the PC Mod Store.
pub fn init(_cx: &mut App) {
    i18n::register();
}

/// Populate `feature-mods` fields in the global UI [`Hooks`].
pub fn with_hooks(
    mut hooks: Hooks,
    open_collection: ModColFn,
    open_configs: irori_ui::hooks::manage::ModConfigFn,
) -> Hooks {
    hooks.mod_store_tab = Some(Arc::new(mod_store_tab_handle));
    hooks.open_nexus_window = Some(Arc::new(open_nexus_companion));
    hooks.open_fomod_dialog = Some(Arc::new(open_fomod_dialog_any));
    hooks.mods = ModHooks {
        panel: Some(Arc::new(|game, w, cx| {
            cx.new(|cx| ModsPanel::new(game, w, cx)).into()
        })),
        collections: Some(Rc::new(game_mods::installed_collections::summary)),
        open_configs: Some(open_configs),
        sheet: Some(Arc::new(open_mods_sheet)),
        open_collection: Some(open_collection),
        open_tools: Some(Arc::new(open_mod_tools_modal)),
    };
    hooks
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
    let e_col = entity.clone();
    let e_clear = entity.clone();
    let e_obs = entity.clone();
    let e_configs = entity.clone();
    let e_actions = entity;
    ModStoreTabHandle {
        view,
        open_configs: Rc::new(move |target, w, cx| {
            e_configs.update(cx, |m, cx| m.open_settings_config(target, w, cx));
        }),
        select_game: Rc::new(move |gid, window, cx| {
            e_select.update(cx, |m, cx| m.select_game(gid, window, cx));
        }),
        open_collection: Rc::new(move |(domain, slug, revision), window, cx| {
            let col = CollectionRef {
                domain,
                slug,
                revision,
            };
            e_col.update(cx, |m, cx| m.open_collection_from_link(col, window, cx));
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
