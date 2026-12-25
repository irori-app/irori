//! GPUI rendering for [`AddDownloadDialog`] and [`AddDownloadFooter`].

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, ExternalPaths, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, relative, rems,
};
use irori_core::util::format_bytes;
use irori_ui::components::{CapsuleBtn, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use super::{AddDownloadDialog, PreviewState};
use crate::common::info_tip;

impl Render for AddDownloadDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let route_card = self.render_route_card(cx);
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

        let c = UiColors::of(cx);
        let theme = cx.theme();
        let radius_lg = rems(0.85);
        let mono = theme.mono_font_family.clone();

        let source_capsule = self.source_capsule(window, cx);
        v_flex()
            .id("add-download-form")
            .debug_selector(|| "add-download-form".into())
            .relative()
            .w_full()
            .gap_3()
            .px_1()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, w, cx| {
                cx.stop_propagation();
                this.accept_torrent(paths.paths(), w, cx);
            }))
            .pt_1()
            .pb_2()
            .child(
                v_flex()
                    .gap_1p5()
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
                    .child(source_capsule),
            )
            .children(route_card)
            .children(bt_notice)
            .children(preview)
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(c.muted)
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
                            .bg(c.secondary)
                            .border_1()
                            .border_color(c.hairline)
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
                                                c.primary,
                                                rems(1.8),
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
                                            .child(CapsuleBtn {
                                                debug_id: Some("add-change-folder".into()),
                                                icon: Some(IconName::FolderOpen),
                                                on_click: Some(Box::new(cx.listener(
                                                    |this, _, window, cx| {
                                                        this.pick_destination(window, cx)
                                                    },
                                                ))),
                                                ..CapsuleBtn::outline(
                                                    "add-change-folder",
                                                    t("manage.downloads.add.change_folder"),
                                                )
                                            }),
                                    ),
                            )
                            .when_some(used_fraction, |card, used| {
                                card.child(
                                    div()
                                        .id("add-download-disk-bar")
                                        .debug_selector(|| "add-download-disk-bar".into())
                                        .w_full()
                                        .h_1()
                                        .rounded_full()
                                        .bg(c.hairline)
                                        .overflow_hidden()
                                        .when(used > 0.0, |bar| {
                                            bar.child(
                                                div().h_full().w(relative(used)).rounded_full().bg(
                                                    if low_space {
                                                        c.danger
                                                    } else {
                                                        c.primary.opacity(0.72)
                                                    },
                                                ),
                                            )
                                        }),
                                )
                            }),
                    ),
            )
            .child(after_download)
            .child(
                v_flex()
                    .id("add-download-drop-hint")
                    .absolute()
                    .inset_0()
                    .invisible()
                    .drag_over::<ExternalPaths>(|style, _, _, _| style.visible())
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded(radius_lg)
                    .border_2()
                    .border_dashed()
                    .border_color(c.primary)
                    .bg(c.bg.opacity(0.96))
                    .child(icon_halo(IconName::FolderDown, c.primary, rems(2.5), cx))
                    .child(
                        div()
                            .font_semibold()
                            .child(t("manage.downloads.drop.title")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("manage.downloads.drop.description")),
                    ),
            )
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
        let cancel = dialog.clone();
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
                    .child(CapsuleBtn {
                        size: Size::Medium,
                        debug_id: Some("add-download-cancel".into()),
                        on_click: Some(Box::new(move |_, window, cx| {
                            cancel.update(cx, |d, cx| d.cleanup(cx));
                            window.close_dialog(cx);
                        })),
                        ..CapsuleBtn::outline("add-download-cancel", t("manage.downloads.cancel"))
                    })
                    .child(CapsuleBtn {
                        size: Size::Medium,
                        icon: Some(IconName::Download),
                        debug_id: Some("add-download-submit".into()),
                        loading: submitting,
                        disabled: !ready,
                        on_click: Some(Box::new(move |_, window, cx| {
                            dialog.update(cx, |d, cx| d.submit(window, cx));
                        })),
                        ..CapsuleBtn::primary(
                            "add-download-submit",
                            t("manage.downloads.add.submit"),
                        )
                    }),
            )
    }
}

impl AddDownloadDialog {
    fn source_capsule(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        let c = UiColors::of(cx);
        let kind_pill = self.detected_kind_label();
        let input_focused = self.input.focus_handle(cx).is_focused(window);
        h_flex()
            .w_full()
            .h(rems(2.85))
            .pl_3p5()
            .pr_1p5()
            .gap_2()
            .items_center()
            .rounded_full()
            .bg(c.secondary.opacity(0.65))
            .border_1()
            .border_color(if input_focused {
                c.primary.opacity(0.65)
            } else {
                c.hairline
            })
            .when(kind_pill.is_none(), |row| {
                row.child(
                    Icon::new(IconName::Link)
                        .small()
                        .text_color(c.muted)
                        .flex_shrink_0(),
                )
            })
            .when_some(kind_pill, |row, pill| {
                row.child(Pill::tonal(pill, PillTone::Primary))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.input).appearance(false).cleanable(true)),
            )
            .child(CapsuleBtn {
                debug_id: Some("add-paste-link".into()),
                disabled: self.submitting,
                icon: Some(IconName::ClipboardPaste),
                on_click: Some(Box::new(
                    cx.listener(|this, _, w, cx| this.paste_link(w, cx)),
                )),
                ..CapsuleBtn::ghost("add-paste-link", t("manage.store_window.paste"))
            })
            .child(CapsuleBtn {
                debug_id: Some("add-pick-torrent".into()),
                disabled: self.submitting,
                icon: Some(IconName::FolderOpen),
                tooltip: Some(t("manage.downloads.add.pick_torrent")),
                on_click: Some(Box::new(
                    cx.listener(|this, _, w, cx| this.pick_torrent_file(w, cx)),
                )),
                ..CapsuleBtn::outline("add-pick-torrent", t("manage.downloads.add.torrent_button"))
            })
    }
}
