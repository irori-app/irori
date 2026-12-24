//! Shared layout helpers and unified read-only Details & Compatibility block
//! for the Big Picture Game Page.

pub(crate) mod tabs;

#[cfg(test)]
pub(crate) use irori_ui_bigpicture::page_helpers::preview_art;
pub(crate) use irori_ui_bigpicture::page_helpers::{
    AchIconStyle, ach_icon_box, card_box, col, rail_bg, rail_game_card, shorten_path,
    split_subview, trunc,
};
pub(crate) use tabs::raw_install_size;

#[cfg(test)]
mod tests;
