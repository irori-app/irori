//! Shared Wine/Proton prefix backup, restore, and import dialogs.
//!
//! Used by Wine Manager -> Prefixes and the Game Page Wine submenu so every
//! desktop entry point shares the same size estimator, active-wineserver guard,
//! manifest inspection, and post-restore game attachment flow.

use irori_services_backups::BackupsServiceExt as _;
mod backup_dialog;
mod restore_dialog;
mod snapshots_dialog;

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, AppContext as _, ParentElement as _, PathPromptOptions, Window};
use irori_core::{GameId, Runner};

use irori_ui::components::{PillTone, clamped_modal_width, modal_title_with_icon};
use irori_ui::i18n::t;
use irori_ui::state::backend;

use backup_dialog::PrefixBackupDialog;
use restore_dialog::PrefixRestoreDialog;
use snapshots_dialog::PrefixSnapshotsDialog;

pub(super) fn default_archive_dir() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
}

/// Suggested `.tar.zst` archive filename for a prefix or game title.
pub fn backup_filename(name: &str) -> String {
    let clean = irori_core::paths::sanitize(name);
    let stem = if clean.trim_matches(['_', ' ', '.']).is_empty() {
        "prefix".to_string()
    } else {
        clean
    };
    format!("irori-prefix-{stem}.tar.zst")
}

/// Open the "Back up prefix…" dialog for an explicit prefix folder.
pub fn open_backup_prefix_dialog(
    prefix: PathBuf,
    display_name: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog_view = cx.new(|cx| PrefixBackupDialog::new(prefix, display_name, window, cx));
    let title = t("ui.prefix_backup.backup_title");
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        dialog
            .title(modal_title_with_icon(
                IconName::FileArchive,
                PillTone::Primary,
                title.clone(),
                cx,
            ))
            .w(clamped_modal_width(38.0, window))
            .overlay(true)
            .on_ok(|_, _, _| false)
            .child(dialog_view.clone())
    });
}

/// Open the "Back up prefix…" dialog for `id`'s resolved Wine/Proton prefix.
pub fn open_backup_game_prefix_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let Some(prefix) = b.game_prefix_path(&id) else {
        window.push_notification(
            Notification::warning(t("ui.prefix_backup.no_prefix_found")),
            cx,
        );
        return;
    };
    let display_name = b.game(&id).map(|g| g.title.clone());
    open_backup_prefix_dialog(prefix, display_name, window, cx);
}

/// Prompt for a `.tar.zst` prefix archive and open the restore/import dialog.
pub fn open_restore_prefix_picker(
    target_prefix: Option<PathBuf>,
    attach_game: Option<GameId>,
    window: &mut Window,
    cx: &mut App,
) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t("ui.prefix_backup.choose_archive_prompt")),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(mut paths))) = rx.await else {
                return;
            };
            let Some(archive) = paths.pop() else {
                return;
            };
            if let Err(e) = cx.update(|window, cx| {
                open_restore_prefix_dialog(archive, target_prefix, attach_game, window, cx);
            }) {
                tracing::debug!("open prefix restore dialog dropped: {e:#}");
            }
        })
        .detach();
}

/// Prompt for a `.tar.zst` archive and restore it into `id`'s prefix folder.
pub fn open_restore_game_prefix_picker(id: GameId, window: &mut Window, cx: &mut App) {
    let Some(target_prefix) = backend(cx).game_prefix_path(&id) else {
        window.push_notification(
            Notification::warning(t("ui.prefix_backup.no_prefix_found")),
            cx,
        );
        return;
    };
    let attach = (id.runner != Runner::Steam).then_some(id);
    open_restore_prefix_picker(Some(target_prefix), attach, window, cx);
}

/// Open the restore/import preview dialog directly for an already chosen archive.
pub fn open_restore_prefix_dialog(
    archive: PathBuf,
    target_prefix: Option<PathBuf>,
    attach_game: Option<GameId>,
    window: &mut Window,
    cx: &mut App,
) {
    let is_import = target_prefix.is_none();
    let dialog_view =
        cx.new(|cx| PrefixRestoreDialog::new(archive, target_prefix, attach_game, window, cx));
    let title = if is_import {
        t("ui.prefix_backup.import_title")
    } else {
        t("ui.prefix_backup.restore_title")
    };
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        dialog
            .title(modal_title_with_icon(
                IconName::ArchiveRestore,
                PillTone::Primary,
                title.clone(),
                cx,
            ))
            .w(clamped_modal_width(40.0, window))
            .overlay(true)
            .on_ok(|_, _, _| false)
            .child(dialog_view.clone())
    });
}

/// Open the snapshots & rollback dialog for an explicit prefix folder.
pub fn open_prefix_snapshots_dialog(
    prefix: PathBuf,
    display_name: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog_view = cx.new(|cx| PrefixSnapshotsDialog::new(prefix, display_name, window, cx));
    let title = t("ui.prefix_backup.snapshots_title");
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        dialog
            .title(modal_title_with_icon(
                IconName::Clock,
                PillTone::Primary,
                title.clone(),
                cx,
            ))
            .w(clamped_modal_width(40.0, window))
            .overlay(true)
            .on_ok(|_, _, _| false)
            .child(dialog_view.clone())
    });
}

/// Open the snapshots & rollback dialog for `id`'s resolved Wine/Proton prefix.
pub fn open_game_prefix_snapshots_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let Some(prefix) = b.game_prefix_path(&id) else {
        window.push_notification(
            Notification::warning(t("ui.prefix_backup.no_prefix_found")),
            cx,
        );
        return;
    };
    let display_name = b.game(&id).map(|g| g.title.clone());
    open_prefix_snapshots_dialog(prefix, display_name, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_filename_sanitizes_name() {
        assert_eq!(
            backup_filename("Cyberpunk 2077"),
            "irori-prefix-Cyberpunk 2077.tar.zst"
        );
        assert_eq!(backup_filename("///"), "irori-prefix-prefix.tar.zst");
    }
}
