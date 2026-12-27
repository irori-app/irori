//! Async apply, restore, re-apply, and anti-cheat confirmation actions for
//! `HexPatchesPanel`.

use irori_services_media_tuning::MediaTuningServiceExt as _;
use std::fmt::Display;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, SharedString, Window};
use irori_services_media_tuning::hex_patch::{HexApplyRequest, HexPatchMode, parse_offset};
use irori_ui::i18n::{t, t_args};
use irori_ui::{BackendTask, backend};

use irori_ui::settings_widgets::{ConfirmDialogSpec, open_confirm_dialog};

use super::{BusyOp, CustomMode, HexPatchesPanel, LoadState};

pub(super) enum BackupAction {
    Restore(PathBuf),
    RestoreAll,
    Dismiss(PathBuf),
    Reapply(PathBuf),
}

impl HexPatchesPanel {
    pub(super) fn request_apply_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.preview_current(cx) {
            return;
        }
        let Some(target) = self.selected_target.clone() else {
            return;
        };
        let label = self.label_input.read(cx).value().trim().to_string();
        let replace = self.replace_input.read(cx).value().to_string();
        let req = match self.custom_mode {
            CustomMode::FindReplace => {
                let find = self.find_input.read(cx).value().to_string();
                let mut selected: Vec<u64> = self.selected_offsets.iter().copied().collect();
                selected.sort_unstable();
                HexApplyRequest {
                    target,
                    label,
                    mode: HexPatchMode::FindReplace { find, replace },
                    selected_offsets: selected,
                }
            }
            CustomMode::AtOffset => {
                let Ok(offset) = parse_offset(&self.offset_input.read(cx).value()) else {
                    return;
                };
                HexApplyRequest {
                    target,
                    label,
                    mode: HexPatchMode::AtOffset { offset, replace },
                    selected_offsets: Vec::new(),
                }
            }
        };
        self.confirm_or_apply(req, window, cx);
    }

    fn confirm_or_apply(
        &mut self,
        req: HexApplyRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let LoadState::Ready(status) = &self.load else {
            return;
        };
        let ac = status.anticheat.join(", ");
        let file = req
            .target
            .strip_prefix(&status.game_root)
            .unwrap_or(&req.target)
            .display();
        let count = req.selected_offsets.len().max(1);
        let action = if count == 1 {
            t("settings.hex.custom.apply_one")
        } else {
            t_args(
                "settings.hex.custom.apply_many",
                &[("count", &count.to_string())],
            )
        };
        let (id_prefix, title, message, confirm_label) = if ac.is_empty() {
            (
                "hex-apply",
                t("settings.hex.custom.apply"),
                t("settings.hex.backup.footer"),
                t("settings.hex.custom.apply"),
            )
        } else {
            (
                "hex-anticheat",
                t("settings.hex.anticheat.title"),
                t_args("settings.hex.anticheat.body", &[("anticheat", &ac)]),
                t("settings.hex.anticheat.confirm"),
            )
        };
        let this = cx.weak_entity();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix,
                icon: IconName::TriangleAlert,
                title,
                description: format!("{file} · {action}\n\n{message}").into(),
                confirm_label,
                danger: !ac.is_empty(),
            },
            move |window, cx| {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |this, cx| {
                        if this.preview_current(cx)
                            && this.selected_target.as_ref() == Some(&req.target)
                        {
                            this.apply_now(req.clone(), window, cx)
                        }
                    });
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn request_backup_action(
        &mut self,
        action: BackupAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let LoadState::Ready(status) = &self.load else {
            return;
        };
        let (id_prefix, title, message, targets) = match &action {
            BackupAction::Restore(path) => (
                "hex-restore",
                t("settings.hex.backup.restore"),
                t("settings.hex.backup.confirm"),
                vec![path],
            ),
            BackupAction::RestoreAll => (
                "hex-restore-all",
                t("settings.hex.backup.restore_all"),
                t("settings.hex.backup.confirm"),
                status
                    .entries
                    .iter()
                    .filter(|e| super::has_restorable_backup(e))
                    .map(|e| &e.entry.abs_path)
                    .collect(),
            ),
            BackupAction::Dismiss(path) => (
                "hex-dismiss",
                t("settings.hex.updated.dismiss"),
                t("settings.hex.updated.confirm"),
                vec![path],
            ),
            BackupAction::Reapply(path) if status.anticheat.is_empty() => {
                return self.reapply_file(path.clone(), window, cx);
            }
            BackupAction::Reapply(path) => (
                "hex-reapply",
                t("settings.hex.updated.reapply"),
                t_args(
                    "settings.hex.anticheat.body",
                    &[("anticheat", &status.anticheat.join(", "))],
                ),
                vec![path],
            ),
        };
        if targets.is_empty() {
            return;
        }
        let files = targets
            .into_iter()
            .map(|path| {
                path.strip_prefix(&status.game_root)
                    .unwrap_or(path)
                    .display()
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join(", ");
        let this = cx.weak_entity();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix,
                icon: IconName::TriangleAlert,
                title: title.clone(),
                description: format!("{message}\n\n{files}").into(),
                confirm_label: title,
                danger: true,
            },
            move |w, cx| {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |this, cx| match &action {
                        BackupAction::Restore(path) => this.restore_file(path.clone(), w, cx),
                        BackupAction::RestoreAll => this.restore_all(w, cx),
                        BackupAction::Dismiss(path) => this.dismiss_external(path.clone(), w, cx),
                        BackupAction::Reapply(path) => this.reapply_file(path.clone(), w, cx),
                    });
                }
            },
            window,
            cx,
        );
    }

    fn run_op<T: 'static, E: Display + 'static>(
        &mut self,
        op: BusyOp,
        task: BackendTask<Result<T, E>>,
        err_title: SharedString,
        success_msg: impl FnOnce(T) -> SharedString + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = Some(op);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match result {
                    Ok(val) => {
                        window.push_notification(Notification::success(success_msg(val)), cx);
                        this.clear_preview_state();
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}")).title(err_title),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn apply_now(&mut self, req: HexApplyRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.hex_patch_apply(&id, req).await });
        self.run_op(
            BusyOp::Applying,
            task,
            t("settings.hex.notice.apply_failed"),
            |status| {
                t_args(
                    "settings.hex.notice.applied",
                    &[("file", &status.entry.rel_path)],
                )
            },
            window,
            cx,
        );
    }

    pub(super) fn restore_file(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.hex_patch_restore(&id, target).await });
        self.run_op(
            BusyOp::Restoring,
            task,
            t("settings.hex.notice.restore_failed"),
            |()| t("settings.hex.notice.restored"),
            window,
            cx,
        );
    }

    pub(super) fn restore_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.hex_patch_restore_all(&id).await });
        self.run_op(
            BusyOp::Restoring,
            task,
            t("settings.hex.notice.restore_failed"),
            |count| {
                if count == 1 {
                    t("settings.hex.notice.restored_all_one")
                } else {
                    t_args(
                        "settings.hex.notice.restored_all",
                        &[("count", &count.to_string())],
                    )
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn reapply_file(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.hex_patch_reapply(&id, target).await });
        self.run_op(
            BusyOp::Reapplying,
            task,
            t("settings.hex.notice.apply_failed"),
            |report| {
                let args = [
                    ("applied", report.applied.to_string()),
                    ("skipped", report.skipped.len().to_string()),
                ];
                let pairs = [
                    (args[0].0, args[0].1.as_str()),
                    (args[1].0, args[1].1.as_str()),
                ];
                if report.applied == 1 {
                    t_args("settings.hex.notice.reapplied_one", &pairs)
                } else {
                    t_args("settings.hex.notice.reapplied", &pairs)
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn dismiss_external(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            b.hex_patch_dismiss_external(&id, target).await
        });
        self.busy = Some(BusyOp::Dismissing);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match result {
                    Ok(()) => {
                        this.clear_preview_state();
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.hex.updated.dismiss")),
                            cx,
                        );
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }
}
