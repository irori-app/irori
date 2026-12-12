//! Top hardware selector card for Overview.

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, div,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::{ControllerInfo, ControllerKind, GamepadInput, PadButton};
use irori_core::controller_prefs::{ConfirmButton, ControllerPrefs, GlyphStyle};
use irori_ui::i18n::{t, t_args};

use crate::controllers::{ControllerStripSpec, render_controller_strip};
use crate::widgets::{CAPSULE_RADIUS, label_with_tooltip};

use super::super::{ButtonMapPanel, confirm_label, glyph_style_label, layout_family_name};

use super::*;

impl ButtonMapPanel {
    pub(super) fn render_overview_top_card(
        &self,
        prefs: &ControllerPrefs,
        map: &ButtonMap,
        controllers: &[ControllerInfo],
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;

        // Compact `Buttons` dropdown with wrapped plain tooltip.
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
            .rounded(CAPSULE_RADIUS)
            .dropdown_caret(true)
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
            .rounded(CAPSULE_RADIUS)
            .dropdown_caret(true)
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

        let prefs_footer = h_flex()
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2()
            .gap_4()
            .flex_wrap()
            .items_center()
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(label_with_tooltip(
                        t("settings.controller_map.overview.buttons_short"),
                        Some((SharedString::new_static("overview-glyphs"), glyphs_tip)),
                        muted_fg,
                    ))
                    .child(glyphs_dropdown),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(label_with_tooltip(
                        t("settings.controller_map.overview.confirm_short"),
                        Some((SharedString::new_static("overview-confirm"), confirm_tip)),
                        muted_fg,
                    ))
                    .child(confirm_dropdown),
            )
            .into_any_element();

        let this = cx.entity().downgrade();
        let on_refresh = std::rc::Rc::new(move |cx: &mut App| {
            let _ = this.update(cx, |_, cx| cx.notify());
        });

        render_controller_strip(
            controllers,
            ControllerStripSpec {
                id_prefix: "overview-controllers",
                remap_profile_id: None,
                footer: Some(prefs_footer),
            },
            Some(on_refresh),
            cx,
        )
    }
}
