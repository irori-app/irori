//! Reusable Big Picture and in-game shortcut controls used by
//! `Settings -> Controller -> Shortcuts`.

use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, Size, StyledExt as _};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div,
};
use irori_core::settings::{
    HoldButton, OverlayChordAction, OverlayPrefs, OverlayToggleTrigger, VolumeChordMode,
};
use irori_ui::backend;
use irori_ui::gamepad::bindings::REBINDABLE;
use irori_ui::gamepad::{ControllerKind, PadButton};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use crate::widgets::{CAPSULE_RADIUS, info_tip_icon, neutral_pill_tag};

use super::{
    capsule_dropdown, card_box, guide_label, menu_choice, render_button_badge, render_text_keycap,
    row, txt_xs, wrap_row,
};

const VOLUME_STEP_PRESETS: [u32; 3] = [2, 5, 10];

pub(crate) fn save_overlay(cx: &mut App, update: impl FnOnce(&mut OverlayPrefs)) {
    backend(cx).settings.update_app(|s| update(&mut s.overlay));
}

fn save_open_big_picture(cx: &mut App, button: HoldButton) {
    backend(cx)
        .settings
        .update_app(|s| s.ui.big_picture_hold_button = button);
}

fn off_label(cx: &App) -> AnyElement {
    txt_xs(
        t("settings.controller_map.overview.off"),
        UiColors::of(cx).muted,
    )
    .into_any_element()
}

fn guide_chord_preview(shown: ControllerKind, badge: AnyElement, cx: &App) -> AnyElement {
    let muted = UiColors::of(cx).muted;
    row()
        .gap_1p5()
        .child(txt_xs(guide_label(shown), muted))
        .child(txt_xs("+", muted))
        .child(badge)
        .into_any_element()
}

fn shortcut_dropdown(
    id: &'static str,
    full_width: bool,
    content: AnyElement,
    build_menu: impl Fn(PopupMenu) -> PopupMenu + 'static,
) -> AnyElement {
    let mut btn = capsule_dropdown(id, Size::Small).child(content);
    if full_width {
        btn = btn.debug_selector(move || id.to_owned()).w_full();
    }
    btn.dropdown_menu(move |menu, _, _| build_menu(menu))
        .into_any_element()
}

pub(crate) fn open_big_picture_description(
    current: HoldButton,
    shown: ControllerKind,
) -> SharedString {
    match current {
        HoldButton::Start | HoldButton::Select => {
            let btn = if current == HoldButton::Start {
                PadButton::Start
            } else {
                PadButton::Select
            };
            t_args(
                "settings.overlay.open_with_desc_hold",
                &[
                    ("button", shown.button_label(btn)),
                    ("guide", guide_label(shown)),
                ],
            )
        }
        HoldButton::Guide => t_args(
            "settings.overlay.open_with_desc_guide",
            &[("guide", guide_label(shown))],
        ),
        HoldButton::Off => t("settings.overlay.open_with_desc_off"),
    }
}

pub(crate) fn overlay_trigger_description(
    overlay: &OverlayPrefs,
    shown: ControllerKind,
    in_steam: bool,
) -> SharedString {
    if in_steam {
        return t_args(
            "settings.overlay.trigger_desc_steam_mode",
            &[
                ("select", shown.button_label(PadButton::Select)),
                ("start", shown.button_label(PadButton::Start)),
                ("guide", guide_label(shown)),
            ],
        );
    }
    match overlay.effective_toggle_trigger(false) {
        OverlayToggleTrigger::Guide => t_args(
            "settings.overlay.trigger_desc_guide",
            &[("guide", guide_label(shown))],
        ),
        OverlayToggleTrigger::SelectStart => t_args(
            "settings.overlay.trigger_desc_select_start",
            &[
                ("select", shown.button_label(PadButton::Select)),
                ("start", shown.button_label(PadButton::Start)),
            ],
        ),
    }
}

pub(crate) fn render_overlay_trigger_dropdown(
    overlay: &OverlayPrefs,
    shown: ControllerKind,
    in_steam: bool,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let guide_n = guide_label(shown);
    let select_start_label: SharedString = format!(
        "{} + {}",
        shown.button_label(PadButton::Select),
        shown.button_label(PadButton::Start)
    )
    .into();
    let effective = overlay.effective_toggle_trigger(in_steam);
    let current_label = match effective {
        OverlayToggleTrigger::Guide => guide_n.into(),
        OverlayToggleTrigger::SelectStart => select_start_label.clone(),
    };
    let content = row()
        .gap_1()
        .child(txt_xs(current_label, c.fg).font_medium())
        .into_any_element();
    if in_steam {
        return render_text_keycap(select_start_label, cx);
    }
    let guide_opt = t_args(
        "settings.overlay.trigger_option_guide",
        &[("guide", guide_n)],
    );
    let chord_opt = t_args(
        "settings.overlay.trigger_option_select_start",
        &[
            ("select", shown.button_label(PadButton::Select)),
            ("start", shown.button_label(PadButton::Start)),
        ],
    );
    shortcut_dropdown("overlay-ingame-trigger", true, content, move |menu| {
        menu.item(menu_choice(
            guide_opt.clone(),
            effective == OverlayToggleTrigger::Guide,
            |cx| save_overlay(cx, |o| o.toggle_trigger = OverlayToggleTrigger::Guide),
        ))
        .item(menu_choice(
            chord_opt.clone(),
            effective == OverlayToggleTrigger::SelectStart,
            |cx| save_overlay(cx, |o| o.toggle_trigger = OverlayToggleTrigger::SelectStart),
        ))
    })
}

pub(crate) fn render_open_big_picture_dropdown(
    current: HoldButton,
    shown: ControllerKind,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let (start_l, select_l, guide_n) = (
        shown.button_label(PadButton::Start),
        shown.button_label(PadButton::Select),
        guide_label(shown),
    );
    let pair = |prefix_key: &'static str, name: &'static str| {
        row()
            .gap_1()
            .child(txt_xs(t(prefix_key), c.muted))
            .child(txt_xs(name, c.fg).font_medium())
            .into_any_element()
    };
    let content = match current {
        HoldButton::Start => pair("settings.overlay.trigger_hold", start_l),
        HoldButton::Select => pair("settings.overlay.trigger_hold", select_l),
        HoldButton::Guide => pair("settings.overlay.trigger_press", guide_n),
        HoldButton::Off => off_label(cx),
    };
    let opt = |key, btn| t_args(key, &[("button", btn)]);
    let options = [
        (
            HoldButton::Start,
            opt("settings.overlay.open_with_hold_option", start_l),
        ),
        (
            HoldButton::Select,
            opt("settings.overlay.open_with_hold_option", select_l),
        ),
        (
            HoldButton::Guide,
            opt("settings.overlay.open_with_press_option", guide_n),
        ),
        (HoldButton::Off, t("settings.controller_map.overview.off")),
    ];
    shortcut_dropdown("overlay-open-with", true, content, move |menu| {
        options.iter().fold(menu, |m, (choice, label)| {
            let choice = *choice;
            m.item(menu_choice(label.clone(), current == choice, move |cx| {
                save_open_big_picture(cx, choice);
            }))
        })
    })
}

pub(crate) fn render_volume_indicator_toggle(enabled: bool, cx: &App) -> AnyElement {
    let sw = Switch::new("overlay-vol-indicator-switch")
        .small()
        .checked(enabled)
        .on_click(|checked: &bool, _, cx| {
            let next = *checked;
            save_overlay(cx, |o| o.level_notice = next);
        });
    row()
        .debug_selector(|| "overlay-vol-indicator".into())
        .gap_1p5()
        .child(txt_xs(
            t("settings.field.overlay_level_notice.label"),
            UiColors::of(cx).muted,
        ))
        .child(info_tip_icon(
            "overlay-vol-osd",
            t("settings.field.overlay_level_notice.help"),
            cx,
        ))
        .child(sw)
        .into_any_element()
}

pub(crate) fn chord_action_label(action: OverlayChordAction) -> SharedString {
    t(match action {
        OverlayChordAction::Screenshot => "settings.controller_map.overview.action_screenshot",
        OverlayChordAction::Clip => "settings.controller_map.overview.action_replay",
        OverlayChordAction::Moment => "settings.controller_map.overview.action_moment",
        OverlayChordAction::Osk => "settings.controller_map.overview.action_osk",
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

/// Locale key describing how an in-game shortcut is triggered while running
/// inside Steam Game Mode (`SteamGamepadUI=1`), where Steam intercepts `Guide`.
pub(crate) fn game_mode_shortcut_key(action: OverlayChordAction) -> &'static str {
    match action {
        OverlayChordAction::Osk => "settings.controller_map.overview.steam_osk",
        OverlayChordAction::Screenshot => "settings.controller_map.overview.steam_screenshot",
        OverlayChordAction::Clip | OverlayChordAction::Moment => {
            "settings.controller_map.overview.quick_access"
        }
    }
}

pub(crate) fn render_single_chord_dropdown(
    id: &'static str,
    action: OverlayChordAction,
    overlay: &OverlayPrefs,
    shown: ControllerKind,
    cx: &App,
) -> AnyElement {
    if irori_core::platform::in_steam_game_mode() {
        return div()
            .debug_selector(move || id.to_owned())
            .child(neutral_pill_tag(t(game_mode_shortcut_key(action)), cx))
            .into_any_element();
    }
    let cur = overlay
        .chord_button(action)
        .and_then(PadButton::from_any_id);
    let content = match cur {
        Some(btn) => guide_chord_preview(shown, render_button_badge(btn, shown, cx), cx),
        None => off_label(cx),
    };
    let cur_id = cur.map(PadButton::id);
    shortcut_dropdown(id, true, content, move |mut menu| {
        menu = menu.item(menu_choice(
            t("settings.controller_map.overview.off"),
            cur_id.is_none(),
            move |cx| save_overlay(cx, |o| o.set_chord_button(action, None)),
        ));
        for btn in REBINDABLE {
            let btn_id = btn.id();
            let label = format!("{} + {}", guide_label(shown), shown.button_label(btn));
            menu = menu.item(menu_choice(label, cur_id == Some(btn_id), move |cx| {
                save_overlay(cx, |o| o.set_chord_button(action, Some(btn_id)));
            }));
        }
        menu
    })
}

pub(crate) fn render_volume_chord_dropdown(
    overlay: &OverlayPrefs,
    shown: ControllerKind,
    cx: &App,
) -> AnyElement {
    if irori_core::platform::in_steam_game_mode() {
        return div()
            .debug_selector(|| "overlay-chord-volume".into())
            .child(neutral_pill_tag(
                t("settings.controller_map.overview.quick_access"),
                cx,
            ))
            .into_any_element();
    }
    let cur = overlay.volume_chord_mode();
    let content = match cur {
        Some(mode) => guide_chord_preview(
            shown,
            render_text_keycap(volume_mode_glyph(mode, shown), cx),
            cx,
        ),
        None => off_label(cx),
    };
    shortcut_dropdown("overlay-chord-volume", true, content, move |mut menu| {
        menu = menu.item(menu_choice(
            t("settings.controller_map.overview.off"),
            cur.is_none(),
            |cx| save_overlay(cx, |o| o.set_volume_chord_mode(None)),
        ));
        for mode in VolumeChordMode::ALL {
            menu = menu.item(menu_choice(
                volume_mode_menu_label(mode, shown),
                cur == Some(mode),
                move |cx| save_overlay(cx, |o| o.set_volume_chord_mode(Some(mode))),
            ));
        }
        menu
    })
}

pub(crate) fn render_volume_step_pills(overlay: &OverlayPrefs, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let current_step = overlay.volume_step() as u32;
    wrap_row()
        .gap_1()
        .child(txt_xs(t("settings.controller_map.overview.in_steps_of"), c.muted).mr_1())
        .children(VOLUME_STEP_PRESETS.into_iter().map(|step| {
            let active = current_step == step;
            let bg = if active {
                c.primary.opacity(0.20)
            } else {
                c.bg.opacity(0.5)
            };
            let bd = if active { c.primary } else { c.hairline };
            card_box(CAPSULE_RADIUS, bg, bd)
                .id(("overlay-vol-step", step as usize))
                .debug_selector(move || format!("overlay-vol-step-{step}"))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .px_2()
                .py_0p5()
                .text_xs()
                .font_medium()
                .text_color(if active { c.fg } else { c.muted })
                .on_click(move |_, _, cx| save_overlay(cx, |o| o.volume_step = step))
                .child(format!("{step}%"))
        }))
        .into_any_element()
}

pub(crate) fn render_screenshot_key_dropdown(enabled: bool, cx: &App) -> AnyElement {
    let key_text = if cfg!(target_os = "macos") {
        "⌃⇧S"
    } else {
        "Ctrl+Shift+S"
    };
    let content = if enabled {
        render_text_keycap(key_text, cx)
    } else {
        off_label(cx)
    };
    shortcut_dropdown("overlay-kb-screenshot", false, content, move |menu| {
        menu.item(menu_choice(key_text, enabled, |cx| {
            save_overlay(cx, |o| o.screenshot_key = true)
        }))
        .item(menu_choice(
            t("settings.controller_map.overview.off"),
            !enabled,
            |cx| save_overlay(cx, |o| o.screenshot_key = false),
        ))
    })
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

    #[test]
    fn game_mode_shortcut_keys_point_to_steam_or_quick_access() {
        assert_eq!(
            game_mode_shortcut_key(OverlayChordAction::Osk),
            "settings.controller_map.overview.steam_osk"
        );
        assert_eq!(
            game_mode_shortcut_key(OverlayChordAction::Screenshot),
            "settings.controller_map.overview.steam_screenshot"
        );
        assert_eq!(
            game_mode_shortcut_key(OverlayChordAction::Clip),
            "settings.controller_map.overview.quick_access"
        );
        assert_eq!(
            game_mode_shortcut_key(OverlayChordAction::Moment),
            "settings.controller_map.overview.quick_access"
        );
    }

    #[test]
    fn overlay_trigger_respects_steam_game_mode_override() {
        let prefs = OverlayPrefs::default();
        assert_eq!(
            prefs.effective_toggle_trigger(false),
            OverlayToggleTrigger::Guide
        );
        assert_eq!(
            prefs.effective_toggle_trigger(true),
            OverlayToggleTrigger::SelectStart
        );
    }
}
