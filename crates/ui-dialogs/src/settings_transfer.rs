//! Shared per-game settings export, import, and copy dialogs and menu helpers.
//!
//! Used by the Game Page (`⋯` menu), Library context menu, and Library bulk
//! action bar so every entry point shares the exact same preview, filtering,
//! and 1-click Undo flow.

mod dialog;
mod format;
mod preview;

pub use format::{format_setting_value, setting_key_label};

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, AppContext as _, ParentElement as _, PathPromptOptions, SharedString, Window};
use irori_core::GameId;
use irori_services::{Backend, GameSettingsExport};

use irori_ui::components::{PillTone, clamped_modal_width, modal_title_with_icon};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::{backend, run};

use dialog::SettingsTransferDialog;

/// Default directory for file save dialogs (no blocking FS checks on UI thread).
fn default_save_dir() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
}

/// Suggested filename for exporting a game's settings as JSON.
pub fn export_filename(title: &str) -> String {
    let clean = irori_core::paths::sanitize(title);
    let stem = if clean.trim_matches(['_', ' ', '.']).is_empty() {
        "game".to_string()
    } else {
        clean
    };
    format!("irori-settings-{stem}.json")
}

/// Label for the shared settings transfer submenu.
pub fn submenu_label() -> SharedString {
    t("ui.settings_transfer.menu.title")
}

/// Append Export / Import / Copy settings menu items for one game.
pub fn menu_items(menu: PopupMenu, id: &GameId) -> PopupMenu {
    let export_id = id.clone();
    let import_id = id.clone();
    let copy_id = id.clone();
    menu.item(
        PopupMenuItem::new(t("ui.settings_transfer.menu.export"))
            .icon(IconName::Upload)
            .on_click(move |_, window, cx| export_game_settings(export_id.clone(), window, cx)),
    )
    .item(
        PopupMenuItem::new(t("ui.settings_transfer.menu.import"))
            .icon(IconName::Download)
            .on_click(move |_, window, cx| {
                import_game_settings(vec![import_id.clone()], window, cx)
            }),
    )
    .item(
        PopupMenuItem::new(t("ui.settings_transfer.menu.copy_from"))
            .icon(IconName::Copy)
            .on_click(move |_, window, cx| {
                copy_game_settings_from(vec![copy_id.clone()], window, cx)
            }),
    )
}

/// Append Import / Copy settings menu items for one or more selected games.
pub fn bulk_menu_items(menu: PopupMenu, ids: Vec<GameId>) -> PopupMenu {
    let import_ids = ids.clone();
    menu.item(
        PopupMenuItem::new(t("ui.settings_transfer.menu.import"))
            .icon(IconName::Download)
            .on_click(move |_, window, cx| import_game_settings(import_ids.clone(), window, cx)),
    )
    .item(
        PopupMenuItem::new(t("ui.settings_transfer.menu.copy_from"))
            .icon(IconName::Copy)
            .on_click(move |_, window, cx| copy_game_settings_from(ids.clone(), window, cx)),
    )
}

/// Prompt for a destination path and write one game's settings overrides as JSON.
pub fn export_game_settings(id: GameId, window: &mut Window, cx: &mut App) {
    let title = backend(cx)
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let name = export_filename(&title);
    let rx = cx.prompt_for_new_path(&default_save_dir(), Some(&name));
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(path))) = rx.await else {
                return;
            };
            let task = cx.update(|_, cx| {
                let b = backend(cx);
                let id = id.clone();
                run(cx, async move {
                    let b2 = b.clone();
                    b.spawn_blocking(move || b2.write_game_settings(&id, &path))
                        .await?
                })
            });
            let Ok(task) = task else {
                return;
            };
            let result = task.await;
            if let Err(e) = cx.update(|window, cx| match result {
                Ok(0) => window.push_notification(
                    Notification::info(t_args(
                        "ui.settings_transfer.exported_empty",
                        &[("title", &title)],
                    )),
                    cx,
                ),
                Ok(1) => window.push_notification(
                    Notification::success(t_args(
                        "ui.settings_transfer.exported_one",
                        &[("title", &title)],
                    )),
                    cx,
                ),
                Ok(count) => window.push_notification(
                    Notification::success(t_args(
                        "ui.settings_transfer.exported_other",
                        &[("title", &title), ("count", &count.to_string())],
                    )),
                    cx,
                ),
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}"))
                        .title(t("ui.settings_transfer.export_failed")),
                    cx,
                ),
            }) {
                tracing::debug!("export settings notification dropped: {e:#}");
            }
        })
        .detach();
}

/// Prompt for a settings JSON file, compute per-game diffs, and open the preview dialog.
pub fn import_game_settings(targets: Vec<GameId>, window: &mut Window, cx: &mut App) {
    if targets.is_empty() {
        return;
    }
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t("ui.settings_transfer.choose_file_prompt")),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(mut paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.pop() else {
                return;
            };
            let read_task = cx.update(|_, cx| {
                let b = backend(cx);
                let path = path.clone();
                run(cx, async move {
                    b.spawn_blocking(move || Backend::read_game_settings(&path))
                        .await?
                })
            });
            let Ok(read_task) = read_task else {
                return;
            };
            let export = match read_task.await {
                Ok(export) => export,
                Err(e) => {
                    if let Err(err) = cx.update(|window, cx| {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("ui.settings_transfer.read_failed")),
                            cx,
                        );
                    }) {
                        tracing::debug!("read settings error notification dropped: {err:#}");
                    }
                    return;
                }
            };
            let source_label = export
                .source_title
                .clone()
                .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default();
            if let Err(e) = cx.update(|window, cx| {
                open_preview_dialog(targets, source_label, export, window, cx);
            }) {
                tracing::debug!("open import preview dialog dropped: {e:#}");
            }
        })
        .detach();
}

/// Open the "Copy settings from…" picker dialog for `targets`.
pub fn copy_game_settings_from(targets: Vec<GameId>, window: &mut Window, cx: &mut App) {
    if targets.is_empty() {
        return;
    }
    let dialog_view = cx.new(|cx| SettingsTransferDialog::new_copy_picker(targets, window, cx));
    let title = t("ui.settings_transfer.copy_title");
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        dialog
            .title(modal_title_with_icon(
                IconName::Copy,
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

/// Open the preview dialog directly for an already-loaded [`GameSettingsExport`].
pub fn open_preview_dialog(
    targets: Vec<GameId>,
    source_label: String,
    export: GameSettingsExport,
    window: &mut Window,
    cx: &mut App,
) {
    if targets.is_empty() {
        return;
    }
    let dialog_view = cx.new(|cx| {
        SettingsTransferDialog::new_import_preview(targets, source_label, export, window, cx)
    });
    let title = t("ui.settings_transfer.import_title");
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        dialog
            .title(modal_title_with_icon(
                IconName::Download,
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

#[cfg(test)]
mod tests {
    use super::*;
    use dialog::filter_copy_sources;
    use irori_core::Runner;
    use irori_services::CopySourceGame;

    #[test]
    fn export_filename_sanitizes_title() {
        assert_eq!(export_filename("Hades II"), "irori-settings-Hades II.json");
        assert_eq!(export_filename("///"), "irori-settings-game.json");
    }

    #[test]
    fn filter_copy_sources_matches_case_insensitively() {
        let list = vec![
            CopySourceGame {
                id: GameId::new(Runner::Gog, "1"),
                title: "Cyberpunk 2077".into(),
                override_count: 4,
            },
            CopySourceGame {
                id: GameId::new(Runner::Gog, "2"),
                title: "Hades".into(),
                override_count: 2,
            },
        ];
        assert_eq!(filter_copy_sources(&list, "").len(), 2);
        let filtered = filter_copy_sources(&list, "hades");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].title, "Hades");
    }
}
