//! Front views of the controller families. Intrinsic shell materials and key
//! engravings stay legible in both themes. Feedback uses the user's accent.

mod art;
mod legends;
pub(crate) mod live;
mod offset;
mod shoulders;
use offset::thumb;
mod steam_controller;

use std::fmt::{self, Write as _};

use super::{
    ART_WIDTH, Colours, Part, RASTER, Shape, art_centre, art_size, art_top, direction_centre,
};
use crate::bindings::CALIBRATION_ORDER;
use crate::input::PadButton::{self, *};

fn key(out: &mut String, shape: Shape, button: PadButton) -> fmt::Result {
    use art::*;
    out.push_str(match button {
        LeftTrigger | RightTrigger | LeftShoulder | RightShoulder => {
            return shoulders::cap(out, shape, button);
        }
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
        Guide => GUIDE,
    });
    Ok(())
}

fn angle(button: PadButton) -> u16 {
    match button {
        DPadDown => 180,
        DPadLeft => 270,
        DPadRight => 90,
        _ => 0,
    }
}

// Also used by the tester, which needs a contrasting engraving over a filled key.
fn engrave(out: &mut String, shape: Shape, button: PadButton, ink: Option<&str>) -> fmt::Result {
    if button == Guide {
        let scale = if shape == Shape::Offset { 0.60 } else { 0.51 };
        write!(out, r#"<g transform="scale({scale}) translate(-25 -39)">"#)?;
        out.push_str(
            &include_str!("../../../../assets/brand/irori-glyph.svg").replacen(
                "<svg ",
                r#"<svg width="50" height="71" "#,
                1,
            ),
        );
        out.push_str("</g>");
        return Ok(());
    }
    if let (Some(ink), Select | Start) = (ink, button) {
        let d = match (shape, button) {
            (Shape::Nintendo, Select) => "M-7 0H7",
            (Shape::Nintendo, _) => "M-7 0H7 M0 -7V7",
            (Shape::PlayStation, Select) => "M-7 -3L-3 -7M0 -4V-10M7 -3L3 -7",
            (_, Select) => "M-4 -3H8V6H-4Z M-8 2V-7H4V-5",
            _ => "M-7 -5H7 M-7 0H7 M-7 5H7",
        };
        return write!(
            out,
            r#"<path fill="none" stroke="{ink}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" d="{d}"/>"#
        );
    }
    legends::write(out, shape, button, ink)
}

fn outline(out: &mut String, shape: Shape, button: PadButton) -> fmt::Result {
    let (w, h) = art_size(shape, button);
    match button {
        LeftTrigger | RightTrigger | LeftShoulder | RightShoulder => {
            shoulders::outline(out, shape, button)
        }
        DPadUp | DPadDown | DPadLeft | DPadRight => {
            out.push_str(match shape {
                Shape::PlayStation => {
                    r#"<path d="M-18 -14 Q-18 -20 -12 -20 H12 Q18 -20 18 -14 V8 L0 24 L-18 8Z"/>"#
                }
                Shape::Nintendo => r#"<path d="M-15 -16 H15 V16 H-15Z"/>"#,
                Shape::Offset => r#"<path d="M-16 -14 Q0 -20 16 -14 L15 16 H-15Z"/>"#,
                _ => r#"<path d="M-19 -17 H19 L14 17 H-14Z"/>"#,
            });
            Ok(())
        }
        _ => write!(
            out,
            r#"<rect x="{}" y="{}" width="{w}" height="{h}" rx="{}"/>"#,
            -w / 2.,
            -h / 2.,
            w.min(h) / 2.
        ),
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
    let (fill, stroke, line) = if active {
        (&colours.active, &colours.ring, 5)
    } else {
        (&colours.lit, &colours.lit_stroke, 2)
    };
    write!(
        out,
        r#"<g fill="{fill}" fill-opacity=".20" stroke="{stroke}" stroke-width="{line}" stroke-linejoin="round">"#
    )?;
    outline(out, shape, button)?;
    out.push_str("</g>");
    Ok(())
}

fn write_front(
    out: &mut String,
    shape: Shape,
    colours: &Colours,
    lit: &[Part],
    active: &[Part],
    chord_guide: bool,
    live: bool,
) -> fmt::Result {
    use art::*;
    let graphite = shape == Shape::PlayStation && !colours.light;
    if shape == Shape::Offset {
        offset::shell(out, colours.light)?;
    } else {
        out.push_str(if graphite { GRAPHITE } else { PEARL });
        out.push_str(MATERIALS);
    }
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
        match shape {
            Shape::PlayStation => {
                out.push_str(DUALSENSE);
                out.push_str(TOUCH_RIM);
            }
            Shape::Nintendo => out.push_str(SWITCH),
            Shape::Offset | Shape::SteamController => {}
        }
    }
    if matches!(shape, Shape::SteamController | Shape::Nintendo) {
        let (x, y) = direction_centre(shape);
        let base = if shape == Shape::SteamController {
            DISH
        } else {
            CROSS
        };
        write!(out, r#"<g transform="translate({x} {y})">{base}</g>"#)?;
    }
    for button in CALIBRATION_ORDER {
        let (x, y) = art_centre(shape, Part::Button(button));
        let angle = angle(button);
        write!(
            out,
            r#"<g id="key-{}" transform="translate({x} {y}) rotate({angle})">"#,
            button.id()
        )?;
        let stick = matches!(button, LeftStickClick | RightStickClick);
        if live && stick {
            if shape != Shape::Offset {
                out.push_str(
                    r##"<circle r="53" fill="url(#edge)" stroke="#0a0f19" stroke-width="2"/><circle r="49" fill="#090c13" stroke="#38414e" stroke-width="1.5"/><circle r="42" fill="url(#rubber)"/>"##,
                );
            }
        } else {
            if shape != Shape::Offset {
                key(out, shape, button)?;
            } else if stick {
                thumb(out);
            }
            let ink = match button {
                South | East | West | North if graphite => Some("#ecf3fc"),
                Select | Start if shape == Shape::Offset => Some(offset::ink(colours.light)),
                _ => None,
            };
            engrave(out, shape, button, ink)?;
        }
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
    live: bool,
) -> String {
    let (w, h) = RASTER;
    let mut out = String::with_capacity(24_000);
    let top = art_top(shape);
    let height = ART_WIDTH * h as f32 / w as f32;
    out.push_str(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 -{top} {ART_WIDTH} {height}">"#));
    if let Err(error) = write_front(&mut out, shape, colours, lit, active, chord_guide, live) {
        tracing::warn!(%error, "controller diagram could not be drawn");
    }
    out.push_str("</svg>");
    out
}
