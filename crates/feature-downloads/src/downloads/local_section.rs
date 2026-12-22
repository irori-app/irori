//! Local long-running tasks (Wine/Proton prefix backup, restore, and
//! snapshots) rendered in [`DownloadsView`] with live progress and cancel.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_services::{LocalTask, LocalTaskKind, LocalTaskState};
use irori_ui::components::{Pill, PillTone, SectionTitle};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::tooltip;
use irori_ui::{backend, models};

use super::{DownloadsView, list_card, list_row};
use crate::common::cap_icon_btn;

impl DownloadsView {
    pub(super) fn render_local_tasks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let snap = models(cx).downloads.read(cx).local_tasks.clone();
        if snap.active.is_empty() && snap.finished.is_empty() {
            return None;
        }
        let rows: Vec<AnyElement> = snap
            .active
            .iter()
            .chain(snap.finished.iter())
            .enumerate()
            .map(|(ix, task)| render_local_task_row(ix, task, cx))
            .collect();
        let active_count = snap.active.len();
        let muted = cx.theme().muted_foreground;
        let mut title = SectionTitle::new(t("manage.downloads.local.title"));
        if active_count > 0 {
            title = title.trailing(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(active_count.to_string()),
            );
        }
        Some(
            v_flex()
                .w_full()
                .gap_2p5()
                .child(super::section_header(title))
                .child(list_card(cx).children(rows))
                .into_any_element(),
        )
    }
}

fn render_local_task_row(ix: usize, task: &LocalTask, cx: &gpui_kit::App) -> AnyElement {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();
    let icon = match task.kind {
        LocalTaskKind::PrefixRestore | LocalTaskKind::LibraryRestore => IconName::ArchiveRestore,
        LocalTaskKind::PrefixBackup
        | LocalTaskKind::PrefixSnapshot
        | LocalTaskKind::LibraryBackup => IconName::FileArchive,
    };
    let kind_label = local_task_kind_label(task.kind);
    let is_running = task.state == LocalTaskState::Running;
    let id = task.id;
    let failed_error = (task.state == LocalTaskState::Failed)
        .then(|| task.error.clone())
        .flatten();

    let subtitle: SharedString = match task.state {
        LocalTaskState::Running => {
            if task.bytes_total > 0 {
                let pct = task.percent.unwrap_or(0);
                format!(
                    "{kind_label} · {} / {} ({pct}%)",
                    format_bytes(task.bytes_done),
                    format_bytes(task.bytes_total),
                )
                .into()
            } else {
                kind_label
            }
        }
        LocalTaskState::Done | LocalTaskState::Canceled => kind_label,
        LocalTaskState::Failed => failed_error
            .clone()
            .map(SharedString::from)
            .unwrap_or(kind_label),
    };

    let status_pill: Option<AnyElement> = match task.state {
        LocalTaskState::Running => None,
        LocalTaskState::Done => Some(
            Pill::tonal(t("manage.downloads.local.status.done"), PillTone::Success)
                .into_any_element(),
        ),
        LocalTaskState::Canceled => Some(
            Pill::tonal(
                t("manage.downloads.local.status.canceled"),
                PillTone::Neutral,
            )
            .into_any_element(),
        ),
        LocalTaskState::Failed => Some(
            Pill::tonal(t("manage.downloads.local.status.failed"), PillTone::Danger)
                .into_any_element(),
        ),
    };

    let action_btn = if is_running {
        cap_icon_btn(
            ElementId::Name(format!("local-task-cancel-{}", id.0).into()),
            Size::Small,
            IconName::X,
            t("manage.downloads.local.cancel"),
            move |_, _, cx| {
                backend(cx).cancel_local_task(id);
            },
        )
    } else {
        cap_icon_btn(
            ElementId::Name(format!("local-task-dismiss-{}", id.0).into()),
            Size::Small,
            IconName::X,
            t("manage.downloads.local.dismiss"),
            move |_, _, cx| {
                backend(cx).dismiss_local_task(id);
            },
        )
    };

    list_row(
        ElementId::Name(format!("local-task-row-{}", id.0).into()),
        ix,
        &c,
    )
    .child(div().flex_shrink_0().child(irori_ui::surface::icon_halo(
        icon,
        if is_running { c.primary } else { c.muted },
        rems(1.9),
        cx,
    )))
    .child(
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(task.title.clone()),
                    )
                    .children(status_pill.map(|p| div().flex_shrink_0().child(p))),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("local-task-sub-{}", id.0).into()))
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .font_family(mono)
                    .text_color(if task.state == LocalTaskState::Failed {
                        c.danger
                    } else {
                        c.muted
                    })
                    .truncate()
                    .when_some(failed_error, |el, err| {
                        el.tooltip(move |w, cx| tooltip::plain(err.clone(), w, cx))
                    })
                    .child(subtitle),
            )
            .when(is_running, |col| {
                col.child(irori_ui::motion::gliding_progress(
                    ElementId::Name(format!("local-task-prog-{}", id.0).into()),
                    task.percent.map(f32::from),
                ))
            }),
    )
    .child(div().flex_shrink_0().child(action_btn))
    .into_any_element()
}

fn local_task_kind_label(kind: LocalTaskKind) -> SharedString {
    match kind {
        LocalTaskKind::PrefixBackup => t("manage.downloads.local.prefix_backup"),
        LocalTaskKind::PrefixRestore => t("manage.downloads.local.prefix_restore"),
        LocalTaskKind::PrefixSnapshot => t("manage.downloads.local.prefix_snapshot"),
        LocalTaskKind::LibraryBackup => t("manage.downloads.local.library_backup"),
        LocalTaskKind::LibraryRestore => t("manage.downloads.local.library_restore"),
    }
}
