//! Reusable Big Picture and in-game shortcut controls (Open Big Picture
//! trigger picker, Guide chord pickers, volume chord mode selector, inline
//! `2% / 5% / 10%` volume step pills, and inline volume indicator switch)
//! used by `Settings -> Controller -> Shortcuts`.

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div,
};
use irori_bigpicture::gamepad::bindings::REBINDABLE;
use irori_bigpicture::gamepad::{ControllerKind, PadButton};
use irori_core::settings::{HoldButton, OverlayChordAction, OverlayPrefs, VolumeChordMode};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hairline_color;

use crate::widgets::{CAPSULE_RADIUS, info_tip_icon};

use super::{guide_label, render_button_badge, render_text_keycap};

const VOLUME_STEP_PRESETS: [u32; 3] = [2, 5, 10];

pub(crate) fn save_overlay(cx: &mut App, update: impl FnOnce(&mut OverlayPrefs)) {
    backend(cx).settings.update_app(|s| update(&mut s.overlay));
}

fn save_open_big_picture(cx: &mut App, button: HoldButton) {
    backend(cx)
        .settings
        .update_app(|s| s.ui.big_picture_hold_button = button);
}

pub(crate) fn open_big_picture_description(
    current: HoldButton,
    shown: ControllerKind,
) -> SharedString {
    match current {
        HoldButton::Start => t_args(
            "settings.overlay.open_with_desc_hold",
            &[
                ("button", shown.button_label(PadButton::Start)),
                ("guide", guide_label(shown)),
            ],
        ),
        HoldButton::Select => t_args(
            "settings.overlay.open_with_desc_hold",
            &[
                ("button", shown.button_label(PadButton::Select)),
                ("guide", guide_label(shown)),
            ],
        ),
        HoldButton::Guide => t_args(
            "settings.overlay.open_with_desc_guide",
            &[("guide", guide_label(shown))],
        ),
        HoldButton::Off => t("settings.overlay.open_with_desc_off"),
    }
}

pub(crate) fn render_open_big_picture_dropdown(
    current: HoldButton,
    shown: ControllerKind,
    cx: &App,
) -> AnyElement {
    let (fg, muted_fg) = {
        let theme = cx.theme();
        (theme.foreground, theme.muted_foreground)
    };
    let start_label = shown.button_label(PadButton::Start);
    let select_label = shown.button_label(PadButton::Select);
    let guide_name = guide_label(shown);

    let content = match current {
        HoldButton::Start => h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.overlay.trigger_hold")),
            )
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(fg)
                    .child(start_label),
            )
            .into_any_element(),
        HoldButton::Select => h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.overlay.trigger_hold")),
            )
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(fg)
                    .child(select_label),
            )
            .into_any_element(),
        HoldButton::Guide => h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.overlay.trigger_press")),
            )
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(fg)
                    .child(guide_name),
            )
            .into_any_element(),
        HoldButton::Off => div()
            .text_xs()
            .text_color(muted_fg)
            .child(t("settings.controller_map.overview.off"))
            .into_any_element(),
    };

    let hold_start_menu = t_args(
        "settings.overlay.open_with_hold_option",
        &[("button", start_label)],
    );
    let hold_select_menu = t_args(
        "settings.overlay.open_with_hold_option",
        &[("button", select_label)],
    );
    let press_guide_menu = t_args(
        "settings.overlay.open_with_press_option",
        &[("button", guide_name)],
    );

    Button::new("overlay-open-with")
        .debug_selector(|| "overlay-open-with".into())
        .w_full()
        .outline()
        .small()
        .rounded(CAPSULE_RADIUS)
        .dropdown_caret(true)
        .child(content)
        .dropdown_menu(move |menu, _, _| {
            menu.item(
                PopupMenuItem::new(hold_start_menu.clone())
                    .checked(current == HoldButton::Start)
                    .on_click(|_, _, cx| save_open_big_picture(cx, HoldButton::Start)),
            )
            .item(
                PopupMenuItem::new(hold_select_menu.clone())
                    .checked(current == HoldButton::Select)
                    .on_click(|_, _, cx| save_open_big_picture(cx, HoldButton::Select)),
            )
            .item(
                PopupMenuItem::new(press_guide_menu.clone())
                    .checked(current == HoldButton::Guide)
                    .on_click(|_, _, cx| save_open_big_picture(cx, HoldButton::Guide)),
            )
            .item(
                PopupMenuItem::new(t("settings.controller_map.overview.off"))
                    .checked(current == HoldButton::Off)
                    .on_click(|_, _, cx| save_open_big_picture(cx, HoldButton::Off)),
            )
        })
        .into_any_element()
}

pub(crate) fn render_volume_indicator_toggle(enabled: bool, cx: &App) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    h_flex()
        .debug_selector(|| "overlay-vol-indicator".into())
        .items_center()
        .gap_1p5()
        .child(
            div()
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.field.overlay_level_notice.label")),
        )
        .child(info_tip_icon(
            "overlay-vol-osd",
            t("settings.field.overlay_level_notice.help"),
            cx,
        ))
        .child(
            Switch::new("overlay-vol-indicator-switch")
                .small()
                .checked(enabled)
                .on_click(|checked: &bool, _, cx| {
                    let next = *checked;
                    save_overlay(cx, |o| o.level_notice = next);
                }),
        )
        .into_any_element()
}

pub(crate) fn chord_action_label(action: OverlayChordAction) -> SharedString {
    t(match action {
        OverlayChordAction::Screenshot => "settings.controller_map.overview.action_screenshot",
        OverlayChordAction::Clip => "settings.controller_map.overview.action_replay",
        OverlayChordAction::Moment => "settings.controller_map.overview.action_moment",
    })
}

pub(crate) fn volume_mode_glyph(mode: VolumeChordMode, shown: ControllerKind) -> SharedString {
    match mode {
        VolumeChordMode::DPadVertical => "↑↓".into(),
        VolumeChordMode::DPadHorizontal => "←→".into(),
        VolumeChordMode::Shoulders => format!(
            "{} / {}",
            shown.button_label(PadButton::LeftShoulder),
            shown.button_label(PadButton::RightShoulder)
        )
        .into(),
    }
}

fn volume_mode_menu_label(mode: VolumeChordMode, shown: ControllerKind) -> SharedString {
    match mode {
        VolumeChordMode::DPadVertical => t("settings.controller_map.overview.volume_dpad_vertical"),
        VolumeChordMode::DPadHorizontal => {
            t("settings.controller_map.overview.volume_dpad_horizontal")
        }
        VolumeChordMode::Shoulders => t_args(
            "settings.controller_map.overview.volume_shoulders",
            &[
                ("left", shown.button_label(PadButton::LeftShoulder)),
                ("right", shown.button_label(PadButton::RightShoulder)),
            ],
        ),
    }
}

pub(crate) fn render_single_chord_dropdown(
    id: &'static str,
    action: OverlayChordAction,
    overlay: &OverlayPrefs,
    shown: ControllerKind,
    cx: &App,
) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    let current_btn = overlay
        .chord_button(action)
        .and_then(PadButton::from_any_id);

    let content = match current_btn {
        Some(btn) => h_flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(guide_label(shown)),
            )
            .child(div().text_xs().text_color(muted_fg).child("+"))
            .child(render_button_badge(btn, shown, cx))
            .into_any_element(),
        None => div()
            .text_xs()
            .text_color(muted_fg)
            .child(t("settings.controller_map.overview.off"))
            .into_any_element(),
    };

    let current_id = current_btn.map(PadButton::id);
    Button::new(id)
        .debug_selector(move || id.to_owned())
        .w_full()
        .outline()
        .small()
        .rounded(CAPSULE_RADIUS)
        .dropdown_caret(true)
        .child(content)
        .dropdown_menu(move |mut menu, _, _| {
            menu = menu.item(
                PopupMenuItem::new(t("settings.controller_map.overview.off"))
                    .checked(current_id.is_none())
                    .on_click(move |_, _, cx| {
                        save_overlay(cx, |o| o.set_chord_button(action, None));
                    }),
            );
            for btn in REBINDABLE {
                let btn_id = btn.id();
                let label: SharedString =
                    format!("{} + {}", guide_label(shown), shown.button_label(btn)).into();
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .checked(current_id == Some(btn_id))
                        .on_click(move |_, _, cx| {
                            save_overlay(cx, |o| o.set_chord_button(action, Some(btn_id)));
                        }),
                );
            }
            menu
        })
        .into_any_element()
}

pub(crate) fn render_volume_chord_dropdown(
    overlay: &OverlayPrefs,
    shown: ControllerKind,
    cx: &App,
) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    let current_mode = overlay.volume_chord_mode();

    let content = match current_mode {
        Some(mode) => h_flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(guide_label(shown)),
            )
            .child(div().text_xs().text_color(muted_fg).child("+"))
            .child(render_text_keycap(volume_mode_glyph(mode, shown), cx))
            .into_any_element(),
        None => div()
            .text_xs()
            .text_color(muted_fg)
            .child(t("settings.controller_map.overview.off"))
            .into_any_element(),
    };

    Button::new("overlay-chord-volume")
        .debug_selector(|| "overlay-chord-volume".into())
        .w_full()
        .outline()
        .small()
        .rounded(CAPSULE_RADIUS)
        .dropdown_caret(true)
        .child(content)
        .dropdown_menu(move |mut menu, _, _| {
            menu = menu.item(
                PopupMenuItem::new(t("settings.controller_map.overview.off"))
                    .checked(current_mode.is_none())
                    .on_click(|_, _, cx| {
                        save_overlay(cx, |o| o.set_volume_chord_mode(None));
                    }),
            );
            for mode in VolumeChordMode::ALL {
                menu = menu.item(
                    PopupMenuItem::new(volume_mode_menu_label(mode, shown))
                        .checked(current_mode == Some(mode))
                        .on_click(move |_, _, cx| {
                            save_overlay(cx, |o| o.set_volume_chord_mode(Some(mode)));
                        }),
                );
            }
            menu
        })
        .into_any_element()
}

pub(crate) fn render_volume_step_pills(overlay: &OverlayPrefs, cx: &App) -> AnyElement {
    let (fg, muted_fg, primary, bg) = {
        let theme = cx.theme();
        (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        )
    };
    let border = hairline_color(cx);
    let current_step = overlay.volume_step() as u32;
    VOLUME_STEP_PRESETS
        .into_iter()
        .fold(
            h_flex().gap_1().flex_wrap().items_center().child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .mr_1()
                    .child(t("settings.controller_map.overview.in_steps_of")),
            ),
            |row, step| {
                let active = current_step == step;
                row.child(
                    div()
                        .id(("overlay-vol-step", step as usize))
                        .debug_selector(move || format!("overlay-vol-step-{step}"))
                        .keyboard_focusable(cx)
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded(CAPSULE_RADIUS)
                        .text_xs()
                        .font_medium()
                        .text_color(if active { fg } else { muted_fg })
                        .bg(if active {
                            primary.opacity(0.20)
                        } else {
                            bg.opacity(0.5)
                        })
                        .border_1()
                        .border_color(if active { primary } else { border })
                        .on_click(move |_, _, cx| {
                            save_overlay(cx, |o| o.volume_step = step);
                        })
                        .child(format!("{step}%")),
                )
            },
        )
        .into_any_element()
}

pub(crate) fn render_screenshot_key_dropdown(enabled: bool, cx: &App) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    let key_text = if cfg!(target_os = "macos") {
        "⌃⇧S"
    } else {
        "Ctrl+Shift+S"
    };
    let content = if enabled {
        render_text_keycap(key_text, cx)
    } else {
        div()
            .text_xs()
            .text_color(muted_fg)
            .child(t("settings.controller_map.overview.off"))
            .into_any_element()
    };
    Button::new("overlay-kb-screenshot")
        .outline()
        .small()
        .rounded(CAPSULE_RADIUS)
        .dropdown_caret(true)
        .child(content)
        .dropdown_menu(move |menu, _, _| {
            menu.item(
                PopupMenuItem::new(key_text)
                    .checked(enabled)
                    .on_click(|_, _, cx| {
                        save_overlay(cx, |o| o.screenshot_key = true);
                    }),
            )
            .item(
                PopupMenuItem::new(t("settings.controller_map.overview.off"))
                    .checked(!enabled)
                    .on_click(|_, _, cx| {
                        save_overlay(cx, |o| o.screenshot_key = false);
                    }),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_mode_glyphs_match_controller_family() {
        assert_eq!(
            volume_mode_glyph(VolumeChordMode::DPadVertical, ControllerKind::Xbox).as_ref(),
            "↑↓"
        );
        assert_eq!(
            volume_mode_glyph(VolumeChordMode::DPadHorizontal, ControllerKind::Xbox).as_ref(),
            "←→"
        );
        assert_eq!(
            volume_mode_glyph(VolumeChordMode::Shoulders, ControllerKind::Xbox).as_ref(),
            "LB / RB"
        );
        assert_eq!(
            volume_mode_glyph(VolumeChordMode::Shoulders, ControllerKind::PlayStation5).as_ref(),
            "L1 / R1"
        );
    }
}
