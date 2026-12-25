//! Render methods for [`PlaytimeDialog`]: Total adjustment tab and dated/monthly manual log tab.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Disableable as _, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Window, div, relative, rems,
};
use irori_services_backups::ManualSessionDate;
use irori_ui::components::{CapsuleBtn, CapsuleTab, CapsuleTabs, Pill, modal_footer};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::{hairline_color, surface_box};
use irori_ui::theme::UiColors;

use super::parse::{ManualPrecision, format_entry_date, format_playtime};
use super::{DialogTab, PlaytimeDialog};

impl PlaytimeDialog {
    fn render_total_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = UiColors::of(cx);
        let counted = format_playtime(self.counted);
        let field = |input: &Entity<InputState>, unit: &'static str| {
            surface_box(cx)
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .p_3()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(colors.muted)
                        .child(t(unit)),
                )
                .child(Input::new(input).small())
        };
        v_flex()
            .gap_3p5()
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(field(&self.hours, "library.playtime_edit.hours"))
                    .child(field(&self.minutes, "library.playtime_edit.minutes")),
            )
            .when(self.invalid_total, |c| {
                c.child(
                    div()
                        .text_xs()
                        .text_color(colors.danger)
                        .child(t("library.playtime_edit.invalid")),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Pill::neutral(t_args(
                            "library.playtime_edit.counted",
                            &[("time", &counted)],
                        ))
                        .icon(IconName::Clock),
                    )
                    .when(self.edited, |row| {
                        row.child(CapsuleBtn {
                            icon: Some(IconName::RotateCcw),
                            size: Size::XSmall,
                            disabled: self.saving,
                            on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                                this.write_total(None, window, cx)
                            }))),
                            ..CapsuleBtn::ghost("playtime-reset", t("library.playtime_edit.reset"))
                        })
                    }),
            )
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.hairline)
                    .child(modal_footer(
                        None,
                        vec![
                            CapsuleBtn {
                                disabled: self.saving,
                                on_click: Some(Box::new(|_, window, cx| window.close_dialog(cx))),
                                ..CapsuleBtn::outline("playtime-cancel", t("library.common.cancel"))
                            }
                            .into_any_element(),
                            CapsuleBtn {
                                icon: Some(IconName::Check),
                                loading: self.saving,
                                on_click: Some(Box::new(
                                    cx.listener(|this, _, window, cx| this.save_total(window, cx)),
                                )),
                                ..CapsuleBtn::primary(
                                    "playtime-save",
                                    t("library.playtime_edit.save"),
                                )
                            }
                            .into_any_element(),
                        ],
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_sessions_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = UiColors::of(cx);
        let precision_tabs = CapsuleTabs::new("playtime-precision")
            .selected_index(usize::from(self.precision == ManualPrecision::Month))
            .child(
                CapsuleTab::new(t("library.playtime_edit.precision_day"))
                    .icon(IconName::Calendar)
                    .debug_selector("playtime-precision-day"),
            )
            .child(
                CapsuleTab::new(t("library.playtime_edit.precision_month"))
                    .icon(IconName::CalendarDays)
                    .debug_selector("playtime-precision-month"),
            )
            .on_click(cx.listener(|this, &ix, window, cx| {
                let target = if ix == 0 {
                    ManualPrecision::Day
                } else {
                    ManualPrecision::Month
                };
                this.set_precision(target, window, cx);
            }));

        let date_label = match self.precision {
            ManualPrecision::Day => "library.playtime_edit.date",
            ManualPrecision::Month => "library.playtime_edit.month",
        };
        let err_key = match self.precision {
            ManualPrecision::Day => "library.playtime_edit.invalid_day",
            ManualPrecision::Month => "library.playtime_edit.invalid_month",
        };
        let is_editing = self.editing_id.is_some();

        surface_box(cx)
            .flex()
            .flex_col()
            .p_3()
            .gap_3()
            .child(precision_tabs)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_end()
                    .child(
                        v_flex()
                            .flex_grow(2.0)
                            .flex_basis(relative(0.0))
                            .min_w(rems(8.5))
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(colors.muted)
                                    .child(t(date_label)),
                            )
                            .child(Input::new(&self.date_input).small()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(4.5))
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(colors.muted)
                                    .child(t("library.playtime_edit.hours")),
                            )
                            .child(Input::new(&self.log_hours).small()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(4.5))
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(colors.muted)
                                    .child(t("library.playtime_edit.minutes")),
                            )
                            .child(Input::new(&self.log_minutes).small()),
                    ),
            )
            .when(self.invalid_log, |col| {
                col.child(div().text_xs().text_color(colors.danger).child(t(err_key)))
            })
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .when(is_editing, |row| {
                        row.child(CapsuleBtn {
                            size: Size::Small,
                            disabled: self.saving,
                            on_click: Some(Box::new(
                                cx.listener(|this, _, window, cx| this.cancel_editing(window, cx)),
                            )),
                            ..CapsuleBtn::ghost(
                                "playtime-manual-cancel-edit",
                                t("library.common.cancel"),
                            )
                        })
                    })
                    .child(CapsuleBtn {
                        icon: Some(if is_editing {
                            IconName::Check
                        } else {
                            IconName::Plus
                        }),
                        size: Size::Small,
                        loading: self.saving,
                        on_click: Some(Box::new(
                            cx.listener(|this, _, window, cx| this.save_manual_entry(window, cx)),
                        )),
                        ..CapsuleBtn::primary(
                            "playtime-manual-submit",
                            t(if is_editing {
                                "library.playtime_edit.update"
                            } else {
                                "library.playtime_edit.add"
                            }),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_sessions_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = UiColors::of(cx);
        let border = hairline_color(cx);
        if self.loading_entries {
            return h_flex()
                .w_full()
                .justify_center()
                .py_4()
                .child(Spinner::new())
                .into_any_element();
        }
        if self.entries.is_empty() {
            return div()
                .w_full()
                .py_3()
                .text_xs()
                .text_color(colors.muted)
                .child(t("library.playtime_edit.sessions_empty"))
                .into_any_element();
        }
        let rows = self.entries.iter().enumerate().map(|(ix, entry)| {
            let entry_for_edit = entry.clone();
            let delete_id = entry.id.clone();
            let active_edit = self.editing_id.as_deref() == Some(entry.id.as_str());
            let badge_key = match entry.date {
                ManualSessionDate::Day(_) => "library.playtime_edit.badge_day",
                ManualSessionDate::Month { .. } => "library.playtime_edit.badge_month",
            };
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(rems(0.625))
                .border_1()
                .border_color(if active_edit { colors.primary } else { border })
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .child(format_entry_date(entry.date)),
                        )
                        .child(Pill::neutral(t(badge_key))),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(format_playtime(entry.seconds)),
                        )
                        .child(
                            Button::new(ElementId::Name(
                                format!("playtime-manual-edit-{ix}").into(),
                            ))
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::Pencil)
                            .tooltip(t("library.playtime_edit.edit"))
                            .disabled(self.saving)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.start_editing(&entry_for_edit, window, cx)
                                },
                            )),
                        )
                        .child(
                            Button::new(ElementId::Name(
                                format!("playtime-manual-delete-{ix}").into(),
                            ))
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::Trash)
                            .tooltip(t("library.playtime_edit.remove"))
                            .disabled(self.saving)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.remove_manual_entry(delete_id.clone(), window, cx)
                                },
                            )),
                        ),
                )
        });
        max_h_scroll(
            "playtime-manual-list",
            rems(13.0),
            v_flex().w_full().gap_1p5().children(rows),
        )
        .into_any_element()
    }

    fn render_sessions_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = UiColors::of(cx);
        v_flex()
            .gap_3()
            .child(self.render_sessions_form(cx))
            .child(self.render_sessions_list(cx))
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.hairline)
                    .child(modal_footer(
                        None,
                        vec![
                            CapsuleBtn {
                                disabled: self.saving,
                                on_click: Some(Box::new(|_, window, cx| window.close_dialog(cx))),
                                ..CapsuleBtn::outline(
                                    "playtime-close",
                                    t("library.playtime_edit.close"),
                                )
                            }
                            .into_any_element(),
                        ],
                        cx,
                    )),
            )
            .into_any_element()
    }
}

impl Render for PlaytimeDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count_badge = (!self.entries.is_empty()).then(|| self.entries.len().to_string());
        let tabs = CapsuleTabs::new("playtime-dialog-tabs")
            .selected_index(usize::from(self.tab == DialogTab::Sessions))
            .child(
                CapsuleTab::new(t("library.playtime_edit.tab_total"))
                    .icon(IconName::Clock)
                    .debug_selector("playtime-tab-total"),
            )
            .child(
                CapsuleTab::new(t("library.playtime_edit.tab_sessions"))
                    .icon(IconName::CalendarDays)
                    .opt_badge(count_badge.map(Into::into))
                    .debug_selector("playtime-tab-sessions"),
            )
            .on_click(cx.listener(|this, &ix, window, cx| {
                this.set_tab(
                    if ix == 0 {
                        DialogTab::Total
                    } else {
                        DialogTab::Sessions
                    },
                    window,
                    cx,
                );
            }));

        v_flex()
            .w_full()
            .gap_3p5()
            .child(tabs)
            .child(match self.tab {
                DialogTab::Total => self.render_total_tab(cx),
                DialogTab::Sessions => self.render_sessions_tab(cx),
            })
    }
}
