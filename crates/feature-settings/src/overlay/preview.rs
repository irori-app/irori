//! Studio controller chord preview card for `Settings -> Controller -> Shortcuts`.

use std::sync::Arc;

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Image, ImageFormat, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, div, img, rems,
};
use irori_core::overlay_support::Os;
use irori_core::settings::{
    HoldButton, OverlayChordAction, OverlayPrefs, OverlayToggleTrigger, VolumeChordMode,
};
use irori_ui::UiColors;
use irori_ui::appearance::hex;
use irori_ui::components::{Pill, PillTone};
use irori_ui::controller_ui::overlay_shortcuts::chord_action_label;
use irori_ui::controller_ui::{guide_label, layout_family_name, render_text_keycap};
use irori_ui::gamepad::drawing::{self, Colours, Part, Shape};
use irori_ui::gamepad::{ControllerKind, PadButton};
use irori_ui::i18n::t;

use crate::widgets::group_panel;

use super::{OverlayPanel, shows_replay_shortcut_row};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoveredShortcutRow {
    OpenWith,
    Switch,
    Screenshot,
    Moment,
    Volume,
    Osk,
    Replay,
}

pub(super) struct PreviewInput<'a> {
    pub shown: ControllerKind,
    pub hold: HoldButton,
    pub overlay: &'a OverlayPrefs,
    pub os: Os,
    pub svg_w: f32,
}

const ALL_ROWS: [HoveredShortcutRow; 7] = [
    HoveredShortcutRow::OpenWith,
    HoveredShortcutRow::Switch,
    HoveredShortcutRow::Screenshot,
    HoveredShortcutRow::Moment,
    HoveredShortcutRow::Volume,
    HoveredShortcutRow::Osk,
    HoveredShortcutRow::Replay,
];

const ROW_PRIORITY: [HoveredShortcutRow; 7] = [
    HoveredShortcutRow::Screenshot,
    HoveredShortcutRow::Moment,
    HoveredShortcutRow::Volume,
    HoveredShortcutRow::Osk,
    HoveredShortcutRow::Replay,
    HoveredShortcutRow::Switch,
    HoveredShortcutRow::OpenWith,
];

fn push_buttons(out: &mut Vec<Part>, btns: &[PadButton]) {
    for &b in btns {
        let p = Part::Button(b);
        if !out.contains(&p) {
            out.push(p);
        }
    }
}

fn parts_for_row(row: HoveredShortcutRow, hold: HoldButton, overlay: &OverlayPrefs) -> Vec<Part> {
    let mut parts = Vec::with_capacity(4);
    let mut chord = |a: OverlayChordAction| {
        if let Some(b) = overlay.chord_button(a).and_then(PadButton::from_any_id) {
            push_buttons(&mut parts, &[PadButton::Guide, b]);
        }
    };
    match row {
        HoveredShortcutRow::OpenWith => match hold {
            HoldButton::Start => push_buttons(&mut parts, &[PadButton::Start]),
            HoldButton::Select => push_buttons(&mut parts, &[PadButton::Select]),
            HoldButton::Guide => push_buttons(&mut parts, &[PadButton::Guide]),
            HoldButton::Off => {}
        },
        HoveredShortcutRow::Switch => {
            match overlay.effective_toggle_trigger(irori_core::platform::in_steam_game_mode()) {
                OverlayToggleTrigger::Guide => push_buttons(&mut parts, &[PadButton::Guide]),
                OverlayToggleTrigger::SelectStart => {
                    push_buttons(&mut parts, &[PadButton::Select, PadButton::Start])
                }
            }
        }
        HoveredShortcutRow::Screenshot => chord(OverlayChordAction::Screenshot),
        HoveredShortcutRow::Moment => chord(OverlayChordAction::Moment),
        HoveredShortcutRow::Osk => chord(OverlayChordAction::Osk),
        HoveredShortcutRow::Replay => chord(OverlayChordAction::Clip),
        HoveredShortcutRow::Volume => {
            if let Some(mode) = overlay.volume_chord_mode() {
                let [a, b] = match mode {
                    VolumeChordMode::DPadVertical => [PadButton::DPadUp, PadButton::DPadDown],
                    VolumeChordMode::DPadHorizontal => [PadButton::DPadLeft, PadButton::DPadRight],
                    VolumeChordMode::Shoulders => {
                        [PadButton::LeftShoulder, PadButton::RightShoulder]
                    }
                };
                push_buttons(&mut parts, &[PadButton::Guide, a, b]);
            }
        }
    }
    parts
}

fn all_shortcut_parts(hold: HoldButton, overlay: &OverlayPrefs, include_replay: bool) -> Vec<Part> {
    let mut parts = Vec::with_capacity(10);
    for row in ALL_ROWS
        .into_iter()
        .filter(|&r| r != HoveredShortcutRow::Replay || include_replay)
    {
        for p in parts_for_row(row, hold, overlay) {
            if !parts.contains(&p) {
                parts.push(p);
            }
        }
    }
    parts
}

fn hovered_caption(
    row: HoveredShortcutRow,
    hold: HoldButton,
    overlay: &OverlayPrefs,
    shown: ControllerKind,
) -> (SharedString, SharedString) {
    let guide = guide_label(shown);
    let chord = |a: OverlayChordAction| {
        let combo = overlay
            .chord_button(a)
            .and_then(PadButton::from_any_id)
            .map_or_else(
                || t("settings.controller_map.overview.off"),
                |b| format!("{guide} + {}", shown.button_label(b)).into(),
            );
        (combo, chord_action_label(a))
    };
    match row {
        HoveredShortcutRow::OpenWith => {
            let combo: SharedString = match hold {
                HoldButton::Start | HoldButton::Select => {
                    let b = if hold == HoldButton::Start {
                        PadButton::Start
                    } else {
                        PadButton::Select
                    };
                    format!(
                        "{} {}",
                        t("settings.overlay.trigger_hold"),
                        shown.button_label(b)
                    )
                    .into()
                }
                HoldButton::Guide => {
                    format!("{} {guide}", t("settings.overlay.trigger_press")).into()
                }
                HoldButton::Off => t("settings.controller_map.overview.off"),
            };
            (combo, t("settings.overlay.open_with"))
        }
        HoveredShortcutRow::Switch => {
            let combo: SharedString = match overlay
                .effective_toggle_trigger(irori_core::platform::in_steam_game_mode())
            {
                OverlayToggleTrigger::Guide => guide.into(),
                OverlayToggleTrigger::SelectStart => format!(
                    "{} + {}",
                    shown.button_label(PadButton::Select),
                    shown.button_label(PadButton::Start)
                )
                .into(),
            };
            (combo, t("settings.overlay.ingame_trigger"))
        }
        HoveredShortcutRow::Volume => {
            let combo: SharedString = match overlay.volume_chord_mode() {
                Some(VolumeChordMode::DPadVertical) => format!("{guide} + ↑ / ↓").into(),
                Some(VolumeChordMode::DPadHorizontal) => format!("{guide} + ← / →").into(),
                Some(VolumeChordMode::Shoulders) => format!(
                    "{guide} + {} / {}",
                    shown.button_label(PadButton::LeftShoulder),
                    shown.button_label(PadButton::RightShoulder)
                )
                .into(),
                None => t("settings.controller_map.overview.off"),
            };
            (combo, t("settings.controller_map.overview.action_volume"))
        }
        HoveredShortcutRow::Screenshot => chord(OverlayChordAction::Screenshot),
        HoveredShortcutRow::Moment => chord(OverlayChordAction::Moment),
        HoveredShortcutRow::Osk => chord(OverlayChordAction::Osk),
        HoveredShortcutRow::Replay => chord(OverlayChordAction::Clip),
    }
}

fn marker_size(button: PadButton, svg_w: f32, svg_h: f32) -> (f32, f32) {
    match button {
        PadButton::LeftTrigger | PadButton::RightTrigger => (svg_w * 0.145, svg_h * 0.082),
        PadButton::LeftShoulder | PadButton::RightShoulder => (svg_w * 0.168, svg_h * 0.068),
        PadButton::Guide => (svg_w * 0.064, svg_w * 0.064),
        PadButton::Select | PadButton::Start => (svg_w * 0.054, svg_w * 0.054),
        PadButton::DPadUp | PadButton::DPadDown | PadButton::DPadLeft | PadButton::DPadRight => {
            (svg_w * 0.052, svg_w * 0.052)
        }
        _ => (svg_w * 0.070, svg_w * 0.070),
    }
}

fn dpad_arrow(button: PadButton) -> Option<&'static str> {
    match button {
        PadButton::DPadUp => Some("↑"),
        PadButton::DPadDown => Some("↓"),
        PadButton::DPadLeft => Some("←"),
        PadButton::DPadRight => Some("→"),
        _ => None,
    }
}

fn placed_box(left: f32, top: f32, w: f32, h: f32) -> Div {
    div()
        .absolute()
        .left(rems(left))
        .top(rems(top))
        .w(rems(w))
        .h(rems(h))
        .flex()
        .items_center()
        .justify_center()
}

fn row_for_preview_part(
    part: Part,
    hold: HoldButton,
    overlay: &OverlayPrefs,
    include_replay: bool,
) -> Option<HoveredShortcutRow> {
    if part == Part::Button(PadButton::Guide) {
        if overlay.effective_toggle_trigger(irori_core::platform::in_steam_game_mode())
            == OverlayToggleTrigger::Guide
        {
            return Some(HoveredShortcutRow::Switch);
        }
        return (hold == HoldButton::Guide).then_some(HoveredShortcutRow::OpenWith);
    }
    ROW_PRIORITY.into_iter().find(|&row| {
        (row != HoveredShortcutRow::Replay || include_replay)
            && parts_for_row(row, hold, overlay).contains(&part)
    })
}

impl OverlayPanel {
    fn base_svg_image(&mut self, shape: Shape, colours: &Colours, cx: &mut App) -> Arc<Image> {
        let key = (shape, colours.clone());
        if let Some(existing) = self.base_svgs.get(&key) {
            return Arc::clone(existing);
        }
        let image = Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            drawing::svg_base(shape, colours).into_bytes(),
        ));
        if self.base_svgs.len() >= 12 {
            let wh = self.window_handle;
            let evicted: Vec<Arc<Image>> = self.base_svgs.drain().map(|(_, old)| old).collect();
            if let Some(wh) = wh {
                cx.defer(move |cx| {
                    for old in evicted {
                        irori_ui::art::drop_image_asset_in(old, wh, cx);
                    }
                });
            }
        }
        self.base_svgs.insert(key, Arc::clone(&image));
        image
    }

    pub(super) fn render_controller_preview_card(
        &mut self,
        input: PreviewInput<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let PreviewInput {
            shown,
            hold,
            overlay,
            os,
            svg_w,
        } = input;
        let c = UiColors::of(cx);
        let (primary_fg, ring) = {
            let t = cx.theme();
            (t.primary_foreground, t.ring)
        };
        let shape = Shape::of(shown);
        let studio_body = c.secondary.blend(c.fg.opacity(0.095));
        let colours = Colours {
            body: hex(studio_body),
            outline: hex(c.border.blend(c.fg.opacity(0.24))),
            part: hex(c.muted_bg.blend(c.fg.opacity(0.055))),
            lit: hex(studio_body.blend(c.primary.opacity(0.26))),
            lit_stroke: hex(studio_body.blend(c.primary.opacity(0.74))),
            active: hex(c.primary),
            ring: hex(ring),
        };
        let cur_image = self.base_svg_image(shape, &colours, cx);
        let svg_h = svg_w * drawing::HEIGHT / drawing::WIDTH;

        let include_replay = shows_replay_shortcut_row(os);
        let lit_parts = all_shortcut_parts(hold, overlay, include_replay);
        let active_parts = self
            .hovered_row
            .map(|r| parts_for_row(r, hold, overlay))
            .unwrap_or_default();
        let has_focus = self.hovered_row.is_some();

        let row_for_part = |part: Part| row_for_preview_part(part, hold, overlay, include_replay);

        let mut markers: Vec<AnyElement> = Vec::with_capacity(lit_parts.len() * 3);
        for (idx, &part) in lit_parts.iter().enumerate() {
            let Part::Button(button) = part else { continue };
            let (sx, sy) = drawing::spot(shape, part);
            let is_active = active_parts.contains(&part);
            let (mw, mh) = marker_size(button, svg_w, svg_h);
            let is_under = matches!(
                button,
                PadButton::Select | PadButton::Start | PadButton::Guide
            );
            let arrow = dpad_arrow(button);
            let label = shown.button_label(button);
            let top_y = svg_h
                * (sy
                    + if matches!(button, PadButton::LeftTrigger | PadButton::RightTrigger) {
                        0.008
                    } else {
                        0.0
                    })
                - mh * 0.5;
            let left_x = svg_w * sx - mw * 0.5;

            if is_active {
                let pad = 0.28;
                markers.push(
                    placed_box(left_x - pad, top_y - pad, mw + pad * 2.0, mh + pad * 2.0)
                        .rounded_full()
                        .bg(c.primary.opacity(0.28))
                        .border_1()
                        .border_color(c.primary.opacity(0.75))
                        .into_any_element(),
                );
            }

            let mut dot = placed_box(left_x, top_y, mw, mh)
                .id(ElementId::Name(format!("overlay-preview-btn-{idx}").into()))
                .rounded_full()
                .when(is_active, |el| {
                    el.bg(c.primary)
                        .border_2()
                        .border_color(ring)
                        .text_color(primary_fg)
                })
                .when(!is_active && !has_focus, |el| {
                    el.bg(c.primary.opacity(0.14))
                        .border_1()
                        .border_color(c.primary.opacity(0.55))
                        .text_color(c.fg)
                })
                .when(!is_active && has_focus, |el| {
                    el.bg(c.secondary.opacity(0.25))
                        .border_1()
                        .border_color(c.border.opacity(0.35))
                        .text_color(c.muted.opacity(0.35))
                })
                .when(!is_under && arrow.is_none(), |el| {
                    el.when(svg_w >= 28.0, |d| d.text_sm())
                        .when(svg_w < 28.0, |d| d.text_xs())
                        .font_bold()
                        .child(label)
                })
                .when_some(arrow, |el, a| el.text_xs().font_bold().child(a));
            if let Some(row_kind) = row_for_part(part) {
                dot = dot.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.set_hovered_row(row_kind, *hovered, cx);
                }));
            }
            markers.push(dot.into_any_element());

            if is_under {
                let (lx, ly) = drawing::label_spot(shape, part);
                markers.push(
                    placed_box(svg_w * lx - 2.2, svg_h * ly - 0.55, 4.4, 1.1)
                        .text_xs()
                        .when(is_active, |d| d.font_bold().text_color(c.primary))
                        .when(!is_active && !has_focus, |d| d.text_color(c.muted))
                        .when(!is_active && has_focus, |d| {
                            d.text_color(c.muted.opacity(0.35))
                        })
                        .child(label)
                        .into_any_element(),
                );
            }
        }

        let diagram = div()
            .image_cache(self.images.clone())
            .relative()
            .w(rems(svg_w))
            .h(rems(svg_h))
            .child(
                placed_box(-svg_w * 0.08, svg_h * 0.04, svg_w * 1.16, svg_h * 0.88)
                    .rounded_full()
                    .bg(c.fg.opacity(0.026)),
            )
            .child(
                placed_box(svg_w * 0.08, svg_h * 0.14, svg_w * 0.84, svg_h * 0.66)
                    .rounded_full()
                    .bg(c.primary.opacity(0.045)),
            )
            .child(img(cur_image).size_full())
            .children(markers);

        let footer = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_center()
            .map(|row| match self.hovered_row {
                Some(r) => {
                    let (combo, label) = hovered_caption(r, hold, overlay, shown);
                    row.gap_2p5().child(render_text_keycap(combo, cx)).child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(c.fg)
                            .truncate()
                            .child(label),
                    )
                }
                None => row.gap_2().child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .truncate()
                        .child(t("settings.group.overlay")),
                ),
            });

        group_panel(cx)
            .debug_selector(|| "overlay-controller-preview".into())
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .when(has_focus, |d| d.border_color(c.primary.opacity(0.45)))
            .child(
                h_flex()
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(c.hairline)
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.fg)
                            .child(layout_family_name(shown)),
                    )
                    .child(Pill::tonal(guide_label(shown).into(), PillTone::Primary)),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_center()
                    .px_4()
                    .py_5()
                    .child(diagram),
            )
            .child(
                div()
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .border_t_1()
                    .border_color(c.hairline)
                    .when(has_focus, |d| d.bg(c.primary.opacity(0.08)))
                    .child(footer),
            )
            .into_any_element()
    }
}
