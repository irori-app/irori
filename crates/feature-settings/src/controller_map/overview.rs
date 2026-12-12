//! Unified `Settings -> Controller -> Overview` screen:
//!
//! 1. Compact connected-controller selector strip + `Buttons` (glyph family)
//!    and `Confirm` button preferences inside one unified top card.
//! 2. Two-context segmented pill bar: `Big Picture` and `Overlay open` (no
//!    `PrevTab`/`NextTab` hijack so LB/RB stay bound to the top sub-tab bar).
//! 3. Purely visual controller diagram with dotted callouts synchronized on
//!    hover with the navigation table below.
//! 4. Unified `Action | Controller` table rendered in `group_panel(cx)` for
//!    rebinding Irori navigation buttons.

mod diagram_stage;
mod diagram_views;
mod table_nav;
mod top_card;

#[cfg(test)]
pub(super) use diagram_stage::{arrange_pill_tops, stage_height_for_pills};
#[cfg(test)]
pub(super) const TEST_PILL_H_REM: f32 = PILL_H_REM;
#[cfg(test)]
pub(super) const TEST_SVG_Y_REM: f32 = SVG_Y_REM;

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, rems, rgb,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::drawing::{self, Shape};
use irori_bigpicture::gamepad::{self, ControllerKind, GamepadInput, PadButton};
use irori_ui::i18n::t;
use irori_ui::models;

use crate::controllers::connected_controllers;
use crate::widgets::CAPSULE_RADIUS;

use super::{ButtonMapPanel, Job};

/// Which navigation binding is currently hovered in the Overview diagram or table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoveredShortcut {
    SwitchTop,
    Nav(Job),
}

/// Family-appropriate label for the `Select + Start` in-game Big Picture switch chord.
pub(super) fn select_start_label(shown: ControllerKind) -> SharedString {
    format!(
        "{} + {}",
        shown.button_label(PadButton::Select),
        shown.button_label(PadButton::Start),
    )
    .into()
}

// Fixed logical geometry (in rem) for the centered dotted-callout diagram stage.
const STAGE_W_REM: f32 = 47.5;
const SVG_W_REM: f32 = 19.6;
const SVG_H_REM: f32 = SVG_W_REM * drawing::HEIGHT / drawing::WIDTH;
const SVG_X_REM: f32 = (STAGE_W_REM - SVG_W_REM) * 0.5;
const SVG_Y_REM: f32 = 2.85;
const STAGE_H_REM: f32 = SVG_Y_REM + SVG_H_REM + 0.5;
const PILL_W_REM: f32 = 12.8;
const PILL_H_REM: f32 = 2.05;
const RIGHT_PILL_X_REM: f32 = STAGE_W_REM - PILL_W_REM;
const TOP_PILL_W_REM: f32 = 23.0;
const TOP_PILL_Y_REM: f32 = 0.25;

/// Semantic accent color for a face button according to controller family.
fn face_button_accent(button: PadButton, shown: ControllerKind) -> Option<(Hsla, Hsla)> {
    let dark_fg: Hsla = rgb(0x0b1016).into();
    let light_fg: Hsla = rgb(0xf8fafc).into();
    match Shape::of(shown) {
        Shape::Offset => match button {
            PadButton::South => Some((rgb(0x22c55e).into(), dark_fg)),
            PadButton::East => Some((rgb(0xef4444).into(), light_fg)),
            PadButton::West => Some((rgb(0x3b82f6).into(), light_fg)),
            PadButton::North => Some((rgb(0xeab308).into(), dark_fg)),
            _ => None,
        },
        Shape::PlayStation => match button {
            PadButton::South => Some((rgb(0x60a5fa).into(), dark_fg)),
            PadButton::East => Some((rgb(0xf87171).into(), dark_fg)),
            PadButton::West => Some((rgb(0xe879f9).into(), dark_fg)),
            PadButton::North => Some((rgb(0x34d399).into(), dark_fg)),
            _ => None,
        },
        Shape::Nintendo => None,
    }
}

/// Compact badge for any physical button: colored circle for Xbox/PlayStation
/// face buttons, crisp rounded keycap for shoulders, system buttons, or D-pad.
pub(crate) fn render_button_badge(
    button: PadButton,
    shown: ControllerKind,
    cx: &App,
) -> AnyElement {
    let label = shown.button_label(button);
    let is_face = matches!(
        button,
        PadButton::South | PadButton::East | PadButton::West | PadButton::North
    );
    if is_face {
        let theme = cx.theme();
        let (bg, fg, border) = match face_button_accent(button, shown) {
            Some((bg, fg)) => (bg, fg, bg),
            None => (theme.secondary, theme.foreground, theme.border),
        };
        return div()
            .size_5()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(CAPSULE_RADIUS)
            .bg(bg)
            .border_1()
            .border_color(border)
            .text_xs()
            .font_bold()
            .text_color(fg)
            .child(label)
            .into_any_element();
    }
    render_text_keycap(label, cx)
}

/// Compact dark rounded keycap pill (`Guide`, `RB`, `↑↓`, `Ctrl+Shift+O`, etc.).
pub(crate) fn render_text_keycap(label: impl Into<SharedString>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .h_5()
        .min_w(rems(1.45))
        .px_1p5()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(CAPSULE_RADIUS)
        .bg(theme.muted.opacity(0.85))
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .font_semibold()
        .text_color(theme.foreground)
        .child(label.into())
        .into_any_element()
}

/// One Big Picture navigation binding shown in Overview.
#[derive(Clone, Copy)]
pub(super) struct NavBindingRow {
    pub(super) job: Job,
    pub(super) label_key: &'static str,
}

const BIG_PICTURE_NAV_ROWS: &[NavBindingRow] = &[
    NavBindingRow {
        job: Job::Input(GamepadInput::PrevPage),
        label_key: "settings.controller_map.job.prev",
    },
    NavBindingRow {
        job: Job::Input(GamepadInput::Menu),
        label_key: "settings.controller_map.job.menu",
    },
    NavBindingRow {
        job: Job::Move,
        label_key: "settings.controller_map.job.move",
    },
    NavBindingRow {
        job: Job::Input(GamepadInput::NextPage),
        label_key: "settings.controller_map.job.next",
    },
    NavBindingRow {
        job: Job::Input(GamepadInput::Search),
        label_key: "settings.controller_map.job.search",
    },
    NavBindingRow {
        job: Job::Input(GamepadInput::Alt),
        label_key: "settings.controller_map.job.alt",
    },
    NavBindingRow {
        job: Job::Input(GamepadInput::Back),
        label_key: "settings.controller_map.job.back",
    },
    NavBindingRow {
        job: Job::Input(GamepadInput::Confirm),
        label_key: "settings.controller_map.job.confirm",
    },
];

impl ButtonMapPanel {
    /// Resolve the active hover highlight for `Overview` from either table/pill
    /// hover (`hovered_shortcut`) or direct SVG button hover (`hovered_part`).
    pub(super) fn resolved_overview_hover(
        &self,
        rows: &[NavBindingRow],
        map: &ButtonMap,
        actual: ControllerKind,
    ) -> Option<HoveredShortcut> {
        if self.hovered_shortcut.is_some() {
            return self.hovered_shortcut;
        }
        let part = self.hovered_part?;
        for &row in rows {
            match row.job {
                Job::Move => {
                    if matches!(
                        part,
                        irori_bigpicture::gamepad::drawing::Part::LeftStick
                            | irori_bigpicture::gamepad::drawing::Part::Button(
                                PadButton::DPadUp
                                    | PadButton::DPadDown
                                    | PadButton::DPadLeft
                                    | PadButton::DPadRight
                            )
                    ) {
                        return Some(HoveredShortcut::Nav(Job::Move));
                    }
                }
                Job::Input(input) => {
                    if map.button_for(input, actual).is_some_and(|b| {
                        irori_bigpicture::gamepad::drawing::Part::Button(b) == part
                    }) {
                        return Some(HoveredShortcut::Nav(row.job));
                    }
                }
            }
        }
        if part == irori_bigpicture::gamepad::drawing::Part::Button(PadButton::Select) {
            return Some(HoveredShortcut::SwitchTop);
        }
        None
    }

    /// Render the complete `Settings -> Controller -> Overview` view.
    pub(super) fn render_overview(
        &mut self,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content_rem = (f32::from(irori_ui::style::visible_size(window).width)
            / f32::from(window.rem_size())
            - 22.0)
            .max(0.0);
        let compact_stage = content_rem < STAGE_W_REM;
        let app_settings = models(cx).settings.read(cx).app.clone();
        let prefs = &app_settings.controller;

        let map = ButtonMap::from_prefs(prefs);
        let actual = Self::actual_kind(cx);
        let shown = map.display_kind(actual);
        let controllers = connected_controllers(cx);
        let live_snap = gamepad::model(cx)
            .map(|m| m.read(cx).telemetry().clone())
            .unwrap_or_default();

        let top_card = self.render_overview_top_card(prefs, &map, &controllers, actual, shown, cx);
        let hint_line = div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(t("settings.controller_map.ctx.hint_big_picture"));

        let stage_el = self.render_nav_diagram(
            BIG_PICTURE_NAV_ROWS,
            "settings.controller_map.overview.tap_big_picture_guide",
            &map,
            actual,
            shown,
            &live_snap,
            compact_stage,
            cx,
        );
        let bottom_el = self.render_nav_table(BIG_PICTURE_NAV_ROWS, prefs, &map, actual, shown, cx);

        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .track_focus(&self.focus)
            .child(top_card)
            .child(hint_line)
            .child(stage_el)
            .child(bottom_el)
            .into_any_element()
    }
}
