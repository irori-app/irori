//! Diff preview body and omitted-fields disclosure for [`SettingsTransferDialog`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::GameSettingsImportPlan;
use irori_settings_schema::SettingSkipReason;

use irori_ui::components::{Pill, PillTone, clamped_modal_height};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, max_h_scroll};
use irori_ui::theme::UiColors;

use super::dialog::{SettingsTransferDialog, TransferStage};
use super::format::{format_setting_value, setting_key_label};

impl SettingsTransferDialog {
    pub(super) fn render_preview(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let TransferStage::Preview {
            source_label,
            plans,
            show_skipped,
            can_go_back,
            applying,
        } = &self.stage
        else {
            return div().into_any_element();
        };

        let total_changes: usize = plans.iter().map(|p| p.changes.len()).sum();
        let total_skipped: usize = plans.iter().map(|p| p.skipped.len()).sum();
        let affected_games = plans.iter().filter(|p| !p.changes.is_empty()).count();
        let summary_text = preview_summary_text(plans, source_label, total_changes, affected_games);
        let multi_game = plans.len() > 1;

        let changes_list = v_flex().w_full().gap_2p5().children(
            plans
                .iter()
                .enumerate()
                .map(|(pix, plan)| render_plan_card(pix, plan, multi_game, cx)),
        );
        let skipped_section = (total_skipped > 0).then(|| {
            self.render_skipped_section(plans, total_skipped, *show_skipped, multi_game, cx)
        });
        let preview_body = v_flex()
            .w_full()
            .gap_3()
            .when(total_changes > 0, |col| col.child(changes_list))
            .children(skipped_section);

        v_flex()
            .w_full()
            .gap_3()
            .child(div().text_sm().text_color(c.muted).child(summary_text))
            .child(max_h_scroll(
                "settings-preview-scroll",
                clamped_modal_height(20.0, window),
                preview_body,
            ))
            .child(self.render_preview_footer(*can_go_back, *applying, total_changes > 0, cx))
            .into_any_element()
    }

    fn render_skipped_section(
        &self,
        plans: &[GameSettingsImportPlan],
        total_skipped: usize,
        show_skipped: bool,
        multi_game: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let toggle_label = if total_skipped == 1 {
            t("ui.settings_transfer.skipped_toggle_one")
        } else {
            t_args(
                "ui.settings_transfer.skipped_toggle_other",
                &[("count", &total_skipped.to_string())],
            )
        };
        v_flex()
            .w_full()
            .gap_1p5()
            .child(
                h_flex()
                    .id("settings-transfer-toggle-skipped")
                    .keyboard_focusable(cx)
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(c.muted)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let TransferStage::Preview { show_skipped, .. } = &mut this.stage {
                            *show_skipped = !*show_skipped;
                            cx.notify();
                        }
                    }))
                    .child(
                        Icon::new(if show_skipped {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .xsmall()
                        .flex_shrink_0(),
                    )
                    .child(toggle_label),
            )
            .when(show_skipped, |col| {
                col.child(
                    v_flex()
                        .w_full()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(c.hairline)
                        .px_3()
                        .py_2()
                        .gap_1()
                        .children(plans.iter().flat_map(|plan| {
                            plan.skipped.iter().map(move |sk| {
                                let label = if multi_game {
                                    format!("{}: {}", plan.title, setting_key_label(&sk.key))
                                } else {
                                    setting_key_label(&sk.key)
                                };
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_xs()
                                    .child(div().min_w_0().truncate().child(label))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(c.muted)
                                            .child(skip_reason_label(sk.reason)),
                                    )
                            })
                        })),
                )
            })
            .into_any_element()
    }

    fn render_preview_footer(
        &self,
        can_go_back: bool,
        applying: bool,
        has_changes: bool,
        cx: &mut Context<Self>,
    ) -> DialogFooter {
        let mut footer = DialogFooter::new();
        if can_go_back {
            footer = footer.child(
                Button::new("settings-transfer-back")
                    .ghost()
                    .rounded_full()
                    .disabled(applying)
                    .label(t("ui.settings_transfer.back"))
                    .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx))),
            );
        }
        footer = footer.child(
            Button::new("settings-transfer-cancel")
                .ghost()
                .rounded_full()
                .disabled(applying)
                .label(t("ui.settings_transfer.cancel"))
                .on_click(|_, window, cx| window.close_dialog(cx)),
        );
        if has_changes {
            footer = footer.child(
                Button::new("settings-transfer-apply")
                    .primary()
                    .rounded_full()
                    .loading(applying)
                    .disabled(applying)
                    .icon(IconName::Check)
                    .label(t("ui.settings_transfer.apply"))
                    .on_click(cx.listener(|this, _, window, cx| this.apply_preview(window, cx))),
            );
        }
        footer
    }
}

fn render_plan_card(
    pix: usize,
    plan: &GameSettingsImportPlan,
    multi_game: bool,
    cx: &gpui_kit::App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();
    let on_label = t("ui.settings_transfer.value_on");
    let off_label = t("ui.settings_transfer.value_off");
    let empty_label = t("ui.settings_transfer.value_empty");

    let mut card = v_flex()
        .w_full()
        .min_w_0()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(c.hairline)
        .overflow_hidden();

    if multi_game {
        let count_pill = if plan.changes.is_empty() {
            Pill::tonal(t("ui.settings_transfer.unchanged_pill"), PillTone::Neutral)
        } else if plan.changes.len() == 1 {
            Pill::tonal(
                t("ui.settings_transfer.change_count_one"),
                PillTone::Primary,
            )
        } else {
            Pill::tonal(
                t_args(
                    "ui.settings_transfer.change_count_other",
                    &[("count", &plan.changes.len().to_string())],
                ),
                PillTone::Primary,
            )
        };
        card = card.child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_2()
                .bg(c.secondary)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_semibold()
                        .child(plan.title.clone()),
                )
                .child(div().flex_shrink_0().child(count_pill)),
        );
    }

    for (cix, change) in plan.changes.iter().enumerate() {
        let before = format_setting_value(
            &change.before,
            on_label.as_ref(),
            off_label.as_ref(),
            empty_label.as_ref(),
        );
        let after = format_setting_value(
            &change.after,
            on_label.as_ref(),
            off_label.as_ref(),
            empty_label.as_ref(),
        );
        card = card.child(
            h_flex()
                .id(ElementId::Name(format!("diff-{pix}-{cix}").into()))
                .w_full()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_1p5()
                .when(multi_game || cix > 0, |r| {
                    r.border_t_1().border_color(c.hairline)
                })
                .child(
                    div()
                        .min_w_0()
                        .max_w(rems(16.0))
                        .truncate()
                        .text_xs()
                        .font_medium()
                        .child(setting_key_label(&change.key)),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .justify_end()
                        .items_center()
                        .gap_1p5()
                        .font_family(mono.clone())
                        .text_xs()
                        .child(div().min_w_0().truncate().text_color(c.muted).child(before))
                        .child(
                            Icon::new(IconName::ArrowRight)
                                .xsmall()
                                .text_color(c.muted)
                                .flex_shrink_0(),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_medium()
                                .text_color(c.primary)
                                .child(after),
                        ),
                ),
        );
    }

    card.into_any_element()
}

fn preview_summary_text(
    plans: &[GameSettingsImportPlan],
    source_label: &str,
    total_changes: usize,
    affected_games: usize,
) -> SharedString {
    if total_changes == 0 {
        return t("ui.settings_transfer.no_changes");
    }
    if plans.len() == 1 {
        let target_title = plans.first().map(|p| p.title.as_str()).unwrap_or("");
        if total_changes == 1 {
            t_args(
                "ui.settings_transfer.summary_single_one",
                &[("source", source_label), ("target", target_title)],
            )
        } else {
            t_args(
                "ui.settings_transfer.summary_single_other",
                &[
                    ("count", &total_changes.to_string()),
                    ("source", source_label),
                    ("target", target_title),
                ],
            )
        }
    } else {
        t_args(
            "ui.settings_transfer.summary_many",
            &[
                ("count", &total_changes.to_string()),
                ("games", &affected_games.to_string()),
                ("source", source_label),
            ],
        )
    }
}

fn skip_reason_label(reason: SettingSkipReason) -> SharedString {
    match reason {
        SettingSkipReason::OtherGame => t("ui.settings_transfer.skip_other_game"),
        SettingSkipReason::WineOnly => t("ui.settings_transfer.skip_wine_only"),
        SettingSkipReason::EmulationOnly => t("ui.settings_transfer.skip_emulation_only"),
        SettingSkipReason::ForeignPath => t("ui.settings_transfer.skip_foreign_path"),
    }
}
