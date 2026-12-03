//! Navigation and outside-games shortcut tables for Overview.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, App, Context, IntoElement, ParentElement as _, Styled as _, div, rems};
use irori_bigpicture::gamepad::bindings::{ButtonMap, REBINDABLE};
use irori_bigpicture::gamepad::{ControllerInfo, ControllerKind, GamepadInput, PadButton};
use irori_core::controller_prefs::ControllerPrefs;
use irori_core::settings::{HoldButton, OverlayPrefs};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::super::{ButtonMapPanel, Job, guide_label};

use super::*;

impl ButtonMapPanel {
    /// Unified `Action | Controller` table for `Overlay open` and `Big Picture`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_nav_table(
        &self,
        rows: &'static [NavBindingRow],
        guide_action_key: &'static str,
        overlay_gate: Option<&OverlayPrefs>,
        prefs: &ControllerPrefs,
        map: &ButtonMap,
        pad: &ControllerInfo,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, secondary, radius_lg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.secondary,
            theme.radius_lg,
        );
        let dimmed = overlay_gate.is_some_and(|o| !o.enabled);
        let rebound = !prefs.buttons.is_empty();
        let is_calibrated = map.has_calibration(&pad.identity());

        let header = h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_3()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_action")),
            )
            .when(rebound || is_calibrated, |row| {
                let pad_for_click = pad.clone();
                row.child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .when(is_calibrated, |r| {
                            r.child(
                                Button::new("overview-nav-clear-cal")
                                    .outline()
                                    .xsmall()
                                    .rounded_full()
                                    .icon(IconName::RotateCcw)
                                    .label(t("settings.controller_map.clear_calibration"))
                                    .on_click(move |_, window, cx| {
                                        let next = ButtonMap::clearing_calibration(
                                            &ButtonMapPanel::prefs(cx),
                                            &pad_for_click.identity(),
                                        );
                                        ButtonMapPanel::save(next, cx);
                                        window.push_notification(
                                            Notification::info(t_args(
                                                "settings.controller_map.wizard.cleared_toast",
                                                &[("controller", pad_for_click.name.as_str())],
                                            )),
                                            cx,
                                        );
                                    }),
                            )
                        })
                        .when(rebound, |r| {
                            r.child(
                                Button::new("overview-nav-reset")
                                    .outline()
                                    .xsmall()
                                    .rounded_full()
                                    .icon(IconName::RotateCcw)
                                    .label(t("settings.controller_map.reset"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let next = ButtonMap::reset(&ButtonMapPanel::prefs(cx));
                                        ButtonMapPanel::save(next, cx);
                                        this.stop_editing(cx);
                                    })),
                            )
                        }),
                )
            })
            .child(
                div()
                    .w(rems(11.5))
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_controller")),
            );

        let overlay_banner = dimmed.then(|| Self::render_overlay_off_banner(cx));

        let guide_row = h_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .items_center()
            .border_t_1()
            .border_color(border.opacity(0.6))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(t(guide_action_key)),
            )
            .child(
                h_flex()
                    .w(rems(11.5))
                    .flex_shrink_0()
                    .gap_1p5()
                    .items_center()
                    .when(dimmed, |r| r.opacity(0.5))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.controller_map.overview.tap_prefix")),
                    )
                    .child(render_text_keycap(guide_label(shown), cx)),
            );

        let mut card = v_flex()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(radius_lg)
            .bg(secondary.opacity(0.32))
            .border_1()
            .border_color(border)
            .child(header)
            .children(overlay_banner)
            .child(guide_row);

        for (ix, &row) in rows.iter().enumerate() {
            let ctrl_el: AnyElement = match row.job {
                Job::Input(input) => {
                    let current_btn = map.button_for(input, actual);
                    let content = match current_btn {
                        Some(btn) => h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(render_button_badge(btn, shown, cx))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(fg)
                                    .child(shown.button_label(btn)),
                            )
                            .into_any_element(),
                        None => div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child("-")
                            .into_any_element(),
                    };
                    Button::new(("overview-nav-btn", ix))
                        .outline()
                        .small()
                        .rounded_full()
                        .dropdown_caret(true)
                        .when(dimmed, |b| b.opacity(0.52))
                        .child(content)
                        .dropdown_menu(move |mut menu, _, _| {
                            for btn in REBINDABLE {
                                menu = menu.item(
                                    PopupMenuItem::new(shown.button_label(btn))
                                        .checked(current_btn == Some(btn))
                                        .on_click(move |_, window, cx| {
                                            assign_nav_button(input, btn, actual, window, cx);
                                        }),
                                );
                            }
                            menu
                        })
                        .into_any_element()
                }
                Job::Move | Job::Chord(_) => h_flex()
                    .gap_1p5()
                    .items_center()
                    .when(dimmed, |r| r.opacity(0.5))
                    .child(render_text_keycap("↑↓←→", cx))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.controller_map.overview.dpad_or_stick")),
                    )
                    .into_any_element(),
            };

            card = card.child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .border_t_1()
                    .border_color(border.opacity(0.6))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_medium()
                            .text_color(fg)
                            .child(t(row.label_key)),
                    )
                    .child(
                        h_flex()
                            .w(rems(11.5))
                            .flex_shrink_0()
                            .items_center()
                            .child(ctrl_el),
                    ),
            );
        }

        card.into_any_element()
    }

    /// Compact action table for the `Outside games` context.
    pub(super) fn render_outside_games_table(
        &self,
        hold_button: HoldButton,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, secondary, bg, radius_lg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.secondary,
            theme.background,
            theme.radius_lg,
        );

        let hold_dropdown = Button::new("overview-hold-big-picture")
            .outline()
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .label(hold_button_label(hold_button, shown))
            .dropdown_menu(move |mut menu, _, _| {
                for choice in [HoldButton::Start, HoldButton::Select, HoldButton::Off] {
                    menu = menu.item(
                        PopupMenuItem::new(hold_button_label(choice, shown))
                            .checked(choice == hold_button)
                            .on_click(move |_, _, cx| {
                                backend(cx)
                                    .settings
                                    .update_app(|s| s.ui.big_picture_hold_button = choice);
                            }),
                    );
                }
                menu
            });

        v_flex()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(radius_lg)
            .bg(secondary.opacity(0.32))
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .child(t("settings.controller_map.overview.col_action")),
                    )
                    .child(
                        div()
                            .w(rems(11.5))
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .child(t("settings.controller_map.overview.col_controller")),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .border_t_1()
                    .border_color(border.opacity(0.6))
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_medium()
                            .text_color(fg)
                            .child(t(
                                "settings.controller_map.overview.action_open_big_picture",
                            )),
                    )
                    .child(
                        h_flex()
                            .w(rems(11.5))
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t("settings.controller_map.overview.tap_prefix")),
                            )
                            .child(render_text_keycap(guide_label(shown), cx)),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .border_t_1()
                    .border_color(border.opacity(0.6))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(fg)
                                    .child(t("settings.field.big_picture_hold_button.label")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t("settings.field.big_picture_hold_button.help")),
                            ),
                    )
                    .child(
                        h_flex()
                            .w(rems(11.5))
                            .flex_shrink_0()
                            .items_center()
                            .child(hold_dropdown),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .gap_2()
                    .items_center()
                    .border_t_1()
                    .border_color(border.opacity(0.6))
                    .bg(bg.opacity(0.25))
                    .child(
                        Icon::new(IconName::Info)
                            .xsmall()
                            .flex_shrink_0()
                            .text_color(muted_fg),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.controller_map.overview.steam_guide_note")),
                    ),
            )
            .into_any_element()
    }
}

pub(super) fn assign_nav_button(
    input: GamepadInput,
    button: PadButton,
    actual: ControllerKind,
    window: &mut gpui_kit::Window,
    cx: &mut App,
) {
    let prefs = ButtonMapPanel::prefs(cx);
    match ButtonMap::assigning(&prefs, input, button, actual) {
        Some(next) => ButtonMapPanel::save(next, cx),
        None => window.push_notification(
            Notification::error(t("settings.controller_map.stranded"))
                .title(t("settings.controller_map.not_changed")),
            cx,
        ),
    }
}
