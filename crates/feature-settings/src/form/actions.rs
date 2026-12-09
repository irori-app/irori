use std::path::PathBuf;

use anyhow::Context as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, Task, Window};
use irori_core::Paths;
use irori_core::settings::AppSettings;
use irori_ui::backend;
use irori_ui::i18n::t;

use crate::registry::ActionKind;

use super::SettingsForm;

/// Resolve a user-entered directory path, expanding a leading `~` or `~/`.
pub(super) fn resolve_directory_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("~\\") {
        return Some(irori_core::paths::expand_home(&format!("~/{rest}")));
    }
    Some(irori_core::paths::expand_home(trimmed))
}

/// Open Irori's settings directory in the system file manager, creating it if
/// needed.
pub(crate) fn open_config_folder(window: &mut Window, cx: &mut App) {
    let dir = Paths::get().config.clone();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        window.push_notification(
            Notification::error(format!("{e}")).title(t("settings.error.config_folder")),
            cx,
        );
        return;
    }
    cx.open_with_system(&dir);
}

/// Open an already-configured directory in the system file manager, notifying
/// if the path does not exist yet.
pub(crate) fn open_existing_directory(raw: &str, window: &mut Window, cx: &mut App) {
    let Some(dir) = resolve_directory_path(raw) else {
        return;
    };
    if !dir.is_dir() {
        window.push_notification(
            Notification::error(dir.display().to_string())
                .title(t("settings.error.folder_missing")),
            cx,
        );
        return;
    }
    cx.open_with_system(&dir);
}

impl SettingsForm {
    // ---- actions ----

    pub(super) fn run_action(
        &mut self,
        action: ActionKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ActionKind::ResetSettings => {
                let weak = cx.entity().downgrade();
                window.open_alert_dialog(cx, move |alert, _, _| {
                    let weak = weak.clone();
                    alert
                        .title(t("settings.reset_settings.title"))
                        .description(t("settings.reset_settings.description"))
                        .show_cancel(true)
                        .cancel_text(t("settings.common.cancel"))
                        .ok_text(t("settings.reset_settings.confirm"))
                        .ok_variant(ButtonVariant::Danger)
                        .on_ok(move |_, window, cx| {
                            weak.update(cx, |this, cx| this.reset_settings(window, cx))
                                .ok();
                            true
                        })
                });
            }
            ActionKind::OpenWindowsFiles => self.open_windows_files(window, cx),
        }
    }

    fn open_windows_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let action = ActionKind::OpenWindowsFiles;
        self.busy.insert(action);
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.open_windows_files_by_default().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&action);
                let note = match result {
                    Ok(()) => Notification::success(t("settings.windows_files.done")),
                    Err(e) => Notification::error(format!("{e:#}"))
                        .title(t("settings.windows_files.failed")),
                };
                window.push_notification(note, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn reset_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.busy.insert(ActionKind::ResetSettings);
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            // Both calls write files synchronously.
            let b_sync = b.clone();
            irori_core::task::spawn_blocking(move || {
                b_sync.settings.replace_app(AppSettings::default());
                b_sync.settings.reset_all_games();
            })
            .await
            .context("resetting settings")?;
            b.set_steamgrid_api_key(None).await?;
            b.set_github_api_token(None).await
        });
        self.finish_action(
            ActionKind::ResetSettings,
            task,
            "settings.reset_settings.done",
            window,
            cx,
        );
    }

    fn finish_action(
        &mut self,
        action: ActionKind,
        task: Task<anyhow::Result<()>>,
        success_key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&action);
                match result {
                    Ok(()) => {
                        window.push_notification(Notification::success(t(success_key)), cx);
                        if action == ActionKind::ResetSettings {
                            irori_ui::theme::apply(
                                &backend(cx).settings.app().ui,
                                Some(window),
                                cx,
                            );
                            this.reload(window, cx);
                        }
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("settings.error.generic")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}
