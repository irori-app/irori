//! Async file I/O helpers and notification reporting for [`BackupPanel`].

use irori_services_backups::BackupsServiceExt as _;
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{AsyncWindowContext, SharedString, WeakEntity};
use irori_services::Backend;
use irori_ui::backend;
use irori_ui::i18n::t;

use crate::restore_paths::RestorePaths;

use super::BackupPanel;

/// Read the backup at `path` and open the Restore modal dialog.
pub(super) async fn load(
    view: WeakEntity<BackupPanel>,
    path: PathBuf,
    cx: &mut AsyncWindowContext,
) {
    if let Err(e) = view.update(cx, |this, cx| {
        this.loading_backup = true;
        cx.notify();
    }) {
        tracing::debug!("backup panel gone before load start: {e:#}");
        return;
    }
    let read_path = path.clone();
    let result = run_backend(cx, move |_| Backend::read_backup(&read_path)).await;
    if let Err(e) = view.update(cx, |this, cx| {
        this.loading_backup = false;
        cx.notify();
    }) {
        tracing::debug!("backup panel gone after load: {e:#}");
        return;
    }
    match result {
        Ok(backup) => {
            if let Err(e) = view.update_in(cx, |this, window, cx| {
                this.restore_parts = backup.parts();
                this.restore_wine_prefixes = !cfg!(windows) && backup.has_wine_prefixes();
                this.chosen = Some((path, backup));
                this.paths = RestorePaths::default();
                this.plan_paths(cx);
                if !this.restore_dialog_open {
                    this.open_restore_dialog(window, cx);
                }
            }) {
                tracing::debug!("backup panel gone before opening restore dialog: {e:#}");
            }
        }
        Err(e) => report::<SharedString>(cx, Err(e), "settings.backup.read_failed"),
    }
}

/// Run blocking backend work on the blocking thread pool off the UI thread.
pub(super) async fn run_backend<T: Send + 'static>(
    cx: &mut AsyncWindowContext,
    f: impl FnOnce(Backend) -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    let task = cx.update(|_, cx| {
        let b = backend(cx);
        irori_ui::run(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || f(b2)).await?
        })
    })?;
    task.await
}

/// Tell the user how an operation went.
pub(super) fn report<S: Into<SharedString>>(
    cx: &mut AsyncWindowContext,
    result: anyhow::Result<S>,
    failed_key: &'static str,
) {
    if let Err(e) = cx.update(|window, cx| match result {
        Ok(message) => window.push_notification(Notification::success(message.into()), cx),
        Err(e) => window.push_notification(
            Notification::error(format!("{e:#}")).title(t(failed_key)),
            cx,
        ),
    }) {
        tracing::debug!("backup notification skipped (window closed): {e:#}");
    }
}

pub(super) fn clear_choice(view: &WeakEntity<BackupPanel>, cx: &mut AsyncWindowContext) -> bool {
    view.update(cx, |this, cx| {
        let was_open = this.restore_dialog_open;
        this.restore_dialog_open = false;
        this.chosen = None;
        this.paths = RestorePaths::default();
        cx.notify();
        was_open
    })
    .unwrap_or(false)
}

/// Where save dialogs open without touching the filesystem on the UI thread.
pub(super) fn start_dir() -> PathBuf {
    irori_core::paths::expand_home("~")
}

/// Today as `YYYY-MM-DD`, for file names.
pub(super) fn today() -> String {
    irori_core::util::now_rfc3339().chars().take(10).collect()
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
