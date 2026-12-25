//! D-pad SVG rendering for front-view controller drawings.

use std::fmt::Write as _;

use crate::input::PadButton;

use super::super::{Colours, Part, Shape, centres, is_dpad};

pub(super) fn write_dpad(
    out: &mut String,
    shape: Shape,
    colours: &Colours,
    lit: &[Part],
    active: &[Part],
) {
    let (dx, dy) = centres(shape).dpad;
    let active_dpads: Vec<PadButton> = active
        .iter()
        .filter_map(|p| match *p {
            Part::Button(
                b @ (PadButton::DPadUp
                | PadButton::DPadDown
                | PadButton::DPadLeft
                | PadButton::DPadRight),
            ) => Some(b),
            _ => None,
        })
        .collect();
    let single_dpad = match active_dpads.as_slice() {
        [only] => Some(*only),
        _ => None,
    };
    let dpad_lit = lit.iter().copied().any(is_dpad);
    let all_active = !active_dpads.is_empty() && single_dpad.is_none();
    let (base_fill, base_stroke) = if all_active {
        (colours.active.as_str(), colours.active.as_str())
    } else if single_dpad.is_none() && dpad_lit {
        (colours.lit.as_str(), colours.lit_stroke.as_str())
    } else {
        (colours.part.as_str(), colours.outline.as_str())
    };

    if shape == Shape::SteamController {
        super::steam_controller::write_left_touchpad(
            out,
            colours,
            base_fill,
            base_stroke,
            single_dpad,
        );
        return;
    }

    // Recessed circular D-pad socket.
    let _ = write!(
        out,
        r##"<circle cx="{dx}" cy="{dy}" r="68" fill="{}" stroke="{}" stroke-width="2.5"/><circle cx="{dx}" cy="{dy}" r="68" fill="url(#stick-well)" opacity="0.75"/>"##,
        colours.body, colours.outline
    );

    match shape {
        Shape::SteamController => {}
        Shape::PlayStation => {
            // 4 sculpted PlayStation arrow petals pointing inward.
            let petals = [
                (
                    PadButton::DPadUp,
                    format!(
                        "M{} {}H{}V{}L{} {}L{} {}Z",
                        dx - 16.0,
                        dy - 60.0,
                        dx + 16.0,
                        dy - 26.0,
                        dx,
                        dy - 10.0,
                        dx - 16.0,
                        dy - 26.0
                    ),
                ),
                (
                    PadButton::DPadDown,
                    format!(
                        "M{} {}H{}V{}L{} {}L{} {}Z",
                        dx - 16.0,
                        dy + 60.0,
                        dx + 16.0,
                        dy + 26.0,
                        dx,
                        dy + 10.0,
                        dx - 16.0,
                        dy + 26.0
                    ),
                ),
                (
                    PadButton::DPadLeft,
                    format!(
                        "M{} {}V{}H{}L{} {}L{} {}Z",
                        dx - 60.0,
                        dy - 16.0,
                        dy + 16.0,
                        dx - 26.0,
                        dx - 10.0,
                        dy,
                        dx - 26.0,
                        dy - 16.0
                    ),
                ),
                (
                    PadButton::DPadRight,
                    format!(
                        "M{} {}V{}H{}L{} {}L{} {}Z",
                        dx + 60.0,
                        dy - 16.0,
                        dy + 16.0,
                        dx + 26.0,
                        dx + 10.0,
                        dy,
                        dx + 26.0,
                        dy - 16.0
                    ),
                ),
            ];
            for (btn, path) in petals {
                let is_arm_active = all_active || single_dpad == Some(btn);
                let (fill, stroke) = if is_arm_active {
                    (colours.active.as_str(), colours.active.as_str())
                } else {
                    (base_fill, base_stroke)
                };
                let _ = write!(
                    out,
                    r##"<path d="{path}" fill="{fill}" stroke="{stroke}" stroke-width="3.5" stroke-linejoin="round"/><path d="{path}" fill="url(#dome-hi)" opacity="0.45"/>"##,
                );
            }
        }
        Shape::Offset => {
            // Xbox Series 8-faceted hybrid circular dish + raised cross ridge.
            let oct = format!(
                "{},{} {},{} {},{} {},{} {},{} {},{} {},{} {},{}",
                dx,
                dy - 58.0,
                dx + 41.0,
                dy - 41.0,
                dx + 58.0,
                dy,
                dx + 41.0,
                dy + 41.0,
                dx,
                dy + 58.0,
                dx - 41.0,
                dy + 41.0,
                dx - 58.0,
                dy,
                dx - 41.0,
                dy - 41.0
            );
            let _ = write!(
                out,
                r##"<polygon points="{oct}" fill="{}" stroke="{}" stroke-width="3"/><polygon points="{dx},{dy} {},{} {},{}" fill="#ffffff" opacity="0.08"/><polygon points="{dx},{dy} {},{} {},{}" fill="#000000" opacity="0.22"/>"##,
                colours.part,
                colours.outline,
                dx - 41.0,
                dy - 41.0,
                dx + 41.0,
                dy - 41.0,
                dx - 41.0,
                dy + 41.0,
                dx + 41.0,
                dy + 41.0,
            );
            let _ = write!(
                out,
                r##"<path d="M{} {}h38v40h40v38h-40v40h-38v-40h-40v-38h40Z" fill="{base_fill}" stroke="{base_stroke}" stroke-width="3.5" stroke-linejoin="round"/><circle cx="{dx}" cy="{dy}" r="11" fill="{}" opacity="0.7"/>"##,
                dx - 19.0,
                dy - 59.0,
                colours.body
            );
            if let Some(arm) = single_dpad {
                write_single_dpad_arm(out, dx, dy, arm, colours);
            }
        }
        Shape::Nintendo => {
            // Classic Nintendo sculpted cross with directional chamfer grooves.
            let _ = write!(
                out,
                r##"<path d="M{} {}h42v38h38v42h-38v38h-42v-38h-38v-42h38Z" fill="{base_fill}" stroke="{base_stroke}" stroke-width="3.8" stroke-linejoin="round"/><path d="M{dx} {}V{}M{dx} {}V{}M{} {dy}H{}M{} {dy}H{}" stroke="#ffffff" stroke-opacity="0.2" stroke-width="3" stroke-linecap="round"/><circle cx="{dx}" cy="{dy}" r="11" fill="{}" stroke="{}" stroke-width="2"/>"##,
                dx - 21.0,
                dy - 59.0,
                dy - 48.0,
                dy - 30.0,
                dy + 30.0,
                dy + 48.0,
                dx - 48.0,
                dx - 30.0,
                dx + 30.0,
                dx + 48.0,
                colours.body,
                colours.outline
            );
            if let Some(arm) = single_dpad {
                write_single_dpad_arm(out, dx, dy, arm, colours);
            }
        }
    }
}

fn write_single_dpad_arm(out: &mut String, dx: f32, dy: f32, arm: PadButton, colours: &Colours) {
    let (rx, ry, rw, rh, arrow) = match arm {
        PadButton::DPadUp => (
            dx - 20.0,
            dy - 58.0,
            40.0,
            40.0,
            format!(
                "M{} {}L{} {}L{} {}",
                dx - 9.0,
                dy - 34.0,
                dx,
                dy - 46.0,
                dx + 9.0,
                dy - 34.0
            ),
        ),
        PadButton::DPadDown => (
            dx - 20.0,
            dy + 18.0,
            40.0,
            40.0,
            format!(
                "M{} {}L{} {}L{} {}",
                dx - 9.0,
                dy + 34.0,
                dx,
                dy + 46.0,
                dx + 9.0,
                dy + 34.0
            ),
        ),
        PadButton::DPadLeft => (
            dx - 58.0,
            dy - 20.0,
            40.0,
            40.0,
            format!(
                "M{} {}L{} {}L{} {}",
                dx - 34.0,
                dy - 9.0,
                dx - 46.0,
                dy,
                dx - 34.0,
                dy + 9.0
            ),
        ),
        _ => (
            dx + 18.0,
            dy - 20.0,
            40.0,
            40.0,
            format!(
                "M{} {}L{} {}L{} {}",
                dx + 34.0,
                dy - 9.0,
                dx + 46.0,
                dy,
                dx + 34.0,
                dy + 9.0
            ),
        ),
    };
    let _ = write!(
        out,
        r##"<rect x="{rx}" y="{ry}" width="{rw}" height="{rh}" rx="9" fill="{}" stroke="{}" stroke-width="3"/><path d="{arrow}" fill="none" stroke="{}" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>"##,
        colours.active, colours.active, colours.body
    );
}
