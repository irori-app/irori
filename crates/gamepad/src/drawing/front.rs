//! Front views of the three controllers. Intrinsic shell materials and key
//! engravings stay legible in both themes. Feedback uses the user's accent.

mod art;
mod legends;
mod steam_controller;

use std::fmt::{self, Write as _};

use super::{
    ART_TOP, ART_WIDTH, Colours, Part, RASTER, Shape, art_centre, art_size, direction_centre,
};
use crate::bindings::CALIBRATION_ORDER;
use crate::input::PadButton::{self, *};

fn key(shape: Shape, button: PadButton) -> &'static str {
    use art::*;
    match button {
        LeftTrigger | RightTrigger => TRIGGER,
        LeftShoulder | RightShoulder => BUMPER,
        LeftStickClick | RightStickClick => STICK,
        South | East | North | West if shape == Shape::PlayStation => PEARL_KEY,
        South | East | North | West => DARK_KEY,
        DPadUp | DPadDown | DPadLeft | DPadRight => match shape {
            Shape::PlayStation => ARROW,
            Shape::Offset | Shape::SteamController => DISH_ARM,
            Shape::Nintendo => CROSS_ARM,
        },
        Select => match shape {
            Shape::PlayStation => PS_SELECT,
            Shape::Offset | Shape::SteamController => XBOX_SELECT,
            Shape::Nintendo => SWITCH_SELECT,
        },
        Start => match shape {
            Shape::PlayStation => PS_START,
            Shape::Offset | Shape::SteamController => XBOX_START,
            Shape::Nintendo => SWITCH_START,
        },
        Guide => match shape {
            Shape::PlayStation => PS_GUIDE,
            Shape::Offset | Shape::SteamController => XBOX_GUIDE,
            Shape::Nintendo => SWITCH_GUIDE,
        },
    }
}

fn marked(parts: &[Part], button: PadButton) -> bool {
    parts.contains(&Part::Button(button))
        || match button {
            LeftStickClick => parts.contains(&Part::LeftStick),
            RightStickClick => parts.contains(&Part::RightStick),
            _ => false,
        }
}

fn feedback(
    out: &mut String,
    shape: Shape,
    button: PadButton,
    colours: &Colours,
    active: bool,
) -> fmt::Result {
    let (w, h) = art_size(shape, button);
    let radius = match button {
        LeftTrigger | RightTrigger | LeftShoulder | RightShoulder => 10.,
        DPadUp | DPadDown | DPadLeft | DPadRight => 8.,
        _ => w.min(h) / 2.,
    };
    let (fill, stroke, line) = if active {
        (&colours.active, &colours.ring, 5)
    } else {
        (&colours.lit, &colours.lit_stroke, 2)
    };
    write!(
        out,
        r#"<rect x="{}" y="{}" width="{w}" height="{h}" rx="{radius}" fill="{fill}" fill-opacity=".23" stroke="{stroke}" stroke-width="{line}"/>"#,
        -w / 2.,
        -h / 2.
    )
}

fn write_front(
    out: &mut String,
    shape: Shape,
    colours: &Colours,
    lit: &[Part],
    active: &[Part],
    chord_guide: bool,
) -> fmt::Result {
    use art::*;
    out.push_str(MATERIALS);
    if shape == Shape::SteamController {
        out.push_str(r#"<g transform="scale(0.64)">"#);
        steam_controller::write_body_shell(out, colours);
        out.push_str("</g>");
        for x in [165, 475] {
            write!(
                out,
                r##"<g transform="translate({x} 155)"><circle r="73" fill="url(#rubber)" stroke="url(#edge)" stroke-width="3"/><circle r="68" fill="url(#knurl)" opacity=".42"/></g>"##
            )?;
        }
    } else {
        out.push_str(match shape {
            Shape::PlayStation => DUALSENSE,
            Shape::Nintendo => SWITCH,
            Shape::Offset | Shape::SteamController => XBOX,
        });
    }
    if shape != Shape::PlayStation {
        let (x, y) = direction_centre(shape);
        let base = if matches!(shape, Shape::Offset | Shape::SteamController) {
            DISH
        } else {
            CROSS
        };
        write!(out, r#"<g transform="translate({x} {y})">{base}</g>"#)?;
    }
    for button in CALIBRATION_ORDER {
        let (x, y) = art_centre(shape, Part::Button(button));
        let angle = match button {
            DPadDown => 180,
            DPadLeft => 270,
            DPadRight => 90,
            _ => 0,
        };
        write!(
            out,
            r#"<g id="key-{}" transform="translate({x} {y}) rotate({angle})">"#,
            button.id()
        )?;
        out.push_str(key(shape, button));
        legends::write(out, shape, button)?;
        let chord = chord_guide && button == Guide;
        let highlighted = chord || marked(active, button);
        if highlighted || marked(lit, button) {
            feedback(out, shape, button, colours, highlighted)?;
        }
        if chord {
            write!(
                out,
                r#"<g transform="translate(30 -22)"><circle r="15" fill="{}"/><path d="M-7 0H7M0 -7V7" stroke="{}" stroke-width="3"/></g>"#,
                colours.active, colours.body
            )?;
        }
        out.push_str("</g>");
    }
    Ok(())
}

pub(super) fn render(
    shape: Shape,
    colours: &Colours,
    lit: &[Part],
    active: &[Part],
    chord_guide: bool,
) -> String {
    let (w, h) = RASTER;
    let mut out = String::with_capacity(24_000);
    let height = ART_WIDTH * h as f32 / w as f32;
    out.push_str(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 -{ART_TOP} {ART_WIDTH} {height}">"#));
    if let Err(error) = write_front(&mut out, shape, colours, lit, active, chord_guide) {
        tracing::warn!(%error, "controller diagram could not be drawn");
    }
    out.push_str("</svg>");
    out
}
