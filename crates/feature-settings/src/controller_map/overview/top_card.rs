//! Top status card, context selector bar, and overlay-off banner for Overview.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::{ControllerInfo, ControllerKind, GamepadInput, PadButton};
use irori_core::controller_prefs::{ConfirmButton, ControllerPrefs, GlyphStyle};
use irori_ui::i18n::{t, t_args};

use crate::controllers::{battery_text, kind_text, render_connection_badge};

use super::super::{ButtonMapPanel, confirm_label, glyph_style_label, layout_family_name, wizard};

use super::*;

impl ButtonMapPanel {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_overview_top_card(
        &self,
        prefs: &ControllerPrefs,
        map: &ButtonMap,
        controllers: &[ControllerInfo],
        primary_pad: Option<&ControllerInfo>,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, secondary, radius_lg, warning, success) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.secondary,
            theme.radius_lg,
            theme.warning,
            theme.success,
        );

        // Compact status segment (left side of the single top bar).
        let (status_segment, remap_button) = if let Some(pad) = primary_pad {
            let extra = controllers.len().saturating_sub(1);
            let mut details = vec![kind_text(pad.kind).to_string()];
            if let Some(bat) = battery_text(pad.battery) {
                details.push(bat.to_string());
            }
            let subtitle = details.join(" · ");
            let conn_badge = render_connection_badge("overview-pad-conn", pad.connection, cx);
            let wizard_pad = pad.clone();
            let status = h_flex()
                .flex_1()
                .min_w(rems(13.0))
                .gap_2p5()
                .items_center()
                .child(div().size_2().flex_shrink_0().rounded_full().bg(success))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .debug_selector(|| "overview-status-text".into())
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(fg)
                                .truncate()
                                .child(pad.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .flex_shrink_0()
                                .child(subtitle),
                        )
                        .when(extra > 0, |row| {
                            row.child(Tag::secondary().xsmall().outline().child(t_args(
                                "settings.controller_map.overview.more_controllers",
                                &[("count", &extra.to_string())],
                            )))
                        })
                        .children(conn_badge),
                )
                .into_any_element();
            let remap = Some(
                Button::new("overview-remap-wizard")
                    .outline()
                    .small()
                    .rounded_full()
                    .icon(IconName::Gamepad2)
                    .tooltip(t("settings.controller_map.remap_with_controller"))
                    .label(t("settings.controller_map.overview.remap_short"))
                    .on_click(move |_, window, cx| {
                        wizard::open_calibration_wizard(wizard_pad.clone(), window, cx);
                    })
                    .into_any_element(),
            );
            (status, remap)
        } else {
            let no_pad_tip = t("settings.controller_map.overview.no_controller_desc");
            let status = div()
                .id("overview-no-controller-status")
                .flex()
                .flex_1()
                .min_w(rems(13.0))
                .gap_2p5()
                .items_center()
                .tooltip(move |window, cx| Tooltip::new(no_pad_tip.clone()).build(window, cx))
                .child(div().size_2().flex_shrink_0().rounded_full().bg(warning))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "overview-status-text".into())
                        .text_sm()
                        .font_semibold()
                        .text_color(fg)
                        .truncate()
                        .child(t("settings.controller_map.overview.no_controller_title")),
                )
                .into_any_element();
            (status, None)
        };

        // Compact `Buttons` dropdown with tooltip for full description.
        let glyph_button_label: SharedString = if prefs.glyphs == GlyphStyle::Auto {
            t_args(
                "settings.controller_map.overview.automatic_resolved",
                &[("value", layout_family_name(shown))],
            )
        } else {
            glyph_style_label(prefs.glyphs)
        };
        let glyphs_tip = t("settings.controller_map.overview.buttons_drawn_as_desc");
        let glyphs_dropdown = Button::new("overview-glyphs")
            .outline()
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .tooltip(glyphs_tip.clone())
            .label(glyph_button_label)
            .dropdown_menu({
                let current = prefs.glyphs;
                move |mut menu, _, _| {
                    for style in [
                        GlyphStyle::Auto,
                        GlyphStyle::Xbox,
                        GlyphStyle::PlayStation,
                        GlyphStyle::Nintendo,
                    ] {
                        menu = menu.item(
                            PopupMenuItem::new(glyph_style_label(style))
                                .checked(style == current)
                                .on_click(move |_, _, cx| {
                                    let mut next = ButtonMapPanel::prefs(cx);
                                    next.glyphs = style;
                                    ButtonMapPanel::save(next, cx);
                                }),
                        );
                    }
                    menu
                }
            });

        // Compact `Confirm` dropdown with inline colored face-button badge.
        let resolved_confirm_btn = map
            .button_for(GamepadInput::Confirm, actual)
            .unwrap_or(PadButton::South);
        let confirm_pos_name = match resolved_confirm_btn {
            PadButton::East => t("settings.controller_map.overview.position_east"),
            _ => t("settings.controller_map.overview.position_south"),
        };
        let confirm_button_label: SharedString = match prefs.confirm_button {
            ConfirmButton::Auto => t_args(
                "settings.controller_map.overview.automatic_resolved",
                &[("value", confirm_pos_name.as_ref())],
            ),
            choice => confirm_label(choice),
        };
        let confirm_tip = t("settings.controller_map.overview.confirm_button_desc");
        let confirm_dropdown = Button::new("overview-confirm")
            .outline()
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .tooltip(confirm_tip.clone())
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(render_button_badge(resolved_confirm_btn, shown, cx))
                    .child(div().text_xs().font_medium().child(confirm_button_label)),
            )
            .dropdown_menu({
                let current = prefs.confirm_button;
                move |mut menu, _, _| {
                    for choice in [
                        ConfirmButton::Auto,
                        ConfirmButton::South,
                        ConfirmButton::East,
                    ] {
                        menu = menu.item(
                            PopupMenuItem::new(confirm_label(choice))
                                .checked(choice == current)
                                .on_click(move |_, _, cx| {
                                    let mut next = ButtonMapPanel::prefs(cx);
                                    next.confirm_button = choice;
                                    ButtonMapPanel::save(next, cx);
                                }),
                        );
                    }
                    menu
                }
            });

        let controls = h_flex()
            .gap_2p5()
            .flex_wrap()
            .min_w_0()
            .items_center()
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        div()
                            .id("overview-glyphs-label")
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .tooltip(move |window, cx| {
                                Tooltip::new(glyphs_tip.clone()).build(window, cx)
                            })
                            .child(t("settings.controller_map.overview.buttons_short")),
                    )
                    .child(glyphs_dropdown),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        div()
                            .id("overview-confirm-label")
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .tooltip(move |window, cx| {
                                Tooltip::new(confirm_tip.clone()).build(window, cx)
                            })
                            .child(t("settings.controller_map.overview.confirm_short")),
                    )
                    .child(confirm_dropdown),
            )
            .children(remap_button);

        h_flex()
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2p5()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .rounded(radius_lg)
            .bg(secondary.opacity(0.32))
            .border_1()
            .border_color(border)
            .child(status_segment)
            .child(controls)
            .into_any_element()
    }

    pub(super) fn render_overview_context_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, bg, secondary, fg, muted_fg) = (
            theme.border,
            theme.background,
            theme.secondary,
            theme.foreground,
            theme.muted_foreground,
        );
        let active_pill_bg = secondary.blend(fg.opacity(0.11));
        let row = OverviewContext::ALL.into_iter().enumerate().fold(
            h_flex()
                .gap_1()
                .flex_wrap()
                .p_1()
                .rounded_full()
                .bg(bg.opacity(0.65))
                .border_1()
                .border_color(border),
            |bar, (ix, ctx)| {
                let selected = self.overview_ctx == ctx;
                bar.child(
                    div()
                        .id(("overview-ctx", ix))
                        .cursor_pointer()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .text_xs()
                        .when(selected, |d| {
                            d.font_semibold()
                                .bg(active_pill_bg)
                                .border_1()
                                .border_color(border.opacity(0.9))
                        })
                        .when(!selected, |d| {
                            d.font_medium()
                                .border_1()
                                .border_color(Hsla::transparent_black())
                        })
                        .text_color(if selected { fg } else { muted_fg })
                        .hover(|s| s.text_color(fg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_overview_ctx(ctx, cx);
                        }))
                        .child(ctx.label()),
                )
            },
        );
        row.into_any_element()
    }

    pub(super) fn render_overlay_off_banner(cx: &App) -> AnyElement {
        let theme = cx.theme();
        h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_3()
            .items_center()
            .justify_between()
            .bg(theme.warning.opacity(0.11))
            .border_t_1()
            .border_color(theme.warning.opacity(0.28))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .small()
                            .flex_shrink_0()
                            .text_color(theme.warning),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .font_medium()
                            .text_color(theme.foreground)
                            .child(t("settings.controller_map.overview.overlay_off_banner")),
                    ),
            )
            .child(
                Button::new("overview-turn-on-overlay")
                    .debug_selector(|| "overview-turn-on-overlay".into())
                    .primary()
                    .small()
                    .rounded_full()
                    .label(t("settings.controller_map.overview.turn_on_overlay"))
                    .on_click(|_, _, cx| {
                        save_overlay(cx, |o| o.enabled = true);
                    }),
            )
            .into_any_element()
    }
}
