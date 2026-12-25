use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, ClipboardItem, Context, Window};
use irori_core::crash::redact_home_paths;
use irori_extras::logs as log_uploads;

use super::LogViewer;
use crate::backend;
use crate::fix::{self, CardAction};
use crate::game_log::build_issue_bundle;
use crate::i18n::{t, t_args};

/// Ensure `dir` exists off the UI thread and open it in the system file manager,
/// showing an error notification titled `err_title` on failure.
pub fn open_folder_async(
    dir: std::path::PathBuf,
    err_title: gpui_kit::SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let create_dir = dir.clone();
    let task = crate::run(cx, async move {
        tokio::fs::create_dir_all(&create_dir).await?;
        Ok(())
    });
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            if let Err(update_err) = cx.update(|window, cx| match res {
                Ok(()) => cx.open_with_system(&dir),
                Err(e) => window
                    .push_notification(Notification::error(format!("{e:#}")).title(err_title), cx),
            }) {
                tracing::debug!("open_folder_async window gone: {update_err:#}");
            }
        })
        .detach();
}

impl LogViewer {
    pub fn toggle_write_logs(&mut self, enable: bool, cx: &mut Context<Self>) {
        let disable = !enable;
        backend(cx)
            .settings
            .update_app(|s| s.disable_logs = disable);
        cx.notify();
    }

    pub fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text: String = self
            .rows
            .iter()
            .filter_map(|r| self.lines.get(r.entry_idx))
            .map(|l| self.redact(&l.raw))
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        window.push_notification(
            Notification::success(t_args(
                "ui.logs.copied_lines",
                &[("count", &self.rows.len().to_string())],
            )),
            cx,
        );
    }

    pub(super) fn copy_context_snippet(
        &self,
        row_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.rows.get(row_idx) else {
            return;
        };
        let start = row.entry_idx.saturating_sub(2);
        let end = (row.entry_idx + 2).min(self.lines.len().saturating_sub(1));
        let body = self.lines[start..=end]
            .iter()
            .map(|l| self.redact(&l.raw))
            .collect::<Vec<_>>()
            .join("\n");
        let fenced = format!("```text\n{body}\n```");
        cx.write_to_clipboard(ClipboardItem::new_string(fenced));
        window.push_notification(Notification::success(t("ui.logs.snippet_copied")), cx);
    }

    pub fn open_in_editor(&self, window: &mut Window, cx: &mut App) {
        if self.path.exists() {
            cx.open_with_system(&self.path);
        } else {
            window.push_notification(Notification::info(t("ui.logs.empty_title")), cx);
        }
    }

    pub fn open_logs_folder(window: &mut Window, cx: &mut App) {
        open_folder_async(
            irori_core::Paths::get().logs_dir(),
            t("ui.logs.open_folder_failed"),
            window,
            cx,
        );
    }

    pub(super) fn load_uploads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.upload_name.clone() else {
            self.uploads.clear();
            return;
        };
        let task = crate::run(cx, async move { log_uploads::list_uploaded().await });
        cx.spawn_in(window, async move |this, cx| {
            let uploads = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.uploads = uploads
                    .into_iter()
                    .filter(|u| u.name == name.as_ref())
                    .collect();
                cx.notify();
            });
        })
        .detach();
    }

    pub fn confirm_upload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_upload() {
            return;
        }
        let weak = cx.entity().downgrade();
        let desc = t_args(
            "ui.logs.upload_description_redacted",
            &[("days", &log_uploads::EXPIRY_DAYS.to_string())],
        );
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak = weak.clone();
            alert
                .title(t("ui.logs.upload_title"))
                .description(desc.clone())
                .show_cancel(true)
                .cancel_text(t("ui.backups.cancel"))
                .ok_text(t("ui.logs.upload_confirm"))
                .on_ok(move |_, window, cx| {
                    let weak = weak.clone();
                    let handle = window.window_handle();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            let _ = weak.update(cx, |this, cx| this.upload(window, cx));
                        });
                    });
                    true
                })
        });
    }

    fn upload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.upload_name.clone() else {
            return;
        };
        if self.uploading {
            return;
        }
        self.uploading = true;
        let path = self.path.clone();
        let home = self.home_dir.clone();
        let task = crate::run(cx, async move {
            let truncated = tokio::fs::metadata(&path)
                .await
                .is_ok_and(|m| m.len() > log_uploads::MAX_UPLOAD_BYTES);
            let raw = log_uploads::read_tail(&path, log_uploads::MAX_UPLOAD_BYTES).await?;
            let redacted = redact_home_paths(&raw, home.as_deref());
            let content =
                irori_services::DiagnosticEnv::current().ensure_upload_header(&redacted, truncated);
            log_uploads::upload_text(&content, name.as_ref()).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.uploading = false;
                match result {
                    Ok(log) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(log.url.clone()));
                        window.push_notification(
                            Notification::success(t_args(
                                "ui.logs.upload_link_copied",
                                &[("url", &log.url)],
                            ))
                            .title(t("ui.logs.upload_done")),
                            cx,
                        );
                        this.uploads.insert(0, log);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("ui.logs.upload_failed")),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn forget_upload(&mut self, token: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.deleting_uploads.insert(token.clone()) {
            return;
        }
        cx.notify();
        let task = crate::run(cx, {
            let token = token.clone();
            async move { log_uploads::delete_uploaded(&token).await }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.deleting_uploads.remove(&token);
                match result {
                    Ok(_) => this.uploads.retain(|u| u.delete_token != token),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("ui.logs.upload_delete_failed")),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn reset_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter = crate::game_log::LevelFilter::All;
        self.filter_user_picked = true;
        self.hide_noise = false;
        self.expanded_row = None;
        self.query.update(cx, |s, cx| s.set_value("", window, cx));
        self.refilter(cx);
    }

    /// Copy a sanitized, paste-ready diagnostic report (`Share` button).
    pub fn copy_bug_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_copy() {
            return;
        }
        let title = self
            .options
            .game_id
            .as_ref()
            .and_then(|id| backend(cx).game(id))
            .map(|g| g.title.clone());
        let findings: Vec<String> = self
            .diagnosis
            .as_ref()
            .map(|d| {
                d.findings
                    .iter()
                    .map(|f| {
                        f.line()
                            .map(|l| format!("{:?}: {l}", f.hint))
                            .unwrap_or_else(|| format!("{:?}", f.hint))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let report = build_issue_bundle(
            &irori_services::DiagnosticEnv::current(),
            title.as_deref(),
            self.launch_summary.runtime.as_deref(),
            &findings,
            &self.lines,
            &self.rows,
            self.home_dir.as_deref(),
        );
        cx.write_to_clipboard(ClipboardItem::new_string(report));
        self.copied_report = true;
        window.push_notification(Notification::success(t("ui.logs.report_copied")), cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                this.copied_report = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn cancel_fix(&mut self, cx: &mut Context<Self>) {
        self.fix_task = None;
        self.applying_fix = false;
        cx.notify();
    }

    pub(super) fn run_card_action(
        &mut self,
        action: CardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.options.game_id.clone() else {
            return;
        };
        if self.applying_fix || action.is_none() {
            return;
        }
        self.applying_fix = true;
        cx.notify();
        let task = fix::run_fix(id, action, window, cx);
        self.fix_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.applying_fix = false;
                this.fix_task = None;
                match res {
                    Ok(saved) => {
                        if let Some(u) = saved
                            && !u.is_empty()
                        {
                            this.last_undo = Some(u);
                        }
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}")).title(t("ui.logs.fix_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn undo_last_fix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(id), Some(saved)) = (self.options.game_id.clone(), self.last_undo.take()) else {
            return;
        };
        fix::undo(&id, saved, cx);
        window.push_notification(Notification::info(t("ui.diagnostics.undone_toast")), cx);
        cx.notify();
    }
}
