//! The two textured shells have empty stick wells. Reuse one cap both on
//! the static front and as the moving surface in the input tester.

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
    // Fine bevels make the two wells and the Guide legible on small cards.
    for (x, y, r) in [(133, 149, 53), (417, 222, 53), (320, 98, 30)] {
        write!(
            out,
            r#"<circle cx="{x}" cy="{y}" r="{r}" fill="none" stroke="{}" stroke-width="1.6" opacity=".32"/>"#,
            ink(light)
        )?;
    }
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
