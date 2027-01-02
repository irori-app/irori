//! The leading edges follow each shell's shoulder line. Mirror only the
//! plastic so the engravings stay readable on the right grip.
use super::Shape;
use crate::input::PadButton::{self, *};
use std::fmt::{self, Write as _};

fn profile(shape: Shape, trigger: bool) -> &'static str {
    match (shape, trigger) {
        // The Xbox front already includes the physical keys in its texture.
        (Shape::Offset, true) => {
            "M-42 14 Q-40 0 -29 -5 C-15 -12 10 -13 26 -10 Q40 -8 43 7 C14 6 -19 8 -42 14Z"
        }
        (Shape::Offset, false) => {
            "M-64 25 C-55 -10 -12 -16 39 -15 Q72 -15 76 10 C23 10 -25 2 -64 25Z"
        }
        (Shape::PlayStation, true) => {
            "M-40 19 L-38 9 Q-37 3 -30 0 C-13 -7 12 -12 28 -13 Q34 -13 35 -8 L39 7 Q1 7 -40 19Z"
        }
        (Shape::PlayStation, false) => {
            "M-54 26 Q-52 3 -41 -2 C-18 -12 14 -16 40 -15 Q49 -14 51 -5 L54 12 C14 8 -28 9 -54 26Z"
        }
        (Shape::Nintendo, true) => {
            "M-46 20 C-42 -3 -14 -10 19 -12 Q36 -13 39 -6 L43 7 Q-5 5 -46 20Z"
        }
        (Shape::Nintendo, false) => {
            "M-61 30 C-56 -1 -28 -12 12 -15 L47 -15 Q57 -15 60 -6 L64 13 C14 7 -27 8 -61 30Z"
        }
        (Shape::SteamController, true) => {
            "M-43 14 L-40 -2 Q-37 -17 -18 -17 H18 Q37 -17 40 -2 L43 14Z"
        }
        (Shape::SteamController, false) => {
            "M-60 17 Q-57 -14 -32 -16 Q0 -21 46 -15 Q59 -13 61 17 Q8 10 -60 17Z"
        }
    }
}

pub(super) fn outline(out: &mut String, shape: Shape, button: PadButton) -> fmt::Result {
    let dir = if matches!(button, RightShoulder | RightTrigger) {
        -1
    } else {
        1
    };
    let path = profile(shape, matches!(button, LeftTrigger | RightTrigger));
    write!(out, r#"<path transform="scale({dir} 1)" d="{path}"/>"#)
}

pub(super) fn cap(out: &mut String, shape: Shape, button: PadButton) -> fmt::Result {
    if shape == Shape::Offset {
        return Ok(());
    }
    out.push_str(r##"<g transform="translate(0 2)" fill="#070a10" stroke="#070a10" stroke-width="3" stroke-linejoin="round">"##);
    outline(out, shape, button)?;
    out.push_str(r##"</g><g fill="url(#metal)" stroke="#758294" stroke-width="1.45" stroke-linejoin="round">"##);
    outline(out, shape, button)?;
    out.push_str("</g>");
    Ok(())
}
