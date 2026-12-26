//! Thin re-export of pure Appearance editor draft state from `irori-ui-bigpicture`.

#[cfg(test)]
use irori_ui_bigpicture::editor_draft::toggle_shelf_in_list;
pub use irori_ui_bigpicture::editor_draft::{
    BACKDROP_KINDS, Editor, EditorPane, EditorRow, EditorSnapshot, accent_from_hue, accent_options,
    apply_appearance_overrides,
};

#[cfg(test)]
mod tests;
