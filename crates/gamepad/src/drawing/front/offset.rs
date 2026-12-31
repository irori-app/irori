//! The two textured shells have empty stick wells. Reuse one cap both on
//! the static front and as the moving surface in the input tester.

use crate::input::PadButton::{self, *};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::fmt::{self, Write as _};

fn webp(out: &mut String, bytes: &[u8]) {
    out.push_str(r#" href="data:image/webp;base64,"#);
    STANDARD.encode_string(bytes, out);
    out.push_str(r#""/>"#);
}

pub(super) fn thumb(out: &mut String) {
    out.push_str(r#"<image x="-44" y="-44" width="88" height="88""#);
    webp(out, include_bytes!("thumb.webp"));
}

pub(super) fn shell(out: &mut String, light: bool) -> fmt::Result {
    out.push_str(r#"<image y="-7" width="640" height="431""#);
    let bytes: &[u8] = if light {
        include_bytes!("white.webp")
    } else {
        include_bytes!("black.webp")
    };
    webp(out, bytes);
    // Share is a physical engraving only. The input model exposes 17 keys.
    write!(
        out,
        r#"<path transform="translate(320 190)" fill="none" stroke="{}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M-5 -2H-8V6H8V-2H5 M0 1V-8 M-4 -4L0 -8L4 -4"/>"#,
        ink(light)
    )
}

pub(super) fn ink(light: bool) -> &'static str {
    if light { "#21232b" } else { "#f8faff" }
}

// Visible edges where each trigger meets its bumper and the case. Mirror
// only the contour on the right so that RT and RB stay readable.
pub(super) fn profile(out: &mut String, button: PadButton) -> fmt::Result {
    let dir = if matches!(button, RightTrigger | RightShoulder) {
        -1
    } else {
        1
    };
    let path = match button {
        LeftTrigger | RightTrigger => {
            "M-42 14 Q-40 0 -29 -5 C-15 -12 10 -13 26 -10 Q40 -8 43 7 C14 6 -19 8 -42 14Z"
        }
        LeftShoulder | RightShoulder => {
            "M-64 25 C-55 -10 -12 -16 39 -15 Q72 -15 76 10 C23 10 -25 2 -64 25Z"
        }
        _ => "M-16 -14 Q0 -20 16 -14 L15 16 H-15Z",
    };
    write!(out, r#"<path transform="scale({dir} 1)" d="{path}"/>"#)
}
