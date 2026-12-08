//! Native single-file picker that can start inside a given directory without
//! modifying vendored GPUI platform crates.
//!
//! - Linux: XDG Desktop Portal (`ashpd::desktop::file_chooser::OpenFileRequest`)
//!   with `.current_folder(start_dir)`.
//! - macOS, Windows, and fallback (e.g. headless or portal-less Linux sessions):
//!   falls back cleanly to GPUI's `App::prompt_for_paths`.

use std::future::Future;
use std::path::PathBuf;

use gpui_kit::{App, PathPromptOptions, SharedString};

#[cfg(target_os = "linux")]
enum PickOutcome {
    /// Native picker ran and returned a selection (or `None` when cancelled).
    Picked(Option<PathBuf>),
    /// Native picker was unavailable or failed; fall back to GPUI's picker.
    Fallback,
}

/// Ask the user for one file, opening the picker inside `start_dir` when
/// supported by the host OS and falling back to GPUI's file picker otherwise.
pub fn pick_file_in_dir(
    start_dir: PathBuf,
    prompt: SharedString,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    #[cfg(target_os = "linux")]
    {
        let fallback_prompt = prompt.clone();
        let prompt_str = prompt.to_string();
        cx.spawn(async move |cx| {
            let dir_exists = cx
                .background_executor()
                .spawn({
                    let dir = start_dir.clone();
                    async move { dir.is_dir() }
                })
                .await;
            let folder = dir_exists.then_some(start_dir);
            match platform_pick_file_in_dir(folder, prompt_str).await {
                PickOutcome::Picked(path) => path,
                PickOutcome::Fallback => {
                    let rx = cx.update(|cx| {
                        cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: false,
                            prompt: Some(fallback_prompt),
                        })
                    });
                    rx.await.ok()?.ok()??.into_iter().next()
                }
            }
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = start_dir;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt),
        });
        async move { rx.await.ok()?.ok()??.into_iter().next() }
    }
}

#[cfg(target_os = "linux")]
async fn platform_pick_file_in_dir(start_dir: Option<PathBuf>, prompt: String) -> PickOutcome {
    let build = || {
        let mut req = ashpd::desktop::file_chooser::OpenFileRequest::default()
            .modal(true)
            .multiple(false)
            .directory(false);
        if !prompt.is_empty() {
            req = req
                .title(Some(prompt.as_str()))
                .accept_label(Some(prompt.as_str()));
        }
        req
    };
    let request = match start_dir {
        Some(dir) => match build().current_folder(&dir) {
            Ok(req) => req,
            Err(err) => {
                tracing::debug!(
                    "desktop file chooser rejected current_folder {}: {err}",
                    dir.display()
                );
                build()
            }
        },
        None => build(),
    };
    let response = match request.send().await {
        Ok(handle) => handle.response(),
        Err(err) => {
            tracing::debug!("desktop file chooser portal unavailable: {err}");
            return PickOutcome::Fallback;
        }
    };
    match response {
        Ok(files) => {
            let picked = files
                .uris()
                .iter()
                .filter_map(|uri| url::Url::parse(uri.as_str()).ok())
                .find_map(|uri| uri.to_file_path().ok());
            PickOutcome::Picked(picked)
        }
        Err(ashpd::Error::Response(_)) => PickOutcome::Picked(None),
        Err(err) => {
            tracing::debug!("desktop file chooser portal failed: {err}");
            PickOutcome::Fallback
        }
    }
}
