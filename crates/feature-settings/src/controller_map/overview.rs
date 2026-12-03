//! Unified `Settings -> Controller -> Overview` screen:
//!
//! 1. Single top card with live controller status, `Buttons drawn as`, and
//!    `Confirm button` (with inline colored face-button badge).
//! 2. Context pill bar: `In a game`, `Outside games`, `Overlay open`, and
//!    `Big Picture`.
//! 3. Consistent airy interactive controller diagram across all four contexts,
//!    with GPU-drawn dotted callout lines anchored to each button perimeter and
//!    pointing to clickable shortcut pills.
//! 4. Unified Action table below the diagram (`Action | Controller | Keyboard`
//!    on `In a game`; `Action | Controller` on `Outside games`, `Overlay open`,
//!    and `Big Picture`), with inline overlay-off banner + `Turn on the overlay`
//!    button, inline `2% / 5% / 10%` volume step pills, and the Steam Guide note.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, PathBuilder, SharedString, StatefulInteractiveElement as _, Styled as _,
    canvas, div, img, point, px, rems, rgb,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, REBINDABLE};
use irori_bigpicture::gamepad::drawing::{self, Colours, Part, Shape};
use irori_bigpicture::gamepad::{self, ControllerInfo, ControllerKind, GamepadInput, PadButton};
use irori_bigpicture::overlay::support::{Os, Support, shortcut_label};
use irori_core::controller_prefs::{ConfirmButton, ControllerPrefs, GlyphStyle};
use irori_core::settings::{HoldButton, OverlayChordAction, OverlayPrefs, VolumeChordMode};
use irori_services::ShortcutState;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::appearance::hex;
use crate::controllers::{battery_text, kind_text, render_connection_badge};

use super::stage::OverlaySpec;
use super::{
    ButtonMapPanel, Job, confirm_label, glyph_style_label, guide_label, layout_family_name, wizard,
};

/// Context pills shown on `Settings -> Controller -> Overview`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverviewContext {
    InGame,
    OutsideGames,
    OverlayOpen,
    BigPicture,
}

impl OverviewContext {
    pub(crate) const ALL: [Self; 4] = [
        Self::InGame,
        Self::OutsideGames,
        Self::OverlayOpen,
        Self::BigPicture,
    ];

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            Self::InGame => "settings.controller_map.ctx.in_game",
            Self::OutsideGames => "settings.controller_map.ctx.outside_games",
            Self::OverlayOpen => "settings.controller_map.ctx.overlay_open",
            Self::BigPicture => "settings.controller_map.ctx.big_picture",
        })
    }

    pub(crate) fn hint(self) -> SharedString {
        t(match self {
            Self::InGame => "settings.controller_map.ctx.hint_in_game",
            Self::OutsideGames => "settings.controller_map.ctx.hint_outside_games",
            Self::OverlayOpen => "settings.controller_map.ctx.hint_overlay_open",
            Self::BigPicture => "settings.controller_map.ctx.hint_big_picture",
        })
    }
}

/// Which shortcut or binding pill is currently hovered in the Overview diagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoveredShortcut {
    GuideTop,
    Single(OverlayChordAction),
    Volume,
    HoldBigPicture,
    Nav(Job),
}

const VOLUME_STEP_PRESETS: [u32; 3] = [2, 5, 10];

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
const TOP_PILL_W_REM: f32 = 16.4;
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
pub(super) fn render_button_badge(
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
            .rounded_full()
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
fn render_text_keycap(label: impl Into<SharedString>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .h_5()
        .min_w(rems(1.45))
        .px_1p5()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme.muted.opacity(0.85))
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .font_semibold()
        .text_color(theme.foreground)
        .child(label.into())
        .into_any_element()
}

fn volume_mode_glyph(mode: VolumeChordMode, shown: ControllerKind) -> SharedString {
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

fn hold_button_label(choice: HoldButton, shown: ControllerKind) -> SharedString {
    match choice {
        HoldButton::Off => t("settings.controller_map.overview.off"),
        HoldButton::Start => shown.button_label(PadButton::Start).into(),
        HoldButton::Select => shown.button_label(PadButton::Select).into(),
    }
}

fn chord_action_label(action: OverlayChordAction) -> SharedString {
    t(match action {
        OverlayChordAction::Screenshot => "settings.controller_map.overview.action_screenshot",
        OverlayChordAction::Clip => "settings.controller_map.overview.action_replay",
        OverlayChordAction::Moment => "settings.controller_map.overview.action_moment",
    })
}

/// One navigation binding shown on `Overlay open` or `Big Picture`.
#[derive(Clone, Copy)]
struct NavBindingRow {
    job: Job,
    label_key: &'static str,
}

const OVERLAY_NAV_ROWS: &[NavBindingRow] = &[
    NavBindingRow {
        job: Job::Input(GamepadInput::PrevPage),
        label_key: "settings.controller_map.overview.overlay_prev_tab",
    },
    NavBindingRow {
        job: Job::Move,
        label_key: "settings.controller_map.overview.overlay_move",
    },
    NavBindingRow {
        job: Job::Input(GamepadInput::NextPage),
        label_key: "settings.controller_map.overview.overlay_next_tab",
    },
    NavBindingRow {
        job: Job::Input(GamepadInput::Back),
        label_key: "settings.controller_map.overview.overlay_back",
    },
    NavBindingRow {
        job: Job::Input(GamepadInput::Confirm),
        label_key: "settings.controller_map.overview.overlay_select",
    },
];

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

/// One dotted elbow line drawn over the diagram connecting a button edge to its pill (in rem).
#[derive(Clone, Copy)]
struct ConnectorLine {
    /// Button perimeter point on the stage `(x_rem, y_rem)`.
    from: (f32, f32),
    /// Pill edge anchor `(x_rem, y_rem)`.
    to: (f32, f32),
    /// Optional vertical elbow x coordinate; `None` draws a straight line.
    elbow_x: Option<f32>,
    /// Whether this connector is highlighted (hovered).
    active: bool,
    /// Dimmed when the overlay is off and this shortcut requires it.
    dimmed: bool,
}

/// Offset a connector start point from button center toward its pill edge so
/// dotted lines never cover button labels.
fn button_perimeter_point(
    part: Part,
    center: (f32, f32),
    dx_sign: f32,
    dy_sign: f32,
) -> (f32, f32) {
    let (rx, ry) = match part {
        Part::Button(PadButton::LeftShoulder | PadButton::RightShoulder) => (1.55, 0.48),
        Part::Button(PadButton::Guide) => (0.68, 0.72),
        Part::Button(
            PadButton::DPadUp | PadButton::DPadDown | PadButton::DPadLeft | PadButton::DPadRight,
        ) => (0.95, 0.95),
        Part::LeftStick | Part::RightStick => (1.10, 1.10),
        Part::Button(PadButton::Start | PadButton::Select) => (0.62, 0.62),
        _ => (0.76, 0.76),
    };
    (center.0 + dx_sign * rx, center.1 + dy_sign * ry)
}

/// Paint dotted segments along a polyline of pixel points plus a small start dot.
fn paint_dotted_polyline(
    pts: &[(f32, f32)],
    color: Hsla,
    stroke_px: f32,
    window: &mut gpui_kit::Window,
) {
    const DASH: f32 = 2.6;
    const GAP: f32 = 3.8;
    const STEP: f32 = DASH + GAP;

    if let Some(&(sx, sy)) = pts.first() {
        // Subtle anchor tick at the button edge.
        let r = stroke_px * 1.15;
        let mut dot = PathBuilder::stroke(px(stroke_px * 1.4));
        dot.move_to(point(px(sx - r * 0.5), px(sy)));
        dot.line_to(point(px(sx + r * 0.5), px(sy)));
        if let Ok(path) = dot.build() {
            window.paint_path(path, color);
        }
    }

    for seg in pts.windows(2) {
        let (x0, y0) = seg[0];
        let (x1, y1) = seg[1];
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len = dx.hypot(dy);
        if len < 0.5 {
            continue;
        }
        let ux = dx / len;
        let uy = dy / len;
        let mut d = 0.0;
        while d < len {
            let end = (d + DASH).min(len);
            let mut pb = PathBuilder::stroke(px(stroke_px));
            pb.move_to(point(px(x0 + ux * d), px(y0 + uy * d)));
            pb.line_to(point(px(x0 + ux * end), px(y0 + uy * end)));
            if let Ok(path) = pb.build() {
                window.paint_path(path, color);
            }
            d += STEP;
        }
    }
}

/// Lay out callout pill `top` positions vertically without overlapping, staying
/// as close as possible to each button's natural Y coordinate.
fn arrange_pill_tops(desired_centers: &[f32], min_y: f32, max_y: f32) -> Vec<f32> {
    let min_gap = PILL_H_REM + 0.36;
    let mut tops: Vec<f32> = desired_centers
        .iter()
        .map(|&cy| (cy - PILL_H_REM * 0.5).clamp(min_y, max_y - PILL_H_REM))
        .collect();
    for i in 1..tops.len() {
        if tops[i] < tops[i - 1] + min_gap {
            tops[i] = tops[i - 1] + min_gap;
        }
    }
    if let Some(&last) = tops.last() {
        let overflow = (last + PILL_H_REM) - max_y;
        if overflow > 0.0 {
            for t in &mut tops {
                *t = (*t - overflow).max(min_y);
            }
        }
    }
    tops
}

/// Center of the D-pad or left shoulder anchor for volume chords.
fn volume_anchor_spot(shape: Shape, mode: VolumeChordMode) -> (Part, (f32, f32)) {
    match mode {
        VolumeChordMode::DPadVertical | VolumeChordMode::DPadHorizontal => {
            let (ux, uy) = drawing::spot(shape, Part::Button(PadButton::DPadUp));
            let (_, dy) = drawing::spot(shape, Part::Button(PadButton::DPadDown));
            (Part::Button(PadButton::DPadLeft), (ux, (uy + dy) * 0.5))
        }
        VolumeChordMode::Shoulders => {
            let p = Part::Button(PadButton::LeftShoulder);
            (p, drawing::spot(shape, p))
        }
    }
}

fn volume_parts(mode: VolumeChordMode) -> [Part; 2] {
    match mode {
        VolumeChordMode::DPadVertical => [
            Part::Button(PadButton::DPadUp),
            Part::Button(PadButton::DPadDown),
        ],
        VolumeChordMode::DPadHorizontal => [
            Part::Button(PadButton::DPadLeft),
            Part::Button(PadButton::DPadRight),
        ],
        VolumeChordMode::Shoulders => [
            Part::Button(PadButton::LeftShoulder),
            Part::Button(PadButton::RightShoulder),
        ],
    }
}

/// A callout item placed in the left or right column of the `In a game` diagram.
#[derive(Clone, Copy)]
enum DiagramCallout {
    Single {
        action: OverlayChordAction,
        button: PadButton,
        dimmed: bool,
    },
    Volume {
        mode: VolumeChordMode,
        dimmed: bool,
    },
}

impl DiagramCallout {
    fn anchor_spot(self, shape: Shape) -> (Part, (f32, f32)) {
        match self {
            Self::Single { button, .. } => {
                let p = Part::Button(button);
                (p, drawing::spot(shape, p))
            }
            Self::Volume { mode, .. } => volume_anchor_spot(shape, mode),
        }
    }

    fn shortcut_id(self) -> HoveredShortcut {
        match self {
            Self::Single { action, .. } => HoveredShortcut::Single(action),
            Self::Volume { .. } => HoveredShortcut::Volume,
        }
    }

    fn is_dimmed(self) -> bool {
        match self {
            Self::Single { dimmed, .. } | Self::Volume { dimmed, .. } => dimmed,
        }
    }
}

fn save_overlay(cx: &mut App, update: impl FnOnce(&mut OverlayPrefs)) {
    backend(cx).settings.update_app(|s| update(&mut s.overlay));
}

impl ButtonMapPanel {
    pub(super) fn set_overview_ctx(&mut self, ctx: OverviewContext, cx: &mut Context<Self>) {
        if self.overview_ctx == ctx {
            return;
        }
        self.overview_ctx = ctx;
        self.hovered_shortcut = None;
        self.hovered_job = None;
        self.hovered_part = None;
        self.stop_editing(cx);
        cx.notify();
    }

    /// Render the complete `Settings -> Controller -> Overview` view.
    pub(super) fn render_overview(
        &mut self,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content_rem = (f32::from(window.viewport_size().width) / f32::from(window.rem_size())
            - 22.0)
            .max(0.0);
        let compact_stage = content_rem < STAGE_W_REM;
        let app_settings = models(cx).settings.read(cx).app.clone();
        let prefs = &app_settings.controller;
        let overlay = &app_settings.overlay;
        let hold_button = app_settings.ui.big_picture_hold_button;

        let map = ButtonMap::from_prefs(prefs);
        let actual = Self::actual_kind(cx);
        let shown = map.display_kind(actual);
        let controllers = gamepad::model(cx)
            .map(|m| m.read(cx).controllers().to_vec())
            .unwrap_or_else(gamepad::controllers);
        let primary_pad = gamepad::model(cx)
            .and_then(|m| m.read(cx).primary().cloned())
            .or_else(|| controllers.first().cloned());
        let game_pad = Self::active_game_pad(shown, cx);
        let live_snap = gamepad::model(cx)
            .map(|m| m.read(cx).telemetry().clone())
            .unwrap_or_default();

        let top_card = self.render_overview_top_card(
            prefs,
            &map,
            &controllers,
            primary_pad.as_ref(),
            actual,
            shown,
            cx,
        );
        let context_bar = self.render_overview_context_bar(cx);
        let hint_line = div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(self.overview_ctx.hint());

        let (stage_el, bottom_el): (AnyElement, AnyElement) = match self.overview_ctx {
            OverviewContext::InGame => (
                self.render_in_game_diagram(overlay, shown, &live_snap, compact_stage, cx),
                self.render_in_game_table(overlay, shown, cx),
            ),
            OverviewContext::OutsideGames => (
                self.render_outside_games_diagram(
                    hold_button,
                    shown,
                    &live_snap,
                    compact_stage,
                    cx,
                ),
                self.render_outside_games_table(hold_button, shown, cx),
            ),
            OverviewContext::OverlayOpen => (
                self.render_nav_diagram(
                    OVERLAY_NAV_ROWS,
                    "settings.controller_map.overview.tap_close_overlay",
                    !overlay.enabled,
                    &map,
                    actual,
                    shown,
                    &live_snap,
                    compact_stage,
                    cx,
                ),
                self.render_nav_table(
                    OVERLAY_NAV_ROWS,
                    "settings.controller_map.overview.action_close_overlay",
                    Some(overlay),
                    prefs,
                    &map,
                    &game_pad,
                    actual,
                    shown,
                    cx,
                ),
            ),
            OverviewContext::BigPicture => (
                self.render_nav_diagram(
                    BIG_PICTURE_NAV_ROWS,
                    "settings.controller_map.overview.tap_big_picture_guide",
                    false,
                    &map,
                    actual,
                    shown,
                    &live_snap,
                    compact_stage,
                    cx,
                ),
                self.render_nav_table(
                    BIG_PICTURE_NAV_ROWS,
                    "settings.controller_map.overview.action_big_picture_guide",
                    None,
                    prefs,
                    &map,
                    &game_pad,
                    actual,
                    shown,
                    cx,
                ),
            ),
        };

        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::PrevTab, _, cx| {
                    let idx = OverviewContext::ALL
                        .iter()
                        .position(|&c| c == this.overview_ctx)
                        .unwrap_or(0);
                    let prev = (idx + OverviewContext::ALL.len() - 1) % OverviewContext::ALL.len();
                    this.set_overview_ctx(OverviewContext::ALL[prev], cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::NextTab, _, cx| {
                    let idx = OverviewContext::ALL
                        .iter()
                        .position(|&c| c == this.overview_ctx)
                        .unwrap_or(0);
                    let next = (idx + 1) % OverviewContext::ALL.len();
                    this.set_overview_ctx(OverviewContext::ALL[next], cx);
                }),
            )
            .when(
                self.editing_job.is_some() || self.editing_game_btn.is_some(),
                |el| el.capture_key_down(cx.listener(Self::on_key_down)),
            )
            .child(top_card)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(context_bar)
                    .child(hint_line),
            )
            .child(stage_el)
            .child(bottom_el)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_overview_top_card(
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

    fn render_overview_context_bar(&self, cx: &mut Context<Self>) -> AnyElement {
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

    /// Airy controller diagram with dotted callouts for the `In a game` context.
    fn render_in_game_diagram(
        &mut self,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        compact_stage: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let overlay_on = overlay.enabled;

        let mut left_items: Vec<(f32, DiagramCallout)> = Vec::new();
        let mut right_items: Vec<(f32, DiagramCallout)> = Vec::new();
        let mut lit_parts: Vec<Part> = vec![Part::Button(PadButton::Guide)];

        for action in OverlayChordAction::ALL {
            if let Some(btn) = overlay
                .chord_button(action)
                .and_then(PadButton::from_any_id)
            {
                let part = Part::Button(btn);
                lit_parts.push(part);
                let (sx, sy) = drawing::spot(shape, part);
                let dimmed = action != OverlayChordAction::Clip && !overlay_on;
                let item = DiagramCallout::Single {
                    action,
                    button: btn,
                    dimmed,
                };
                if sx < 0.50 {
                    left_items.push((sy, item));
                } else {
                    right_items.push((sy, item));
                }
            }
        }
        if let Some(mode) = overlay.volume_chord_mode() {
            lit_parts.extend(volume_parts(mode));
            let (_, (sx, sy)) = volume_anchor_spot(shape, mode);
            let item = DiagramCallout::Volume {
                mode,
                dimmed: !overlay_on,
            };
            if sx < 0.50 {
                left_items.push((sy, item));
            } else {
                right_items.push((sy, item));
            }
        }

        left_items.sort_by(|a, b| a.0.total_cmp(&b.0));
        right_items.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut active_parts: Vec<Part> = Vec::new();
        let mut chord_guide = false;
        match self.hovered_shortcut {
            Some(HoveredShortcut::GuideTop) => active_parts.push(Part::Button(PadButton::Guide)),
            Some(HoveredShortcut::Single(action)) => {
                chord_guide = true;
                if let Some(btn) = overlay
                    .chord_button(action)
                    .and_then(PadButton::from_any_id)
                {
                    active_parts.push(Part::Button(btn));
                }
            }
            Some(HoveredShortcut::Volume) => {
                chord_guide = true;
                if let Some(mode) = overlay.volume_chord_mode() {
                    active_parts.extend(volume_parts(mode));
                }
            }
            _ => {}
        }

        let mut connectors: Vec<ConnectorLine> = Vec::new();
        let (gx, gy) = drawing::spot(shape, Part::Button(PadButton::Guide));
        let guide_center = (SVG_X_REM + gx * SVG_W_REM, SVG_Y_REM + gy * SVG_H_REM);
        let guide_from =
            button_perimeter_point(Part::Button(PadButton::Guide), guide_center, 0.0, -1.0);
        let top_pill_x = (STAGE_W_REM - TOP_PILL_W_REM) * 0.5;
        connectors.push(ConnectorLine {
            from: guide_from,
            to: (guide_center.0, TOP_PILL_Y_REM + PILL_H_REM),
            elbow_x: None,
            active: self.hovered_shortcut == Some(HoveredShortcut::GuideTop) || chord_guide,
            dimmed: !overlay_on,
        });

        let left_desired: Vec<f32> = left_items
            .iter()
            .map(|(sy, _)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let left_tops = arrange_pill_tops(&left_desired, SVG_Y_REM + 0.25, STAGE_H_REM - 0.35);

        let right_desired: Vec<f32> = right_items
            .iter()
            .map(|(sy, _)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let right_tops = arrange_pill_tops(&right_desired, SVG_Y_REM + 0.25, STAGE_H_REM - 0.35);

        for (idx, (_, item)) in left_items.iter().enumerate() {
            let (part, (sx, sy)) = item.anchor_spot(shape);
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let from = button_perimeter_point(part, center, -1.0, 0.0);
            let pill_cy = left_tops[idx] + PILL_H_REM * 0.5;
            let elbow_x = (SVG_X_REM - 0.55 - idx as f32 * 0.35).max(PILL_W_REM + 0.35);
            connectors.push(ConnectorLine {
                from,
                to: (PILL_W_REM, pill_cy),
                elbow_x: Some(elbow_x),
                active: self.hovered_shortcut == Some(item.shortcut_id()),
                dimmed: item.is_dimmed(),
            });
        }

        for (idx, (_, item)) in right_items.iter().enumerate() {
            let (part, (sx, sy)) = item.anchor_spot(shape);
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let from = button_perimeter_point(part, center, 1.0, 0.0);
            let pill_cy = right_tops[idx] + PILL_H_REM * 0.5;
            let elbow_x =
                (SVG_X_REM + SVG_W_REM + 0.55 + idx as f32 * 0.35).min(RIGHT_PILL_X_REM - 0.35);
            connectors.push(ConnectorLine {
                from,
                to: (RIGHT_PILL_X_REM, pill_cy),
                elbow_x: Some(elbow_x),
                active: self.hovered_shortcut == Some(item.shortcut_id()),
                dimmed: item.is_dimmed(),
            });
        }

        let svg_layer = self.render_clean_svg(
            shape,
            shown,
            &lit_parts,
            &active_parts,
            chord_guide,
            live,
            cx,
        );
        if compact_stage {
            return self.render_compact_stage(
                svg_layer,
                "overview-callout-guide",
                "settings.controller_map.overview.tap_open_overlay",
                !overlay_on,
                shown,
                cx,
            );
        }
        let connector_canvas = self.render_connector_canvas(connectors, cx);
        let top_pill = self.render_top_guide_pill(
            "overview-callout-guide",
            top_pill_x,
            "settings.controller_map.overview.tap_open_overlay",
            !overlay_on,
            shown,
            cx,
        );

        let mut pills: Vec<AnyElement> = vec![top_pill];
        for (idx, (_, item)) in left_items.into_iter().enumerate() {
            pills.push(self.render_diagram_callout_pill(
                ElementId::Name(format!("overview-left-callout-{idx}").into()),
                0.0,
                left_tops[idx],
                item,
                overlay,
                shown,
                cx,
            ));
        }
        for (idx, (_, item)) in right_items.into_iter().enumerate() {
            pills.push(self.render_diagram_callout_pill(
                ElementId::Name(format!("overview-right-callout-{idx}").into()),
                RIGHT_PILL_X_REM,
                right_tops[idx],
                item,
                overlay,
                shown,
                cx,
            ));
        }

        self.wrap_centered_stage(svg_layer, connector_canvas, pills)
    }

    /// Airy controller diagram with dotted callouts for `Overlay open` and `Big Picture`.
    #[allow(clippy::too_many_arguments)]
    fn render_nav_diagram(
        &mut self,
        rows: &'static [NavBindingRow],
        top_label_key: &'static str,
        dimmed: bool,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        compact_stage: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let mut lit_parts: Vec<Part> = vec![Part::Button(PadButton::Guide)];
        let mut left_items: Vec<(f32, NavBindingRow, Part, (f32, f32))> = Vec::new();
        let mut right_items: Vec<(f32, NavBindingRow, Part, (f32, f32))> = Vec::new();

        for &row in rows {
            match row.job {
                Job::Move => {
                    lit_parts.push(Part::LeftStick);
                    lit_parts.push(Part::Button(PadButton::DPadUp));
                    let (ux, uy) = drawing::spot(shape, Part::Button(PadButton::DPadUp));
                    let (_, dy) = drawing::spot(shape, Part::Button(PadButton::DPadDown));
                    let spot = (ux, (uy + dy) * 0.5);
                    left_items.push((spot.1, row, Part::Button(PadButton::DPadLeft), spot));
                }
                Job::Input(input) => {
                    if let Some(btn) = map.button_for(input, actual) {
                        let part = Part::Button(btn);
                        lit_parts.push(part);
                        let spot = drawing::spot(shape, part);
                        if spot.0 < 0.50 {
                            left_items.push((spot.1, row, part, spot));
                        } else {
                            right_items.push((spot.1, row, part, spot));
                        }
                    }
                }
                Job::Chord(_) => {}
            }
        }

        left_items.sort_by(|a, b| a.0.total_cmp(&b.0));
        right_items.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut active_parts: Vec<Part> = Vec::new();
        match self.hovered_shortcut {
            Some(HoveredShortcut::GuideTop) => active_parts.push(Part::Button(PadButton::Guide)),
            Some(HoveredShortcut::Nav(Job::Move)) => {
                active_parts.push(Part::LeftStick);
                active_parts.push(Part::Button(PadButton::DPadUp));
            }
            Some(HoveredShortcut::Nav(Job::Input(input))) => {
                if let Some(btn) = map.button_for(input, actual) {
                    active_parts.push(Part::Button(btn));
                }
            }
            _ => {}
        }

        let mut connectors: Vec<ConnectorLine> = Vec::new();
        let (gx, gy) = drawing::spot(shape, Part::Button(PadButton::Guide));
        let guide_center = (SVG_X_REM + gx * SVG_W_REM, SVG_Y_REM + gy * SVG_H_REM);
        let guide_from =
            button_perimeter_point(Part::Button(PadButton::Guide), guide_center, 0.0, -1.0);
        let top_pill_x = (STAGE_W_REM - TOP_PILL_W_REM) * 0.5;
        connectors.push(ConnectorLine {
            from: guide_from,
            to: (guide_center.0, TOP_PILL_Y_REM + PILL_H_REM),
            elbow_x: None,
            active: self.hovered_shortcut == Some(HoveredShortcut::GuideTop),
            dimmed,
        });

        let left_desired: Vec<f32> = left_items
            .iter()
            .map(|(sy, ..)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let left_tops = arrange_pill_tops(&left_desired, SVG_Y_REM + 0.15, STAGE_H_REM - 0.15);

        let right_desired: Vec<f32> = right_items
            .iter()
            .map(|(sy, ..)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let right_tops = arrange_pill_tops(&right_desired, SVG_Y_REM + 0.15, STAGE_H_REM - 0.15);

        for (idx, (_, row, part, (sx, sy))) in left_items.iter().enumerate() {
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let from = button_perimeter_point(*part, center, -1.0, 0.0);
            let pill_cy = left_tops[idx] + PILL_H_REM * 0.5;
            let elbow_x = (SVG_X_REM - 0.5 - idx as f32 * 0.28).max(PILL_W_REM + 0.35);
            connectors.push(ConnectorLine {
                from,
                to: (PILL_W_REM, pill_cy),
                elbow_x: Some(elbow_x),
                active: self.hovered_shortcut == Some(HoveredShortcut::Nav(row.job)),
                dimmed,
            });
        }

        for (idx, (_, row, part, (sx, sy))) in right_items.iter().enumerate() {
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let from = button_perimeter_point(*part, center, 1.0, 0.0);
            let pill_cy = right_tops[idx] + PILL_H_REM * 0.5;
            let elbow_x =
                (SVG_X_REM + SVG_W_REM + 0.5 + idx as f32 * 0.28).min(RIGHT_PILL_X_REM - 0.35);
            connectors.push(ConnectorLine {
                from,
                to: (RIGHT_PILL_X_REM, pill_cy),
                elbow_x: Some(elbow_x),
                active: self.hovered_shortcut == Some(HoveredShortcut::Nav(row.job)),
                dimmed,
            });
        }

        let svg_layer =
            self.render_clean_svg(shape, shown, &lit_parts, &active_parts, false, live, cx);
        if compact_stage {
            return self.render_compact_stage(
                svg_layer,
                "overview-nav-guide",
                top_label_key,
                dimmed,
                shown,
                cx,
            );
        }
        let connector_canvas = self.render_connector_canvas(connectors, cx);
        let top_pill = self.render_top_guide_pill(
            "overview-nav-guide",
            top_pill_x,
            top_label_key,
            dimmed,
            shown,
            cx,
        );

        let mut pills: Vec<AnyElement> = vec![top_pill];
        for (idx, (_, row, ..)) in left_items.into_iter().enumerate() {
            pills.push(self.render_nav_callout_pill(
                ElementId::Name(format!("overview-nav-left-{idx}").into()),
                0.0,
                left_tops[idx],
                row,
                dimmed,
                map,
                actual,
                shown,
                cx,
            ));
        }
        for (idx, (_, row, ..)) in right_items.into_iter().enumerate() {
            pills.push(self.render_nav_callout_pill(
                ElementId::Name(format!("overview-nav-right-{idx}").into()),
                RIGHT_PILL_X_REM,
                right_tops[idx],
                row,
                dimmed,
                map,
                actual,
                shown,
                cx,
            ));
        }

        self.wrap_centered_stage(svg_layer, connector_canvas, pills)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_nav_callout_pill(
        &self,
        id: ElementId,
        left_rem: f32,
        top_rem: f32,
        row: NavBindingRow,
        dimmed: bool,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, primary, bg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        );
        let shortcut_id = HoveredShortcut::Nav(row.job);
        let hovered = self.hovered_shortcut == Some(shortcut_id);

        let inner: AnyElement = match row.job {
            Job::Input(input) => {
                let current_btn = map.button_for(input, actual);
                let badge = match current_btn {
                    Some(btn) => render_button_badge(btn, shown, cx),
                    None => render_text_keycap("-", cx),
                };
                Button::new(id)
                    .ghost()
                    .small()
                    .w(rems(PILL_W_REM))
                    .h(rems(PILL_H_REM))
                    .px_2p5()
                    .rounded_full()
                    .bg(bg.opacity(0.65))
                    .border_1()
                    .border_color(if hovered { primary } else { border })
                    .when(dimmed, |b| b.opacity(0.62))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(badge)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(if hovered { fg } else { muted_fg })
                                    .truncate()
                                    .child(t(row.label_key)),
                            ),
                    )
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
            Job::Move | Job::Chord(_) => div()
                .id(id)
                .w(rems(PILL_W_REM))
                .h(rems(PILL_H_REM))
                .px_2p5()
                .flex()
                .items_center()
                .gap_2()
                .rounded_full()
                .bg(bg.opacity(0.65))
                .border_1()
                .border_color(if hovered { primary } else { border })
                .when(dimmed, |d| d.opacity(0.62))
                .child(render_text_keycap("↑↓←→", cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(if hovered { fg } else { muted_fg })
                        .truncate()
                        .child(t(row.label_key)),
                )
                .into_any_element(),
        };

        div()
            .id(ElementId::Name(
                format!("overview-nav-wrap-{left_rem:.1}-{top_rem:.1}").into(),
            ))
            .absolute()
            .left(rems(left_rem))
            .top(rems(top_rem))
            .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                let next = is_hovered.then_some(shortcut_id);
                if this.hovered_shortcut != next {
                    this.hovered_shortcut = next;
                    cx.notify();
                }
            }))
            .child(inner)
            .into_any_element()
    }

    fn render_top_guide_pill(
        &self,
        id: &'static str,
        top_pill_x: f32,
        label_key: &'static str,
        dimmed: bool,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, primary, bg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        );
        let hovered = self.hovered_shortcut == Some(HoveredShortcut::GuideTop);
        div()
            .id(id)
            .absolute()
            .left(rems(top_pill_x))
            .top(rems(TOP_PILL_Y_REM))
            .w(rems(TOP_PILL_W_REM))
            .h(rems(PILL_H_REM))
            .px_2p5()
            .flex()
            .items_center()
            .gap_2()
            .rounded_full()
            .bg(bg.opacity(0.65))
            .border_1()
            .border_color(if hovered { primary } else { border })
            .when(dimmed, |d| d.opacity(0.62))
            .on_hover(cx.listener(|this, is_hovered: &bool, _, cx| {
                let next = is_hovered.then_some(HoveredShortcut::GuideTop);
                if this.hovered_shortcut != next {
                    this.hovered_shortcut = next;
                    cx.notify();
                }
            }))
            .child(render_text_keycap(guide_label(shown), cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(if hovered { fg } else { muted_fg })
                    .truncate()
                    .child(t(label_key)),
            )
            .into_any_element()
    }

    /// Narrow-viewport stage: stacks the Guide pill cleanly above the centered
    /// controller SVG without clipping side callouts (every binding remains
    /// editable in the Action table directly below).
    fn render_compact_stage(
        &self,
        svg_layer: AnyElement,
        guide_id: &'static str,
        label_key: &'static str,
        dimmed: bool,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let pill = h_flex()
            .id(guide_id)
            .px_3()
            .py_1()
            .gap_2()
            .items_center()
            .rounded_full()
            .bg(theme.background.opacity(0.65))
            .border_1()
            .border_color(theme.border)
            .when(dimmed, |d| d.opacity(0.62))
            .child(render_text_keycap(guide_label(shown), cx))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t(label_key)),
            );
        v_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .py_1()
            .child(pill)
            .child(svg_layer)
            .into_any_element()
    }

    fn wrap_centered_stage(
        &self,
        svg_layer: AnyElement,
        connector_canvas: AnyElement,
        pills: Vec<AnyElement>,
    ) -> AnyElement {
        h_flex()
            .w_full()
            .min_w_0()
            .justify_center()
            .py_1()
            .child(
                div()
                    .relative()
                    .w(rems(STAGE_W_REM))
                    .h(rems(STAGE_H_REM))
                    .flex_shrink_0()
                    .child(
                        div()
                            .absolute()
                            .left(rems(SVG_X_REM))
                            .top(rems(SVG_Y_REM))
                            .child(svg_layer),
                    )
                    // Painted above the SVG so dotted lines reach each button edge cleanly.
                    .child(connector_canvas)
                    .children(pills),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_diagram_callout_pill(
        &self,
        id: ElementId,
        left_rem: f32,
        top_rem: f32,
        item: DiagramCallout,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, primary, bg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        );
        let shortcut_id = item.shortcut_id();
        let hovered = self.hovered_shortcut == Some(shortcut_id);

        let (badge, label) = match item {
            DiagramCallout::Single { action, button, .. } => (
                render_button_badge(button, shown, cx),
                chord_action_label(action),
            ),
            DiagramCallout::Volume { mode, .. } => (
                render_text_keycap(volume_mode_glyph(mode, shown), cx),
                t("settings.controller_map.overview.action_volume"),
            ),
        };

        let trigger = Button::new(id)
            .ghost()
            .small()
            .w(rems(PILL_W_REM))
            .h(rems(PILL_H_REM))
            .px_2p5()
            .rounded_full()
            .bg(bg.opacity(0.65))
            .border_1()
            .border_color(if hovered { primary } else { border })
            .when(item.is_dimmed(), |b| b.opacity(0.62))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(badge)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(if hovered { fg } else { muted_fg })
                            .truncate()
                            .child(label),
                    ),
            )
            .dropdown_menu({
                let current_overlay = overlay.clone();
                move |mut menu, _, _| match item {
                    DiagramCallout::Single { action, .. } => {
                        let current_btn = current_overlay.chord_button(action);
                        menu = menu.item(
                            PopupMenuItem::new(t("settings.controller_map.overview.off"))
                                .checked(current_btn.is_none())
                                .on_click(move |_, _, cx| {
                                    save_overlay(cx, |o| o.set_chord_button(action, None));
                                }),
                        );
                        for btn in REBINDABLE {
                            let btn_id = btn.id();
                            let item_label: SharedString =
                                format!("{} + {}", guide_label(shown), shown.button_label(btn))
                                    .into();
                            menu = menu.item(
                                PopupMenuItem::new(item_label)
                                    .checked(current_btn == Some(btn_id))
                                    .on_click(move |_, _, cx| {
                                        save_overlay(cx, |o| {
                                            o.set_chord_button(action, Some(btn_id));
                                        });
                                    }),
                            );
                        }
                        menu
                    }
                    DiagramCallout::Volume { .. } => {
                        let current_mode = current_overlay.volume_chord_mode();
                        menu = menu.item(
                            PopupMenuItem::new(t("settings.controller_map.overview.off"))
                                .checked(current_mode.is_none())
                                .on_click(move |_, _, cx| {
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
                    }
                }
            });

        div()
            .id(ElementId::Name(
                format!("overview-pill-wrap-{left_rem:.1}-{top_rem:.1}").into(),
            ))
            .absolute()
            .left(rems(left_rem))
            .top(rems(top_rem))
            .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                let next = is_hovered.then_some(shortcut_id);
                if this.hovered_shortcut != next {
                    this.hovered_shortcut = next;
                    cx.notify();
                }
            }))
            .child(trigger)
            .into_any_element()
    }

    /// Airy controller diagram for `Outside games`: highlights Guide and the
    /// optional hold-to-open-Big-Picture button.
    fn render_outside_games_diagram(
        &mut self,
        hold_button: HoldButton,
        shown: ControllerKind,
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        compact_stage: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let mut lit_parts = vec![Part::Button(PadButton::Guide)];
        let mut active_parts = Vec::new();
        if self.hovered_shortcut == Some(HoveredShortcut::GuideTop) {
            active_parts.push(Part::Button(PadButton::Guide));
        }

        let mut connectors: Vec<ConnectorLine> = Vec::new();
        let (gx, gy) = drawing::spot(shape, Part::Button(PadButton::Guide));
        let guide_center = (SVG_X_REM + gx * SVG_W_REM, SVG_Y_REM + gy * SVG_H_REM);
        let guide_from =
            button_perimeter_point(Part::Button(PadButton::Guide), guide_center, 0.0, -1.0);
        let top_pill_x = (STAGE_W_REM - TOP_PILL_W_REM) * 0.5;
        connectors.push(ConnectorLine {
            from: guide_from,
            to: (guide_center.0, TOP_PILL_Y_REM + PILL_H_REM),
            elbow_x: None,
            active: self.hovered_shortcut == Some(HoveredShortcut::GuideTop),
            dimmed: false,
        });

        let hold_pad_btn = match hold_button {
            HoldButton::Start => Some(PadButton::Start),
            HoldButton::Select => Some(PadButton::Select),
            HoldButton::Off => None,
        };
        let mut pills: Vec<AnyElement> = vec![self.render_top_guide_pill(
            "overview-outside-guide",
            top_pill_x,
            "settings.controller_map.overview.tap_open_big_picture",
            false,
            shown,
            cx,
        )];

        if let Some(btn) = hold_pad_btn {
            let part = Part::Button(btn);
            lit_parts.push(part);
            let hold_hovered = self.hovered_shortcut == Some(HoveredShortcut::HoldBigPicture);
            if hold_hovered {
                active_parts.push(part);
            }
            let (sx, sy) = drawing::spot(shape, part);
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let on_left = sx < 0.50;
            let from = button_perimeter_point(part, center, if on_left { -1.0 } else { 1.0 }, 0.0);
            let pill_y =
                (center.1 - PILL_H_REM * 0.5).clamp(SVG_Y_REM + 0.5, STAGE_H_REM - PILL_H_REM);
            let (pill_x, anchor_x, elbow_x) = if on_left {
                (0.0, PILL_W_REM, (SVG_X_REM - 0.55).max(PILL_W_REM + 0.35))
            } else {
                (
                    RIGHT_PILL_X_REM,
                    RIGHT_PILL_X_REM,
                    (SVG_X_REM + SVG_W_REM + 0.55).min(RIGHT_PILL_X_REM - 0.35),
                )
            };
            connectors.push(ConnectorLine {
                from,
                to: (anchor_x, pill_y + PILL_H_REM * 0.5),
                elbow_x: Some(elbow_x),
                active: hold_hovered,
                dimmed: false,
            });
            let theme = cx.theme();
            let (border, fg, muted_fg, primary, bg) = (
                theme.border,
                theme.foreground,
                theme.muted_foreground,
                theme.primary,
                theme.background,
            );
            pills.push(
                div()
                    .id("overview-outside-hold-wrap")
                    .absolute()
                    .left(rems(pill_x))
                    .top(rems(pill_y))
                    .on_hover(cx.listener(|this, is_hovered: &bool, _, cx| {
                        let next = is_hovered.then_some(HoveredShortcut::HoldBigPicture);
                        if this.hovered_shortcut != next {
                            this.hovered_shortcut = next;
                            cx.notify();
                        }
                    }))
                    .child(
                        Button::new("overview-outside-hold-pill")
                            .ghost()
                            .small()
                            .w(rems(PILL_W_REM))
                            .h(rems(PILL_H_REM))
                            .px_2p5()
                            .rounded_full()
                            .bg(bg.opacity(0.65))
                            .border_1()
                            .border_color(if hold_hovered { primary } else { border })
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .child(render_button_badge(btn, shown, cx))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .text_color(if hold_hovered { fg } else { muted_fg })
                                            .truncate()
                                            .child(t(
                                                "settings.controller_map.overview.hold_open_big_picture",
                                            )),
                                    ),
                            )
                            .dropdown_menu(move |mut menu, _, _| {
                                for choice in
                                    [HoldButton::Start, HoldButton::Select, HoldButton::Off]
                                {
                                    menu = menu.item(
                                        PopupMenuItem::new(hold_button_label(choice, shown))
                                            .checked(choice == hold_button)
                                            .on_click(move |_, _, cx| {
                                                backend(cx).settings.update_app(|s| {
                                                    s.ui.big_picture_hold_button = choice;
                                                });
                                            }),
                                    );
                                }
                                menu
                            }),
                    )
                    .into_any_element(),
            );
        }

        let svg_layer =
            self.render_clean_svg(shape, shown, &lit_parts, &active_parts, false, live, cx);
        if compact_stage {
            return self.render_compact_stage(
                svg_layer,
                "overview-outside-guide",
                "settings.controller_map.overview.tap_open_big_picture",
                false,
                shown,
                cx,
            );
        }
        let connector_canvas = self.render_connector_canvas(connectors, cx);
        self.wrap_centered_stage(svg_layer, connector_canvas, pills)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_clean_svg(
        &mut self,
        shape: Shape,
        shown: ControllerKind,
        lit: &[Part],
        active: &[Part],
        chord_guide: bool,
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let colours = Colours {
            body: hex(theme.secondary),
            outline: hex(theme.border),
            part: hex(theme.muted),
            lit: hex(theme.secondary.blend(theme.primary.opacity(0.24))),
            lit_stroke: hex(theme.secondary.blend(theme.primary.opacity(0.68))),
            active: hex(theme.primary),
            ring: hex(theme.ring),
        };
        let cur_image = self.base_svg_image(shape, &colours);
        let spec = OverlaySpec {
            shape,
            shown,
            size: (SVG_W_REM, SVG_H_REM),
            lit,
            active,
            remapped_mask: 0,
            chord_guide,
            live,
            rumble: None,
        };
        let overlays = self.build_front_overlays(&spec, cx);
        div()
            .image_cache(self.images.clone())
            .relative()
            .w(rems(SVG_W_REM))
            .h(rems(SVG_H_REM))
            .child(img(cur_image).size_full())
            .children(overlays)
            .into_any_element()
    }

    fn render_connector_canvas(
        &self,
        connectors: Vec<ConnectorLine>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let base_color = theme.muted_foreground.opacity(0.55);
        let dim_color = theme.muted_foreground.opacity(0.26);
        let active_color = theme.primary.opacity(0.95);

        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let rem = f32::from(window.rem_size());
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                for line in &connectors {
                    let color = if line.active {
                        active_color
                    } else if line.dimmed {
                        dim_color
                    } else {
                        base_color
                    };
                    let stroke = if line.active { 1.6 } else { 1.15 };
                    let p0 = (ox + line.from.0 * rem, oy + line.from.1 * rem);
                    let p_end = (ox + line.to.0 * rem, oy + line.to.1 * rem);
                    if let Some(ex) = line.elbow_x {
                        let ex_px = ox + ex * rem;
                        let pts = [p0, (ex_px, p0.1), (ex_px, p_end.1), p_end];
                        paint_dotted_polyline(&pts, color, stroke, window);
                    } else {
                        paint_dotted_polyline(&[p0, p_end], color, stroke, window);
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element()
    }

    fn render_overlay_off_banner(cx: &App) -> AnyElement {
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

    /// Unified `Action | Controller | Keyboard` table for the `In a game` context.
    fn render_in_game_table(
        &self,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, secondary, bg, primary, radius_lg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.secondary,
            theme.background,
            theme.primary,
            theme.radius_lg,
        );
        let overlay_on = overlay.enabled;
        let support = Support::current();
        let clip_shortcuts = backend(cx).clip_shortcut();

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
            .child(
                div()
                    .w(rems(11.5))
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_controller")),
            )
            .child(
                div()
                    .w(rems(9.5))
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_keyboard")),
            );

        let overlay_off_banner = (!overlay_on).then(|| Self::render_overlay_off_banner(cx));

        let table_row = |action_el: AnyElement, ctrl_el: AnyElement, kb_el: AnyElement| {
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .items_center()
                .border_t_1()
                .border_color(border.opacity(0.6))
                .child(div().flex_1().min_w_0().child(action_el))
                .child(
                    h_flex()
                        .w(rems(11.5))
                        .flex_shrink_0()
                        .items_center()
                        .child(ctrl_el),
                )
                .child(
                    h_flex()
                        .w(rems(9.5))
                        .flex_shrink_0()
                        .items_center()
                        .child(kb_el),
                )
        };

        let muted_dash = || {
            div()
                .text_xs()
                .text_color(muted_fg.opacity(0.65))
                .child("-")
                .into_any_element()
        };

        // Row 1: Open the overlay
        let open_overlay_ctrl = h_flex()
            .gap_1p5()
            .items_center()
            .when(!overlay_on, |r| r.opacity(0.5))
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.tap_prefix")),
            )
            .child(render_text_keycap(guide_label(shown), cx))
            .into_any_element();
        let open_overlay_kb = if support.shortcut {
            div()
                .when(!overlay_on, |d| d.opacity(0.5))
                .child(render_text_keycap(shortcut_label(Os::current()), cx))
                .into_any_element()
        } else {
            muted_dash()
        };

        // Row 2: Take a screenshot
        let screenshot_ctrl = self.render_single_chord_dropdown(
            "overview-chord-screenshot",
            OverlayChordAction::Screenshot,
            overlay,
            shown,
            !overlay_on,
            cx,
        );
        let screenshot_kb =
            if support.shortcut {
                let key_text = if cfg!(target_os = "macos") {
                    "⌃⇧S"
                } else {
                    "Ctrl+Shift+S"
                };
                let enabled = overlay.screenshot_key;
                Button::new("overview-kb-screenshot")
                    .outline()
                    .small()
                    .rounded_full()
                    .dropdown_caret(true)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .when(!enabled, |r| r.opacity(0.6))
                            .when(!enabled, |r| {
                                r.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child(t("settings.controller_map.overview.off")),
                                )
                            })
                            .child(render_text_keycap(key_text, cx)),
                    )
                    .dropdown_menu(move |menu, _, _| {
                        menu.item(PopupMenuItem::new(key_text).checked(enabled).on_click(
                            |_, _, cx| {
                                save_overlay(cx, |o| o.screenshot_key = true);
                            },
                        ))
                        .item(
                            PopupMenuItem::new(t("settings.controller_map.overview.off"))
                                .checked(!enabled)
                                .on_click(|_, _, cx| {
                                    save_overlay(cx, |o| o.screenshot_key = false);
                                }),
                        )
                    })
                    .into_any_element()
            } else {
                render_portal_key_cell(&clip_shortcuts, false, cx)
            };

        // Row 3: Save the replay (works even with overlay off)
        let replay_ctrl = self.render_single_chord_dropdown(
            "overview-chord-clip",
            OverlayChordAction::Clip,
            overlay,
            shown,
            false,
            cx,
        );
        let replay_kb = render_portal_key_cell(&clip_shortcuts, true, cx);

        // Row 4: Mark a moment
        let moment_ctrl = self.render_single_chord_dropdown(
            "overview-chord-moment",
            OverlayChordAction::Moment,
            overlay,
            shown,
            !overlay_on,
            cx,
        );

        // Row 5: Volume up / down + inline `In steps of 2% 5% 10%` pills
        let current_step = overlay.volume_step() as u32;
        let step_pills = VOLUME_STEP_PRESETS.into_iter().fold(
            h_flex()
                .gap_1()
                .items_center()
                .when(!overlay_on, |r| r.opacity(0.5))
                .child(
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
                        .id(("overview-vol-step", step as usize))
                        .debug_selector(move || format!("overview-vol-step-{step}"))
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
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
        );
        let volume_action = v_flex()
            .gap_1p5()
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(t("settings.controller_map.overview.action_volume")),
            )
            .child(step_pills)
            .into_any_element();
        let volume_ctrl = self.render_volume_chord_dropdown(overlay, shown, !overlay_on, cx);

        let steam_footer = h_flex()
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
            );

        v_flex()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(radius_lg)
            .bg(secondary.opacity(0.32))
            .border_1()
            .border_color(border)
            .child(header)
            .children(overlay_off_banner)
            .child(table_row(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(t("settings.controller_map.overview.action_open_overlay"))
                    .into_any_element(),
                open_overlay_ctrl,
                open_overlay_kb,
            ))
            .child(table_row(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(chord_action_label(OverlayChordAction::Screenshot))
                    .into_any_element(),
                screenshot_ctrl,
                screenshot_kb,
            ))
            .child(table_row(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(chord_action_label(OverlayChordAction::Clip))
                    .into_any_element(),
                replay_ctrl,
                replay_kb,
            ))
            .child(table_row(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(chord_action_label(OverlayChordAction::Moment))
                    .into_any_element(),
                moment_ctrl,
                muted_dash(),
            ))
            .child(table_row(volume_action, volume_ctrl, muted_dash()))
            .child(steam_footer)
            .into_any_element()
    }

    /// Unified `Action | Controller` table for `Overlay open` and `Big Picture`.
    #[allow(clippy::too_many_arguments)]
    fn render_nav_table(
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

    fn render_single_chord_dropdown(
        &self,
        id: &'static str,
        action: OverlayChordAction,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        dimmed: bool,
        cx: &Context<Self>,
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
            .outline()
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .when(dimmed, |b| b.opacity(0.52))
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

    fn render_volume_chord_dropdown(
        &self,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        dimmed: bool,
        cx: &Context<Self>,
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

        Button::new("overview-chord-volume")
            .debug_selector(|| "overview-chord-volume".into())
            .outline()
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .when(dimmed, |b| b.opacity(0.52))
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

    /// Compact action table for the `Outside games` context.
    fn render_outside_games_table(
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

fn assign_nav_button(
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

/// Render the Linux portal / global-grabbed keyboard shortcut cell for Clip or Screenshot.
fn render_portal_key_cell(state: &ShortcutState, is_clip: bool, cx: &App) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    match state {
        ShortcutState::Portal { clip, screenshot } => {
            let key = if is_clip { clip } else { screenshot };
            match key.as_deref() {
                Some(k) if !k.is_empty() => render_text_keycap(k.to_owned(), cx),
                Some(_) => div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.kb_desktop"))
                    .into_any_element(),
                None => div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.none"))
                    .into_any_element(),
            }
        }
        ShortcutState::Grabbed { clip, screenshot } => {
            let key = if is_clip { clip } else { screenshot };
            render_text_keycap(key.clone(), cx)
        }
        _ => div()
            .text_xs()
            .text_color(muted_fg.opacity(0.65))
            .child(t("settings.controller_map.overview.none"))
            .into_any_element(),
    }
}
