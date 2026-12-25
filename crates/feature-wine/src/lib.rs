//! Irori Wine & Proton manager feature: installing GE-Proton/Wine builds,
//! managing shared and per-game prefixes, and switching default runtimes.

mod i18n;
#[cfg(test)]
mod ui_tests;
mod wine;

pub(crate) use irori_ui::format;
pub(crate) use irori_ui::manage_common as common;

pub use wine::{
    PrefixDetailView, WineManagerView, open_move_to_prefix_modal, open_new_prefix_modal,
};

/// Register `manage.` translations for the Wine & Proton manager.
pub fn init(_cx: &mut gpui_kit::App) {
    i18n::register();
}
