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

mod diagram_stage;
mod diagram_views;
mod table_in_game;
mod table_nav;
mod top_card;

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, rems, rgb,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::drawing::{self, Shape};
use irori_bigpicture::gamepad::{self, ControllerKind, GamepadInput, PadButton};
use irori_core::settings::{HoldButton, OverlayChordAction, OverlayPrefs, VolumeChordMode};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::{ButtonMapPanel, Job};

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
}
