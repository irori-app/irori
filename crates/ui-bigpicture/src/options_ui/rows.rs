//! Full-width setting rows with a single activation target and state-aware control.
use super::{ControlDisplay, OptionItem, RowView};
use crate::Colors;
use crate::page_helpers::trunc;
use crate::row_helpers::bp_h_box;
use crate::tab_rail::{bp_progress_bar, bp_section_cap, bp_toggle_switch};
use crate::types::{OptionsTab, PerfRow};
use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::components::RowClickFn;
use irori_ui::i18n::t;

fn render_option_control(control: ControlDisplay, focused: bool, c: Colors) -> AnyElement {
    match control {
        ControlDisplay::Switch(on) => bp_toggle_switch(
            on,
            false,
            Colors {
                primary: c.green,
                ..c
            },
        ),
        ControlDisplay::DisabledSwitch { on, .. } => h_flex()
            .flex_shrink_0()
            .gap_2()
            .child(
                Icon::new(IconName::Lock)
                    .small()
                    .text_color(c.muted_foreground),
            )
            .child(div().opacity(0.45).child(bp_toggle_switch(
                on,
                false,
                Colors {
                    primary: c.green,
                    ..c
                },
            )))
            .into_any_element(),
        ControlDisplay::ModalLink(label) | ControlDisplay::Picker { label, fill: None } => h_flex()
            .min_w_0()
            .gap_2()
            .max_w(gpui_kit::relative(0.46))
            .text_color(if focused {
                c.primary
            } else {
                c.foreground.opacity(0.87)
            })
            .child(trunc(label).font_bold().text_base())
            .child(
                Icon::new(IconName::ChevronRight)
                    .size(rems(1.0))
                    .flex_shrink_0(),
            )
            .into_any_element(),
        ControlDisplay::Picker {
            label,
            fill: Some(fill),
        } => h_flex()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .w(rems(5.0))
                    .child(bp_progress_bar(fill, 0.375, c.primary, c)),
            )
            .child(trunc(label).font_bold().text_color(if focused {
                c.primary
            } else {
                c.foreground
            }))
            .child(Icon::new(IconName::ChevronRight).small())
            .into_any_element(),
        ControlDisplay::Action {
            danger,
            busy,
            badge,
        } => {
            if busy {
                Spinner::new().into_any_element()
            } else if let Some((badge_label, installed)) = badge {
                let (tone, icon, bg_a, bd_a) = if installed {
                    (c.green, IconName::Check, 0.16, 0.45)
                } else {
                    (c.primary, IconName::Download, 0.18, 0.50)
                };
                bp_h_box(999.0, tone.opacity(bg_a), tone.opacity(bd_a))
                    .w_auto()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .gap_1p5()
                    .text_xs()
                    .font_bold()
                    .text_color(tone)
                    .child(Icon::new(icon).xsmall().text_color(tone))
                    .child(badge_label)
                    .into_any_element()
            } else {
                Icon::new(IconName::ChevronRight)
                    .small()
                    .flex_shrink_0()
                    .text_color(if danger {
                        c.danger
                    } else if focused {
                        c.primary
                    } else {
                        c.muted_foreground
                    })
                    .into_any_element()
            }
        }
    }
}

/// Keep any caption and banner in the same scroll child as its action.
pub fn option_row(
    ix: usize,
    item: &OptionItem,
    rv: RowView,
    active_tab: OptionsTab,
    (focused, compact, c, row_bg): (bool, bool, Colors, gpui_kit::Hsla),
    banner_for_row: Option<AnyElement>,
    on_click: RowClickFn,
) -> AnyElement {
    let section_el = rv.section.filter(|_| ix != 0).map(|sec| {
        bp_section_cap(sec, c.primary)
            .text_size(rems(0.8125))
            .px_2()
            .pt_3()
            .pb_1()
            .into_any_element()
    });
    let danger = matches!(rv.control, ControlDisplay::Action { danger: true, .. });
    let accent = if danger { c.danger } else { c.primary };
    let bg = if focused {
        row_bg.blend(accent.opacity(if c.background.l < 0.5 { 0.145 } else { 0.11 }))
    } else if danger {
        row_bg.blend(accent.opacity(0.09))
    } else {
        row_bg
    };
    let border = if focused {
        accent
    } else if danger {
        accent.opacity(0.32)
    } else {
        c.foreground.opacity(0.075)
    };
    let dense = compact || active_tab != OptionsTab::Manage;
    let min_h = match (rv.subtitle.is_some(), dense) {
        (true, false) => 5.125,
        (false, false) => 3.625,
        (true, true) => 4.5,
        (false, true) => 3.125,
    };
    let row_el = bp_h_box(0.8, bg, border)
        .id(("bp-opt-row", ix))
        .role(Role::MenuItem)
        .aria_selected(focused)
        .map(|d| match item {
            OptionItem::PlayWithLogs | OptionItem::ShowLiveLog => {
                d.aria_description(t("bigpicture.options.section.launch_logs"))
            }
            OptionItem::Mods
            | OptionItem::MoveInstall
            | OptionItem::VerifyRepair
            | OptionItem::ImportExisting => {
                d.aria_description(t("bigpicture.options.section.library_files"))
            }
            OptionItem::Perf(PerfRow::FpsLimit) => {
                d.aria_description(t("bigpicture.options.fps_limit_desc"))
            }
            OptionItem::RefreshDetails => d
                .aria_description(t("bigpicture.options.desc.refresh_details"))
                .tooltip(|window, cx| {
                    irori_ui::tooltip::plain(
                        t("bigpicture.options.desc.refresh_details"),
                        window,
                        cx,
                    )
                }),
            _ => d,
        })
        .flex_shrink_0()
        .min_w_0()
        .min_h(rems(min_h))
        .gap_4()
        .px_4()
        .py_2p5()
        .cursor_pointer()
        .when(c.hearth, |d| d.rounded(rems(0.45)))
        .when(focused, |d| d.border_2())
        .when(c.hearth && focused, |d| d.border_l_4().border_color(accent))
        .when(!focused, |d| {
            d.hover(|s| s.bg(row_bg.blend(c.foreground.opacity(0.07))))
        })
        .child(
            Icon::new(rv.icon)
                .size(rems(1.25))
                .flex_shrink_0()
                .text_color(if danger || focused {
                    accent
                } else {
                    c.muted_foreground
                }),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    trunc(rv.title)
                        .font_bold()
                        .text_size(rems(1.125))
                        .line_height(rems(1.45))
                        .text_color(if danger { c.danger } else { c.foreground }),
                )
                .when_some(rv.subtitle, |v, sub| {
                    v.child(
                        div()
                            .text_size(rems(0.9375))
                            .line_height(rems(1.25))
                            .line_clamp(2)
                            .text_color(if focused {
                                c.foreground.opacity(0.84)
                            } else {
                                c.muted_foreground
                            })
                            .child(sub),
                    )
                }),
        )
        .child(render_option_control(rv.control, focused, c))
        .on_click(move |event, window, cx| on_click(event, window, cx))
        .into_any_element();

    if banner_for_row.is_some() || section_el.is_some() {
        v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .when_some(banner_for_row, |d, b| d.child(b))
            .when_some(section_el, |d, s| d.child(s))
            .child(row_el)
            .into_any_element()
    } else {
        row_el
    }
}
