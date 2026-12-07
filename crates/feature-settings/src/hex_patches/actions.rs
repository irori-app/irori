//! Async apply, restore, re-apply, and anti-cheat confirmation actions for
//! `HexPatchesPanel`.

use std::path::PathBuf;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use irori_services::hex_patch::{HexApplyRequest, HexPatchMode, parse_offset};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::{BusyOp, CustomMode, HexPatchesPanel, LoadState, OffsetPreviewState, ScanState};

impl HexPatchesPanel {
    pub(super) fn request_apply_aspect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.selected_target.clone() else {
            return;
        };
        let Some((w, h)) = self.target_aspect_dims(cx) else {
            return;
        };
        let find = self.aspect_base.find_hex();
        let Ok(replace) = self.aspect_base.replace_hex(w, h) else {
            return;
        };
        let req = HexApplyRequest {
            target,
            label: format!("Aspect ratio {w}×{h}"),
            mode: HexPatchMode::FindReplace { find, replace },
            selected_offsets: Vec::new(),
        };
        self.confirm_or_apply(req, window, cx);
    }

    pub(super) fn request_apply_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.selected_target.clone() else {
            return;
        };
        let label = self.label_input.read(cx).value().trim().to_string();
        let req = match self.custom_mode {
            CustomMode::FindReplace => {
                let find = self.find_input.read(cx).value().to_string();
                let replace = self.replace_input.read(cx).value().to_string();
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
                let offset_hex = self.offset_input.read(cx).value().to_string();
                let Ok(offset) = parse_offset(&offset_hex) else {
                    return;
                };
                let replace = self.replace_input.read(cx).value().to_string();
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
            window.open_alert_dialog(cx, move |alert, _, _| {
                let this = this.clone();
                let req = req.clone();
                alert
                    .title(t("settings.hex.anticheat.title"))
                    .description(t_args("settings.hex.anticheat.body", &[("anticheat", &ac)]))
                    .show_cancel(true)
                    .cancel_text(t("settings.common.cancel"))
                    .ok_text(t("settings.hex.anticheat.confirm"))
                    .ok_variant(ButtonVariant::Danger)
                    .on_ok(move |_, window, cx| {
                        this.update(cx, |this, cx| this.apply_now(req.clone(), window, cx))
                            .ok();
                        true
                    })
            });
            return;
        }
        self.apply_now(req, window, cx);
    }

    fn apply_now(&mut self, req: HexApplyRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(BusyOp::Applying);
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.hex_patch_apply(&id, req).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match result {
                    Ok(status) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.hex.notice.applied",
                                &[("file", &status.entry.rel_path)],
                            )),
                            cx,
                        );
                        this.custom_scan = ScanState::Idle;
                        this.selected_offsets.clear();
                        this.offset_preview = OffsetPreviewState::Idle;
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.hex.notice.apply_failed")),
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

    pub(super) fn restore_file(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(BusyOp::Restoring);
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.hex_patch_restore(&id, target).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match result {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(t("settings.hex.notice.restored")),
                            cx,
                        );
                        this.custom_scan = ScanState::Idle;
                        this.offset_preview = OffsetPreviewState::Idle;
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.hex.notice.restore_failed")),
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

    pub(super) fn restore_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(BusyOp::Restoring);
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.hex_patch_restore_all(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match result {
                    Ok(count) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.hex.notice.restored_all",
                                &[("count", &count.to_string())],
                            )),
                            cx,
                        );
                        this.custom_scan = ScanState::Idle;
                        this.offset_preview = OffsetPreviewState::Idle;
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.hex.notice.restore_failed")),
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

    pub(super) fn reapply_file(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(BusyOp::Reapplying);
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.hex_patch_reapply(&id, target).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match result {
                    Ok(report) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.hex.notice.reapplied",
                                &[
                                    ("applied", &report.applied.to_string()),
                                    ("skipped", &report.skipped.len().to_string()),
                                ],
                            )),
                            cx,
                        );
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.hex.notice.apply_failed")),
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

    pub(super) fn dismiss_external(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.hex_patch_dismiss_external(&id, target).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let _ = task.await;
            this.update_in(cx, |this, window, cx| {
                this.reload(window, cx);
            })
            .ok();
        })
        .detach();
    }
}
