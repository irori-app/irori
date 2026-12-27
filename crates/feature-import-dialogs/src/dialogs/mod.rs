//! Import, sideload, metadata-fetch, Lutris, and art-picker dialog modules.

pub mod folder;
pub mod lutris;
pub mod metadata_fetch;
pub mod sideload;
pub mod steamgrid;

use std::future::Future;
use std::path::PathBuf;

use gpui_kit::{App, SharedString};

pub(crate) use irori_ui::components::dialog_controls::{
    DialogBtnExt as CapsuleBtnExt, centered_empty, danger_btn, error_xs, field_block, footer_bar,
    ghost_btn, icon_btn, is_picture, labeled_input, muted_sm, muted_xs, open_modal,
    open_modal_focused, optional_text, outline_btn, pick_path, primary_btn, selectable_pill,
    spinner_notice, subscribe_enter, text, track_pill,
};
pub(crate) use irori_ui::media_picker;

pub(crate) fn pick_file_in_dir(
    start_dir: PathBuf,
    prompt: SharedString,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    irori_ui::file_picker::pick_file_in_dir(start_dir, prompt, cx)
}
