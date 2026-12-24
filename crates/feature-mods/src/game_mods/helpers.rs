//! Async load state and small UI action helpers for `game_mods`.

use std::future::Future;
use std::path::{Path, PathBuf};

use gpui_kit::{App, PathPromptOptions, SharedString, Task, Window};
use irori_ui::i18n::{t, t_args};
pub(super) use irori_ui::toast::{notify_error, notify_success};

/// State of data fetched from the backend.
#[derive(Debug, Clone, Default)]
pub(super) enum Load<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed(SharedString),
}

impl<T> Load<T> {
    pub(super) fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(v) => Some(v),
            _ => None,
        }
    }

    pub(super) fn from_result(r: anyhow::Result<T>) -> Self {
        match r {
            Ok(v) => Load::Ready(v),
            Err(e) => Load::Failed(format!("{e:#}").into()),
        }
    }
}

pub(super) fn run_reporting<T, F>(
    window: &Window,
    cx: &mut App,
    failure: impl Into<SharedString>,
    fut: F,
    on_ok: impl FnOnce(T, &mut Window, &mut App) + 'static,
) -> Task<bool>
where
    F: Future<Output = anyhow::Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let failure = failure.into();
    let task = irori_ui::run(cx, fut);
    window.spawn(cx, async move |cx| {
        let result = task.await;
        cx.update(|window, cx| match result {
            Ok(v) => {
                on_ok(v, window, cx);
                true
            }
            Err(e) => {
                notify_error(failure, &e, window, cx);
                false
            }
        })
        .unwrap_or(false)
    })
}

fn reveals_instead(path: &Path) -> bool {
    cfg!(target_os = "macos")
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

pub(super) fn open_path(path: PathBuf, window: &mut Window, cx: &mut App) {
    let opened = if reveals_instead(&path) {
        irori_ui::file_picker::reveal_in_finder(&path)
    } else {
        open::that_detached(&path)
    };
    if let Err(e) = opened {
        let e = anyhow::Error::from(e).context(t_args(
            "game.ops.opening_path",
            &[("path", &path.display().to_string())],
        ));
        notify_error(t("game.ops.open_failed"), &e, window, cx);
    }
}

pub(super) fn pick_path(
    window: &mut Window,
    cx: &mut App,
    directories: bool,
    prompt: SharedString,
) -> Task<Option<PathBuf>> {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: !directories,
        directories,
        multiple: false,
        prompt: Some(prompt),
    });
    window.spawn(cx, async move |cx| match rx.await {
        Ok(Ok(Some(mut paths))) => paths.pop(),
        Ok(Ok(None)) | Err(_) => None,
        Ok(Err(e)) => {
            drop(cx.update(|window, cx| {
                notify_error(t("game.ops.file_chooser_failed"), &e, window, cx)
            }));
            None
        }
    })
}
