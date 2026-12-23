//! Dialogs owned by the library: categories (and the smart category editor),
//! adding a whole folder of games, editing a game's title, art and game modes,
//! duplicates, and saving and managing library views.

pub mod categories;
mod categories_look;
pub(crate) mod category_music;
pub mod collection;
pub(crate) mod collection_games;
pub(crate) mod collection_look;
pub(crate) mod collection_tags;
pub mod duplicates;
pub mod edit_game;
pub mod fields;
pub mod folder;
pub mod metadata;
pub mod scrape;
pub mod shuffle;
pub mod smart;
pub mod views;

pub(crate) use irori_ui::components::dialog_controls::{
    DialogBtnExt as CapsuleBtnExt, centered_empty, danger_btn, dialog_width, error_xs, field_block,
    footer_bar, ghost_btn, icon_btn, inline_rename_row, is_picture, labeled_input, muted_sm,
    muted_xs, open_modal, open_modal_focused, outline_btn, pick_path, primary_btn, selectable_pill,
    subscribe_enter, text, track_pill,
};
pub(crate) use irori_ui::media_picker;
