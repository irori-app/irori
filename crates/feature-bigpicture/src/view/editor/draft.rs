//! Thin re-export of pure Appearance editor draft state from `irori-ui-bigpicture`.

pub use irori_ui_bigpicture::editor_draft::{
    BACKDROP_KINDS, Editor, EditorPane, EditorRow, accent_from_hue, accent_options,
};
#[cfg(test)]
use irori_ui_bigpicture::editor_draft::{apply_appearance_overrides, toggle_shelf_in_list};

#[cfg(test)]
mod tests;
