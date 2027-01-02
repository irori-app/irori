//! Paint the current sample directly on the shared front. Only the clipping
//! rectangles and stick translations change at the telemetry rate.

use std::sync::Arc;

use super::{ButtonMapPanel, abs_rect};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, Image, ImageFormat, IntoElement, ParentElement as _, Styled as _,
    img, rems,
};
use irori_ui::appearance::hex;
use irori_ui::gamepad::{
    LivePadSnapshot,
    PadButton::*,
    bindings::CALIBRATION_ORDER,
    drawing::{self, Part, Shape, Sprite},
};
use irori_ui::theme::UiColors;

fn travel((x, y): (f32, f32)) -> (f32, f32) {
    // Keep full diagonal deflection inside the circular gate.
    let radius = drawing::stick_radius_fraction().0 * drawing::ART_WIDTH;
    let scale = (radius - 41.) / x.hypot(y).max(1.);
    (x * scale, y * scale)
}

impl ButtonMapPanel {
    fn live_sheet(&mut self, shape: Shape, fill: Hsla, cx: &mut Context<Self>) -> Arc<Image> {
        let ink = cx.theme().primary_foreground;
        if let Some((bg, fg, sheet)) = self.live_sheets.get(&shape)
            && (*bg, *fg) == (fill, ink)
        {
            return Arc::clone(sheet);
        }
        let svg = drawing::live_controls_svg(shape, &hex(fill), &hex(ink));
        let sheet = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
        if let Some((_, _, old)) = self
            .live_sheets
            .insert(shape, (fill, ink, Arc::clone(&sheet)))
        {
            let window = self.window_handle;
            cx.defer(move |cx| irori_ui::art::drop_image_asset_in(old, window, cx));
        }
        sheet
    }

    pub(super) fn live_keys(
        &mut self,
        shape: Shape,
        (w, h): (f32, f32),
        live: &LivePadSnapshot,
        cx: &mut Context<Self>,
        out: &mut Vec<AnyElement>,
    ) {
        let fill = UiColors::of(cx).primary;
        let sheet = self.live_sheet(shape, fill, cx);
        let scale = w / drawing::ART_WIDTH;
        let (sw, sh) = Sprite::SHEET;
        for button in CALIBRATION_ORDER {
            let axes = match button {
                LeftStickClick => Some(live.left_stick),
                RightStickClick => Some(live.right_stick),
                _ => None,
            };
            // A stick cap remains visible at rest and travels with its click.
            let amount = if axes.is_some() {
                1.
            } else {
                live.button_level(button)
            };
            if amount <= 0. {
                continue;
            }
            let (dx, dy) = axes.map(travel).unwrap_or_default();
            let (cx, cy) = drawing::spot(shape, Part::Button(button));
            if axes.is_some() && (dx.hypot(dy) > 1. || live.is_pressed(button)) {
                let r = 54. * scale;
                out.push(
                    abs_rect(cx * w - r, cy * h - r, 2. * r, 2. * r)
                        .rounded_full()
                        .border_2()
                        .border_color(fill)
                        .into_any_element(),
                );
            }
            let Sprite {
                source: (sx, sy),
                offset: (ox, oy),
                size: (bw, bh),
            } = Sprite::for_button(shape, button);
            // Sweep along the lip from the outer edge of either grip.
            let visible = bw * amount;
            let inset = if button == RightTrigger {
                bw - visible
            } else {
                0.
            };
            let key = abs_rect(
                cx * w + (ox + dx + inset) * scale,
                cy * h + (oy + dy) * scale,
                visible * scale,
                bh * scale,
            )
            .overflow_hidden()
            .child(
                img(Arc::clone(&sheet))
                    .absolute()
                    .left(rems(-(sx + inset) * scale))
                    .top(rems(-sy * scale))
                    .w(rems(sw as f32 * scale))
                    .h(rems(sh as f32 * scale)),
            )
            .when(axes.is_some() && live.is_pressed(button), |el| {
                el.child(
                    abs_rect(2. * scale, 2. * scale, 84. * scale, 84. * scale)
                        .rounded_full()
                        .bg(fill.opacity(0.58))
                        .border_2()
                        .border_color(fill),
                )
            });
            out.push(key.into_any_element());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_ui::gamepad::telemetry::button_bit;

    #[test]
    fn partial_triggers_keep_their_own_levels_even_after_digital_activation() {
        let mut live = LivePadSnapshot {
            pressed_mask: button_bit(RightTrigger),
            left_trigger: 0.34,
            right_trigger: 0.78,
            ..Default::default()
        };
        assert_eq!(live.button_level(LeftTrigger), 0.34);
        assert_eq!(live.button_level(RightTrigger), 0.78);
        live.left_trigger = 1.1;
        live.right_trigger = 0.;
        assert_eq!(live.button_level(LeftTrigger), 1.);
        assert_eq!(live.button_level(RightTrigger), 1.);
        live.pressed_mask = 0;
        assert_eq!(live.button_level(RightTrigger), 0.);
    }

    #[test]
    fn diagonal_and_face_keys_light_and_release_independently() {
        let mut live = LivePadSnapshot::default();
        for key in [DPadUp, DPadRight, South, Guide] {
            live.pressed_mask |= button_bit(key);
        }
        for key in [DPadUp, DPadRight, South, Guide] {
            assert_eq!(live.button_level(key), 1.);
        }
        live.pressed_mask &= !button_bit(DPadUp);
        assert_eq!(live.button_level(DPadUp), 0.);
        assert_eq!(live.button_level(DPadRight), 1.);
        assert_eq!(live.button_level(North), 0.);
        let (x, y) = travel((1., -1.));
        assert!((x.hypot(y) - 12.).abs() < 0.001 && x == -y);
        assert_eq!(travel((0., 0.)), (0., 0.));
    }
}
