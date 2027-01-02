//! Card 2 of `Sync`: cloud copies of Irori backups, Ludusavi save backups,
//! and screenshots, with storage breakdown bar and per-kind mode controls.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _, div,
};
use irori_core::util::format_bytes;
use irori_services_backups::BackupsServiceExt as _;
use irori_services_backups::backup_schedule::local_time;
use irori_services_backups::sync::copies::{CopyKind, CopySize, CopyStatus};
use irori_settings_schema::CopyMode;
use irori_ui::components::gdrive_sync::sync_outline_xs_btn;
use irori_ui::components::sync_widgets::{sync_copies_bar, sync_copy_row};
use irori_ui::i18n::{t, t_args};
use irori_ui::{UiColors, backend};

use crate::widgets::{CAPSULE_RADIUS, SegmentedOption, group_panel};

use super::{SyncPanel, SyncPanelEvent};

const COPY_MODES: [CopyMode; 3] = [CopyMode::Off, CopyMode::Manual, CopyMode::Automatic];

fn size_text(size: &CopySize) -> SharedString {
    if size.files == 0 {
        return t("settings.sync.copies.size_empty");
    }
    let held = counted(
        "settings.sync.copies.size_one",
        "settings.sync.copies.size_other",
        size.files,
    );
    let waiting = if size.waiting_files == 0 {
        t("settings.sync.copies.all_sent")
    } else {
        t_args(
            "settings.sync.copies.waiting",
            &[("size", &format_bytes(size.waiting_bytes))],
        )
    };
    t_args(
        "settings.sync.copies.size_line",
        &[("held", &held), ("waiting", &waiting)],
    )
}

impl SyncPanel {
    pub(super) fn render_copies_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let statuses = backend(cx).cloud_copies_status();
        let ludusavi_missing = matches!(self.ludusavi.info(cx), Some(None));
        let any_on = statuses
            .iter()
            .any(|s| s.mode != CopyMode::Off && !(s.kind == CopyKind::Saves && ludusavi_missing));
        let header = section_header(
            t("settings.sync.copies.title"),
            "sync-copies-desc",
            t("settings.sync.copies.description"),
            sync_outline_xs_btn(
                "copies-send",
                IconName::CloudUpload,
                if self.sending {
                    t("settings.sync.copies.sending")
                } else {
                    t("settings.sync.copies.send_now")
                },
                self.sending,
                self.sending || !any_on || !self.can_sync(cx),
                Box::new(cx.listener(|this, _, window, cx| this.send_copies(window, cx))),
            ),
            cx,
        );
        let bar = self.sizes.as_ref().and_then(|sizes| {
            let total: u64 = sizes.iter().map(|s| s.bytes).sum();
            if total == 0 {
                return None;
            }
            let slices: Vec<(f32, SharedString)> = sizes
                .iter()
                .map(|s| {
                    let label = t_args(
                        "settings.sync.copies.legend",
                        &[
                            ("what", &kind_label(s.kind)),
                            ("size", &format_bytes(s.bytes)),
                        ],
                    );
                    (s.bytes as f32 / total as f32, label)
                })
                .collect();
            Some(sync_copies_bar(&slices, cx))
        });
        let has_bar = bar.is_some();
        let mut card = group_panel(cx);
        if let Some(bar) = bar {
            card = card.child(bar);
        }
        for (row, status) in statuses.iter().enumerate() {
            card = card.child(
                div()
                    .when(has_bar || row > 0, |d| {
                        d.border_t_1().border_color(c.hairline)
                    })
                    .child(self.render_copy_row(row, status, ludusavi_missing, c, cx)),
            );
        }
        v_flex().w_full().gap_1().child(header).child(card)
    }

    fn render_copy_row(
        &self,
        row: usize,
        status: &CopyStatus,
        ludusavi_missing: bool,
        c: UiColors,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let kind = status.kind;
        let size = self
            .sizes
            .as_ref()
            .and_then(|s| s.iter().find(|s| s.kind == kind))
            .map(size_text);
        let mode_items: Vec<SegmentedOption> = COPY_MODES
            .iter()
            .enumerate()
            .map(|(ix, &target)| {
                let label = match target {
                    CopyMode::Off => t("settings.sync.copies.off"),
                    CopyMode::Manual => t("settings.sync.copies.manual"),
                    CopyMode::Automatic => t("settings.sync.copies.automatic"),
                };
                SegmentedOption {
                    id: ElementId::Name(format!("copies-mode-{row}-{ix}").into()),
                    debug_id: format!("copies-mode-{row}-{ix}"),
                    label,
                    tooltip: None,
                    selected: status.mode == target,
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        this.set_copy_mode(kind, target, window, cx);
                    })),
                }
            })
            .collect();
        let last = status.last.as_ref().map(|last| match &last.error {
            Some(e) => SharedString::from(e.clone()),
            None => t_args(
                "settings.sync.copies.last",
                &[
                    ("time", &local_time(&last.at)),
                    ("sent", &last.sent.to_string()),
                    ("kept", &(last.sent + last.unchanged).to_string()),
                ],
            ),
        });
        let preparing = kind == CopyKind::Saves && self.gdrive.preparing_saves.is_some();
        let setup_btn = (kind == CopyKind::Saves && ludusavi_missing && !preparing).then(|| {
            Button::new("copies-setup-ludusavi")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .text_color(c.warn_fg)
                .label(t("settings.sync.copies.setup_ludusavi"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SyncPanelEvent::OpenSaves)))
                .into_any_element()
        });
        let last = if preparing && ludusavi_missing {
            Some(t("settings.sync.copies.installing_ludusavi"))
        } else {
            last
        };
        sync_copy_row(kind_label(kind), setup_btn, size, last, mode_items, cx)
    }
}

pub(super) use irori_ui::components::sync_widgets::sync_section_header as section_header;

pub(super) fn os_name(os: &str) -> &str {
    match os {
        "linux" => "Linux",
        "windows" => "Windows",
        "macos" => "macOS",
        other => other,
    }
}

pub(super) fn counted(one: &str, other: &str, count: usize) -> SharedString {
    let n = count.to_string();
    t_args(if count == 1 { one } else { other }, &[("count", &n)])
}

pub(super) fn kind_label(kind: CopyKind) -> SharedString {
    t(match kind {
        CopyKind::Backups => "settings.sync.copies.backups",
        CopyKind::Saves => "settings.sync.copies.saves",
        CopyKind::Screenshots => "settings.sync.copies.screenshots",
    })
}

#[cfg(test)]
mod tests;
