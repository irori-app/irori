//! Irori Emulators feature: emulator installation and configuration, native PC
//! Recompilations tab, and ScummVM game importer.

use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Window};
use irori_ui::hooks::CacheableTabHandle;

mod emulators;
mod game_cheats;
mod game_textures;
mod game_tools;
mod i18n;
mod recomps;
mod scummvm_import;
#[cfg(test)]
mod test_ports;
#[cfg(test)]
mod ui_tests;

pub(crate) use irori_ui::format;
pub(crate) use irori_ui::manage_common as common;
pub(crate) use irori_ui::popovers;

pub use emulators::{
    EmulatorsView, InstallTarget, OpenableEngine, choice_name, has_active_engine_ops,
    open_custom_engine_dialog, open_emulation_setup, open_engine, open_engine_settings,
    open_rom_sources_dialog, openable_engines, start_install,
};
pub use recomps::install_recomp_store;
pub use scummvm_import::{open_scummvm_import_dialog, start_scummvm_import_with_toast};

/// Register `manage.` translations for Emulators, Recompilations, and ScummVM,
/// and install the per-game Emulation Cheats & HD Texture Packs panel factories.
pub fn init(cx: &mut App) {
    i18n::register();
    irori_ui::hooks::set_emu_panel(
        Rc::new(|kind, id, window, cx| match kind {
            irori_ui::hooks::EmuPanelKind::Cheats => {
                let entity = cx.new(|cx| game_cheats::EmuCheatsPanel::new(id, window, cx));
                let view = entity.clone().into();
                let e_act = entity.clone();
                let e_obs = entity;
                irori_ui::hooks::ActivatableViewHandle {
                    view,
                    activate: Rc::new(move |window, cx| {
                        e_act.update(cx, |p, cx| p.activate(window, cx));
                    }),
                    set_embedded: Rc::new(|_, _| {}),
                    observe_in: Rc::new(move |cb, window, cx| {
                        let cb = cb.clone();
                        window.observe(&e_obs, cx, move |_, window, cx| cb(window, cx))
                    }),
                }
            }
            irori_ui::hooks::EmuPanelKind::Textures => {
                let entity = cx.new(|_| game_textures::EmuTexturesPanel::new(id));
                let view = entity.clone().into();
                let e_act = entity.clone();
                let e_obs = entity;
                irori_ui::hooks::ActivatableViewHandle {
                    view,
                    activate: Rc::new(move |window, cx| {
                        e_act.update(cx, |p, cx| p.activate(window, cx));
                    }),
                    set_embedded: Rc::new(|_, _| {}),
                    observe_in: Rc::new(move |cb, window, cx| {
                        let cb = cb.clone();
                        window.observe(&e_obs, cx, move |_, window, cx| cb(window, cx))
                    }),
                }
            }
        }),
        cx,
    );
}

/// Build an opaque [`CacheableTabHandle`] for the Recomp tab inside `StoresView`.
pub fn recomps_tab_handle(window: &mut Window, cx: &mut App) -> CacheableTabHandle {
    let entity = cx.new(|cx| recomps::RecompsSection::new(window, cx));
    let view = entity.clone().into();
    let e_clear = entity.clone();
    let e_actions = entity;
    CacheableTabHandle {
        view,
        clear_image_cache: Rc::new(move |window, cx| {
            e_clear.update(cx, |r, cx| r.clear_image_cache(window, cx));
        }),
        render_hub_actions: Rc::new(move |_window, cx| {
            recomps::RecompsSection::render_hub_actions(&e_actions, cx)
        }),
    }
}
