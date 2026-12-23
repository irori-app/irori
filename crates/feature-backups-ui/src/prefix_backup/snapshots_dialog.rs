//! Modal view for listing, taking, deleting, and rolling back Wine/Proton
//! prefix snapshots.

use irori_services_backups::BackupsServiceExt as _;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window, div,
};
use irori_core::util::format_bytes;
use irori_services_backups::PrefixSnapshot;

use irori_ui::components::{
    ConfirmModalSpec, Pill, PillTone, clamped_modal_height, open_confirm_modal,
};
use irori_ui::i18n::t;
use irori_ui::state::{backend, run, run_infallible};
use irori_ui::style::max_h_scroll;
use irori_ui::theme::UiColors;

enum SnapshotsStage {
    Loading,
    Ready(Vec<PrefixSnapshot>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SnapshotOp {
    Restore,
    Delete,
}

pub(super) struct PrefixSnapshotsDialog {
    focus: FocusHandle,
    prefix: PathBuf,
    display_name: Option<String>,
    stage: SnapshotsStage,
    taking: bool,
    busy: Option<(String, SnapshotOp)>,
}

impl Focusable for PrefixSnapshotsDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn reason_label(reason: &str) -> SharedString {
    match reason {
        "winetricks" => t("ui.prefix_backup.snap_reason_winetricks"),
        "protontricks" => t("ui.prefix_backup.snap_reason_protontricks"),
        "wine_change" => t("ui.prefix_backup.snap_reason_wine_change"),
        "before_restore" => t("ui.prefix_backup.snap_reason_before_restore"),
        _ => t("ui.prefix_backup.snap_reason_manual"),
    }
}

fn format_when(rfc3339: &str) -> SharedString {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d · %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| rfc3339.to_string())
        .into()
}

impl PrefixSnapshotsDialog {
    pub(super) fn new(
        prefix: PathBuf,
        display_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            focus,
            prefix,
            display_name,
            stage: SnapshotsStage::Loading,
            taking: false,
            busy: None,
        };
        this.reload(window, cx);
        this
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let prefix = self.prefix.clone();
        let task = run_infallible(cx, async move { b.list_prefix_snapshots(&prefix).await });
        cx.spawn_in(window, async move |this, cx| {
            let Some(list) = task.await else {
                return;
            };
            if let Err(e) = this.update(cx, |this, cx| {
                this.stage = SnapshotsStage::Ready(list);
                cx.notify();
            }) {
                tracing::debug!("prefix snapshots dialog closed before load: {e:#}");
            }
        })
        .detach();
    }

    fn take_manual_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.taking || self.busy.is_some() {
            return;
        }
        self.taking = true;
        cx.notify();
        let b = backend(cx);
        let prefix = self.prefix.clone();
        let keep = b.settings.app().backups.prefix_snapshots_keep;
        let task = run(cx, async move {
            b.take_prefix_snapshot(&prefix, "manual", keep).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.taking = false;
                match res {
                    Ok(Some(_)) => {
                        window.push_notification(
                            Notification::success(t("ui.prefix_backup.snap_taken")),
                            cx,
                        );
                        this.reload(window, cx);
                    }
                    Ok(None) => {
                        window.push_notification(
                            Notification::warning(t("ui.prefix_backup.snap_skipped")),
                            cx,
                        );
                        cx.notify();
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("{err:#}"))
                                .title(t("ui.prefix_backup.snap_failed")),
                            cx,
                        );
                        cx.notify();
                    }
                }
            }) {
                tracing::debug!("prefix snapshots dialog closed after manual take: {e:#}");
            }
        })
        .detach();
    }

    fn restore_snapshot(
        &mut self,
        snapshot_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.taking || self.busy.is_some() {
            return;
        }
        self.busy = Some((snapshot_id.clone(), SnapshotOp::Restore));
        cx.notify();
        let b = backend(cx);
        let prefix = self.prefix.clone();
        let task = run(cx, async move {
            b.restore_prefix_snapshot(&prefix, &snapshot_id).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(_) => {
                        window.close_dialog(cx);
                        window.push_notification(
                            Notification::info(t("ui.prefix_backup.restore_started_body"))
                                .title(t("ui.prefix_backup.restore_started_title")),
                            cx,
                        );
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("{err:#}"))
                                .title(t("ui.prefix_backup.restore_start_failed")),
                            cx,
                        );
                        cx.notify();
                    }
                }
            }) {
                tracing::debug!("prefix snapshots dialog closed after restore: {e:#}");
            }
        })
        .detach();
    }

    fn request_delete_snapshot(
        &mut self,
        snapshot_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.taking || self.busy.is_some() {
            return;
        }
        let weak = cx.entity().downgrade();
        open_confirm_modal(
            ConfirmModalSpec::new(
                "prefix-snap-delete-confirm",
                IconName::Trash,
                t("ui.prefix_backup.snap_delete_confirm_title"),
                t("ui.prefix_backup.snap_delete_confirm_body"),
                t("ui.prefix_backup.cancel"),
                t("ui.prefix_backup.snap_delete"),
            )
            .danger(true),
            Rc::new(move |window, cx| {
                if let Err(e) = weak.update(cx, |this, cx| {
                    this.delete_snapshot(snapshot_id.clone(), window, cx);
                }) {
                    tracing::debug!("prefix snapshots dialog closed before delete confirm: {e:#}");
                }
            }),
            window,
            cx,
        );
    }

    fn delete_snapshot(
        &mut self,
        snapshot_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.taking || self.busy.is_some() {
            return;
        }
        self.busy = Some((snapshot_id.clone(), SnapshotOp::Delete));
        cx.notify();
        let b = backend(cx);
        let prefix = self.prefix.clone();
        let task = run(cx, async move {
            b.delete_prefix_snapshot(&prefix, &snapshot_id).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                if let Err(err) = res {
                    window.push_notification(
                        Notification::error(format!("{err:#}"))
                            .title(t("ui.prefix_backup.snap_delete_failed")),
                        cx,
                    );
                    cx.notify();
                } else {
                    this.reload(window, cx);
                }
            }) {
                tracing::debug!("prefix snapshots dialog closed after delete: {e:#}");
            }
        })
        .detach();
    }

    fn render_row(&self, ix: usize, snap: &PrefixSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let is_restoring = self
            .busy
            .as_ref()
            .is_some_and(|(id, op)| id == &snap.id && *op == SnapshotOp::Restore);
        let is_deleting = self
            .busy
            .as_ref()
            .is_some_and(|(id, op)| id == &snap.id && *op == SnapshotOp::Delete);
        let any_busy = self.taking || self.busy.is_some();
        let restore_id = snap.id.clone();
        let delete_id = snap.id.clone();
        let meta_line: SharedString = format!(
            "{} · {}",
            format_when(&snap.created),
            format_bytes(snap.archive_bytes)
        )
        .into();

        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2p5()
            .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .flex_wrap()
                            .items_center()
                            .child(Pill::tonal(reason_label(&snap.reason), PillTone::Primary))
                            .when_some(snap.arch.clone(), |row, arch| {
                                row.child(Pill::tonal(arch.into(), PillTone::Neutral))
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_xs()
                            .font_family(mono)
                            .text_color(c.muted)
                            .truncate()
                            .child(meta_line),
                    ),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        Button::new(ElementId::Name(format!("snap-restore-{ix}").into()))
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ArchiveRestore)
                            .loading(is_restoring)
                            .disabled(any_busy)
                            .label(t("ui.prefix_backup.snap_restore"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.restore_snapshot(restore_id.clone(), window, cx);
                            })),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("snap-delete-{ix}").into()))
                            .small()
                            .ghost()
                            .rounded_full()
                            .icon(IconName::Trash)
                            .loading(is_deleting)
                            .disabled(any_busy)
                            .tooltip(t("ui.prefix_backup.snap_delete"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_delete_snapshot(delete_id.clone(), window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for PrefixSnapshotsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let header_name: SharedString = self
            .display_name
            .clone()
            .or_else(|| {
                self.prefix
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| self.prefix.display().to_string())
            .into();
        let path_text: SharedString = self.prefix.display().to_string().into();

        let body = match &self.stage {
            SnapshotsStage::Loading => h_flex()
                .items_center()
                .justify_center()
                .gap_2()
                .py_6()
                .child(Spinner::new().small())
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("ui.prefix_backup.snap_loading")),
                )
                .into_any_element(),
            SnapshotsStage::Ready(list) if list.is_empty() => v_flex()
                .w_full()
                .items_center()
                .gap_1()
                .py_6()
                .child(Icon::new(IconName::Clock).text_color(c.muted))
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("ui.prefix_backup.snap_empty")),
                )
                .into_any_element(),
            SnapshotsStage::Ready(list) => {
                let rows = v_flex()
                    .w_full()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(c.hairline)
                    .overflow_hidden()
                    .children(
                        list.iter()
                            .enumerate()
                            .map(|(ix, s)| self.render_row(ix, s, cx)),
                    );
                max_h_scroll(
                    "prefix-snapshots-scroll",
                    clamped_modal_height(20.0, window),
                    rows,
                )
                .into_any_element()
            }
        };

        v_flex()
            .track_focus(&self.focus)
            .w_full()
            .min_w_0()
            .gap_3()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_sm()
                            .font_semibold()
                            .truncate()
                            .child(header_name),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_xs()
                            .font_family(mono)
                            .text_color(c.muted)
                            .truncate()
                            .child(path_text),
                    ),
            )
            .child(body)
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("prefix-snap-take")
                            .outline()
                            .rounded_full()
                            .icon(IconName::Clock)
                            .loading(self.taking)
                            .disabled(self.taking || self.busy.is_some())
                            .label(t("ui.prefix_backup.snap_take_now"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.take_manual_snapshot(window, cx);
                            })),
                    )
                    .child(
                        Button::new("prefix-snap-close")
                            .ghost()
                            .rounded_full()
                            .label(t("ui.prefix_backup.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
