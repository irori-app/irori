//! Native single-file picker that can start inside a given directory without
//! modifying vendored GPUI platform crates.
//!
//! - Linux: XDG Desktop Portal (`ashpd::desktop::file_chooser::OpenFileRequest`)
//!   with `.current_folder(start_dir)`.
//! - Windows: `IFileOpenDialog::SetFolder` on a dedicated STA COM thread.
//! - macOS and fallback (e.g. headless or portal-less Linux sessions): falls
//!   back cleanly to GPUI's `App::prompt_for_paths`.

use std::future::Future;
use std::path::PathBuf;

use gpui_kit::{App, PathPromptOptions, SharedString};

#[cfg(any(target_os = "linux", windows))]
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
    #[cfg(any(target_os = "linux", windows))]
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
    #[cfg(not(any(target_os = "linux", windows)))]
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

#[cfg(windows)]
async fn platform_pick_file_in_dir(start_dir: Option<PathBuf>, prompt: String) -> PickOutcome {
    let (tx, rx) = futures::channel::oneshot::channel();
    let spawn = std::thread::Builder::new()
        .name("irori-file-picker".into())
        .spawn(move || {
            let result = windows_picker::pick_file(start_dir.as_deref(), &prompt);
            let _ = tx.send(result);
        });
    if let Err(err) = spawn {
        tracing::debug!("could not spawn Windows file picker thread: {err}");
        return PickOutcome::Fallback;
    }
    match rx.await {
        Ok(Ok(path)) => PickOutcome::Picked(path),
        Ok(Err(err)) => {
            tracing::debug!("Windows file picker failed, falling back: {err}");
            PickOutcome::Fallback
        }
        Err(_) => PickOutcome::Fallback,
    }
}

#[cfg(windows)]
mod windows_picker {
    use std::path::{Path, PathBuf};

    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FileOpenDialog, IFileOpenDialog, IShellItem,
        SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    };
    use windows::core::{HRESULT, HSTRING};

    struct ComGuard;

    impl Drop for ComGuard {
        fn drop(&mut self) {
            // SAFETY: Paired with a successful `CoInitializeEx` on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }

    pub(super) fn pick_file(
        start_dir: Option<&Path>,
        prompt: &str,
    ) -> Result<Option<PathBuf>, String> {
        // SAFETY: Initializing single-threaded COM on this dedicated picker thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if hr.is_err() {
            return Err(format!("CoInitializeEx failed: {hr}"));
        }
        let _com = ComGuard;

        // SAFETY: COM is initialized on this thread; `FileOpenDialog` is a standard
        // Shell COM class implementing `IFileOpenDialog`.
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL) }
                .map_err(|e| format!("CoCreateInstance(FileOpenDialog) failed: {e}"))?;

        // SAFETY: `dialog` is a live `IFileOpenDialog` COM interface pointer created above.
        unsafe {
            dialog
                .SetOptions(FOS_FILEMUSTEXIST)
                .map_err(|e| format!("SetOptions failed: {e}"))?;
            if !prompt.is_empty() {
                let label = HSTRING::from(prompt);
                dialog
                    .SetOkButtonLabel(&label)
                    .map_err(|e| format!("SetOkButtonLabel failed: {e}"))?;
            }
            if let Some(dir) = start_dir {
                let raw = dir.to_string_lossy();
                let clean = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
                let folder = HSTRING::from(clean);
                let item: windows::core::Result<IShellItem> =
                    SHCreateItemFromParsingName(&folder, None);
                if let Ok(item) = item {
                    let _ = dialog.SetFolder(&item);
                }
            }
            if let Err(err) = dialog.Show(None) {
                if err.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                    return Ok(None);
                }
                return Err(format!("IFileOpenDialog::Show failed: {err}"));
            }
            let item = dialog
                .GetResult()
                .map_err(|e| format!("IFileOpenDialog::GetResult failed: {e}"))?;
            let pwstr = item
                .GetDisplayName(SIGDN_FILESYSPATH)
                .map_err(|e| format!("IShellItem::GetDisplayName failed: {e}"))?;
            let path = pwstr.to_string();
            CoTaskMemFree(Some(pwstr.as_ptr().cast()));
            let path = path.map_err(|e| format!("invalid UTF-16 path from shell: {e}"))?;
            Ok(Some(PathBuf::from(path)))
        }
    }
}
