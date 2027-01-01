//! Small, font-independent engravings. Keep the platform's canonical button
//! names, including Nintendo's reversed AB/XY positions, in bindings.rs.

use std::fmt::{self, Write as _};

use super::super::Shape;
use crate::input::{ControllerKind, PadButton};

fn path(letter: char) -> &'static str {
    match letter {
        'A' => "M-6 8L0 -8L6 8M-4 3H4",
        'B' => "M-5 -8H0Q5 -8 5 -4Q5 0 0 0H-5M0 0Q6 0 6 4Q6 8 0 8H-5V-8",
        'X' => "M-5 -8L5 8M5 -8L-5 8",
        'Y' => "M-6 -8L0 1L6 -8M0 1V8",
        'L' => "M-4 -8V8H5",
        'R' => "M-5 8V-8H0Q6 -8 6 -3Q6 1 0 1H-5M0 1L6 8",
        'T' => "M-6 -8H6M0 -8V8",
        'Z' => "M-5 -8H5L-5 8H5",
        '1' => "M-4 -5L1 -8V8",
        '2' => "M-5 -4C-4 -11 8 -9 5 -2Q4 1 -5 8H5",
        '3' => "M-5 -6C-2 -10 5 -9 5 -4Q5 0 0 0H-1Q6 -1 6 4C6 9 -3 10 -5 5",
        'S' => "M5 -5C1 -11 -6 -8 -5 -4C-5 1 5 -1 5 4C5 9 -3 10 -5 5",
        'P' => "M-5 8V-8H0Q6 -8 6 -3Q6 2 0 2H-5",
        '✕' => "M-8 -8L8 8M-8 8L8 -8",
        '○' => "M-9 0a9 9 0 1 0 18 0a9 9 0 1 0 -18 0",
        '□' => "M-8 -8H8V8H-8Z",
        '△' => "M0 -10L10 7H-10Z",
        _ => "",
    }
}

fn colour(shape: Shape, button: PadButton) -> &'static str {
    use PadButton::*;
    match (shape, button) {
        (Shape::PlayStation, South) => "#2067cb",
        (Shape::PlayStation, East) => "#d12b4c",
        (Shape::PlayStation, West) => "#ac3692",
        (Shape::PlayStation, North) => "#008065",
        (Shape::Offset | Shape::SteamController, South) => "#87e767",
        (Shape::Offset | Shape::SteamController, East) => "#ff6256",
        (Shape::Offset | Shape::SteamController, West) => "#57b9ff",
        (Shape::Offset | Shape::SteamController, North) => "#ffd453",
        _ => "#f2f6ff",
    }
}

pub(super) fn write(
    out: &mut String,
    shape: Shape,
    button: PadButton,
    ink: Option<&str>,
) -> fmt::Result {
    use PadButton::*;
    let family = match shape {
        Shape::PlayStation => ControllerKind::PlayStation5,
        Shape::Nintendo => ControllerKind::Nintendo,
        Shape::Offset => ControllerKind::Xbox,
        Shape::SteamController => ControllerKind::SteamController,
    };
    let (label, scale) = match button {
        RightStickClick if shape == Shape::SteamController => ("RP", 0.92),
        LeftStickClick | RightStickClick if shape == Shape::Offset => return Ok(()),
        LeftTrigger | RightTrigger => (family.button_label(button), 0.76),
        LeftShoulder | RightShoulder => (family.button_label(button), 0.84),
        Guide | Start | Select | DPadUp | DPadDown | DPadLeft | DPadRight => return Ok(()),
        South | East | West | North => (family.button_label(button), 1.22),
        _ => (family.button_label(button), 0.92),
    };
    let angle = match button {
        LeftTrigger if shape == Shape::PlayStation => -10,
        RightTrigger if shape == Shape::PlayStation => 10,
        LeftTrigger | LeftShoulder => -5,
        RightTrigger | RightShoulder => 5,
        _ => 0,
    };
    let colour = ink.unwrap_or_else(|| colour(shape, button));
    write!(
        out,
        r#"<g transform="rotate({angle}) scale({scale})" fill="none" stroke="{colour}" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">"#
    )?;
    let mut x = if label.chars().count() == 2 { -8 } else { 0 };
    for letter in label.chars() {
        let d = path(letter);
        write!(out, r#"<path transform="translate({x} 0)" d="{d}"/>"#)?;
        x += 16;
    }
    out.push_str("</g>");
    Ok(())
}
