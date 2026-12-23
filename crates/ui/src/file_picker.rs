//! Native single-file picker that can start inside a given directory.
//!
//! Delegates to GPUI's `App::prompt_for_paths_in_dir`:
//! - Linux: XDG Desktop Portal (`ashpd::desktop::file_chooser::OpenFileRequest`)
//!   with modal window parenting and `.current_folder(start_dir)`.
//! - Windows: `IFileOpenDialog` with parent `HWND` and `SetFolder`.
//! - macOS and fallback backends: falls back cleanly to `prompt_for_paths`.

use std::future::Future;
use std::path::{Path, PathBuf};

use gpui_kit::{App, PathPromptOptions, SharedString, Task};
use irori_core::GameId;

/// Ask the user for one file, opening the picker inside `start_dir` when
/// supported by the host OS and falling back to GPUI's default picker
/// otherwise.
pub fn pick_file_in_dir(
    start_dir: PathBuf,
    prompt: SharedString,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let rx = cx.prompt_for_paths_in_dir(
        PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt),
        },
        Some(start_dir),
    );
    async move { rx.await.ok()?.ok()??.into_iter().next() }
}

/// Ask the user for one file, opening inside the game's resolved executable
/// folder (override, store executable, install folder, or Wine `drive_c`).
/// Preserves portal errors so callers can surface a notification.
pub fn pick_game_exe(
    id: &GameId,
    prompt: SharedString,
    cx: &mut App,
) -> Task<anyhow::Result<Option<PathBuf>>> {
    let b = crate::backend(cx);
    let id = id.clone();
    let start_dir_task =
        crate::state::run_infallible(cx, async move { b.game_exe_start_dir(&id).await });
    cx.spawn(async move |cx| {
        let start_dir = start_dir_task.await.flatten();
        let rx = cx.update(|cx| {
            cx.prompt_for_paths_in_dir(
                PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(prompt),
                },
                start_dir,
            )
        });
        match rx.await {
            Ok(Ok(Some(paths))) => Ok(paths.into_iter().next()),
            Ok(Ok(None)) | Err(_) => Ok(None),
            Ok(Err(e)) => Err(e),
        }
    })
}

/// Reveal `path` in macOS Finder (`open -R`) without blocking the UI thread.
pub fn reveal_in_finder(path: &Path) -> std::io::Result<()> {
    irori_platform::process_util::reveal_in_finder(path)
}
