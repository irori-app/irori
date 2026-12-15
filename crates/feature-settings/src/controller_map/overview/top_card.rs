//! Top hardware selector card for `Settings -> Controller -> Overview`:
//! connected-controller status + quick `Test vibration` action, `Icons` and
//! `Confirm` capsule pickers (kept in sync with custom remaps), and conditional
//! `Reset buttons`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, div,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::{ControllerInfo, ControllerKind, GamepadInput, PadButton};
use irori_core::controller_prefs::{ConfirmButton, ControllerPrefs, GlyphStyle};
use irori_ui::i18n::{t, t_args};

use crate::controllers::{ControllerStripSpec, active_controller, render_controller_strip};
use crate::widgets::{CAPSULE_RADIUS, label_with_tooltip};

use super::super::{ButtonMapPanel, confirm_label, glyph_style_label, layout_family_name};

use super::*;

fn preset_confirm_pair(
    choice: ConfirmButton,
    display_kind: ControllerKind,
) -> (PadButton, PadButton) {
    let swapped = match choice {
        ConfirmButton::Auto => display_kind.swaps_face_buttons(),
        ConfirmButton::South => false,
        ConfirmButton::East => true,
    };
    if swapped {
        (PadButton::East, PadButton::South)
    } else {
        (PadButton::South, PadButton::East)
    }
}

/// Whether `Confirm`/`Back` currently diverge from the selected `confirm_button`
/// preset (for example after remapping via the diagram), so the top `Confirm`
/// picker should display `Custom`.
pub(in crate::controller_map) fn is_custom_confirm(
    prefs: &ControllerPrefs,
    map: &ButtonMap,
    actual: ControllerKind,
) -> bool {
    let (expected_confirm, expected_back) =
        preset_confirm_pair(prefs.confirm_button, map.display_kind(actual));
    map.button_for(GamepadInput::Confirm, actual) != Some(expected_confirm)
        || map.button_for(GamepadInput::Back, actual) != Some(expected_back)
}

/// Apply `choice` to `prefs`, syncing `Confirm`/`Back` to the chosen preset and
/// pruning any now-redundant face-button overrides from `prefs.buttons`.
pub(in crate::controller_map) fn apply_confirm_choice(
    prefs: &ControllerPrefs,
    choice: ConfirmButton,
    actual: ControllerKind,
) -> ControllerPrefs {
    let mut next = prefs.clone();
    next.confirm_button = choice;
    let map = ButtonMap::from_prefs(&next);
    let (confirm_btn, back_btn) = preset_confirm_pair(choice, map.display_kind(actual));
    if let Some(updated) = ButtonMap::assigning(&next, GamepadInput::Confirm, confirm_btn, actual) {
        next = updated;
    }
    if let Some(updated) = ButtonMap::assigning(&next, GamepadInput::Back, back_btn, actual) {
        next = updated;
    }
    next
}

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

        // Quick `Test vibration` action hosted on Overview only (never duplicated on Test).
        let can_rumble = active_controller(cx).is_some_and(|p| p.rumble_supported);
        let rumbling = self.is_overview_rumbling();
        let rumble_btn = can_rumble.then(|| {
            Button::new("overview-test-rumble")
                .debug_selector(|| "overview-test-rumble".into())
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Vibrate)
                .label(if rumbling {
                    t("settings.controller_map.cal.rumble_vibrating")
                } else {
                    t("settings.controller_map.overview.test_rumble")
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.trigger_overview_rumble(cx);
                }))
                .into_any_element()
        });

        // Compact `Icons` dropdown with wrapped plain tooltip.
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

        // Compact `Confirm` dropdown with inline colored face-button badge, synced with custom remaps.
        let resolved_confirm_btn = map
            .button_for(GamepadInput::Confirm, actual)
            .unwrap_or(PadButton::South);
        let custom_confirm = is_custom_confirm(prefs, map, actual);
        let confirm_pos_name = match resolved_confirm_btn {
            PadButton::East => t("settings.controller_map.overview.position_east"),
            _ => t("settings.controller_map.overview.position_south"),
        };
        let confirm_button_label: SharedString = if custom_confirm {
            t("settings.controller_map.overview.custom_confirm")
        } else {
            match prefs.confirm_button {
                ConfirmButton::Auto => t_args(
                    "settings.controller_map.overview.automatic_resolved",
                    &[("value", confirm_pos_name.as_ref())],
                ),
                choice => confirm_label(choice),
            }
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
                let current = (!custom_confirm).then_some(prefs.confirm_button);
                move |mut menu, _, _| {
                    for choice in [
                        ConfirmButton::Auto,
                        ConfirmButton::South,
                        ConfirmButton::East,
                    ] {
                        menu = menu.item(
                            PopupMenuItem::new(confirm_label(choice))
                                .checked(current == Some(choice))
                                .on_click(move |_, _, cx| {
                                    let cur = ButtonMapPanel::prefs(cx);
                                    let next = apply_confirm_choice(&cur, choice, actual);
                                    ButtonMapPanel::save(next, cx);
                                }),
                        );
                    }
                    menu
                }
            });

        let rebound = !prefs.buttons.is_empty();
        let prefs_footer = h_flex()
            .w_full()
            .min_w_0()
            .px_3p5()
            .py_2()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_4()
                    .flex_wrap()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(label_with_tooltip(
                                t("settings.controller_map.overview.icons_short"),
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
                    ),
            )
            .when(rebound, |row| {
                row.child(
                    Button::new("overview-nav-reset")
                        .debug_selector(|| "overview-nav-reset".into())
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::RotateCcw)
                        .label(t("settings.controller_map.reset"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = ButtonMap::reset(&ButtonMapPanel::prefs(cx));
                            ButtonMapPanel::save(next, cx);
                            this.stop_editing(cx);
                        })),
                )
            })
            .into_any_element();

        let this = cx.entity().downgrade();
        let on_refresh = std::rc::Rc::new(move |cx: &mut App| {
            let _ = this.update(cx, |_, cx| cx.notify());
        });

        render_controller_strip(
            controllers,
            ControllerStripSpec {
                id_prefix: "overview-controllers",
                extra_action: rumble_btn,
                footer: Some(prefs_footer),
            },
            Some(on_refresh),
            cx,
        )
    }
}
