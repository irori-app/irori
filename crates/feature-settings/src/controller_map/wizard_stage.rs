//! Spotlight controller diagram stage for [`super::CalibrationWizard`].
//!
//! Renders the unified front controller SVG (with visible LT/RT triggers right
//! above LB/RB), overlays glyph labels, animates the pulsing target halo, and
//! rises into focus via [`irori_ui::motion::rise_in`].

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Image, ImageFormat, InteractiveElement as _,
    IntoElement, ParentElement as _, Styled as _, div, img, rems,
};
use irori_bigpicture::gamepad::PadButton;
use irori_bigpicture::gamepad::bindings::CALIBRATION_ORDER;
use irori_bigpicture::gamepad::drawing::{self, Colours, Part, Shape};
use irori_ui::motion;

use crate::appearance::hex;

use super::super::{guide_label, layout_family_name};
use super::CalibrationWizard;

/// Width of the spotlight controller diagram inside the calibration modal.
const STAGE_WIDTH_REM: f32 = 28.0;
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

    pub(super) fn render_spotlight_stage(
        &mut self,
        target_btn: PadButton,
        cx: &mut App,
    ) -> AnyElement {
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
        let is_confirmed = self.confirmed.is_some_and(|(step, _)| step == self.step);

        let lit: Vec<Part> = CALIBRATION_ORDER
            .iter()
            .zip(self.assignments.iter())
            .filter_map(|(&btn, assigned)| assigned.is_some().then_some(Part::Button(btn)))
            .collect();
        let active = [Part::Button(target_btn)];

        let box_w = STAGE_WIDTH_REM;
        let box_h = box_w * drawing::HEIGHT / drawing::WIDTH;

        let svg = drawing::svg(shape, &colours, &lit, &active, false);
        let (sx, sy) = drawing::spot(shape, Part::Button(target_btn));
        let (pulse_w, pulse_h, round_pulse) = match target_btn {
            PadButton::LeftTrigger | PadButton::RightTrigger => (5.2, 2.5, false),
            PadButton::LeftShoulder | PadButton::RightShoulder => (6.0, 2.3, false),
            PadButton::LeftStickClick | PadButton::RightStickClick => (4.0, 4.0, true),
            PadButton::Select | PadButton::Start => (2.4, 2.4, true),
            PadButton::DPadUp
            | PadButton::DPadDown
            | PadButton::DPadLeft
            | PadButton::DPadRight => (2.4, 2.4, true),
            _ => (3.1, 3.1, true),
        };

        let mut labels: Vec<AnyElement> = Vec::with_capacity(13);
        for btn in [
            PadButton::LeftTrigger,
            PadButton::RightTrigger,
            PadButton::LeftShoulder,
            PadButton::RightShoulder,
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
            labels.push(
                div()
                    .absolute()
                    .left(rems(box_w * bx - 1.5))
                    .top(rems(box_h * by - 0.75))
                    .w(rems(3.0))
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
            labels.push(
                div()
                    .absolute()
                    .left(rems(box_w * lx - 2.0))
                    .top(rems(box_h * ly - 0.6))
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

        let image = if let Some((cached_svg, cached_img)) = &self.stage_svg
            && cached_svg == &svg
        {
            Arc::clone(cached_img)
        } else {
            let next = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec()));
            if let Some((_, old)) = self.stage_svg.replace((svg, Arc::clone(&next))) {
                let window_handle = self.window_handle;
                cx.defer(move |cx| irori_ui::art::drop_image_asset_in(old, window_handle, cx));
            }
            next
        };
        let pulse_color = if is_confirmed { success } else { ring };
        let pulse_fill = if is_confirmed { success } else { primary };
        let pulse_overlay = div()
            .id(("calibration-pulse-ring", self.step))
            .absolute()
            .left(rems(box_w * sx - pulse_w * 0.5))
            .top(rems(box_h * sy - pulse_h * 0.5))
            .w(rems(pulse_w))
            .h(rems(pulse_h))
            .rounded(if round_pulse { rems(999.0) } else { rems(0.75) })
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

        let diagram_box = div()
            .image_cache(self.images.clone())
            .relative()
            .mx_auto()
            .flex_shrink_0()
            .w(rems(box_w))
            .h(rems(box_h))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(rems(box_w))
                    .h(rems(box_h))
                    .child(img(image).size_full())
                    .child(pulse_overlay)
                    .children(labels),
            );

        let stage_header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(fg_muted)
                    .child(layout_family_name(shown)),
            );

        let stage_card = v_flex()
            .w_full()
            .p_4()
            .gap_2()
            .items_center()
            .justify_center()
            .rounded(radius_lg)
            .bg(bg.opacity(0.62))
            .border_1()
            .border_color(if is_confirmed { success } else { border })
            .child(stage_header)
            .child(diagram_box);

        motion::rise_in("calibration-stage-rise", stage_card, 24.0)
    }
}
