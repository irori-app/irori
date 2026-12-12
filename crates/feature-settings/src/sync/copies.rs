//! Card 2 of `Sync`: cloud copies of Irori backups, Ludusavi save backups,
//! and screenshots, with storage breakdown bar and per-kind mode controls.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _, div, relative,
    rems,
};
use irori_core::CopyMode;
use irori_core::util::format_bytes;
use irori_services::backup_schedule::local_time;
use irori_services::sync::copies::{CopyKind, CopySize, CopyStatus};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use crate::widgets::{CAPSULE_RADIUS, SegmentedOption, capsule_choice, group_panel, info_tip_icon};

use super::{SyncPanel, SyncPanelEvent, kind_label};

const COPY_MODES: [CopyMode; 3] = [CopyMode::Off, CopyMode::Manual, CopyMode::Automatic];

/// "40 files · 300 MB to send" for one kind (byte totals live in the storage
/// bar legend above so sizes aren't repeated), or what it says when empty or
/// everything is sent.
fn size_text(size: &CopySize) -> SharedString {
    if size.files == 0 {
        return t("settings.sync.copies.size_empty");
    }
    let held = if size.files == 1 {
        t("settings.sync.copies.size_one")
    } else {
        t_args(
            "settings.sync.copies.size_other",
            &[("count", &size.files.to_string())],
        )
    };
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
        let border = hairline_color(cx);
        let statuses = backend(cx).cloud_copies_status();
        let any_on = statuses.iter().any(|s| s.mode != CopyMode::Off);
        let ludusavi_missing = matches!(self.ludusavi.read(cx).info(), Some(None));

        let header = h_flex()
            .w_full()
            .pt_4()
            .pb_1()
            .gap_2()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(irori_ui::style::caption(
                        t("settings.sync.copies.title"),
                        cx,
                    ))
                    .child(info_tip_icon(
                        "sync-copies-desc",
                        t("settings.sync.copies.description"),
                        cx,
                    )),
            )
            .child(
                Button::new("copies-send")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::CloudUpload)
                    .label(if self.sending {
                        t("settings.sync.copies.sending")
                    } else {
                        t("settings.sync.copies.send_now")
                    })
                    .loading(self.sending)
                    .disabled(self.sending || !any_on)
                    .on_click(cx.listener(|this, _, window, cx| this.send_copies(window, cx))),
            );

        let bar = self.render_copies_bar(cx);
        let has_bar = bar.is_some();
        let mut card = group_panel(cx);
        if let Some(bar) = bar {
            card = card.child(v_flex().w_full().px_4().py_3().child(bar));
        }
        for (row, status) in statuses.iter().enumerate() {
            card = card.child(
                div()
                    .when(has_bar || row > 0, |d| d.border_t_1().border_color(border))
                    .child(self.render_copy_row(row, status, ludusavi_missing, cx)),
            );
        }

        v_flex().w_full().gap_1().child(header).child(card)
    }

    /// The kinds' shares of what the cloud copies hold here, as one bar with
    /// a legend; `None` before they are measured or when they hold nothing.
    fn render_copies_bar(&self, cx: &Context<Self>) -> Option<gpui_kit::Div> {
        let sizes = self.sizes.as_ref()?;
        let total: u64 = sizes.iter().map(|s| s.bytes).sum();
        if total == 0 {
            return None;
        }
        let theme = cx.theme();
        let colors = [theme.chart_1, theme.chart_2, theme.chart_3];
        let (track, muted_fg) = (theme.muted, theme.muted_foreground);
        let bar = h_flex()
            .w_full()
            .h(rems(0.45))
            .rounded_full()
            .overflow_hidden()
            .bg(track)
            .children(sizes.iter().zip(colors).map(|(size, color)| {
                div()
                    .h_full()
                    .w(relative(size.bytes as f32 / total as f32))
                    .bg(color)
            }));
        let legend = h_flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_1()
            .text_xs()
            .text_color(muted_fg)
            .children(sizes.iter().zip(colors).map(|(size, color)| {
                h_flex()
                    .gap_1p5()
                    .child(div().size_2p5().rounded_full().bg(color))
                    .child(t_args(
                        "settings.sync.copies.legend",
                        &[
                            ("what", &kind_label(size.kind)),
                            ("size", &format_bytes(size.bytes)),
                        ],
                    ))
            }));
        Some(v_flex().gap_1p5().child(bar).child(legend))
    }

    fn render_copy_row(
        &self,
        row: usize,
        status: &CopyStatus,
        ludusavi_missing: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let muted_fg = cx.theme().muted_foreground;
        let warning = legible(
            cx.theme().warning,
            &[cx.theme().secondary],
            TEXT_CONTRAST,
            cx,
        );
        let kind = status.kind;
        let size = self
            .sizes
            .as_ref()
            .and_then(|s| s.iter().find(|s| s.kind == kind))
            .map(size_text);
        let mode_items: Vec<SegmentedOption> = COPY_MODES
            .iter()
            .enumerate()
            .map(|(ix, m)| {
                let label = match m {
                    CopyMode::Off => t("settings.sync.copies.off"),
                    CopyMode::Manual => t("settings.sync.copies.manual"),
                    CopyMode::Automatic => t("settings.sync.copies.automatic"),
                };
                let target = *m;
                SegmentedOption {
                    id: ElementId::Name(format!("copies-mode-{row}-{ix}").into()),
                    debug_id: format!("copies-mode-{row}-{ix}"),
                    label,
                    tooltip: None,
                    selected: status.mode == target,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.set_copy_mode(kind, target, cx);
                    })),
                }
            })
            .collect();
        let modes = capsule_choice(mode_items, false, cx);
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
        let show_setup_ludusavi = kind == CopyKind::Saves && ludusavi_missing;

        h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .truncate()
                                    .child(kind_label(kind)),
                            )
                            .when(show_setup_ludusavi, |r| {
                                r.child(
                                    Button::new("copies-setup-ludusavi")
                                        .ghost()
                                        .xsmall()
                                        .rounded(CAPSULE_RADIUS)
                                        .text_color(warning)
                                        .label(t("settings.sync.copies.setup_ludusavi"))
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            cx.emit(SyncPanelEvent::OpenSaves);
                                        })),
                                )
                            }),
                    )
                    .when_some(size, |col, size| {
                        col.child(div().text_xs().text_color(muted_fg).child(size))
                    })
                    .when_some(last, |col, last| {
                        col.child(div().text_xs().text_color(muted_fg).child(last))
                    }),
            )
            .child(modes)
    }
}

#[cfg(test)]
mod tests {
    use irori_services::sync::copies::{CopyKind, CopySize};

    use super::size_text;

    #[test]
    fn size_text_omits_duplicate_held_bytes_and_handles_empty_and_pending() {
        crate::i18n::register();
        let empty = CopySize {
            kind: CopyKind::Backups,
            files: 0,
            bytes: 0,
            waiting_files: 0,
            waiting_bytes: 0,
        };
        assert!(!size_text(&empty).contains("0 B"));

        let all_sent = CopySize {
            kind: CopyKind::Saves,
            files: 1,
            bytes: 42 * 1024 * 1024,
            waiting_files: 0,
            waiting_bytes: 0,
        };
        let s = size_text(&all_sent);
        assert!(
            !s.contains("42"),
            "held bytes should live in legend only: {s}"
        );

        let pending = CopySize {
            kind: CopyKind::Screenshots,
            files: 5,
            bytes: 120 * 1024 * 1024,
            waiting_files: 2,
            waiting_bytes: 3 * 1024 * 1024,
        };
        let p = size_text(&pending);
        assert!(p.contains('5'), "file count missing: {p}");
        assert!(
            !p.contains("120"),
            "held bytes should live in legend only: {p}"
        );
    }
}
