//! Dialogs owned by the library: categories (and the smart category
//! editor), adding or editing a manually
//! added app or a whole folder of games, editing a game's title, art and
//! game modes,
//! installing with a Lutris script, and saving and managing library views.

pub mod categories;
pub mod collection;
pub(crate) mod collection_games;
pub(crate) mod collection_look;
pub(crate) mod collection_tags;
pub mod duplicates;
pub mod edit_game;
pub mod fields;
pub mod folder;
pub mod lutris;
pub mod metadata;
pub(crate) mod metadata_fetch;
mod metadata_fetch_ui;
pub mod shuffle;
pub mod sideload;
pub mod smart;
pub mod steamgrid;
pub mod views;

use std::future::Future;
use std::path::{Path, PathBuf};

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, PathPromptOptions, Pixels, SharedString, Window};

/// Ask the user for one file (or folder). Resolves to `None` when the picker
/// is dismissed or unavailable.
pub(crate) fn pick_path(
    directories: bool,
    prompt: SharedString,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: !directories,
        directories,
        multiple: false,
        prompt: Some(prompt),
    });
    async move { rx.await.ok()?.ok()??.into_iter().next() }
}

/// Ask the user for one file, starting the native file picker inside
/// `start_dir` when supported by the host OS and falling back to GPUI's picker
/// otherwise.
pub(crate) fn pick_file_in_dir(
    start_dir: PathBuf,
    prompt: SharedString,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    irori_ui::file_picker::pick_file_in_dir(start_dir, prompt, cx)
}

/// Whether a file is a picture usable as cover art (themed icon names and
/// SVGs are not).
pub(crate) fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp"
        )
    })
}

/// Trimmed text of an input.
pub(crate) fn text(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_string()
}

/// `Some(text)` for a non-empty input.
pub(crate) fn optional_text(input: &Entity<InputState>, cx: &App) -> Option<String> {
    Some(text(input, cx)).filter(|s| !s.is_empty())
}

/// Dialog width derived from the window's rem size, so dialogs zoom with the
/// interface.
pub(crate) fn dialog_width(window: &Window, rems: f32) -> Pixels {
    window.rem_size() * rems
}
