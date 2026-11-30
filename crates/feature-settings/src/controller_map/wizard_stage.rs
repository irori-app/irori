//! Spotlight controller diagram stage for [`super::CalibrationWizard`].
//!
//! Renders either the front controller SVG or the top-edge shoulder/trigger SVG
//! (for L1/L2/R1/R2), overlays glyph labels, animates the pulsing target halo,
//! and rises the controller into center focus via [`irori_ui::motion::rise_in`].

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Image, ImageFormat, InteractiveElement as _,
    IntoElement, ParentElement as _, Styled as _, div, img, rems,
};
use irori_bigpicture::gamepad::PadButton;
use irori_bigpicture::gamepad::bindings::CALIBRATION_ORDER;
use irori_bigpicture::gamepad::drawing::{self, Colours, Part, Shape};
use irori_ui::i18n::t;
use irori_ui::motion;

use crate::appearance::hex;

use super::super::guide_label;
use super::{CalibrationWizard, is_top_view_button};

/// Width of the spotlight controller diagram inside the calibration modal.
const STAGE_WIDTH_REM: f32 = 27.0;
/// Fixed spotlight stage height so front <-> top view switches never jump.
const STAGE_BOX_HEIGHT_REM: f32 = 17.6;
/// Pulse period for the blinking target halo ring.
const PULSE_PERIOD: Duration = Duration::from_millis(850);

impl CalibrationWizard {
    fn colours(cx: &App) -> Colours {
        let theme = cx.theme();
        Colours {
            body: hex(theme.secondary),
            outline: hex(theme.border),
            part: hex(theme.muted),
            lit: hex(theme.secondary.blend(theme.primary.opacity(0.24))),
            lit_stroke: hex(theme.secondary.blend(theme.primary.opacity(0.68))),
            active: hex(theme.primary),
            ring: hex(theme.ring),
        }
    }

    pub(super) fn render_spotlight_stage(&self, target_btn: PadButton, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let (fg_main, fg_muted, fg_primary, primary, success, ring, border, bg, radius_lg) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary_foreground,
            theme.primary,
            theme.success,
            theme.ring,
            theme.border,
            theme.background,
            theme.radius_lg,
        );
        let shown = self.shown_kind(cx);
        let shape = Shape::of(shown);
        let colours = Self::colours(cx);
        let top_view = is_top_view_button(target_btn);
        let is_confirmed = self.confirmed.is_some_and(|(step, _)| step == self.step);

        let lit: Vec<Part> = CALIBRATION_ORDER
            .iter()
            .zip(self.assignments.iter())
            .filter_map(|(&btn, assigned)| assigned.is_some().then_some(Part::Button(btn)))
            .collect();
        let active = [Part::Button(target_btn)];

        let (svg, w, h, sx, sy, pulse_w, pulse_h, round_pulse, labels) = if top_view {
            let top_lit = [
                Part::Button(PadButton::LeftShoulder),
                Part::Button(PadButton::LeftTrigger),
                Part::Button(PadButton::RightShoulder),
                Part::Button(PadButton::RightTrigger),
            ];
            let svg = drawing::svg_top(shape, &colours, &top_lit, &active);
            let w = STAGE_WIDTH_REM;
            let h = w * drawing::TOP_HEIGHT / drawing::TOP_WIDTH;
            let (sx, sy) = drawing::top_spot(shape, target_btn);
            let (pw, ph) = match target_btn {
                PadButton::LeftTrigger | PadButton::RightTrigger => (6.8, 3.3),
                _ => (7.3, 2.7),
            };
            let mut overlays: Vec<AnyElement> = Vec::with_capacity(4);
            for btn in [
                PadButton::LeftShoulder,
                PadButton::LeftTrigger,
                PadButton::RightShoulder,
                PadButton::RightTrigger,
            ] {
                let (bx, by) = drawing::top_spot(shape, btn);
                let text_color = if btn == target_btn {
                    fg_primary
                } else {
                    fg_main
                };
                overlays.push(
                    div()
                        .absolute()
                        .left(rems(w * bx - 2.2))
                        .top(rems(h * by - 0.75))
                        .w(rems(4.4))
                        .h(rems(1.5))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .font_bold()
                        .text_color(text_color)
                        .child(shown.button_label(btn))
                        .into_any_element(),
                );
            }
            (svg, w, h, sx, sy, pw, ph, false, overlays)
        } else {
            let svg = drawing::svg(shape, &colours, &lit, &active, false);
            let w = STAGE_WIDTH_REM;
            let h = w * drawing::HEIGHT / drawing::WIDTH;
            let (sx, sy) = drawing::spot(shape, Part::Button(target_btn));
            let (pw, ph, round) = match target_btn {
                PadButton::LeftStickClick | PadButton::RightStickClick => (4.0, 4.0, true),
                PadButton::Select | PadButton::Start => (2.4, 1.6, false),
                PadButton::DPadUp
                | PadButton::DPadDown
                | PadButton::DPadLeft
                | PadButton::DPadRight => (2.3, 2.3, true),
                _ => (3.0, 3.0, true),
            };
            let mut overlays: Vec<AnyElement> = Vec::with_capacity(11);
            for btn in [
                PadButton::South,
                PadButton::East,
                PadButton::West,
                PadButton::North,
                PadButton::LeftStickClick,
                PadButton::RightStickClick,
            ] {
                let (bx, by) = drawing::spot(shape, Part::Button(btn));
                let text_color = if btn == target_btn {
                    fg_primary
                } else {
                    fg_muted
                };
                overlays.push(
                    div()
                        .absolute()
                        .left(rems(w * bx - 1.2))
                        .top(rems(h * by - 0.75))
                        .w(rems(2.4))
                        .h(rems(1.5))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .font_bold()
                        .text_color(text_color)
                        .child(shown.button_label(btn))
                        .into_any_element(),
                );
            }
            for btn in [PadButton::Select, PadButton::Start, PadButton::Guide] {
                let (lx, ly) = drawing::label_spot(shape, Part::Button(btn));
                let label = if btn == PadButton::Guide {
                    guide_label(shown)
                } else {
                    shown.button_label(btn)
                };
                overlays.push(
                    div()
                        .absolute()
                        .left(rems(w * lx - 2.0))
                        .top(rems(h * ly - 0.6))
                        .w(rems(4.0))
                        .h(rems(1.2))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .font_medium()
                        .text_color(if btn == target_btn { fg_main } else { fg_muted })
                        .child(label)
                        .into_any_element(),
                );
            }
            (svg, w, h, sx, sy, pw, ph, round, overlays)
        };

        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
        let pulse_color = if is_confirmed { success } else { ring };
        let pulse_fill = if is_confirmed { success } else { primary };
        let pulse_overlay = div()
            .id(("calibration-pulse-ring", self.step))
            .absolute()
            .left(rems(w * sx - pulse_w * 0.5))
            .top(rems(h * sy - pulse_h * 0.5))
            .w(rems(pulse_w))
            .h(rems(pulse_h))
            .rounded(if round_pulse { rems(999.0) } else { rems(1.4) })
            .border_2()
            .border_color(pulse_color)
            .bg(pulse_fill.opacity(0.18))
            .with_animation(
                ("calibration-pulse-anim", self.step),
                Animation::new(PULSE_PERIOD)
                    .repeat()
                    .with_easing(gpui_kit::pulsating_between(0.2, 1.0)),
                |el, alpha| el.opacity(alpha),
            );

        let view_badge = Tag::secondary().xsmall().outline().child(t(if top_view {
            "settings.controller_map.wizard.view_top"
        } else {
            "settings.controller_map.wizard.view_front"
        }));

        let stage_card = v_flex()
            .w_full()
            .min_h(rems(STAGE_BOX_HEIGHT_REM))
            .p_4()
            .gap_2()
            .items_center()
            .justify_center()
            .rounded(radius_lg)
            .bg(bg.opacity(0.55))
            .border_1()
            .border_color(if is_confirmed { success } else { border })
            .child(h_flex().w_full().justify_end().child(view_badge))
            .child(
                div()
                    .image_cache(self.images.clone())
                    .relative()
                    .mx_auto()
                    .flex_shrink_0()
                    .w(rems(w))
                    .h(rems(h))
                    .child(img(image).size_full())
                    .child(pulse_overlay)
                    .children(labels),
            );

        motion::rise_in("calibration-stage-rise", stage_card, 24.0)
    }
}
