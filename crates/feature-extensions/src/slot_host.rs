//! Declarative UI slot host surfaces (`game_card_badge`, `sidebar_page`, and
//! `bigpicture_shelf`) backed by [`irori_extensions::ui_slot_runner`] and
//! [`irori_ui::components::ui_slot_node_to_widget`].

use gpui_kit::{AnyElement, App};
use irori_core::GameId;
use irori_ui::hooks::{AddonBpShelf, AddonSidebarEntry};

/// Render cached `game_card_badge` declarative elements for `id`.
pub fn game_card_badges(_id: &GameId, _cx: &App) -> Vec<AnyElement> {
    Vec::new()
}

/// Return declarative `sidebar_page` entries contributed by enabled extensions.
pub fn sidebar_pages(_cx: &App) -> Vec<AddonSidebarEntry> {
    Vec::new()
}

/// Return cached `bigpicture_shelf` entries contributed by enabled extensions.
pub fn bp_extension_shelves(_cx: &App) -> Vec<AddonBpShelf> {
    Vec::new()
}
