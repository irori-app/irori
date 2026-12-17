//! GPUI rendering for [`AddDownloadDialog`] and [`AddDownloadFooter`].

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Window, div, relative, rems,
};
use irori_core::util::format_bytes;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo};

use super::{AddDownloadDialog, PreviewState};
use crate::common::{PILL, info_tip};

impl Render for AddDownloadDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind_pill = self.detected_kind_label();
        let debrid_card = self.render_debrid_magnet_card(cx);
        let bt_notice = self.render_bt_notice(cx);
        let preview = self.render_preview(cx);
        let after_download = self.render_after_download(cx);
        let free_text = self.free_space.map(|free| {
            t_args(
                "manage.downloads.space.idle_free",
                &[("free", &format_bytes(free))],
            )
        });
        let used_fraction = self.used_space_fraction();
        let selected_bytes = match &self.preview {
            PreviewState::Ready {
                preview, selected, ..
            } => preview
                .files
                .iter()
                .filter(|f| selected.contains(&f.index))
                .map(|f| f.length)
                .fold(0u64, u64::saturating_add),
            _ => 0,
        };
        let low_space = used_fraction.is_some_and(|used| used > 0.9)
            || (selected_bytes > 0 && self.free_space.is_some_and(|free| free < selected_bytes));
        let input_focused = self.input.focus_handle(cx).is_focused(window);
        let hairline = hairline_color(cx);
        let theme = cx.theme();
        let radius_lg = theme.radius_lg;
        let surface = theme.secondary;
        let muted_fg = theme.muted_foreground;
        let primary = theme.primary;
        let info = theme.info;
        let danger = theme.danger;
        let mono = theme.mono_font_family.clone();

        let source_capsule = h_flex()
            .w_full()
            .h(rems(2.5))
            .px_3p5()
            .gap_2()
            .items_center()
            .rounded_full()
            .bg(surface.opacity(0.65))
            .border_1()
            .border_color(if input_focused {
                primary.opacity(0.65)
            } else {
                hairline
            })
            .when_some(kind_pill, |row, pill| {
                row.child(Pill::tonal(pill, PillTone::Primary))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.input).appearance(false).cleanable(true)),
            );

        v_flex()
            .id("add-download-form")
            .debug_selector(|| "add-download-form".into())
            .gap_4()
            .pt_1()
            .pb_2()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .child(t("manage.downloads.add.source_label")),
                                    )
                                    .child(info_tip(
                                        "add-download-formats",
                                        t("manage.downloads.add.subtitle"),
                                        cx,
                                    )),
                            )
                            .child(
                                Button::new("add-pick-torrent")
                                    .outline()
                                    .xsmall()
                                    .rounded(PILL)
                                    .icon(IconName::FolderOpen)
                                    .label(t("manage.downloads.add.browse_torrent"))
                                    .tooltip(t("manage.downloads.add.pick_torrent"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_torrent_file(window, cx)
                                    })),
                            ),
                    )
                    .child(source_capsule),
            )
            .children(debrid_card)
            .children(bt_notice)
            .children(preview)
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .child(t("manage.downloads.add.save_to")),
                    )
                    .child(
                        v_flex()
                            .id("add-save-to-card")
                            .debug_selector(|| "add-save-to-card".into())
                            .w_full()
                            .px_3p5()
                            .py_2p5()
                            .gap_2()
                            .rounded(radius_lg)
                            .bg(surface)
                            .border_1()
                            .border_color(hairline)
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap_2p5()
                                            .child(icon_halo(
                                                IconName::HardDrive,
                                                info,
                                                rems(1.5),
                                                cx,
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_xs()
                                                    .font_family(mono)
                                                    .child(self.destination.display().to_string()),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_2()
                                            .when_some(free_text, |row, free| {
                                                let pill = if low_space {
                                                    Pill::tonal(free, PillTone::Danger).mono()
                                                } else {
                                                    Pill::neutral(free).mono()
                                                };
                                                row.child(pill)
                                            })
                                            .child(
                                                Button::new("add-change-folder")
                                                    .debug_selector(|| "add-change-folder".into())
                                                    .outline()
                                                    .small()
                                                    .rounded(PILL)
                                                    .label(t("manage.downloads.add.change_folder"))
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.pick_destination(window, cx)
                                                        },
                                                    )),
                                            ),
                                    ),
                            )
                            .when_some(used_fraction, |card, used| {
                                card.child(
                                    div()
                                        .id("add-download-disk-bar")
                                        .debug_selector(|| "add-download-disk-bar".into())
                                        .w_full()
                                        .h_1p5()
                                        .rounded_full()
                                        .bg(hairline)
                                        .overflow_hidden()
                                        .when(used > 0.0, |bar| {
                                            bar.child(
                                                div()
                                                    .h_full()
                                                    .w(relative(used))
                                                    .rounded_full()
                                                    .bg(if low_space { danger } else { primary }),
                                            )
                                        }),
                                )
                            }),
                    ),
            )
            .child(after_download)
    }
}

pub(super) struct AddDownloadFooter {
    dialog: Entity<AddDownloadDialog>,
    _observe: Subscription,
}

impl AddDownloadFooter {
    pub(super) fn new(dialog: Entity<AddDownloadDialog>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&dialog, |_, _, cx| cx.notify());
        Self {
            dialog,
            _observe: observe,
        }
    }
}

impl Render for AddDownloadFooter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.dialog.read(cx);
        let ready = state.can_submit(cx);
        let submitting = state.submitting;
        let error = state.error.clone();
        let dialog = self.dialog.clone();
        v_flex()
            .id("add-download-footer")
            .w_full()
            .gap_3()
            .when_some(error, |box_el, msg| {
                box_el.child(Alert::error("add-download-error", msg))
            })
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("add-download-cancel")
                            .outline()
                            .rounded(PILL)
                            .label(t("manage.downloads.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("add-download-submit")
                            .primary()
                            .rounded(PILL)
                            .icon(IconName::Download)
                            .label(t("manage.downloads.add.submit"))
                            .loading(submitting)
                            .disabled(!ready)
                            .on_click(move |_, window, cx| {
                                dialog.update(cx, |d, cx| d.submit(window, cx));
                            }),
                    ),
            )
    }
}
