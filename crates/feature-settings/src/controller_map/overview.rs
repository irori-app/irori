//! Unified `Settings -> Controller -> Overview` screen:
//!
//! 1. Compact connected-controller selector strip with quick `Test vibration`
//!    action plus `Icons`, `Confirm`, and conditional `Reset buttons` controls
//!    inside one unified top card.
//! 2. Single-card direct-manipulation controller stage with dynamically sorted
//!    clickable binding cards, precision leader lines, clickable SVG buttons,
//!    inline remap picker dock, and a slim live footer (no redundant table).

mod diagram_stage;
mod diagram_views;
mod table_nav;
mod top_card;

#[cfg(test)]
pub(super) use diagram_stage::{arrange_pill_tops, stage_height_for_pills};
#[cfg(test)]
pub(super) use top_card::{apply_confirm_choice, is_custom_confirm};

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems, rgb,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, REBINDABLE};
use irori_bigpicture::gamepad::drawing::{self, Part, Shape};
use irori_bigpicture::gamepad::{self, ControllerKind, GamepadInput, PadButton};
use irori_ui::models;

use crate::controllers::connected_controllers;
use crate::widgets::{CAPSULE_RADIUS, group_panel};

use super::{ButtonMapPanel, Job};

/// Which navigation binding is currently hovered or edited in Overview.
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

/// Maximum width (in rem) for the Controller studio tabs (`Overview`, `Remaps`, `Test`)
/// so the controller diagram breathes comfortably on 16:9 and 21:9 ultrawide displays.
pub(crate) const CONTROLLER_MAX_WIDTH_REM: f32 = 128.0;

/// Minimum inner card width (in rem) for the side-by-side direct-callout diagram;
/// narrower viewports switch to the stacked compact layout.
const MIN_STAGE_W_REM: f32 = 49.0;

/// Combined width (in rem) of the outer collapsed icon rail (4.25), Settings nav
/// sidebar (15.0), content padding (2.5), card padding (1.75), and scrollbar/borders (1.5).
pub(super) const SETTINGS_CHROME_W_REM: f32 = 25.0;

/// Responsive stage geometry (in rem) computed from the active viewport size so
/// the controller scales smoothly from 1280px laptops up to 21:9 ultrawides while
/// fitting vertically without scrolling.
#[derive(Debug, Clone, Copy)]
pub(super) struct StageMetrics {
    pub(super) stage_w: f32,
    pub(super) svg_w: f32,
    pub(super) svg_h: f32,
    pub(super) svg_x: f32,
    pub(super) svg_y: f32,
    pub(super) stage_h: f32,
    pub(super) pill_w: f32,
    pub(super) pill_h: f32,
    pub(super) right_pill_x: f32,
    pub(super) top_pill_w: f32,
    pub(super) top_pill_y: f32,
}

impl StageMetrics {
    pub(super) fn compute(avail_w_rem: f32, vis_h_rem: f32) -> Self {
        let stage_w = avail_w_rem.clamp(MIN_STAGE_W_REM, 114.0);
        let pill_w = (stage_w * 0.23).clamp(13.8, 22.0);
        let leader_gap = (stage_w * 0.045).clamp(2.2, 5.2);
        let max_svg_w_from_w = (stage_w - 2.0 * (pill_w + leader_gap)).max(20.0);
        let avail_svg_h = (vis_h_rem - 23.0).clamp(15.0, 34.0);
        let max_svg_w_from_h = avail_svg_h * drawing::WIDTH / drawing::HEIGHT;
        let svg_w = max_svg_w_from_w.min(max_svg_w_from_h).clamp(21.0, 44.0);
        let svg_h = svg_w * drawing::HEIGHT / drawing::WIDTH;
        let svg_x = (stage_w - svg_w) * 0.5;
        let svg_y = (3.15 + (svg_w - 22.0) * 0.032).clamp(3.0, 3.85);
        let stage_h = svg_y + svg_h + 0.90;
        let pill_h = (2.35 + (svg_w - 22.0) * 0.028).clamp(2.30, 2.95);
        let top_pill_w = (svg_w * 0.96).clamp(24.0, 34.0);
        let top_pill_y = 0.30;
        let right_pill_x = stage_w - pill_w;
        Self {
            stage_w,
            svg_w,
            svg_h,
            svg_x,
            svg_y,
            stage_h,
            pill_w,
            pill_h,
            right_pill_x,
            top_pill_w,
            top_pill_y,
        }
    }
}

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
    pub(super) id: &'static str,
    pub(super) job: Job,
    pub(super) label_key: &'static str,
    pub(super) fixed: bool,
    pub(super) tip_key: Option<&'static str>,
}

pub(super) const BIG_PICTURE_NAV_ROWS: &[NavBindingRow] = &[
    NavBindingRow {
        id: "prev-collection",
        job: Job::Input(GamepadInput::PrevTrigger),
        label_key: "settings.controller_map.job.prev_collection",
        fixed: true,
        tip_key: None,
    },
    NavBindingRow {
        id: "prev-page",
        job: Job::Input(GamepadInput::PrevPage),
        label_key: "settings.controller_map.job.prev",
        fixed: false,
        tip_key: None,
    },
    NavBindingRow {
        id: "move",
        job: Job::Move,
        label_key: "settings.controller_map.job.move",
        fixed: true,
        tip_key: None,
    },
    NavBindingRow {
        id: "next-collection",
        job: Job::Input(GamepadInput::NextTrigger),
        label_key: "settings.controller_map.job.next_collection",
        fixed: true,
        tip_key: None,
    },
    NavBindingRow {
        id: "next-page",
        job: Job::Input(GamepadInput::NextPage),
        label_key: "settings.controller_map.job.next",
        fixed: false,
        tip_key: None,
    },
    NavBindingRow {
        id: "search",
        job: Job::Input(GamepadInput::Search),
        label_key: "settings.controller_map.job.search",
        fixed: false,
        tip_key: None,
    },
    NavBindingRow {
        id: "alt",
        job: Job::Input(GamepadInput::Alt),
        label_key: "settings.controller_map.job.alt",
        fixed: false,
        tip_key: None,
    },
    NavBindingRow {
        id: "back",
        job: Job::Input(GamepadInput::Back),
        label_key: "settings.controller_map.job.back",
        fixed: false,
        tip_key: None,
    },
    NavBindingRow {
        id: "confirm",
        job: Job::Input(GamepadInput::Confirm),
        label_key: "settings.controller_map.job.confirm",
        fixed: false,
        tip_key: Some("settings.controller_map.job.confirm_tip"),
    },
    NavBindingRow {
        id: "menu",
        job: Job::Input(GamepadInput::Menu),
        label_key: "settings.controller_map.job.menu",
        fixed: false,
        tip_key: None,
    },
];

impl ButtonMapPanel {
    /// Resolve the active highlight for `Overview` from active inline editing,
    /// card hover (`hovered_shortcut`), or direct SVG button hover (`hovered_part`).
    pub(super) fn resolved_overview_hover(
        &self,
        rows: &[NavBindingRow],
        map: &ButtonMap,
        actual: ControllerKind,
    ) -> Option<HoveredShortcut> {
        if let Some(editing) = self.editing_nav_input {
            return Some(HoveredShortcut::Nav(Job::Input(editing)));
        }
        if self.hovered_shortcut.is_some() {
            return self.hovered_shortcut;
        }
        let part = self.hovered_part?;
        for &row in rows {
            match row.job {
                Job::Move => {
                    if matches!(
                        part,
                        Part::LeftStick
                            | Part::Button(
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
                    if map
                        .button_for(input, actual)
                        .is_some_and(|b| Part::Button(b) == part)
                    {
                        return Some(HoveredShortcut::Nav(row.job));
                    }
                }
            }
        }
        if part == Part::Button(PadButton::Select) {
            return Some(HoveredShortcut::SwitchTop);
        }
        None
    }

    /// Handle direct clicks on a physical button overlay inside the `Overview` SVG.
    pub(in crate::controller_map) fn on_overview_svg_button_click(
        &mut self,
        button: PadButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let actual = Self::actual_kind(cx);
        if let Some(editing) = self.editing_nav_input {
            if REBINDABLE.contains(&button) {
                self.assign_nav_and_stop(editing, button, actual, window, cx);
            }
            return;
        }
        let prefs = Self::prefs(cx);
        let map = ButtonMap::from_prefs(&prefs);
        for &row in BIG_PICTURE_NAV_ROWS {
            if row.fixed {
                continue;
            }
            if let Job::Input(input) = row.job
                && map.button_for(input, actual) == Some(button)
            {
                self.start_editing_nav(input, window, cx);
                return;
            }
        }
    }

    /// Assign `button` to Big Picture navigation `input` and exit remap mode.
    pub(in crate::controller_map) fn assign_nav_and_stop(
        &mut self,
        input: GamepadInput,
        button: PadButton,
        actual: ControllerKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        table_nav::assign_nav_button(input, button, actual, window, cx);
        self.stop_editing(cx);
    }

    /// Render the complete `Settings -> Controller -> Overview` view.
    pub(super) fn render_overview(
        &mut self,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let vis = irori_ui::style::visible_size(window);
        let rem = f32::from(window.rem_size()).max(1.0);
        let vis_w_rem = f32::from(vis.width) / rem;
        let vis_h_rem = f32::from(vis.height) / rem;
        let avail_w_rem =
            (vis_w_rem - SETTINGS_CHROME_W_REM).clamp(0.0, CONTROLLER_MAX_WIDTH_REM - 4.5);
        let compact_stage = avail_w_rem < MIN_STAGE_W_REM;
        let metrics = StageMetrics::compute(avail_w_rem, vis_h_rem);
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
        let stage_el = self.render_nav_diagram(
            BIG_PICTURE_NAV_ROWS,
            "settings.controller_map.overview.tap_big_picture_guide",
            &map,
            actual,
            shown,
            &live_snap,
            compact_stage,
            metrics,
            cx,
        );
        let dock_and_footer = self.render_overview_dock_and_footer(
            BIG_PICTURE_NAV_ROWS,
            &map,
            actual,
            shown,
            !controllers.is_empty(),
            cx,
        );

        let editing = self.editing_nav_input.is_some();
        let primary = cx.theme().primary;

        let hero_card = group_panel(cx)
            .debug_selector(|| "overview-stage-card".into())
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .when(editing, |d| d.border_color(primary))
            .child(div().w_full().min_w_0().px_3p5().py_3().child(stage_el))
            .child(dock_and_footer);

        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .track_focus(&self.focus)
            .when(editing, |el| {
                el.capture_key_down(cx.listener(Self::on_key_down))
            })
            .child(top_card)
            .child(hero_card)
            .into_any_element()
    }
}
