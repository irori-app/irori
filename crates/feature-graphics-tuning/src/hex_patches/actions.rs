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

impl HexPatchesPanel {
    pub(super) fn request_apply_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let anticheat = match &self.load {
            LoadState::Ready(s) if !s.anticheat.is_empty() => Some(s.anticheat.join(", ")),
            _ => None,
        };
        if let Some(ac) = anticheat {
            let this = cx.entity().downgrade();
            open_confirm_dialog(
                ConfirmDialogSpec {
                    id_prefix: "hex-anticheat",
                    icon: IconName::TriangleAlert,
                    title: t("settings.hex.anticheat.title"),
                    description: t_args("settings.hex.anticheat.body", &[("anticheat", &ac)]),
                    confirm_label: t("settings.hex.anticheat.confirm"),
                    danger: true,
                },
                move |window, cx| {
                    this.update(cx, |this, cx| this.apply_now(req.clone(), window, cx))
                        .ok();
                },
                window,
                cx,
            );
            return;
        }
        self.apply_now(req, window, cx);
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
        cx.spawn_in(window, async move |this, cx| {
            let _ = task.await;
            this.update_in(cx, |this, window, cx| this.reload(window, cx))
                .ok();
        })
        .detach();
    }
}
